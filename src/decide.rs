mod answers;
mod codes;
mod container;
mod entries;
mod first;
pub mod group;
mod members;
mod pods;
mod pull;
mod repairs;
mod stage;
mod start;
mod track;

use crate::clock::DAY;
use crate::kube::{Container, Kind, Pod, Workload};
use crate::reference::{Reference, is_digest};
use crate::registry::{Class, Error, sha256};
use crate::report::{self, Report};
use crate::rollout::{self, Pull, Roll};
use crate::state::{self, Entry, Invalid, Rollout, State, Verdict};
use crate::{CONTAINERS, COOLDOWN, ENABLE, IMAGES, MONITOR_ONLY, RESTARTED_AT, SETTINGS, STATE, clock};
use codes::{ALREADY_CURRENT, IMAGE_ID_UNKNOWN, INVALID_CONFIG, NOT_RUNNING, NOT_SETTLED, OWNED, PINNED, PULL_POLICY};
use codes::{RECALLED, STATE_INVALID, STATE_VERSION, STUCK, base, describe};
use entries::{former, postpone};
use members::restarts;
use stage::CONTAINERD;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub use codes::{GROUP_INVALID, PULL_SECRET_FORBIDDEN, REMEDIES};

const NIGHT: u64 = DAY - 3600;
const WEEK: u64 = 7 * DAY;
const STEADY: u64 = 60;
const LOOKUPS: usize = 4;
pub(crate) const PULLING: u64 = 600;
const NAMES: usize = 64;
const STATEFUL: &str = "a StatefulSet is rolled only with the annotation watchtower-k8s/enable=true";
const RESOLVER: &str = "a DNS server is rolled only with imagePullPolicy IfNotPresent and a pull before it, or with \
                        the annotation watchtower-k8s/enable=true";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub all: bool,
    pub monitor_only: bool,
    pub dry_run: bool,
    pub cooldown: u64,
    pub rollout_timeout: u64,
    pub patience: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Need {
    Pods,
    Digest(Reference),
    Content(Reference, String),
}

#[derive(Clone, Debug, Default)]
pub struct Lookups {
    pub digests: HashMap<String, Result<String, Error>>,
    pub contents: HashMap<(String, String), Result<Vec<String>, Error>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub image: String,
    pub applied: String,
    pub content: String,
}

impl Past {
    fn same(&self, digest: &str, wanted: &[String]) -> bool {
        self.applied == digest || !wanted.is_empty() && self.content == fingerprint(wanted)
    }
}

fn fingerprint(digests: &[String]) -> String {
    sha256(digests.join(","))
}

pub type Last = HashMap<String, BTreeMap<String, Past>>;

pub struct Input<'a> {
    pub now: u64,
    pub since: u64,
    pub workload: &'a Workload,
    pub pods: Option<&'a [Pod]>,
    pub platforms: &'a [String],
    pub lookups: &'a Lookups,
    pub lost: &'a Last,
    pub streaks: &'a HashMap<String, u32>,
    pub extra: &'a [String],
    pub halted: bool,
    pub capacity: bool,
    pub pull: bool,
    pub grouped: bool,
    pub settings: &'a Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub needs: Vec<Need>,
    pub state: State,
    pub write: bool,
    pub ready: Option<u64>,
    pub pulls: Vec<Pull>,
    pub roll: Option<Roll>,
    pub reports: Vec<Report>,
    pub streaks: HashMap<String, u32>,
}

pub fn watched(workload: &Workload, all: bool) -> bool {
    workload.annotations.get(ENABLE).map_or(all, |value| value != "false")
}

pub fn open(state: &State) -> bool {
    state.rollout.as_ref().is_some_and(|rollout| rollout.pulling() || !rollout.failed)
}

pub(crate) fn pulling(state: &State) -> bool {
    state.rollout.as_ref().is_some_and(Rollout::pulling)
}

pub fn halting(workload: &Workload, state: &State, now: u64) -> bool {
    let want = |rollout: &Rollout| rollout.want.min(rollout::wanted(workload));
    let worse = |rollout: &Rollout| rollout.failed && rollout::up(workload) < want(rollout);
    state.rollout.as_ref().is_some_and(|rollout| worse(rollout) && now.abs_diff(rollout.failed_since) < NIGHT)
}

