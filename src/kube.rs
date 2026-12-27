mod objects;

use crate::http::{self, Request, Response, Transport, encode};
use crate::{clock, json};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use objects::{build, member, platform, size, text};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

const APPS: &str = "/apis/apps/v1";
const CORE: &str = "/api/v1";
const EVENTS: &str = "/apis/events.k8s.io/v1";
const JSON: &str = "application/json";
const MERGE: &str = "application/strategic-merge-patch+json";
const BODY: usize = 8 << 20;
const SINGLE: usize = 16 << 20;
const WEIGHT: usize = 8 << 20;
const NODES: usize = 50_000;
const ITEMS: &[u8] = b"\"items\"";
const LARGE: &str = "the response is too large";
const TOKEN: u64 = 64 << 10;
const PAGE: usize = 100;
const PAGES: usize = 10_000;
const SHRUNK: usize = 20;
const STREAK: usize = 50;
pub(crate) const SUBDOMAIN: usize = 253;
const WAIT: u64 = 30;
const INSTANCE: usize = 128;
pub(crate) const NOTE: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    Deployment,
    StatefulSet,
    DaemonSet,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Deployment, Kind::StatefulSet, Kind::DaemonSet];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Deployment => "Deployment",
            Kind::StatefulSet => "StatefulSet",
            Kind::DaemonSet => "DaemonSet",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Kind::Deployment => "deployments",
            Kind::StatefulSet => "statefulsets",
            Kind::DaemonSet => "daemonsets",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub policy: String,
    pub init: bool,
    pub dns: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workload {
    pub kind: Kind,
    pub namespace: String,
    pub name: String,
    pub uid: String,
    pub version: String,
    pub annotations: BTreeMap<String, String>,
    pub template: BTreeMap<String, String>,
    pub selector: String,
    pub containers: Vec<Container>,
    pub owned: bool,
    pub terminating: bool,
    pub paused: bool,
    pub on_delete: bool,
    pub partition: i64,
    pub min_ready: i64,
    pub deadline: bool,
    pub finished: bool,
    pub generation: i64,
    pub observed: i64,
    pub replicas: i64,
    pub current: i64,
    pub updated: i64,
    pub ready: i64,
    pub available: i64,
    pub desired: i64,
    pub history: i64,
    pub revision: String,
    pub update_revision: String,
}

impl Container {
    pub fn always(&self) -> bool {
        self.policy == "Always"
    }

    pub fn never(&self) -> bool {
        self.policy == "Never"
    }
}

