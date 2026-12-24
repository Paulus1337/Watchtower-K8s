use crate::guard;
use crate::http::{Failure, Request, Response, Transport};
use crate::json;
use crate::keyring::Credential;
use crate::reference::{Reference, is_digest};
use crate::{NAME, VERSION, state};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::digest::{Context, SHA256, digest as hash};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::time::{Duration, Instant};
use ureq::http::Uri;

const TYPES: [&str; 4] = [
    "application/vnd.oci.image.index.v1+json",
    "application/vnd.docker.distribution.manifest.list.v2+json",
    "application/vnd.oci.image.manifest.v1+json",
    "application/vnd.docker.distribution.manifest.v2+json",
];
const SCHEMA1: &str = "application/vnd.docker.distribution.manifest.v1+";
const PRIVATE: &str = "the address is not public: check the DNS, or list your own registry in --private-registries";
const REALMS: [(&str, &str); 2] = [("registry-1.docker.io", "auth.docker.io"), ("registry.gitlab.com", "gitlab.com")];
const MANIFEST: usize = 4 << 20;
const CONTENT: usize = 1 << 20;
const TOKEN: usize = 64 << 10;
const BEARER: usize = 8 << 10;
const KEPT: usize = 256;
const TAGS: usize = 10_000;
const ENTRIES: usize = 64;
const TRIES: usize = 8;
const HOPS: u8 = 5;
const LEAST: u64 = 10;
const LOOKUP: u64 = 30;
const SLOW: Duration = Duration::from_secs(10);
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    NotFound,
    Unauthorized,
    RateLimited,
    Unreachable,
    Registry,
    Budget,
    NodeLocal,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::NotFound => "NotFound",
            Class::Unauthorized => "Unauthorized",
            Class::RateLimited => "RateLimited",
            Class::Unreachable => "Unreachable",
            Class::Registry => "Registry",
            Class::Budget => "Budget",
            Class::NodeLocal => "NodeLocal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub class: Class,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub insecure: Vec<String>,
    pub endpoints: Vec<(String, String)>,
    pub realms: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub ok: u64,
    pub unauthorized: u64,
    pub not_found: u64,
    pub rate_limited: u64,
    pub error: u64,
}

type Site = (bool, String, u16);
type Account = (Site, Vec<u8>);
type Grant = (String, Vec<u8>);
type Kept = (String, String, String, Vec<u8>);
type Asked = (Site, String, bool, Vec<u8>);

#[derive(Clone)]
struct Target {
    secure: bool,
    authority: String,
    host: String,
    port: u16,
    rest: String,
}

impl Target {
    fn parse(url: &str) -> Option<Target> {
        let uri = url.parse::<Uri>().ok()?;
        let secure = match uri.scheme_str()? {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let authority = uri.authority().filter(|authority| !authority.as_str().contains('@'))?;
        let port = match authority.as_str().strip_prefix(authority.host()) {
            Some("") if secure => 443,
            Some("") => 80,
            _ => authority.port_u16()?,
        };
        let rest = uri.path_and_query().map(ToString::to_string).unwrap_or_default();
        Some(Target {
            secure,
            authority: authority.to_string(),
            host: authority.host().to_ascii_lowercase(),
            port,
            rest,
        })
    }

    fn scheme(&self) -> &'static str {
        if self.secure { "https" } else { "http" }
    }

    fn url(&self) -> String {
        format!("{}://{}{}", self.scheme(), self.authority, self.rest)
    }

    fn origin(&self) -> (bool, &str, u16) {
        (self.secure, &self.host, self.port)
    }

    fn site(&self) -> Site {
        (self.secure, self.host.clone(), self.port)
    }

    fn follow(&self, location: &str) -> Option<Target> {
        let local = location.starts_with('/') && !location.starts_with("//");
        let prefix = if local { format!("{}://{}", self.scheme(), self.authority) } else { String::new() };
        Target::parse(&format!("{prefix}{location}")).filter(|next| next.secure || next.origin() == self.origin())
    }
}

struct Ask {
    method: &'static str,
    target: Target,
    manifest: bool,
    safe: bool,
    limit: usize,
}

#[derive(Clone, Copy)]
struct Job<'j> {
    reference: &'j Reference,
    credentials: &'j [Credential],
    now: u64,
    start: Instant,
}

struct Refusal {
    run: u64,
    wait: u64,
    at: u64,
}

enum Challenge {
    Bearer(Target, Option<String>),
    Basic,
    Unknown,
}