pub fn stored(workload: &Workload) -> State {
    workload.annotations.get(STATE).and_then(|text| state::decode(text).ok()).unwrap_or_default()
}

pub fn applied(state: &State) -> BTreeMap<String, String> {
    state.containers.iter().map(|(name, entry)| (name.clone(), entry.applied.clone())).collect()
}

pub fn past(entry: &Entry, platforms: &[String]) -> Past {
    let content = fingerprint(&state::relevant(&entry.content, platforms));
    Past { image: sha256(&entry.image), applied: entry.applied.clone(), content }
}

pub fn remember(uid: &str, before: &BTreeMap<String, String>, state: &State, platforms: &[String], last: &mut Last) {
    let known = last.entry(uid.to_string()).or_default();
    let room = known.len() <= NAMES;
    let ended = |name: &String| before.get(name).is_some_and(|digest| !digest.is_empty());
    known.retain(|name, _| state.containers.contains_key(name) || room && !ended(name));
    for (name, entry) in state.containers.iter().filter(|(_, entry)| entry.reason != RECALLED) {
        let (old, new) = (before.get(name), past(entry, platforms));
        let stays = |past: &Past| {
            let undone = entry.verdict == Verdict::Undone && past.image == new.image && past.content != new.content;
            Some(&past.applied) != old && (undone || old == Some(&entry.applied))
        };
        if !known.get(name).is_some_and(stays) {
            known.insert(name.clone(), new);
        }
    }
}

pub fn refused(workload: &Workload, now: u64, cause: &str) -> (State, Report) {
    let mut state = stored(workload);
    let again = postpone(&mut state, now, |_| true);
    state.rollout = state.rollout.as_ref().and_then(|rollout| former(workload, rollout));
    let text = format!("the API server refused the update ({cause}), nothing was restarted");
    let reason = if again { report::NOTE } else { report::UPDATE_FAILED };
    (state, told(workload, now, reason, text, Report::default()))
}

fn told(workload: &Workload, time: u64, reason: &'static str, text: String, report: Report) -> Report {
    let (namespace, name, uid) = (workload.namespace.clone(), workload.name.clone(), workload.uid.clone());
    Report { reason, text, kind: workload.kind, namespace, name, uid, time, ..report }
}

fn records(workload: &Workload) -> BTreeMap<String, String> {
    let named = |name: &str| workload.containers.iter().any(|container| container.name == name);
    let records = workload.template.get(IMAGES).into_iter().flat_map(|text| text.split(','));
    let pairs = records.filter_map(|record| record.split_once('='));
    let valid = pairs.filter(|(name, digest)| named(name) && is_digest(digest));
    valid.map(|(name, digest)| (name.to_string(), digest.to_string())).collect()
}

struct Wishes<'a> {
    explicit: bool,
    monitor: bool,
    cooldown: u64,
    selected: BTreeMap<&'a str, &'a Container>,
    invalid: Vec<&'a str>,
}

