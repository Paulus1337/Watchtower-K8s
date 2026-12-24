use crate::http::{self, Request, Transport};
use crate::{clock, config, json};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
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
const KEPT: usize = 64 << 10;
const WEIGHT: usize = 8 << 20;
const STATE: usize = 256 << 10;
const CONTAINERS: usize = 64;
const NODES: usize = 50_000;
const SECRETS: usize = 16;
const ITEMS: &[u8] = b"\"items\"";
const LARGE: &str = "the response is too large";
const OWN: &str = "watchtower-k8s/";
const TOKEN: u64 = 64 << 10;
const PAGE: usize = 100;
const PAGES: usize = 10_000;
const SHRUNK: usize = 20;
const STREAK: usize = 50;
const SUBDOMAIN: usize = 253;
const WAIT: u64 = 30;
const INSTANCE: usize = 128;
const NOTE: usize = 1024;
const DNS: i64 = 53;
const PULLED: [&str; 6] = [
    "CreateContainerConfigError",
    "PreCreateHookError",
    "CreateContainerError",
    "PreStartHookError",
    "RunContainerError",
    "CrashLoopBackOff",
];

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
    pub deadline: bool,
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

impl Workload {
    pub fn identity(self) -> Workload {
        let Workload { kind, namespace, name, uid, .. } = self;
        Workload { kind, namespace, name, uid, ..Workload::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pod {
    pub name: String,
    pub ready: bool,
    pub changed: u64,
    pub since: Option<u64>,
    pub secrets: Vec<String>,
    pub images: Vec<(String, String)>,
    pub pulls: Vec<(String, bool)>,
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

    fn call(
        &self,
        method: &'static str,
        path: &str,
        query: &str,
        kind: &str,
        body: &[u8],
        limit: usize,
    ) -> Result<Vec<u8>, Failure> {
        if path.split('/').skip(1).any(|part| matches!(part, "" | "." | "..")) {
            return Err(Failure::Invalid("empty or relative name in the request path".to_string()));
        }
        let (mut renewed, mut waited) = (false, false);
        loop {
            let mut headers = vec![
                ("Accept".to_string(), JSON.to_string()),
                ("Authorization".to_string(), self.bearer()?),
                ("User-Agent".to_string(), format!("{}/{}", crate::NAME, crate::VERSION)),
            ];
            headers.extend((!kind.is_empty()).then(|| ("Content-Type".to_string(), kind.to_string())));
            let url = format!("{}{path}{query}", self.base);
            let request = Request { method, url, headers, body: body.to_vec(), limit, timeout: 0 };
            let response = self.transport.send(&request).map_err(network)?;
            match response.status {
                200..=299 => return Ok(response.body),
                401 if !renewed => renewed = true,
                429 if !waited => {
                    let wait = response.header("Retry-After").and_then(|value| value.trim().parse().ok()).unwrap_or(1);
                    (self.sleep)(Duration::from_secs(WAIT.min(wait)));
                    waited = true;
                }
                403 => return Err(Failure::Forbidden),
                status => return Err(Failure::Status(status)),
            }
        }
    }

    fn read(&self, path: &str) -> Result<Value, Failure> {
        sift(&self.call("GET", path, "", "", &[], BODY)?, |_| ())
    }

    fn write(&self, path: &str, body: &str) -> Result<(), Failure> {
        let query = format!("?fieldManager={}", crate::NAME);
        self.call("PATCH", path, &query, MERGE, body.as_bytes(), BODY).map(drop)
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
            let body = self.call("GET", path, &format!("?{query}limit={limit}{next}"), "", &[], cap);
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
            let slim = |object: &Value| build(kind, object).filter(|workload| wanted(workload)).map(Workload::identity);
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
        self.list(&path, &query, |object| member(workload, object), |pod| weight(texts(pod)))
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
        self.write(&address(workload), body).map_err(swap(409, Failure::Conflict))
    }

    fn pull(&self, namespace: &str, pod: &str, body: &str) -> Result<(), Failure> {
        let path = format!("{CORE}/namespaces/{}/pods/{}/ephemeralcontainers", encode(namespace), encode(pod));
        self.write(&path, body).map_err(swap(404, Failure::Gone))
    }

    fn event(&self, event: &Event) -> Result<(), Failure> {
        let (namespace, kind) = (event.namespace.as_str(), if event.warning { "Warning" } else { "Normal" });
        let metadata = [("generateName", format!("{}-", crate::NAME).into()), ("namespace", namespace.into())];
        let regarding = [
            ("apiVersion", "apps/v1".into()),
            ("kind", event.kind.name().into()),
            ("namespace", namespace.into()),
            ("name", event.name.as_str().into()),
            ("uid", event.uid.as_str().into()),
        ];
        let body = object([
            ("apiVersion", "events.k8s.io/v1".into()),
            ("kind", "Event".into()),
            ("metadata", object(metadata)),
            ("regarding", object(regarding)),
            ("eventTime", clock::micro(event.time).into()),
            ("reportingController", crate::NAME.into()),
            ("reportingInstance", cut(&self.instance, INSTANCE).into()),
            ("action", event.action.as_str().into()),
            ("reason", event.reason.as_str().into()),
            ("type", kind.into()),
            ("note", cut(&event.note, NOTE).into()),
        ]);
        let path = format!("{EVENTS}/namespaces/{}/events", encode(namespace));
        self.call("POST", &path, "", JSON, body.to_string().as_bytes(), BODY).map(drop)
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

fn weight<'a>(texts: impl Iterator<Item = &'a String>) -> usize {
    texts.map(String::len).sum()
}

fn texts(pod: &Pod) -> impl Iterator<Item = &String> {
    let images = pod.images.iter().flat_map(|(name, image)| [name, image]);
    images.chain(&pod.secrets).chain(pod.pulls.iter().map(|(name, _)| name)).chain([&pod.name])
}

fn swap(status: u16, with: Failure) -> impl Fn(Failure) -> Failure {
    move |failure| if failure == Failure::Status(status) { with.clone() } else { failure }
}

fn encode(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
    text.bytes().map(|byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

fn cut(text: &str, limit: usize) -> String {
    let fits = |(start, symbol): &(usize, char)| start + symbol.len_utf8() <= limit;
    text.char_indices().take_while(fits).map(|(_, symbol)| symbol).collect()
}

fn object<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Object(pairs.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

fn text(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number(value: &Value, path: &str) -> i64 {
    value.pointer(path).and_then(Value::as_i64).unwrap_or_default()
}

fn flag(value: &Value, path: &str) -> bool {
    value.pointer(path) == Some(&Value::Bool(true))
}

fn present(value: &Value, path: &str) -> bool {
    value.pointer(path).is_some_and(|found| !found.is_null())
}

fn items<'a>(value: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    value.pointer(path).and_then(Value::as_array).into_iter().flatten()
}

fn pairs(value: &Value, path: &str, prefix: &str) -> BTreeMap<String, String> {
    let entries = value.pointer(path).and_then(Value::as_object).into_iter().flatten();
    let wanted = entries.filter(|(key, _)| key.starts_with(prefix));
    wanted.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string()))).collect()
}

fn address(workload: &Workload) -> String {
    format!("{APPS}/namespaces/{}/{}/{}", encode(&workload.namespace), workload.kind.plural(), encode(&workload.name))
}

fn controller(object: &Value) -> Option<&Value> {
    items(object, "/metadata/ownerReferences").find(|owner| flag(owner, "/controller"))
}

fn selector(object: &Value) -> String {
    let labels =
        pairs(object, "/spec/selector/matchLabels", "").into_iter().map(|(key, value)| format!("{key}={value}"));
    let expressions = items(object, "/spec/selector/matchExpressions").filter_map(|expression| {
        let key = text(expression, "/key");
        let values = items(expression, "/values").filter_map(Value::as_str).collect::<Vec<_>>().join(",");
        match text(expression, "/operator").as_str() {
            "In" => Some(format!("{key} in ({values})")),
            "NotIn" => Some(format!("{key} notin ({values})")),
            "Exists" => Some(key),
            "DoesNotExist" => Some(format!("!{key}")),
            _ => None,
        }
    });
    labels.chain(expressions).collect::<Vec<_>>().join(",")
}

fn build(kind: Kind, object: &Value) -> Option<Workload> {
    let identity = ["namespace", "name", "uid", "resourceVersion"].map(|key| text(object, &format!("/metadata/{key}")));
    let spec = "/spec/template/spec";
    let listed =
        |init: bool, key: &str| items(object, &format!("{spec}/{key}")).map(move |container| (init, container));
    let containers: Vec<(bool, &Value)> = listed(false, "containers").chain(listed(true, "initContainers")).collect();
    if identity.iter().any(String::is_empty) || containers.len() > CONTAINERS {
        return None;
    }
    let [namespace, name, uid, version] = identity;
    let (updated, available) = match kind {
        Kind::DaemonSet => ("/status/updatedNumberScheduled", "/status/numberAvailable"),
        _ => ("/status/updatedReplicas", "/status/availableReplicas"),
    };
    let stuck = |condition: &Value| {
        text(condition, "/type") == "Progressing" && text(condition, "/reason") == "ProgressDeadlineExceeded"
    };
    let workload = Workload {
        kind,
        namespace,
        name,
        uid,
        version,
        annotations: pairs(object, "/metadata/annotations", OWN),
        template: pairs(object, "/spec/template/metadata/annotations", OWN),
        selector: selector(object),
        containers: containers
            .into_iter()
            .map(|(init, container)| Container {
                name: text(container, "/name"),
                image: text(container, "/image"),
                policy: text(container, "/imagePullPolicy"),
                init,
                dns: items(container, "/ports").any(|port| number(port, "/containerPort") == DNS),
            })
            .filter(|container| config::label(&container.name))
            .collect(),
        owned: controller(object).is_some(),
        terminating: present(object, "/metadata/deletionTimestamp"),
        paused: flag(object, "/spec/paused"),
        on_delete: text(object, "/spec/updateStrategy/type") == "OnDelete",
        partition: number(object, "/spec/updateStrategy/rollingUpdate/partition"),
        deadline: items(object, "/status/conditions").any(stuck),
        generation: number(object, "/metadata/generation"),
        observed: number(object, "/status/observedGeneration"),
        replicas: object.pointer("/spec/replicas").and_then(Value::as_i64).unwrap_or(1),
        current: number(object, "/status/replicas"),
        updated: number(object, updated),
        ready: number(object, "/status/readyReplicas"),
        available: number(object, available),
        desired: number(object, "/status/desiredNumberScheduled"),
        history: text(object, "/metadata/annotations/deployment.kubernetes.io~1revision")
            .parse::<i64>()
            .unwrap_or_default()
            .max(0),
        revision: text(object, "/status/currentRevision"),
        update_revision: text(object, "/status/updateRevision"),
    };
    let single = [
        &workload.namespace,
        &workload.name,
        &workload.uid,
        &workload.version,
        &workload.selector,
        &workload.revision,
        &workload.update_revision,
    ];
    let state = workload.annotations.get(crate::STATE).map_or(0, String::len);
    let notes = workload.annotations.iter().filter(|(key, _)| *key != crate::STATE).chain(&workload.template);
    let notes = notes.flat_map(|(key, value)| [key, value]);
    let parts = workload.containers.iter().flat_map(|part| [&part.name, &part.image, &part.policy]);
    let size = weight(single.into_iter().chain(notes).chain(parts));
    (size <= KEPT && state <= STATE).then_some(workload)
}

fn member(workload: &Workload, object: &Value) -> Option<Pod> {
    let owner = controller(object)?;
    let (kind, owner_name, name) = (text(owner, "/kind"), text(owner, "/name"), text(object, "/metadata/name"));
    let mine = match workload.kind {
        Kind::Deployment => {
            let hash = text(object, "/metadata/labels/pod-template-hash");
            kind == "ReplicaSet" && owner_name == format!("{}-{hash}", workload.name)
        }
        _ => kind == workload.kind.name() && owner_name == workload.name && text(owner, "/uid") == workload.uid,
    };
    let statuses = items(object, "/status/containerStatuses").chain(items(object, "/status/initContainerStatuses"));
    let secrets = items(object, "/spec/imagePullSecrets").map(|secret| text(secret, "/name"));
    let ended = matches!(text(object, "/status/phase").as_str(), "Failed" | "Succeeded");
    let ready = items(object, "/status/conditions").find(|condition| text(condition, "/type") == "Ready");
    let changed = ready.map(|condition| text(condition, "/lastTransitionTime")).unwrap_or_default();
    let times = [changed, text(object, "/metadata/creationTimestamp")];
    let started = |status: &Value| clock::parse(&text(status, "/state/running/startedAt"));
    let sidecar = |container: &&Value| text(container, "/restartPolicy") == "Always";
    let sidecars = items(object, "/spec/initContainers").filter(sidecar);
    let sidecars: BTreeSet<String> = sidecars.map(|container| text(container, "/name")).collect();
    let lasting = items(object, "/status/initContainerStatuses");
    let lasting = lasting.filter(|status| sidecars.contains(&text(status, "/name")));
    let running = items(object, "/status/containerStatuses").chain(lasting).map(started);
    let running: Option<Vec<u64>> = running.collect();
    let done = items(object, "/status/ephemeralContainerStatuses").filter(|status| pulled(status));
    let done: BTreeSet<String> = done.map(|status| text(status, "/name")).collect();
    let pulls = items(object, "/spec/ephemeralContainers").map(|container| text(container, "/name"));
    let pulls = pulls.filter(|name| name.starts_with(crate::PULL));
    let pod = (mine && !name.is_empty() && !ended && !present(object, "/metadata/deletionTimestamp")).then(|| Pod {
        name,
        ready: ready.is_some_and(|condition| text(condition, "/status") == "True"),
        changed: times.iter().find_map(|time| clock::parse(time)).unwrap_or_default(),
        since: running.into_iter().flatten().max(),
        secrets: secrets.filter(|secret| (1..=SUBDOMAIN).contains(&secret.len())).take(SECRETS).collect(),
        images: statuses.filter_map(image).collect(),
        pulls: pulls.map(|name| (name.clone(), done.contains(&name))).collect(),
    });
    pod.filter(|pod| weight(texts(pod)) <= KEPT)
}

fn image(status: &Value) -> Option<(String, String)> {
    let found = (text(status, "/name"), text(status, "/imageID"));
    (!found.1.is_empty() || text(status, "/state/waiting/reason").contains("Image")).then_some(found)
}

fn pulled(status: &Value) -> bool {
    !text(status, "/imageID").is_empty()
        || present(status, "/state/running")
        || present(status, "/state/terminated")
        || PULLED.contains(&text(status, "/state/waiting/reason").as_str())
}

fn platform(node: &Value) -> Option<String> {
    let label = |name: &str| {
        Some(text(node, &format!("/metadata/labels/kubernetes.io~1{name}"))).filter(|value| !value.is_empty())
    };
    Some(format!("{}/{}", label("os")?, label("arch")?))
}
