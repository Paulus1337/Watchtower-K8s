use super::{Member, Place, Plan};
use crate::decide::codes::{
    ALREADY_CURRENT, IMAGE_ID_UNKNOWN, NAMESPACE_HALTED, NOT_RUNNING, NOT_SETTLED, PULL_NEEDED,
};
use crate::decide::codes::{STATE_LOST, STUCK, base};
use crate::decide::{Output, Settings, Wishes};
use crate::kube::{Container, Kind, Pod, Workload};
use crate::{GROUP, GROUP_ROLLBACK, GROUP_WITNESS};
use std::collections::BTreeSet;

const MEMBERS: usize = 16;
const WITNESSES: usize = 8;
const SWITCH: [(&str, bool); 3] = [("", true), ("true", true), ("false", false)];

pub fn key(workload: &Workload) -> String {
    named(&(workload.kind, workload.name.clone()))
}

pub fn forbids(code: &str) -> bool {
    !matches!(base(code), ALREADY_CURRENT | IMAGE_ID_UNKNOWN | STATE_LOST | NOT_RUNNING | NOT_SETTLED | STUCK)
}

pub fn place(workload: &Workload) -> Place {
    (workload.namespace.clone(), clean(workload.annotations.get(GROUP)))
}

pub fn watching(workload: &Workload, pull: bool, settings: &Settings) -> bool {
    let wishes = Wishes::read(workload, settings);
    let resolver = workload.containers.iter().any(|container| container.dns);
    let served = pull && !workload.containers.iter().any(Container::always);
    wishes.monitor || settings.dry_run || resolver && !served && !wishes.explicit
}

fn clean(text: Option<&String>) -> String {
    text.map(|text| text.split(',').map(str::trim).collect::<Vec<_>>().join(",")).unwrap_or_default()
}

fn named((kind, name): &(Kind, String)) -> String {
    format!("{}/{name}", kind.name().to_lowercase())
}

fn list(text: &str, kinds: &[Kind], most: usize) -> Option<Vec<(Kind, String)>> {
    let item = |item: &str| {
        let (kind, name) = item.split_once('/')?;
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'.';
        let kind = kinds.iter().find(|known| known.name().eq_ignore_ascii_case(kind))?;
        (!name.is_empty() && name.bytes().all(plain)).then(|| (*kind, name.to_string()))
    };
    let items = text.split(',').filter(|item| !item.is_empty() || !text.is_empty()).map(item);
    let items = items.collect::<Option<Vec<(Kind, String)>>>()?;
    let keys: BTreeSet<String> = items.iter().map(named).collect();
    (items.len() <= most && keys.len() == items.len()).then_some(items)
}

pub fn plan(found: &[&Workload]) -> Option<Plan> {
    let first = found.first()?;
    let values =
        |workload: &Workload| [GROUP, GROUP_WITNESS, GROUP_ROLLBACK].map(|name| clean(workload.annotations.get(name)));
    let [members, witnesses, rollback] = values(first);
    let members = list(&members, &[Kind::DaemonSet, Kind::Deployment], MEMBERS)?;
    let members: Vec<String> = members.iter().map(named).collect();
    let witnesses = list(&witnesses, &Kind::ALL, WITNESSES)?;
    let rollback = SWITCH.into_iter().find(|(text, _)| *text == rollback)?.1;
    let seat = |workload: &&Workload| members.iter().position(|member| *member == key(workload));
    let places = found.iter().map(seat).collect::<Option<Vec<usize>>>()?;
    let same = found.iter().all(|workload| values(workload) == values(first));
    let apart = !witnesses.iter().any(|witness| members.contains(&named(witness)));
    let identity = |(kind, name): (Kind, String)| Workload {
        kind,
        namespace: first.namespace.clone(),
        name,
        ..Workload::default()
    };
    let witnesses = witnesses.into_iter().map(identity).collect();
    (same && apart && found.len() == members.len()).then_some(Plan { places, witnesses, rollback })
}

impl<'a> Member<'a> {
    pub fn new(workload: &'a Workload, pods: &'a [Pod], out: &Output, pull: bool, halted: bool) -> Member<'a> {
        let mut codes: Vec<String> = out.streaks.keys().filter(|code| forbids(code)).cloned().collect();
        codes.sort();
        let more = [(PULL_NEEDED, !pull), (NAMESPACE_HALTED, halted)];
        codes.extend(more.into_iter().filter(|(_, applies)| *applies).map(|(code, _)| code.to_string()));
        let failed = !out.needs.is_empty() || out.streaks.contains_key(STUCK);
        Member { key: key(workload), workload, state: out.state.clone(), pods, failed, codes }
    }
}