impl<'a> Wishes<'a> {
    fn read(w: &'a Workload, settings: &Settings) -> Wishes<'a> {
        let flag = |key: &str| match w.annotations.get(key).map(String::as_str) {
            None | Some("false") => Some(false),
            Some("true") => Some(true),
            Some(_) => None,
        };
        let within = |text: &String| clock::duration(text).filter(|seconds| *seconds <= clock::MONTH);
        let cooldown = w.annotations.get(COOLDOWN).map_or(Some(settings.cooldown), within);
        let names: Vec<&str> = match w.annotations.get(CONTAINERS) {
            None => w.containers.iter().map(|container| container.name.as_str()).collect(),
            Some(list) => list.split(',').map(str::trim).collect(),
        };
        let named = |name: &&str| w.containers.iter().find(|container| container.name == *name);
        let keyed = |name: &&str| named(name).map(|container| (container.name.as_str(), container));
        let selected: Option<BTreeMap<&str, &Container>> = names.iter().map(keyed).collect();
        let only = flag(MONITOR_ONLY);
        let wrong = [
            (ENABLE, flag(ENABLE).is_none()),
            (MONITOR_ONLY, only.is_none()),
            (CONTAINERS, selected.is_none()),
            (COOLDOWN, cooldown.is_none()),
        ];
        let known = |key: &&str| SETTINGS.contains(key) || [STATE, RESTARTED_AT, IMAGES].contains(key);
        let strange = w.annotations.keys().chain(w.template.keys()).map(String::as_str).filter(|key| !known(key));
        Wishes {
            explicit: w.annotations.contains_key(ENABLE),
            monitor: settings.monitor_only || only.unwrap_or_default(),
            cooldown: cooldown.unwrap_or_default(),
            invalid: wrong.into_iter().filter(|(_, wrong)| *wrong).map(|(key, _)| key).chain(strange).collect(),
            selected: selected.unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Kept,
    Undone,
}

struct Member<'a> {
    container: &'a Container,
    reference: Reference,
    written: String,
    entry: Entry,
}

struct Run<'a> {
    input: &'a Input<'a>,
    explicit: bool,
    monitor: bool,
    reserve: Option<&'static str>,
    cooldown: u64,
    selected: BTreeMap<&'a str, &'a Container>,
    records: BTreeMap<String, String>,
    dns: bool,
    busy: bool,
    broken: bool,
    frozen: bool,
    blocked: bool,
    recalled: bool,
    closing: bool,
    told: BTreeSet<String>,
    stranded: BTreeSet<String>,
    repairs: BTreeSet<String>,
    codes: BTreeMap<String, BTreeSet<String>>,
    out: Output,
}

impl<'a> Run<'a> {
    fn new(input: &'a Input<'a>, wishes: &Wishes<'a>) -> Run<'a> {
        let w = input.workload;
        let any = |test: fn(&Container) -> bool| w.containers.iter().any(test);
        let dns = any(|container| container.dns);
        let resolver = dns && (!input.pull || any(Container::always));
        let reserve = (w.kind == Kind::StatefulSet).then_some(STATEFUL).or(resolver.then_some(RESOLVER));
        let monitor = wishes.monitor || input.grouped;
        let reserve = reserve.filter(|_| !monitor && !wishes.explicit);
        Run {
            input,
            explicit: wishes.explicit,
            monitor: monitor || reserve.is_some(),
            reserve,
            cooldown: wishes.cooldown,
            selected: wishes.selected.clone(),
            records: records(w),
            dns,
            busy: rollout::busy(w),
            broken: false,
            frozen: false,
            blocked: false,
            recalled: false,
            closing: false,
            told: BTreeSet::new(),
            stranded: BTreeSet::new(),
            repairs: BTreeSet::new(),
            codes: BTreeMap::new(),
            out: Output::default(),
        }
    }

    fn code(&mut self, code: &str, detail: &str) {
        let details = self.codes.entry(code.to_string()).or_default();
        details.extend((!detail.is_empty()).then(|| detail.to_string()));
    }

    fn failed(&mut self, class: Class, container: &str) {
        self.code(&format!("{STUCK}:{}", class.name()), container);
        let unchecked = |other: &Container| other.name == container && restarts(other) && other.always();
        self.blocked |= self.input.workload.containers.iter().any(unchecked);
    }

    fn need(&mut self, need: Need) {
        if !self.out.needs.contains(&need) {
            self.out.needs.push(need);
        }
    }

    fn pods(&mut self) -> Option<&'a [Pod]> {
        if self.input.pods.is_none() {
            self.need(Need::Pods);
        }
        self.input.pods
    }

    fn served(&self) -> bool {
        let known = |pod: &&Pod| !pod.runtime.is_empty();
        let proven = |pods: &[Pod]| pods.iter().filter(known).all(|pod| pod.runtime == CONTAINERD);
        self.input.pull && self.input.pods.is_none_or(proven)
    }

    fn report(&mut self, reason: &'static str, text: String, report: Report) {
        self.out.reports.push(told(self.input.workload, self.input.now, reason, text, report));
    }

    fn say(&mut self, reason: &'static str, text: String) {
        self.report(reason, text, Report::default());
    }