impl Workload {
    pub fn identity(&self) -> Workload {
        let (namespace, name, uid) = (self.namespace.clone(), self.name.clone(), self.uid.clone());
        Workload { kind: self.kind, namespace, name, uid, ..Workload::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pod {
    pub name: String,
    pub node: String,
    pub runtime: String,
    pub ready: bool,
    pub changed: u64,
    pub since: Option<u64>,
    pub secrets: Vec<String>,
    pub images: Vec<(String, String)>,
    pub pulls: Vec<(String, bool)>,
    pub pulled: Vec<(String, String)>,
    pub blind: bool,
    pub unscheduled: bool,
    pub ip: String,
    pub port: u16,
    pub created: u64,
    pub crashed: bool,
    pub empty: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Secret {
    pub legacy: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub namespace: String,
    pub name: String,
    pub uid: String,
    pub reason: String,
    pub action: String,
    pub warning: bool,
    pub note: String,
    pub time: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Conflict,
    Gone,
    Forbidden,
    Status(u16),
    Network(String),
    Invalid(String),
}

pub trait Api {
    fn workloads(&self, namespace: &str, wanted: &dyn Fn(&Workload) -> bool) -> Result<Vec<Workload>, Failure>;
    fn get(&self, workload: &Workload) -> Result<Workload, Failure>;
    fn pods(&self, workload: &Workload) -> Result<Vec<Pod>, Failure>;
    fn platforms(&self) -> Result<Vec<String>, Failure>;
    fn secret(&self, namespace: &str, name: &str) -> Result<Secret, Failure>;
    fn patch(&self, workload: &Workload, body: &str) -> Result<(), Failure>;
    fn pull(&self, namespace: &str, pod: &str, body: &str) -> Result<(), Failure>;
    fn event(&self, event: &Event) -> Result<(), Failure>;
}

pub struct Cluster<'a> {
    transport: &'a dyn Transport,
    base: String,
    token: PathBuf,
    instance: String,
    sleep: fn(Duration),
}

impl<'a> Cluster<'a> {
    pub fn new(transport: &'a dyn Transport, base: String, token: PathBuf, instance: String) -> Cluster<'a> {
        Cluster { transport, base, token, instance, sleep: std::thread::sleep }
    }

    pub fn with_sleep(mut self, sleep: fn(Duration)) -> Cluster<'a> {
        self.sleep = sleep;
        self
    }

    fn bearer(&self) -> Result<String, Failure> {
        let mut text = String::new();
        File::open(&self.token)
            .and_then(|file| file.take(TOKEN).read_to_string(&mut text))
            .map(|_| format!("Bearer {}", text.trim()))
            .map_err(|error| Failure::Invalid(format!("token file: {}", error.kind())))
    }

    fn answer(
        &self,
        method: &'static str,
        path: &str,
        query: &str,
        body: Option<(&str, &[u8])>,
        limit: usize,
    ) -> Result<Response, Failure> {
        if path.split('/').skip(1).any(|part| matches!(part, "" | "." | "..")) {
            return Err(Failure::Invalid("empty or relative name in the request path".to_string()));
        }
        let (mut renewed, mut waited) = (false, false);
        loop {
            let mut headers = vec![
                ("Accept".to_string(), JSON.to_string()),
                ("Authorization".to_string(), self.bearer()?),
                ("User-Agent".to_string(), http::agent()),
            ];
            headers.extend(body.map(|(kind, _)| ("Content-Type".to_string(), kind.to_string())));
            let url = format!("{}{path}{query}", self.base);
            let sent = body.map_or_else(Vec::new, |(_, bytes)| bytes.to_vec());
            let request = Request { method, url, headers, body: sent, limit, timeout: 0 };
            let response = self.transport.send(&request).map_err(network)?;
            match response.status {
                401 if !renewed => renewed = true,
                429 if !waited => {
                    let wait = response.header("Retry-After").and_then(|value| value.trim().parse().ok()).unwrap_or(1);
                    (self.sleep)(Duration::from_secs(WAIT.min(wait)));
                    waited = true;
                }
                _ => return Ok(response),
            }
        }
    }

    fn call(
        &self,
        method: &'static str,
        path: &str,
        query: &str,
        body: Option<(&str, &[u8])>,
        limit: usize,
    ) -> Result<Vec<u8>, Failure> {
        settle(self.answer(method, path, query, body, limit)?)
    }

    fn read(&self, path: &str) -> Result<Value, Failure> {
        sift(&self.call("GET", path, "", None, BODY)?, |_| ())
    }

    fn write(&self, path: &str, body: &str) -> Result<Response, Failure> {
        let query = format!("?fieldManager={}", crate::NAME);
        self.answer("PATCH", path, &query, Some((MERGE, body.as_bytes())), BODY)
    }

    fn list<T>(
        &self,
        path: &str,
        query: &str,
        convert: impl Fn(&Value) -> Option<T>,
        weigh: impl Fn(&T) -> usize,
    ) -> Result<Vec<T>, Failure> {
        let (mut found, mut size, mut next, mut restarted) = (Vec::new(), 0, String::new(), false);
        let (mut limit, mut large, mut good) = (PAGE, 0, 0);
        for _ in 0..PAGES {
            let (mut fresh, mut sum) = (Vec::new(), size);
            let each = |object: &Value| {
                let item = convert(object);
                sum += item.as_ref().map(&weigh).unwrap_or_default();
                fresh.extend(item.filter(|_| sum <= WEIGHT));
            };
            let cap = if limit == 1 { SINGLE } else { BODY };
            let body = self.call("GET", path, &format!("?{query}limit={limit}{next}"), None, cap);
            match body.and_then(|body| sift(&body, each)) {
                Err(Failure::Status(410)) if !restarted => {
                    (found, size, next, restarted) = (Vec::new(), 0, String::new(), true);
                }
                Err(Failure::Network(cause)) if cause == LARGE && limit > 1 => {
                    (limit, large, good) = (limit / 4, large + 1, 0);
                }
                Err(failure) => return Err(failure),
                Ok(_) if sum > WEIGHT => return Err(Failure::Invalid("the list has too much text".to_string())),
                Ok(page) => {
                    found.append(&mut fresh);
                    next = encode(&text(&page, "/metadata/continue"));
                    if next.is_empty() {
                        return Ok(found);
                    }
                    next.insert_str(0, "&continue=");
                    (size, good) = (sum, good + 1);
                    let grow = large < SHRUNK || good % STREAK == 0;
                    limit = if grow { PAGE.min(limit * 4) } else { limit };
                }
            }
        }
        Err(Failure::Invalid("the list has too many pages".to_string()))
    }
}

impl Api for Cluster<'_> {
    fn workloads(&self, namespace: &str, wanted: &dyn Fn(&Workload) -> bool) -> Result<Vec<Workload>, Failure> {
        let scope = if namespace.is_empty() { String::new() } else { format!("/namespaces/{}", encode(namespace)) };
        let mut found = Vec::new();
        for kind in Kind::ALL {
            let slim = |object: &Value| {
                build(kind, object).filter(|workload| wanted(workload)).map(|workload| workload.identity())
            };
            found.extend(self.list(&format!("{APPS}{scope}/{}", kind.plural()), "", slim, |_| 0)?);
        }
        Ok(found)
    }

    fn get(&self, workload: &Workload) -> Result<Workload, Failure> {
        let object = self.read(&address(workload)).map_err(swap(404, Failure::Gone))?;
        let missing = "the object has no namespace, name, uid or resourceVersion, or is too large";
        build(workload.kind, &object).ok_or_else(|| Failure::Invalid(missing.to_string()))
    }

    fn pods(&self, workload: &Workload) -> Result<Vec<Pod>, Failure> {
        let path = format!("{CORE}/namespaces/{}/pods", encode(&workload.namespace));
        let query = format!("labelSelector={}&", encode(&workload.selector));
        self.list(&path, &query, |object| member(workload, object), size)
    }

    fn platforms(&self) -> Result<Vec<String>, Failure> {
        let mut found = self.list(&format!("{CORE}/nodes"), "", platform, |_| 0)?;
        found.sort();
        found.dedup();
        Ok(found)
    }

    fn secret(&self, namespace: &str, name: &str) -> Result<Secret, Failure> {
        if name.len() > SUBDOMAIN || !name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.')) {
            return Err(Failure::Invalid("the secret name is not an object name".to_string()));
        }
        let object = self.read(&format!("{CORE}/namespaces/{}/secrets/{name}", encode(namespace)))?;
        let (legacy, key) = match text(&object, "/type").as_str() {
            "kubernetes.io/dockerconfigjson" => (false, "/data/.dockerconfigjson"),
            "kubernetes.io/dockercfg" => (true, "/data/.dockercfg"),
            _ => return Err(Failure::Invalid("the secret is not a docker config".to_string())),
        };
        let data = object.pointer(key).and_then(Value::as_str).and_then(|data| STANDARD.decode(data).ok());
        data.map(|data| Secret { legacy, data })
            .ok_or_else(|| Failure::Invalid("the secret has no docker config data".to_string()))
    }

    fn patch(&self, workload: &Workload, body: &str) -> Result<(), Failure> {
        let done = settle(self.write(&address(workload), body)?);
        done.map(drop).map_err(swap(409, Failure::Conflict))
    }

    fn pull(&self, namespace: &str, pod: &str, body: &str) -> Result<(), Failure> {
        let path = format!("{CORE}/namespaces/{}/pods/{}/ephemeralcontainers", encode(namespace), encode(pod));
        let response = self.write(&path, body)?;
        let names = |body: &[u8]| sift(body, |_| ()).is_ok_and(|status| text(&status, "/details/name") == pod);
        match response.status {
            404 if names(&response.body) => Err(Failure::Gone),
            _ => settle(response).map(drop),
        }
    }

    fn event(&self, event: &Event) -> Result<(), Failure> {
        let body = json!({
            "apiVersion": "events.k8s.io/v1",
            "kind": "Event",
            "metadata": {"generateName": format!("{}-", crate::NAME), "namespace": event.namespace},
            "regarding": {
                "apiVersion": "apps/v1",
                "kind": event.kind.name(),
                "namespace": event.namespace,
                "name": event.name,
                "uid": event.uid,
            },
            "eventTime": clock::micro(event.time),
            "reportingController": crate::NAME,
            "reportingInstance": cut(&self.instance, INSTANCE),
            "action": event.action,
            "reason": event.reason,
            "type": if event.warning { "Warning" } else { "Normal" },
            "note": cut(&event.note, NOTE),
        });
        let path = format!("{EVENTS}/namespaces/{}/events", encode(&event.namespace));
        self.call("POST", &path, "", Some((JSON, body.to_string().as_bytes())), BODY).map(drop)
    }
}

fn network(failure: http::Failure) -> Failure {
    Failure::Network(match failure {
        http::Failure::Refused => "the address is refused".to_string(),
        http::Failure::TooLarge => LARGE.to_string(),
        http::Failure::Network(cause) => cause,
    })
}

fn sift(body: &[u8], mut each: impl FnMut(&Value)) -> Result<Value, Failure> {
    let (mut rest, mut depth, mut quoted, mut escaped, mut listed) = (Vec::new(), 0_usize, false, false, false);
    let (mut key, mut start, mut outer) = (0, 0, 0);
    for (index, &byte) in body.iter().enumerate() {
        let inside = listed && depth > 2;
        match byte {
            _ if quoted => (quoted, escaped) = (escaped || byte != b'"', !escaped && byte == b'\\'),
            b'"' => (quoted, key) = (true, index),
            b'{' | b'[' => {
                let named = byte == b'[' && body.get(key..index).is_some_and(|name| name.starts_with(ITEMS));
                (listed, depth) = (if depth == 1 { named } else { listed }, depth + 1);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if listed && depth > 2 {
            if !inside {
                rest.push(b'0');
                start = index;
            }
        } else if inside {
            json::parse(body.get(start..=index).unwrap_or_default(), NODES).iter().for_each(&mut each);
        } else {
            rest.push(byte);
            outer += usize::from(!quoted && matches!(byte, b'{' | b'[' | b','));
        }
    }
    if outer > NODES {
        return Err(Failure::Network(LARGE.to_string()));
    }
    json::parse(&rest, NODES).ok_or_else(|| Failure::Invalid("the response is not JSON".to_string()))
}

fn settle(response: Response) -> Result<Vec<u8>, Failure> {
    match response.status {
        200..=299 => Ok(response.body),
        403 => Err(Failure::Forbidden),
        status => Err(Failure::Status(status)),
    }
}

fn swap(status: u16, with: Failure) -> impl Fn(Failure) -> Failure {
    move |failure| if failure == Failure::Status(status) { with.clone() } else { failure }
}

pub(crate) fn cut(text: &str, limit: usize) -> String {
    text.get(..text.floor_char_boundary(limit)).unwrap_or_default().to_string()
}

fn address(workload: &Workload) -> String {
    format!("{APPS}/namespaces/{}/{}/{}", encode(&workload.namespace), workload.kind.plural(), encode(&workload.name))
}
