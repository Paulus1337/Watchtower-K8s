use super::challenge::{Challenge, challenge};
use super::target::Target;
use super::{Ask, Class, DAY, Error, Grant, Job, Refusal, Registry, error, keep, note, seal, sha256, within};
use crate::http::{Response, encode};
use crate::json;
use crate::keyring::Credential;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

const REALMS: [(&str, &str); 2] = [("registry-1.docker.io", "auth.docker.io"), ("registry.gitlab.com", "gitlab.com")];
const TOKEN: usize = 64 << 10;
const BEARER: usize = 8 << 10;
const TRIES: usize = 8;

fn basic(credential: &Credential) -> String {
    format!("Basic {}", STANDARD.encode(format!("{}:{}", credential.username, credential.password)))
}

fn escape(text: &str) -> String {
    encode(text).replace("%3A", ":").replace("%2F", "/")
}

impl Registry<'_> {
    pub(super) fn answer(&mut self, job: Job, ask: &Ask, first: Response, end: Target) -> Result<Response, Error> {
        let ask = &Ask { safe: ask.safe && end.origin() == ask.target.origin(), target: end, ..*ask };
        let open = |realm: &Target| {
            let named = |host: &String| host.eq_ignore_ascii_case(&realm.authority);
            realm.secure || realm.origin() == ask.target.origin() || self.settings.insecure.iter().any(named)
        };
        let challenge = if first.status == 401 { challenge(&first, open) } else { Challenge::Unknown };
        let place = match &challenge {
            Challenge::Bearer(realm, _) => realm,
            _ => &ask.target,
        };
        if !self.open && self.listed(place) {
            let Ask { method, target, .. } = ask;
            let detail = format!("{method} {}: token realm at an address that is not allowed", target.authority);
            return Err(error(Class::Registry, &detail));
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
        let repository = ask.target.image().map_or(job.reference.repository.as_str(), |(_, repository)| repository);
        let scope = escape(&format!("repository:{repository}:pull"));
        let target = realm.at(format!("{}{mark}{service}scope={scope}", realm.rest));
        let grant = (sha256(target.url()), seal(credential));
        let valid = |(key, _, end): &&(Grant, String, u64)| *key == grant && within(0, *end, job.now);
        let kept = self.tokens.iter().find(valid).map(|(_, token, _)| format!("Bearer {token}"));
        let kept = kept.map(|token| self.walk(job, ask, Some(&token))).transpose()?;
        let old = |(response, end): &(Response, Target)| response.status == 401 && end.origin() == ask.target.origin();
        let (response, end) = match kept.filter(|answer| !old(answer)) {
            Some(answer) => answer,
            None => {
                self.tokens.retain(|(key, ..)| *key != grant);
                let token = self.token(job, grant, target, credential)?;
                self.walk(job, ask, Some(&format!("Bearer {token}")))?
            }
        };
        if response.status == 401 && end.origin() != ask.target.origin() {
            return self.answer(job, ask, response, end);
        }
        self.settle(job, ask, response)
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
        let (response, _) = self.walk(job, ask, authorization.as_deref())?;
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
        let Some((root, _)) = ask.target.image().filter(|_| ask.manifest) else {
            return false;
        };
        let target = ask.target.at(format!("{root}/v2/"));
        let base = Ask { method: "GET", target, manifest: false, safe: false, limit: TOKEN };
        self.walk(job, &base, authorization).is_ok_and(|(response, _)| response.status == 200)
    }
}
