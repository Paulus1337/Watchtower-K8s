use crate::kube::{Container, Kind, Workload};
use crate::state::{filled, object};
use crate::{IMAGES, RESTARTED_AT, STATE, clock};
use ring::hmac;
use serde_json::{Value, json};
use std::fmt::Write;

const COMMAND: &str = "/proc/watchtower-k8s-only-pulls-this-image";
const USER: u32 = 65532;
const EACH: u64 = 120;
const LONGEST: u64 = 6 * 3600;
pub const PAUSED: &str = "Paused";
pub const ON_DELETE: &str = "OnDelete";
pub const PARTITIONED: &str = "Partitioned";
pub const SCALED_TO_ZERO: &str = "ScaledToZero";
pub const TERMINATING: &str = "Terminating";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roll {
    pub mark: String,
    pub pins: Vec<(String, String)>,
    pub rolled: Vec<(String, String)>,
    pub records: Vec<(String, String)>,
    pub min_ready: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pull {
    pub pod: String,
    pub name: String,
    pub image: String,
    pub digest: String,
}

pub fn wanted(workload: &Workload) -> i64 {
    if workload.kind == Kind::DaemonSet { workload.desired } else { workload.replicas }
}

pub fn skip(workload: &Workload) -> Option<&'static str> {
    [
        (workload.paused, PAUSED),
        (workload.on_delete, ON_DELETE),
        (workload.partition > 0, PARTITIONED),
        (wanted(workload) <= 0, SCALED_TO_ZERO),
        (workload.terminating, TERMINATING),
    ]
    .into_iter()
    .find_map(|(applies, code)| applies.then_some(code))
}

pub fn complete(workload: &Workload) -> bool {
    let w = workload;
    w.observed >= w.generation
        && match w.kind {
            Kind::Deployment => w.current == w.updated,
            Kind::StatefulSet if w.partition > 0 => {
                w.observed != 0 && w.updated >= w.replicas.saturating_sub(w.partition)
            }
            Kind::StatefulSet => {
                let all = w.updated >= w.replicas && w.current == w.updated;
                w.observed != 0 && (all || w.update_revision == w.revision)
            }
            Kind::DaemonSet => w.updated >= w.desired,
        }
}

pub fn deadline(workload: &Workload) -> bool {
    workload.kind == Kind::Deployment && workload.deadline && workload.observed >= workload.generation
}

fn unwatched(workload: &Workload) -> bool {
    workload.kind == Kind::Deployment && workload.finished && workload.observed >= workload.generation
}

pub fn busy(workload: &Workload) -> bool {
    !complete(workload) && !deadline(workload) && !unwatched(workload)
}

pub fn up(workload: &Workload) -> i64 {
    let up = if workload.kind == Kind::StatefulSet { workload.ready } else { workload.available };
    up.min(wanted(workload)).max(0)
}

pub fn least(workload: &Workload, want: i64) -> i64 {
    want.max(1).min(wanted(workload))
}

pub fn limit(workload: &Workload, timeout: u64) -> u64 {
    timeout.max(LONGEST.min(EACH.saturating_mul(wanted(workload).max(0).unsigned_abs())))
}

pub fn mark(workload: &Workload, now: u64) -> String {
    let last = workload.template.get(RESTARTED_AT).and_then(|value| clock::parse(value));
    clock::format(now + u64::from(last == Some(now)))
}

pub fn patch(workload: &Workload, state: &str, roll: Option<&Roll>) -> String {
    let template = roll.map(|roll| {
        let pins = |init: bool| -> Value {
            let parts = workload.containers.iter().filter(|part| part.init == init);
            let pins = parts.filter_map(|part| roll.pins.iter().find(|(name, _)| *name == part.name));
            pins.map(|(name, image)| json!({"name": name, "image": image})).collect()
        };
        let stays = |pair: &&str| {
            let (name, digest) = pair.split_once('=').unwrap_or_default();
            let kept = |part: &Container| part.name == name && part.image.ends_with(&format!("@{digest}"));
            let taken = roll.pins.iter().chain(&roll.records).any(|(taken, _)| taken == name);
            !taken && workload.containers.iter().any(kept)
        };
        let old = workload.template.get(IMAGES);
        let kept = old.into_iter().flat_map(|text| text.split(',')).filter(stays).map(str::to_string);
        let added = roll.records.iter().map(|(name, digest)| format!("{name}={digest}"));
        let pairs: Vec<String> = kept.chain(added).collect();
        let images = if pairs.is_empty() { Value::Null } else { json!(pairs.join(",")) };
        let record = (old.is_some() || !pairs.is_empty()).then_some((IMAGES, images));
        let mark = (!roll.mark.is_empty()).then(|| (RESTARTED_AT, json!(roll.mark)));
        let notes: Value = mark.into_iter().chain(record).map(|(key, value)| (key.to_string(), value)).collect();
        let parts = object([("containers", pins(false)), ("initContainers", pins(true))]);
        object([("metadata", object([("annotations", notes)])), ("spec", parts)])
    });
    let hold = roll.and_then(|roll| roll.min_ready).map(|seconds| ("minReadySeconds", Value::from(seconds)));
    let spec: Value = filled([("template", template.into())]).chain(hold).collect();
    let metadata = json!({"resourceVersion": workload.version, "annotations": {STATE: state}});
    object([("metadata", metadata), ("spec", spec)]).to_string()
}

fn hidden(pull: &Pull, namespace: &str, key: &[u8]) -> String {
    let named = [namespace, pull.pod.as_str(), pull.name.as_str()].join("\0");
    let signed = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), named.as_bytes());
    let mut text = String::new();
    for byte in signed.as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

pub fn pull(pull: &Pull, namespace: &str, key: &[u8]) -> String {
    let security = json!({
        "allowPrivilegeEscalation": false,
        "capabilities": {"drop": ["ALL"]},
        "readOnlyRootFilesystem": true,
        "runAsNonRoot": true,
        "runAsUser": USER,
        "seccompProfile": {"type": "RuntimeDefault"},
    });
    let exact: String =
        pull.digest.rsplit(':').next().unwrap_or_default().chars().filter(char::is_ascii_hexdigit).collect();
    let hidden = hidden(pull, namespace, key);
    let (policy, command) = if pull.digest.is_empty() {
        ("Always", format!("{COMMAND}/{hidden}"))
    } else {
        ("IfNotPresent", format!("{COMMAND}/{exact}/{hidden}"))
    };
    let container = json!({
        "name": pull.name,
        "image": pull.image,
        "imagePullPolicy": policy,
        "command": [command],
        "securityContext": security,
    });
    json!({"spec": {"ephemeralContainers": [container]}}).to_string()
}
