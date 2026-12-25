use crate::json;
use crate::reference::{self, Reference};
use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, PAD_INDIFFERENT};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::net::Ipv6Addr;
use std::sync::Arc;

const LONGEST: usize = 8 << 10;
const BASE64: GeneralPurpose = GeneralPurpose::new(&STANDARD, PAD_INDIFFERENT.with_decode_allow_trailing_bits(true));

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Credential {
    pub username: String,
    pub password: String,
}

#[derive(Clone, Default)]
pub struct Keyring {
    sources: Vec<Arc<Vec<(String, Credential)>>>,
}

impl Keyring {
    pub fn parse(data: &[u8], legacy: bool) -> Result<Keyring, String> {
        let none = Map::new();
        let document = json::parse(data, json::NODES).ok_or("invalid JSON")?;
        let top = object(Some(&document), &none).ok_or("not a JSON object")?;
        let auths = if legacy { top } else { object(top.get("auths"), &none).ok_or("auths is not a JSON object")? };
        let mut entries: Vec<(String, Credential)> = auths.iter().filter_map(entry).collect();
        entries.sort_by(|left, right| right.0.cmp(&left.0));
        Ok(Keyring { sources: vec![Arc::new(entries)] })
    }

    pub fn extend(&mut self, other: Keyring) {
        self.sources.extend(other.sources);
    }

    pub fn lookup(&self, reference: &Reference) -> Vec<Credential> {
        let mut seen = HashSet::new();
        let chosen = self.sources.iter().flat_map(|source| {
            let pick = |wanted: &dyn Fn(&str) -> bool| {
                source.iter().filter(|(key, _)| wanted(key)).map(|(_, credential)| credential).collect::<Vec<_>>()
            };
            let found = pick(&|key| matches(key, reference));
            let hub = found.is_empty() && reference.host == "docker.io";
            if hub { pick(&|key| key == "index.docker.io") } else { found }
        });
        chosen.filter(|credential| seen.insert(*credential)).cloned().collect()
    }
}

fn object<'a>(value: Option<&'a Value>, none: &'a Map<String, Value>) -> Option<&'a Map<String, Value>> {
    value.filter(|value| !value.is_null()).map_or(Some(none), Value::as_object)
}

fn entry((location, value): (&String, &Value)) -> Option<(String, Credential)> {
    let field = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default();
    let decoded = BASE64.decode(field("auth").replace(['\r', '\n'], "")).ok()?;
    let auth = String::from_utf8(decoded).ok()?;
    let pair = if field("auth").is_empty() { (field("username"), field("password")) } else { auth.split_once(':')? };
    let credential = Credential { username: pair.0.into(), password: pair.1.into() };
    let usable = !pair.0.is_empty() && !pair.1.is_empty() && pair.0.len() + pair.1.len() <= LONGEST;
    key(location).filter(|_| usable).map(|key| (key, credential))
}

fn cut(text: &str) -> (&str, &str) {
    text.find('/').and_then(|at| text.split_at_checked(at)).unwrap_or((text, ""))
}

fn key(location: &str) -> Option<String> {
    let schemeless = location.strip_prefix("https://").or_else(|| location.strip_prefix("http://"));
    let (host, path) = cut(schemeless.unwrap_or(location));
    let digits = |port: &str| port.bytes().all(|byte| byte.is_ascii_digit());
    let valid = match host.strip_prefix('[').and_then(|rest| rest.split_once("]:")) {
        Some((address, port)) => address.parse::<Ipv6Addr>().is_ok() && digits(port),
        None => {
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._*-:".contains(&byte);
            host.bytes().all(plain) && host.split_once(':').is_none_or(|(_, port)| digits(port))
        }
    };
    let versioned = |prefix: &&str| path.strip_prefix(*prefix).filter(|rest| rest.starts_with('/'));
    let path = ["/v1", "/v2"].iter().find_map(versioned).unwrap_or(path);
    valid.then(|| format!("{}{}", host.to_ascii_lowercase(), if path == "/" { "" } else { path }))
}

fn split(host: &str) -> (&str, &str) {
    match reference::split(host) {
        (name, Some(port)) => (name.trim_matches(['[', ']']), port),
        (name, None) => (name, ""),
    }
}

fn glob(pattern: &str, name: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else { return pattern == name };
    let (middle, tail) = rest.rsplit_once('*').unwrap_or(("", rest));
    let inner = name.strip_prefix(head).and_then(|name| name.strip_suffix(tail));
    let skip = |name: &str, part: &str| name.find(part).map(|at| at + part.len());
    inner.is_some_and(|name| middle.split('*').try_fold(name, |name, part| name.get(skip(name, part)?..)).is_some())
}

fn matches(key: &str, reference: &Reference) -> bool {
    let ((host, path), (name, port)) = (cut(key), split(&reference.host));
    let (pattern, wanted) = split(host);
    wanted == port
        && path.strip_prefix('/').is_none_or(|prefix| reference.repository.starts_with(prefix))
        && pattern.split('.').count() == name.split('.').count()
        && pattern.split('.').zip(name.split('.')).all(|(pattern, name)| glob(pattern, name))
}
