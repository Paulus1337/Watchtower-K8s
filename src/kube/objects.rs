use super::{Container, Kind, Pod, SUBDOMAIN, Workload, cut};
use crate::state::CONTAINERS;
use crate::{clock, config};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

const KEPT: usize = 64 << 10;
const STATE: usize = 256 << 10;
const SECRETS: usize = 16;
const OWN: &str = "watchtower-k8s/";
const DNS: i64 = 53;
const UNPULLED: [&str; 7] = [
    "ErrImagePull",
    "ImagePullBackOff",
    "ErrImageNeverPull",
    "InvalidImageName",
    "ImageInspectError",
    "RegistryUnavailable",
    "SignatureValidationFailed",
];
const PULLED: [&str; 6] = [
    "CreateContainerConfigError",
    "PreCreateHookError",
    "CreateContainerError",
    "PreStartHookError",
    "RunContainerError",
    "CrashLoopBackOff",
];

pub(super) fn text(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn named(value: &Value, path: &str) -> Option<String> {
    Some(text(value, path)).filter(|found| !found.is_empty())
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

fn controller(object: &Value) -> Option<&Value> {
    items(object, "/metadata/ownerReferences").find(|owner| flag(owner, "/controller"))
}

fn weight<'a>(texts: impl Iterator<Item = &'a String>) -> usize {
    texts.map(String::len).sum()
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

fn containers(object: &Value) -> Option<Vec<Container>> {
    let listed = |init: bool, key: &str| {
        items(object, &format!("/spec/template/spec/{key}")).map(move |container| (init, container))
    };
    let found: Vec<(bool, &Value)> = listed(false, "containers").chain(listed(true, "initContainers")).collect();
    let small = found.len() <= CONTAINERS;
    let read = |(init, container): (bool, &Value)| Container {
        name: text(container, "/name"),
        image: text(container, "/image"),
        policy: text(container, "/imagePullPolicy"),
        init,
        dns: items(container, "/ports").any(|port| number(port, "/containerPort") == DNS),
    };
    small.then(|| found.into_iter().map(read).filter(|container| config::label(&container.name)).collect())
}

fn small(workload: &Workload) -> bool {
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
    weight(single.into_iter().chain(notes).chain(parts)) <= KEPT && state <= STATE
}

pub(super) fn build(kind: Kind, object: &Value) -> Option<Workload> {
    let (updated, available) = match kind {
        Kind::DaemonSet => ("/status/updatedNumberScheduled", "/status/numberAvailable"),
        _ => ("/status/updatedReplicas", "/status/availableReplicas"),
    };
    let progress = |reason: &'static str| {
        move |condition: &Value| text(condition, "/type") == "Progressing" && text(condition, "/reason") == reason
    };
    let template = pairs(object, "/spec/template/metadata/annotations", OWN);
    let settings = template.clone().into_iter().filter(|(key, _)| crate::SETTINGS.contains(&key.as_str()));
    let history = text(object, "/metadata/annotations/deployment.kubernetes.io~1revision");
    let workload = Workload {
        kind,
        namespace: named(object, "/metadata/namespace")?,
        name: named(object, "/metadata/name")?,
        uid: named(object, "/metadata/uid")?,
        version: named(object, "/metadata/resourceVersion")?,
        annotations: settings.chain(pairs(object, "/metadata/annotations", OWN)).collect(),
        template,
        selector: selector(object),
        containers: containers(object)?,
        owned: controller(object).is_some(),
        terminating: present(object, "/metadata/deletionTimestamp"),
        paused: flag(object, "/spec/paused"),
        on_delete: text(object, "/spec/updateStrategy/type") == "OnDelete",
        partition: number(object, "/spec/updateStrategy/rollingUpdate/partition"),
        min_ready: number(object, "/spec/minReadySeconds").max(0),
        deadline: items(object, "/status/conditions").any(progress("ProgressDeadlineExceeded")),
        finished: items(object, "/status/conditions").any(progress("NewReplicaSetAvailable")),
        generation: number(object, "/metadata/generation"),
        observed: number(object, "/status/observedGeneration"),
        replicas: object.pointer("/spec/replicas").and_then(Value::as_i64).unwrap_or(1),
        current: number(object, "/status/replicas"),
        updated: number(object, updated),
        ready: number(object, "/status/readyReplicas"),
        available: number(object, available),
        desired: number(object, "/status/desiredNumberScheduled"),
        history: history.parse::<i64>().unwrap_or_default().max(0),
        revision: text(object, "/status/currentRevision"),
        update_revision: text(object, "/status/updateRevision"),
    };
    small(&workload).then_some(workload)
}

fn belongs(workload: &Workload, object: &Value) -> bool {
    let Some(owner) = controller(object) else {
        return false;
    };
    let (kind, name) = (text(owner, "/kind"), text(owner, "/name"));
    if workload.kind == Kind::Deployment {
        let hash = text(object, "/metadata/labels/pod-template-hash");
        let room = SUBDOMAIN.saturating_sub(hash.len() + 1);
        return kind == "ReplicaSet" && name == format!("{}-{hash}", cut(&workload.name, room));
    }
    kind == workload.kind.name() && name == workload.name && text(owner, "/uid") == workload.uid
}

fn running(object: &Value) -> Option<u64> {
    let sidecar = |container: &&Value| text(container, "/restartPolicy") == "Always";
    let sidecars = items(object, "/spec/initContainers").filter(sidecar);
    let sidecars: BTreeSet<String> = sidecars.map(|container| text(container, "/name")).collect();
    let lasting = items(object, "/status/initContainerStatuses");
    let lasting = lasting.filter(|status| sidecars.contains(&text(status, "/name")));
    let started = |status: &Value| clock::parse(&text(status, "/state/running/startedAt"));
    let times = items(object, "/status/containerStatuses").chain(lasting).map(started);
    times.collect::<Option<Vec<u64>>>()?.into_iter().max()
}

fn pulls(object: &Value) -> Vec<(String, bool)> {
    let done = items(object, "/status/ephemeralContainerStatuses").filter(|status| pulled(status));
    let done: BTreeSet<String> = done.map(|status| text(status, "/name")).collect();
    let names = items(object, "/spec/ephemeralContainers").map(|container| text(container, "/name"));
    let own = names.filter(|name| name.starts_with(crate::PULL));
    own.map(|name| (name.clone(), done.contains(&name))).collect()
}

fn fetched(object: &Value) -> Vec<(String, String)> {
    let own = |status: &&Value| text(status, "/name").starts_with(crate::PULL);
    let shown = |status: &Value| Some((text(status, "/name"), named(status, "/imageID")?));
    items(object, "/status/ephemeralContainerStatuses").filter(own).filter_map(shown).collect()
}

fn runtime(object: &Value) -> String {
    let lists = ["/status/containerStatuses", "/status/initContainerStatuses", "/status/ephemeralContainerStatuses"];
    let ids = lists.iter().flat_map(|path| items(object, path)).map(|status| text(status, "/containerID"));
    let mut schemes = ids.filter_map(|id| id.split_once("://").map(|(scheme, _)| scheme.to_string()));
    schemes.next().unwrap_or_default()
}

pub(super) fn member(workload: &Workload, object: &Value) -> Option<Pod> {
    let ended = matches!(text(object, "/status/phase").as_str(), "Failed" | "Succeeded");
    let name = named(object, "/metadata/name")?;
    if ended || present(object, "/metadata/deletionTimestamp") || !belongs(workload, object) {
        return None;
    }
    let secrets = items(object, "/spec/imagePullSecrets").map(|secret| text(secret, "/name"));
    let ready = items(object, "/status/conditions").find(|condition| text(condition, "/type") == "Ready");
    let changed = ready.map(|condition| text(condition, "/lastTransitionTime")).unwrap_or_default();
    let created = clock::parse(&text(object, "/metadata/creationTimestamp")).unwrap_or_default();
    let (pulls, node) = (pulls(object), text(object, "/spec/nodeName"));
    let pod = Pod {
        name,
        runtime: runtime(object),
        ready: ready.is_some_and(|condition| text(condition, "/status") == "True"),
        changed: clock::parse(&changed).unwrap_or(created),
        since: running(object),
        secrets: secrets.filter(|secret| (1..=SUBDOMAIN).contains(&secret.len())).take(SECRETS).collect(),
        images: statuses(object).flat_map(images).collect(),
        blind: !pulls.is_empty() && items(object, "/status/ephemeralContainerStatuses").next().is_none(),
        pulls,
        pulled: fetched(object),
        unscheduled: node.is_empty(),
        node,
        ip: Some(text(object, "/status/podIP")).filter(|ip| ip.parse::<IpAddr>().is_ok()).unwrap_or_default(),
        port: port(object),
        created,
        crashed: statuses(object).any(crashed),
        empty: !statuses(object).any(started),
    };
    Some(pod).filter(|pod| size(pod) <= KEPT)
}

fn statuses(object: &Value) -> impl Iterator<Item = &Value> {
    items(object, "/status/containerStatuses").chain(items(object, "/status/initContainerStatuses"))
}

fn port(object: &Value) -> u16 {
    let ports = items(object, "/spec/containers").flat_map(|container| items(container, "/ports"));
    let tcp = ports.filter(|port| matches!(text(port, "/protocol").as_str(), "" | "TCP"));
    let mut numbers = tcp.filter_map(|port| u16::try_from(number(port, "/containerPort")).ok());
    numbers.find(|port| *port > 0).unwrap_or_default()
}

fn crashed(status: &Value) -> bool {
    let reason = text(status, "/state/waiting/reason");
    let failing = reason.ends_with("BackOff") || reason.ends_with("Error");
    failing || number(status, "/restartCount") > 0 && !flag(status, "/ready")
}

fn started(status: &Value) -> bool {
    named(status, "/imageID").is_some() || present(status, "/state/running") || present(status, "/state/terminated")
}

pub(super) fn size(pod: &Pod) -> usize {
    let images = pod.images.iter().chain(&pod.pulled).flat_map(|(name, image)| [name, image]);
    let single = [&pod.name, &pod.node, &pod.runtime];
    weight(images.chain(&pod.secrets).chain(pod.pulls.iter().map(|(name, _)| name)).chain(single))
}

fn images(status: &Value) -> impl Iterator<Item = (String, String)> + use<> {
    let name = text(status, "/name");
    let waits = UNPULLED.contains(&text(status, "/state/waiting/reason").as_str());
    let started = named(status, "/imageID").map(|id| (name.clone(), id));
    started.into_iter().chain(waits.then(|| (name, String::new())))
}

fn pulled(status: &Value) -> bool {
    started(status) || PULLED.contains(&text(status, "/state/waiting/reason").as_str())
}

pub(super) fn platform(node: &Value) -> Option<String> {
    let os = named(node, "/metadata/labels/kubernetes.io~1os")?;
    let architecture = named(node, "/metadata/labels/kubernetes.io~1arch")?;
    Some(format!("{os}/{architecture}"))
}