    fn follow(&mut self, state: &mut State) {
        let failed = state.rollout.as_ref().is_some_and(|rollout| rollout.failed);
        self.broken = self.input.workload.kind != Kind::Deployment && failed;
        let before = std::mem::take(&mut state.containers);
        for (name, container) in self.selected.clone() {
            let entry = self.container(container, before.get(name));
            state.containers.extend(entry.map(|entry| (name.to_string(), entry)));
        }
        self.start(state);
    }

    fn finish(mut self, mut state: State, stored: &State, kept: bool) -> Output {
        if self.out.needs.contains(&Need::Pods) {
            return Output { needs: self.out.needs, state: stored.clone(), ..Output::default() };
        }
        let (input, settings, explicit) = (self.input, self.input.settings, self.explicit);
        let count = |code: &str| input.streaks.get(base(code)).map_or(1, |runs| runs.saturating_add(1));
        let patient = |code: &str| matches!(base(code), NOT_SETTLED | STUCK);
        let told: BTreeSet<&str> = stored.warn.split(',').filter(|code| !code.is_empty()).map(base).collect();
        let quiet = |code: &str| {
            matches!(code, IMAGE_ID_UNKNOWN | ALREADY_CURRENT | NOT_RUNNING)
                || !explicit && matches!(code, OWNED | PULL_POLICY | rollout::SCALED_TO_ZERO)
                || !explicit && !self.frozen && code == PINNED
                || patient(code) && count(code) < settings.patience && !told.contains(base(code))
        };
        let (silent, loud): (Vec<_>, Vec<_>) = self.codes.iter().partition(|(code, _)| quiet(code));
        let complete = !kept && self.out.needs.is_empty();
        let changed = if kept {
            loud.iter().any(|(code, _)| count(code) == 1 && !patient(code))
        } else {
            complete && loud.iter().map(|(code, _)| base(code)).collect::<BTreeSet<_>>() != told
        };
        if complete && changed {
            state.warn = loud.iter().map(|(code, _)| code.as_str()).collect::<Vec<_>>().join(",");
        }
        let lists = [(loud, if changed { report::SKIPPED } else { report::NOTE }), (silent, report::NOTE)];
        let lists = lists.map(|(list, reason)| (reason, describe(&list)));
        let streaks = self.codes.keys().map(|code| (base(code).to_string(), count(code))).collect();
        for (reason, text) in lists.into_iter().filter(|(_, text)| !text.is_empty()) {
            self.say(reason, text);
        }
        Output { write: state != *stored, state, streaks, ..self.out }
    }
}

pub fn evaluate(input: &Input) -> Output {
    let w = input.workload;
    let decoded = w.annotations.get(STATE).map_or(Ok(State::default()), |text| state::decode(text));
    let invalid = decoded.as_ref().err().copied();
    let stored = decoded.unwrap_or_default();
    if !watched(w, input.settings.all) {
        return Output { state: stored, ..Output::default() };
    }
    let wishes = Wishes::read(w, input.settings);
    let mut run = Run::new(input, &wishes);
    if invalid == Some(Invalid::Version) {
        run.code(STATE_VERSION, "");
        return run.finish(stored.clone(), &stored, true);
    }
    let mut state = stored.clone();
    run.told = stored.warn.split(',').map(|code| base(code).to_string()).collect();
    run.closing = stored.rollout.is_some();
    let refused = w.owned || !wishes.invalid.is_empty();
    run.recall(&mut state);
    run.abandon(&mut state, refused);
    if let Some(current) = state.rollout.clone()
        && run.track(&mut state, &current)
    {
        return run.finish(state, &stored, true);
    }
    for annotation in wishes.invalid {
        run.code(INVALID_CONFIG, annotation);
    }
    let own = [(STATE_INVALID, invalid == Some(Invalid::Format)), (OWNED, w.owned)];
    let own = own.into_iter().filter(|(_, applies)| *applies).map(|(code, _)| code);
    for code in own.chain(input.extra.iter().map(String::as_str)) {
        run.code(code, "");
    }
    if !refused {
        run.follow(&mut state);
    }
    run.finish(state, &stored, false)
}
