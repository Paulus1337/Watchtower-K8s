use crate::kube::{Kind, Workload};
use crate::state::object;
use crate::{IMAGES, RESTARTED_AT, STATE, clock};
use serde_json::{Value, json};

const COMMAND: &str = "/watchtower-k8s-only-pulls-this-image";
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
    pub images: String,
    pub pins: Vec<(String, String)>,
    pub rolled: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pull {
    pub pod: String,
    pub name: String,
    pub image: String,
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

pub fn busy(workload: &Workload) -> bool {
    !complete(workload) && !deadline(workload)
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
        let notes = json!({"annotations": {RESTARTED_AT: roll.mark, IMAGES: roll.images}});
        let parts = object([("containers", pins(false)), ("initContainers", pins(true))]);
        object([("metadata", notes), ("spec", parts)])
    });
    let metadata = json!({"resourceVersion": workload.version, "annotations": {STATE: state}});
    object([("metadata", metadata), ("spec", object([("template", template.into())]))]).to_string()
}

pub fn pull(pull: &Pull) -> String {
    let security = json!({
        "allowPrivilegeEscalation": false,
        "capabilities": {"drop": ["ALL"]},
        "readOnlyRootFilesystem": true,
        "runAsNonRoot": true,
        "runAsUser": USER,
        "seccompProfile": {"type": "RuntimeDefault"},
    });
    let digest = pull.image.rsplit(':').next().unwrap_or_default();
    let container = json!({
        "name": pull.name,
        "image": pull.image,
        "imagePullPolicy": "IfNotPresent",
        "command": [format!("{COMMAND}/{digest}")],
        "securityContext": security,
    });
    json!({"spec": {"ephemeralContainers": [container]}}).to_string()
}
