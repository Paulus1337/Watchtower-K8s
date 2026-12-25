mod challenge;
mod content;
mod login;
mod target;

use crate::clock::DAY;
use crate::guard;
use crate::http::{Failure, Request, Response, Transport};
use crate::keyring::Credential;
use crate::reference::{Reference, is_digest};
use content::entries;
use ring::digest::{Context, SHA256, digest as hash};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::hash::Hash;
use std::time::{Duration, Instant};
use target::{Site, Target};

const TYPES: [&str; 4] = [
    "application/vnd.oci.image.index.v1+json",
    "application/vnd.docker.distribution.manifest.list.v2+json",
    "application/vnd.oci.image.manifest.v1+json",
    "application/vnd.docker.distribution.manifest.v2+json",
];
const SCHEMA1: &str = "application/vnd.docker.distribution.manifest.v1+";
const PRIVATE: &str = "the address is not public: check the DNS, or list your own registry in --private-registries";
const MANIFEST: usize = 4 << 20;
const CONTENT: usize = 1 << 20;
const KEPT: usize = 256;
const TAGS: usize = 10_000;
const HOPS: u8 = 5;
const LEAST: u64 = 10;
const LOOKUP: u64 = 30;
const SLOW: Duration = Duration::from_secs(10);
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;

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
    pub private: Vec<String>,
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

type Account = (Site, Vec<u8>);
type Grant = (String, Vec<u8>);
type Kept = (String, String, String, Vec<u8>);
type Asked = (Site, String, bool, Vec<u8>);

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

fn error(class: Class, detail: &str) -> Error {
    Error { class, detail: detail.chars().take(160).collect() }
}

pub(crate) fn sha256(data: impl AsRef<[u8]>) -> String {
    let mut text = "sha256:".to_owned();
    for byte in hash(&SHA256, data.as_ref()).as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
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

pub struct Registry<'a> {
    transport: &'a dyn Transport,
    settings: Settings,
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
    tags: HashMap<Asked, (u64, Result<String, Error>)>,
}

impl<'a> Registry<'a> {
    pub fn new(transport: &'a dyn Transport, settings: Settings) -> Registry<'a> {
        Registry {
            transport,
            settings,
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
        self.tokens.retain(|(_, _, end)| within(0, *end, now));
    }

    pub fn digest(&mut self, reference: &Reference, credentials: &[Credential], now: u64) -> Result<String, Error> {
        let place = self.address(reference, &reference.tag).ok();
        let key = place.map(|(target, direct)| (target.site(), target.rest, direct, seal(credentials)));
        let fresh = |(at, _): &&(u64, _)| within(*at, MINUTE, now);
        if let Some((_, found)) = key.as_ref().and_then(|key| self.tags.get(key)).filter(fresh) {
            return found.clone();
        }
        let job = self.job(reference, credentials, now);
        let result = self.resolve(job);
        let result = self.count(job, result);
        key.into_iter().for_each(|key| note(&mut self.tags, key, (now, result.clone())));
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
        (self.hops, self.failed, self.open, self.account) = (0, false, false, Account::default());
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
        let (first, end) = self.walk(job, &ask, None)?;
        let response = self.answer(job, &ask, first, end)?;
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

    fn listed(&self, place: &Target) -> bool {
        let named = |host: &String| host.eq_ignore_ascii_case(&place.authority);
        let reached = |(_, url): &(String, String)| Target::parse(url).is_some_and(|end| named(&end.authority));
        let Settings { private, insecure, endpoints, .. } = &self.settings;
        private.iter().chain(insecure).any(named) || endpoints.iter().any(reached)
    }

    fn walk(&mut self, job: Job, ask: &Ask, authorization: Option<&str>) -> Result<(Response, Target), Error> {
        let agent = crate::http::agent();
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
                return Ok((response, target));
            };
            let next = target.follow(location.trim()).filter(|next| self.open || !self.listed(next));
            target = next.ok_or_else(|| {
                error(Class::Registry, &format!("{place}: redirect to an address that is not allowed"))
            })?;
            if self.hops == HOPS {
                let detail = format!("{} {}: more than 5 redirects", ask.method, ask.target.authority);
                return Err(error(Class::Registry, &detail));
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