fn error(class: Class, detail: &str) -> Error {
    Error { class, detail: detail.chars().take(160).collect() }
}

pub fn sha256(data: &[u8]) -> String {
    hash(&SHA256, data).as_ref().iter().fold("sha256:".to_owned(), |text, byte| format!("{text}{byte:02x}"))
}

fn seal<'c>(credentials: impl IntoIterator<Item = &'c Credential>) -> Vec<u8> {
    let mut context = Context::new(&SHA256);
    for text in credentials.into_iter().flat_map(|credential| [&credential.username, &credential.password]) {
        context.update(&text.len().to_le_bytes());
        context.update(text.as_bytes());
    }
    context.finish().as_ref().to_vec()
}

fn paused(until: u64, now: u64) -> bool {
    (1..=HOUR).contains(&until.saturating_sub(now))
}

fn within(at: u64, span: u64, now: u64) -> bool {
    (at..at.saturating_add(span)).contains(&now)
}

fn basic(credential: &Credential) -> String {
    format!("Basic {}", STANDARD.encode(format!("{}:{}", credential.username, credential.password)))
}

fn escape(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~:/".contains(&byte);
    text.bytes().map(|byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

fn kind(response: &Response) -> String {
    let stated = response.header("content-type").unwrap_or_default();
    stated.split_once(';').map_or(stated, |(kind, _)| kind).trim().to_ascii_lowercase()
}

fn note<K: Eq + Hash, V>(map: &mut HashMap<K, V>, key: K, value: V) {
    if map.len() < TAGS || map.contains_key(&key) {
        map.insert(key, value);
    }
}

fn keep<T>(cache: &mut VecDeque<T>, entry: T) {
    cache.push_back(entry);
    if cache.len() > KEPT {
        cache.pop_front();
    }
}

fn challenge(response: &Response) -> Challenge {
    let mut found = Challenge::Unknown;
    for (_, value) in response.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("www-authenticate")) {
        let (scheme, mut rest) = value.trim().split_once(' ').unwrap_or((value.trim(), ""));
        let (mut realm, mut service) = (None, None);
        while let Some((name, after)) = rest.split_once('=') {
            let (text, tail) = match after.trim_start().strip_prefix('"') {
                Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
                None => after.split_once(',').unwrap_or((after, "")),
            };
            match name.trim().to_ascii_lowercase().as_str() {
                "realm" => realm = Target::parse(text.trim()),
                "service" => service = Some(text.trim().to_owned()).filter(|service| !service.is_empty()),
                _ => {}
            }
            rest = tail.trim_start_matches([',', ' ']);
        }
        match realm.filter(|realm| realm.secure && scheme.eq_ignore_ascii_case("bearer")) {
            Some(realm) => return Challenge::Bearer(realm, service),
            None if scheme.eq_ignore_ascii_case("basic") => found = Challenge::Basic,
            None => {}
        }
    }
    found
}

fn entry(item: &Value) -> Option<String> {
    let plain = |text: &&str| {
        (1..=32).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    let word = |name: &str| item.get("platform")?.get(name)?.as_str().filter(plain);
    let (os, architecture) = (word("os")?, word("architecture")?);
    let digest = item.get("digest").and_then(Value::as_str).filter(|digest| is_digest(digest))?;
    let variant = word("variant").map(|variant| format!("/{variant}")).unwrap_or_default();
    let attestation = item.get("annotations").is_some_and(|notes| notes.get("vnd.docker.reference.type").is_some());
    let image = !attestation && (os, architecture) != ("unknown", "unknown");
    image.then(|| format!("{os}/{architecture}{variant}={digest}"))
}

fn entries(digest: &str, body: &[u8]) -> Result<Vec<String>, Error> {
    let document = json::parse(body, json::NODES).unwrap_or_default();
    if document.get("schemaVersion").and_then(Value::as_u64) != Some(2) {
        return Err(error(Class::Registry, "the content is not a schema 2 manifest"));
    }
    let Some(manifests) = document.get("manifests").and_then(Value::as_array) else {
        let id = document.pointer("/config/digest").and_then(Value::as_str).filter(|id| is_digest(id));
        return Ok([format!("*={digest}")].into_iter().chain(id.map(state::image)).collect());
    };
    let mut found: Vec<String> = manifests.iter().filter_map(entry).collect();
    found.sort();
    found.dedup();
    if found.len() > ENTRIES {
        return Err(error(Class::Registry, "the index has more than 64 platform entries"));
    }
    Ok(found)
}

pub struct Registry<'a> {
    transport: &'a dyn Transport,
    settings: Settings,
    private: Vec<String>,
    clock: fn() -> Instant,
    run: u64,
    hops: u8,
    failed: bool,
    open: bool,
    account: Account,
    counts: Counts,
    failures: HashMap<Account, Vec<Error>>,
    pauses: HashMap<Account, u64>,
    scarce: HashSet<Account>,
    refused: HashMap<Account, Refusal>,
    tokens: VecDeque<(Grant, String, u64)>,
    contents: VecDeque<(Kept, Vec<String>)>,
    tags: HashMap<Asked, Result<String, Error>>,
}

impl<'a> Registry<'a> {
    pub fn new(transport: &'a dyn Transport, settings: Settings) -> Registry<'a> {
        Registry {
            transport,
            settings,
            private: Vec::new(),
            clock: Instant::now,
            run: 0,
            hops: 0,
            failed: false,
            open: false,
            account: Account::default(),
            counts: Counts::default(),
            failures: HashMap::new(),
            pauses: HashMap::new(),
            scarce: HashSet::new(),
            refused: HashMap::new(),
            tokens: VecDeque::new(),
            contents: VecDeque::new(),
            tags: HashMap::new(),
        }
    }

    pub fn private(&mut self, hosts: Vec<String>) {
        self.private = hosts;
    }

    pub fn clock(&mut self, clock: fn() -> Instant) {
        self.clock = clock;
    }

    pub fn resume(&mut self) {
        self.failures.clear();
        self.tags.clear();
    }

    pub fn begin(&mut self, now: u64) {
        self.run += 1;
        self.resume();
        self.scarce.clear();
        self.pauses.retain(|_, until| paused(*until, now));
        self.refused.retain(|_, refusal| within(refusal.at, 2 * DAY, now));
        self.tokens.retain(|(_, _, end)| now < *end);
    }

    pub fn digest(&mut self, reference: &Reference, credentials: &[Credential], now: u64) -> Result<String, Error> {
        let place = self.address(reference, &reference.tag).ok();
        let key = place.map(|(target, direct)| (target.site(), target.rest, direct, seal(credentials)));
        if let Some(found) = key.as_ref().and_then(|key| self.tags.get(key)) {
            return found.clone();
        }
        let job = self.job(reference, credentials, now);
        let result = self.resolve(job);
        let result = self.count(job, result);
        key.into_iter().for_each(|key| note(&mut self.tags, key, result.clone()));
        result
    }

    pub fn content(
        &mut self,
        reference: &Reference,
        digest: &str,
        credentials: &[Credential],
        now: u64,
    ) -> Result<Vec<String>, Error> {
        let key = (reference.host.clone(), reference.repository.clone(), digest.to_owned(), seal(credentials));
        if let Some((_, found)) = self.contents.iter().find(|(kept, _)| *kept == key) {
            return Ok(found.clone());
        }
        let job = self.job(reference, credentials, now);
        let result = self.inspect(job, digest);
        if let Ok(found) = &result {
            keep(&mut self.contents, (key, found.clone()));
        }
        self.count(job, result)
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    fn job<'j>(&mut self, reference: &'j Reference, credentials: &'j [Credential], now: u64) -> Job<'j> {
        (self.hops, self.failed) = (0, false);
        Job { reference, credentials, now, start: (self.clock)() }
    }

    fn spent(&self, job: Job) -> Duration {
        (self.clock)().saturating_duration_since(job.start)
    }

    fn count<T>(&mut self, job: Job, result: Result<T, Error>) -> Result<T, Error> {
        if !self.failed && self.spent(job) > SLOW {
            self.fail(Class::Unreachable, "a lookup at this host took more than 10 s");
        }
        let counter = match result.as_ref().map_err(|error| error.class) {
            Ok(_) => &mut self.counts.ok,
            Err(Class::Unauthorized) => &mut self.counts.unauthorized,
            Err(Class::NotFound) => &mut self.counts.not_found,
            Err(Class::RateLimited) => &mut self.counts.rate_limited,
            Err(_) => &mut self.counts.error,
        };
        *counter += 1;
        result
    }

    fn resolve(&mut self, job: Job) -> Result<String, Error> {
        let head = self.fetch(job, "HEAD", &job.reference.tag, MANIFEST)?;
        let usable = |stated: &&str| head.status == 200 && is_digest(stated) && TYPES.contains(&kind(&head).as_str());
        match head.header("docker-content-digest").map(str::trim).filter(usable) {
            Some(stated) => Ok(stated.to_owned()),
            None => self.fetch(job, "GET", &job.reference.tag, MANIFEST).map(|full| sha256(&full.body)),
        }
    }

    fn inspect(&mut self, job: Job, digest: &str) -> Result<Vec<String>, Error> {
        if !is_digest(digest) {
            return Err(error(Class::Registry, "the digest is not a sha256 digest"));
        }
        let full = self.fetch(job, "GET", digest, CONTENT)?;
        if sha256(&full.body) != digest {
            return Err(error(Class::Registry, "the content does not match its digest"));
        }
        entries(digest, &full.body)
    }

    fn address(&self, reference: &Reference, last: &str) -> Result<(Target, bool), Error> {
        let named = |entry: &String| entry.eq_ignore_ascii_case(&reference.host);
        let endpoint = self.settings.endpoints.iter().find(|(host, _)| named(host));
        let base = match endpoint {
            Some((_, url)) => url.trim_end_matches('/').to_owned(),
            None if guard::local(&reference.host) => {
                return Err(error(Class::NodeLocal, "a node-local image host needs an entry in --registry-endpoints"));
            }
            None if self.settings.insecure.iter().any(named) => format!("http://{}", reference.host),
            None if reference.host == "docker.io" => "https://registry-1.docker.io".to_owned(),
            None => format!("https://{}", reference.host),
        };
        Target::parse(&format!("{base}/v2/{}/manifests/{last}", reference.repository))
            .map(|target| (target, endpoint.is_none()))
            .ok_or_else(|| error(Class::Registry, "the image name does not give a valid registry address"))
    }

    fn fetch(&mut self, job: Job, method: &'static str, last: &str, limit: usize) -> Result<Response, Error> {
        let (target, direct) = self.address(job.reference, last)?;
        (self.account, self.open) = ((target.site(), seal(job.credentials)), self.listed(&target));
        if let Some(failure) = self.failures.get(&self.account).and_then(|failures| failures.get(2)) {
            return Err(failure.clone());
        }
        if self.pauses.get(&self.account).is_some_and(|until| paused(*until, job.now)) {
            return Err(error(Class::RateLimited, "the host is paused after status 429"));
        }
        if method == "GET" && self.scarce.contains(&self.account) {
            return Err(error(Class::Budget, "the rest of the rate limit of the host is left to the nodes"));
        }
        let ask = Ask { method, safe: direct && target.secure, target, manifest: true, limit };
        let response = self.negotiate(job, &ask)?;
        let count = |name: &str| {
            let stated = response.header(name)?;
            stated.split_once(';').map_or(stated, |(count, _)| count).trim().parse::<u64>().ok()
        };
        if let Some(left) = count("ratelimit-remaining") {
            self.scarce.remove(&self.account);
            let least = LEAST.max(count("ratelimit-limit").unwrap_or_default().div_ceil(2));
            let scarce = left < least && self.scarce.len() < TAGS;
            self.scarce.extend(scarce.then(|| self.account.clone()));
        }
        if kind(&response).starts_with(SCHEMA1) {
            return Err(error(Class::Registry, "the registry answered with a schema 1 manifest"));
        }
        Ok(response)
    }

    fn negotiate(&mut self, job: Job, ask: &Ask) -> Result<Response, Error> {
        let first = self.call(job, ask, None)?;
        let challenge = if first.status == 401 { challenge(&first) } else { Challenge::Unknown };
        let place = match &challenge {
            Challenge::Bearer(realm, _) => realm,
            _ => &ask.target,
        };
        if !self.open && self.listed(place) {
            let place = format!("{} {}", ask.method, ask.target.authority);
            return Err(error(Class::Registry, &format!("{place}: token realm at an address that is not allowed")));
        }
        let mut result = self.settle(job, ask, first);
        for credential in self.attempts(job, ask, &challenge, place) {
            result = match &challenge {
                Challenge::Bearer(realm, service) => self.bearer(job, ask, realm, service, credential),
                _ => self.present(job, ask, credential),
            };
            if result.is_ok() {
                self.refused.remove(&(place.site(), seal(credential)));
            }
            if !matches!(&result, Err(Error { class: Class::Unauthorized | Class::NotFound, .. })) {
                break;
            }
        }
        let withheld = |realm: &Target| ask.safe && !job.credentials.is_empty() && !self.trusted(job, ask, realm);
        match (&challenge, result) {
            (Challenge::Bearer(realm, _), Err(Error { class: Class::Unauthorized, .. })) if withheld(realm) => {
                let detail = format!("credentials not sent to realm {}, see --realm-allow", realm.authority);
                Err(error(Class::Unauthorized, &detail))
            }
            (_, result) => result,
        }
    }

    fn listed(&self, place: &Target) -> bool {
        let named = |host: &String| host.eq_ignore_ascii_case(&place.authority);
        let reached = |(_, url): &(String, String)| Target::parse(url).is_some_and(|end| named(&end.authority));
        self.private.iter().chain(&self.settings.insecure).any(named) || self.settings.endpoints.iter().any(reached)
    }

    fn attempts<'c>(
        &self,
        job: Job<'c>,
        ask: &Ask,
        challenge: &Challenge,
        place: &Target,
    ) -> Vec<Option<&'c Credential>> {
        let resting = |refusal: &Refusal| {
            let runs = self.run.saturating_sub(refusal.run);
            runs == 0 || (runs <= refusal.wait && within(refusal.at, DAY, job.now))
        };
        let free =
            |credential: &&Credential| !self.refused.get(&(place.site(), seal(Some(*credential)))).is_some_and(resting);
        let ready = || job.credentials.iter().take(TRIES).filter(free).map(Some).collect();
        let anonymous = job.credentials.is_empty() || !ask.safe;
        match challenge {
            Challenge::Bearer(realm, _) if anonymous || !self.trusted(job, ask, realm) => vec![None],
            Challenge::Bearer(..) => ready(),
            Challenge::Basic if ask.safe => ready(),
            _ => Vec::new(),
        }
    }

    fn trusted(&self, job: Job, ask: &Ask, realm: &Target) -> bool {
        let at = |name: &str, place: &Target| {
            Target::parse(&format!("https://{name}")).is_some_and(|named| named.origin() == place.origin())
        };
        let from = |name: &str| name.eq_ignore_ascii_case(&job.reference.host) || at(name, &ask.target);
        let listed = self.settings.realms.iter().map(|(registry, host)| (registry.as_str(), host.as_str()));
        realm.origin() == ask.target.origin()
            || REALMS.into_iter().chain(listed).any(|(registry, host)| from(registry) && at(host, realm))
    }

    fn bearer(
        &mut self,
        job: Job,
        ask: &Ask,
        realm: &Target,
        service: &Option<String>,
        credential: Option<&Credential>,
    ) -> Result<Response, Error> {
        let service = service.as_ref().map(|service| format!("service={}&", escape(service))).unwrap_or_default();
        let mark = if realm.rest.contains('?') { '&' } else { '?' };
        let scope = escape(&format!("repository:{}:pull", job.reference.repository));
        let target = Target { rest: format!("{}{mark}{service}scope={scope}", realm.rest), ..realm.clone() };
        let grant = (sha256(target.url().as_bytes()), seal(credential));
        let valid = |(key, _, end): &&(Grant, String, u64)| *key == grant && job.now < *end;
        if let Some(token) = self.tokens.iter().find(valid).map(|(_, token, _)| format!("Bearer {token}")) {
            let response = self.call(job, ask, Some(&token))?;
            if response.status != 401 {
                return self.settle(job, ask, response);
            }
            self.tokens.retain(|(key, ..)| *key != grant);
        }
        let token = self.token(job, grant, target, credential)?;
        self.direct(job, ask, Some(&format!("Bearer {token}")))
    }

    fn token(
        &mut self,
        job: Job,
        grant: Grant,
        target: Target,
        credential: Option<&Credential>,
    ) -> Result<String, Error> {
        let ask = Ask { method: "GET", target, manifest: false, safe: false, limit: TOKEN };
        let response = self.present(job, &ask, credential)?;
        let answer = json::parse(&response.body, json::NODES).unwrap_or_default();
        let usable =
            |token: &&str| (1..=BEARER).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_graphic());
        let field = |name: &str| answer.get(name).and_then(Value::as_str).filter(usable);
        let token = field("token").or_else(|| field("access_token")).ok_or_else(|| {
            error(Class::Registry, &format!("GET {}: the answer has no usable token", ask.target.authority))
        })?;
        let life = answer.get("expires_in").and_then(Value::as_u64).unwrap_or(60).max(60);
        keep(&mut self.tokens, (grant, token.to_owned(), job.now.saturating_add(life - 10)));
        Ok(token.to_owned())
    }

    fn present(&mut self, job: Job, ask: &Ask, credential: Option<&Credential>) -> Result<Response, Error> {
        let authorization = credential.map(basic);
        let response = self.call(job, ask, authorization.as_deref())?;
        if let Some(credential) = credential.filter(|_| response.status == 401)
            && !self.valid(job, ask, authorization.as_deref())
        {
            let key = (ask.target.site(), seal(Some(credential)));
            let wait = self.refused.get(&key).map_or(1, |refusal| refusal.wait.saturating_mul(2));
            note(&mut self.refused, key, Refusal { run: self.run, wait, at: job.now });
        }
        self.settle(job, ask, response)
    }

    fn valid(&mut self, job: Job, ask: &Ask, authorization: Option<&str>) -> bool {
        let tail = format!("{}/manifests/", job.reference.repository);
        let Some((rest, _)) = ask.target.rest.rsplit_once(&tail).filter(|_| ask.manifest) else {
            return false;
        };
        let target = Target { rest: rest.to_owned(), ..ask.target.clone() };
        let base = Ask { method: "GET", target, manifest: false, safe: false, limit: TOKEN };
        self.call(job, &base, authorization).is_ok_and(|response| response.status == 200)
    }

    fn direct(&mut self, job: Job, ask: &Ask, authorization: Option<&str>) -> Result<Response, Error> {
        let response = self.call(job, ask, authorization)?;
        self.settle(job, ask, response)
    }

    fn call(&mut self, job: Job, ask: &Ask, authorization: Option<&str>) -> Result<Response, Error> {
        let agent = format!("{NAME}/{VERSION}");
        let accept = if ask.manifest { TYPES.join(", ") } else { "application/json".to_owned() };
        let fixed = authorization.is_some_and(|value| value.starts_with("Basic "));
        let mut target = ask.target.clone();
        loop {
            let place = format!("{} {}", ask.method, target.authority);
            let Some(timeout) = LOOKUP.checked_sub(self.spent(job).as_secs()).filter(|left| *left > 0) else {
                return Err(self.fail(Class::Unreachable, &format!("{place}: the 30 s of the lookup are used up")));
            };
            let allowed = authorization.filter(|_| target.origin() == ask.target.origin());
            let headers = [("Accept", accept.as_str()), ("User-Agent", agent.as_str())];
            let headers = headers.into_iter().chain(allowed.map(|value| ("Authorization", value)));
            let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
            let (method, url, limit) = (ask.method, target.url(), ask.limit);
            let request = Request { method, url, headers, limit, timeout, ..Default::default() };
            let response = match self.transport.send(&request) {
                Ok(response) => response,
                Err(Failure::TooLarge) => return Err(error(Class::Registry, &format!("{place}: answer too large"))),
                Err(Failure::Refused) => return Err(self.fail(Class::Unreachable, PRIVATE)),
                Err(Failure::Network(cause)) => {
                    return Err(self.fail(Class::Unreachable, &format!("{place}: {cause}")));
                }
            };
            let moved = !fixed && matches!(response.status, 301 | 302 | 303 | 307 | 308);
            let Some(location) = response.header("location").filter(|_| moved) else {
                return Ok(response);
            };
            let next = target.follow(location.trim()).filter(|next| self.open || !self.listed(next));
            target = next.ok_or_else(|| {
                error(Class::Registry, &format!("{place}: redirect to an address that is not allowed"))
            })?;
            if self.hops == HOPS {
                let place = format!("{} {}", ask.method, ask.target.authority);
                return Err(error(Class::Registry, &format!("{place}: more than 5 redirects")));
            }
            self.hops += 1;
        }
    }

    fn settle(&mut self, job: Job, ask: &Ask, response: Response) -> Result<Response, Error> {
        let detail = format!("{} {}: status {}", ask.method, ask.target.authority, response.status);
        let class = match response.status {
            200 => return Ok(response),
            405 if ask.method == "HEAD" => return Ok(response),
            401 | 403 => Class::Unauthorized,
            404 if ask.manifest => Class::NotFound,
            429 => {
                let stated = response.header("retry-after").and_then(|value| value.trim().parse::<u64>().ok());
                let wait = stated.map_or(300, |seconds| seconds.clamp(60, HOUR));
                note(&mut self.pauses, self.account.clone(), job.now.saturating_add(wait));
                Class::RateLimited
            }
            500..=599 => return Err(self.fail(Class::Registry, &detail)),
            _ => Class::Registry,
        };
        Err(error(class, &detail))
    }

    fn fail(&mut self, class: Class, detail: &str) -> Error {
        let failure = error(class, detail);
        self.failed = true;
        self.failures.entry(self.account.clone()).or_default().push(failure.clone());
        failure
    }
}
