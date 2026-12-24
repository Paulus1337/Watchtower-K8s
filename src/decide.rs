use crate::kube::{Container, Kind, Pod, Workload};
use crate::reference::{self, Reference};
use crate::registry::{Class, Error, sha256};
use crate::report::{self, Report};
use crate::rollout::{self, Pull, Roll};
use crate::state::{self, Entry, Invalid, Rollout, State, Status, Verdict};
use crate::{CONTAINERS, COOLDOWN, ENABLE, IMAGES, MONITOR_ONLY, PULL, RESTARTED_AT, STATE, clock};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DAY: u64 = 86400;
const LONGEST: u64 = 30 * DAY;
const WEEK: u64 = 7 * DAY;
const STEADY: u64 = 60;
pub const PULLING: u64 = 600;
const COOLDOWNS: u64 = 3;
const GUARDED: usize = 8;
const UNFINISHED: usize = 3;
const LOOKUPS: usize = 4;
const NAMED: usize = 5;
const NAMES: usize = 64;
const COMMAND: usize = 900;
const STATEFUL: &str = "a StatefulSet is rolled only with the annotation watchtower-k8s/enable=true";
const RESOLVER: &str = "a DNS server is rolled only with imagePullPolicy IfNotPresent and a pull before it, or with \
                        the annotation watchtower-k8s/enable=true";
const RETRY: &str = "Retry";
const REPAIR: &str = "Repair";
const STUCK: &str = "CheckFailed";
const ROLLED_BACK: &str = "RolledBack";
const RECALLED: &str = "Recalled";
const WAITS: [&str; 4] = ["", "Cooldown", "RolloutLimit", REPAIR];
const SHORT: std::ops::Range<usize> = 7..19;
const HUB: [&str; 2] = ["docker.io/", "index.docker.io/"];
const REMEDIES: [(&str, &str); 24] = [
    ("PullPolicy", "with imagePullPolicy Never the node never asks for a new image, change it or use monitor-only"),
    ("DigestPinned", "the image is pinned by digest, there is no tag to follow"),
    ("InvalidImage", "the image name cannot be read"),
    (
        "ShortName",
        "it is not certain that this short name comes from Docker Hub, write the image with its registry host",
    ),
    ("NoPlatform", "the new image has no manifest for the platforms of this cluster"),
    ("Paused", "resume the Deployment"),
    ("OnDelete", "use the RollingUpdate update strategy"),
    ("Partitioned", "set the partition to 0"),
    ("ScaledToZero", "scale the workload up"),
    ("Owned", "the workload is managed by another controller, annotate its owner"),
    ("Terminating", "the workload is being deleted"),
    ("NotSettled", "a rollout that this controller did not start has to finish first"),
    ("NotRunning", "no pod has started yet, the node may be away or the image cannot be pulled"),
    ("NamespaceHalted", "an update in this namespace failed, repair it or wait a day"),
    ("Reverted", "another tool puts the image field back every time, set imagePullPolicy to Always"),
    (ROLLED_BACK, "an earlier version was put back, it stays until the next new image"),
    ("InvalidConfig", "correct the value of the annotation"),
    ("StateInvalid", "the state annotation could not be read and is built again"),
    ("StateVersion", "the state annotation was written by a newer version, upgrade this controller"),
    ("StateLost", "the state annotation was removed after a roll, the running image is taken as current"),
    ("PullSecretForbidden", "allow get on the image pull secrets of this namespace"),
    ("CheckFailed", "the registry could not be asked, the state is kept and the check is repeated"),
    ("ImageIDUnknown", "a pod reports no usable image digest, the tag digest is taken as running"),
    ("AlreadyCurrent", "the pods already run the new image, nothing is rolled"),
];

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
    pub pinned: bool,
}

impl Past {
    fn same(&self, digest: &str, wanted: &[String]) -> bool {
        self.applied == digest || !wanted.is_empty() && self.content == seal(&wanted.join(","))
    }
}

pub type Last = HashMap<String, BTreeMap<String, Past>>;

type Ids = BTreeMap<String, String>;

pub struct Input<'a> {
    pub now: u64,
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
    state.rollout.as_ref().is_some_and(|rollout| rollout.mark.is_empty() || !rollout.failed)
}

pub fn pulling(state: &State) -> bool {
    state.rollout.as_ref().is_some_and(|rollout| rollout.mark.is_empty())
}

pub fn halting(workload: &Workload, state: &State, now: u64) -> bool {
    let want = |rollout: &Rollout| rollout.want.min(rollout::wanted(workload));
    let worse = |rollout: &Rollout| rollout.failed && rollout::up(workload) < want(rollout);
    state.rollout.as_ref().is_some_and(|rollout| worse(rollout) && now.abs_diff(rollout.failed_since) < DAY)
}

pub fn stored(workload: &Workload) -> State {
    workload.annotations.get(STATE).and_then(|text| state::decode(text).ok()).unwrap_or_default()
}

pub fn applied(state: &State) -> BTreeMap<String, String> {
    state.containers.iter().map(|(name, entry)| (name.clone(), entry.applied.clone())).collect()
}

fn seal(text: &str) -> String {
    sha256(text.as_bytes())
}

pub fn past(entry: &Entry, platforms: &[String]) -> Past {
    let content = seal(&state::relevant(&entry.content, platforms).join(","));
    Past { image: seal(&entry.image), applied: entry.applied.clone(), content, pinned: !entry.pin.is_empty() }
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

fn postpone(state: &mut State, now: u64, hit: impl Fn(&Entry) -> bool) -> bool {
    let mut again = true;
    for entry in state.containers.values_mut().filter(|entry| entry.status == Status::Pulling) {
        if hit(entry) {
            let failed_at = if repair(entry) { &mut entry.repair_failed_at } else { &mut entry.failed_at };
            again = std::mem::replace(failed_at, now) > 0 && again;
            entry.reason = RETRY.to_string();
        }
        entry.status = Status::Pending;
    }
    again
}

fn former(workload: &Workload, rollout: &Rollout) -> Option<Rollout> {
    let mark = workload.template.get(RESTARTED_AT).filter(|mark| rollout.failed && !mark.is_empty())?;
    Some(Rollout { mark: mark.clone(), ..rollout.clone() })
}

fn images<'a>(pods: &'a [Pod], container: &'a str) -> impl Iterator<Item = Option<(String, String)>> + 'a {
    let started = move |pod: &'a Pod| pod.images.iter().find(|(name, id)| name == container && !id.is_empty());
    pods.iter().filter_map(started).map(|(_, id)| reference::image_id(id))
}

fn running(pods: &[Pod], container: &str, repository: &str, ids: &Ids) -> Vec<Option<String>> {
    let digest = |(name, digest): (String, String)| {
        if name == repository { Some(digest) } else { ids.get(&digest).cloned() }
    };
    images(pods, container).map(|image| image.and_then(digest)).collect()
}

fn loaded(pods: &[Pod], container: &str) -> Vec<String> {
    images(pods, container).flatten().filter(|(name, _)| name.is_empty()).map(|(_, id)| id).collect()
}

fn foreign(pods: &[Pod], container: &str, repository: &str) -> Vec<String> {
    let other = |(name, _): &(String, String)| !name.is_empty() && name != repository;
    images(pods, container).flatten().filter(other).map(|(_, digest)| digest).collect()
}

fn short(container: &Container, reference: &Reference) -> bool {
    reference.host == "docker.io" && !HUB.iter().any(|host| container.image.starts_with(host))
}

fn bare(entry: &Entry) -> bool {
    state::ids(&entry.content).contains(&entry.applied)
}

fn idle(pods: &[Pod], container: &str) -> bool {
    images(pods, container).next().is_none()
}

fn placed(pods: &[Pod], container: &str) -> bool {
    pods.iter().any(|pod| pod.images.iter().any(|(name, _)| name == container))
}

fn waits(pods: &[Pod], container: &str) -> bool {
    pods.iter().any(|pod| pod.images.iter().any(|(name, id)| name == container && id.is_empty()))
}

fn asked(pod: &Pod, pull: &str) -> Option<bool> {
    pod.pulls.iter().find(|(name, _)| name == pull).map(|(_, done)| *done)
}

fn free(pod: &Pod) -> usize {
    UNFINISHED.saturating_sub(pod.pulls.iter().filter(|(_, done)| !done).count())
}

fn full(pod: &Pod, pull: &str) -> bool {
    asked(pod, pull).is_none() && free(pod) == 0
}

fn records(workload: &Workload) -> BTreeMap<String, String> {
    let named = |name: &str| workload.containers.iter().any(|container| container.name == name);
    let records = workload.template.get(IMAGES).into_iter().flat_map(|text| text.split(','));
    let valid = records.filter_map(|record| record.split_once('=')).filter(|(name, _)| named(name));
    valid.map(|(name, digest)| (name.to_string(), digest.to_string())).collect()
}

fn read(container: &Container) -> Option<(Reference, String)> {
    let mut reference = reference::parse(&container.image).ok()?;
    let written = std::mem::take(&mut reference.digest);
    Some((reference, written))
}

fn restarts(container: &Container) -> bool {
    container.policy == "Always" && read(container).is_some_and(|(_, written)| written.is_empty())
}

fn retry(entry: &Entry) -> u64 {
    entry.failed_at.saturating_add(DAY)
}

fn settle(entry: Entry) -> Entry {
    Entry { candidate: String::new(), candidate_content: Vec::new(), since: 0, first: 0, failed_at: 0, ..entry }
}

fn repair(entry: &Entry) -> bool {
    entry.status == Status::Pulling && entry.reason == REPAIR
}

fn target(entry: &Entry) -> (&String, &Vec<String>) {
    if repair(entry) { (&entry.applied, &entry.content) } else { (&entry.candidate, &entry.candidate_content) }
}

fn adopt(entry: Entry, now: u64, status: Status) -> Entry {
    let (repair, applied, content) = (repair(&entry), target(&entry).0.clone(), target(&entry).1.clone());
    let (reason, verdict, repair_failed_at) = (String::new(), Verdict::Good, 0);
    let entry = Entry { applied, content, applied_at: now, status, reason, verdict, repair_failed_at, ..entry };
    if repair { entry } else { settle(entry) }
}

fn turn(state: &mut State, which: impl Fn(&String, &Entry) -> bool, status: Status, reason: &str) {
    for (_, entry) in state.containers.iter_mut().filter(|(name, entry)| which(name, entry)) {
        (entry.status, entry.reason) = (status, reason.to_string());
    }
}

fn at(status: Status) -> impl Fn(&String, &Entry) -> bool {
    move |_, entry| entry.status == status
}

fn close(workload: &Workload, state: &mut State, rollout: &Rollout) {
    turn(state, at(Status::Pulling), Status::Pending, "");
    state.rollout = former(workload, rollout);
}

fn pulls(digest: &str) -> String {
    format!("{PULL}{}", digest.get(SHORT).unwrap_or_default())
}

fn pairs<'a>(items: impl IntoIterator<Item = (&'a String, &'a String)>) -> String {
    items.into_iter().map(|(name, digest)| format!("{name}={digest}")).collect::<Vec<_>>().join(",")
}

fn some<'a>(names: impl ExactSizeIterator<Item = &'a String>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let named = names.take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if more == 0 { named } else { format!("{named} and {more} more") }
}

fn describe(codes: &[(&String, &BTreeSet<String>)]) -> String {
    let one = |(code, details): &(&String, &BTreeSet<String>)| {
        let base = code.split_once(':').map_or(code.as_str(), |(base, _)| base);
        let remedy = REMEDIES.iter().find(|(name, _)| *name == base).map_or("see the README", |(_, remedy)| remedy);
        let subject = if details.is_empty() { String::new() } else { format!(" [{}]", some(details.iter())) };
        format!("{code}{subject}: {remedy}")
    };
    codes.iter().map(one).collect::<Vec<_>>().join("; ")
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Kept,
    Undone,
    Reverted,
}

struct Member<'a> {
    container: &'a Container,
    reference: Reference,
    written: String,
    entry: Entry,
}

impl Member<'_> {
    fn restarts(&self) -> bool {
        restarts(self.container)
    }
}

struct Want<'a> {
    name: String,
    container: &'a Container,
    reference: Reference,
    written: String,
    digest: String,
    content: Vec<String>,
}

struct Run<'a> {
    input: &'a Input<'a>,
    explicit: bool,
    monitor: bool,
    reserve: Option<&'static str>,
    cooldown: u64,
    busy: bool,
    broken: bool,
    selected: BTreeMap<&'a str, &'a Container>,
    blocked: bool,
    recalled: bool,
    records: BTreeMap<String, String>,
    stranded: BTreeSet<String>,
    repairs: BTreeSet<String>,
    needs: Vec<Need>,
    ready: Option<u64>,
    pulls: Vec<Pull>,
    roll: Option<Roll>,
    reports: Vec<Report>,
    codes: BTreeMap<String, BTreeSet<String>>,
}

impl<'a> Run<'a> {
    fn code(&mut self, code: &str, detail: &str) {
        let details = self.codes.entry(code.to_string()).or_default();
        details.extend((!detail.is_empty()).then(|| detail.to_string()));
    }

    fn failed(&mut self, class: Class, container: &str) {
        self.code(&format!("CheckFailed:{}", class.name()), container);
        self.blocked |= self.input.workload.containers.iter().any(|other| other.name == container && restarts(other));
    }

    fn need(&mut self, need: Need) {
        if !self.needs.contains(&need) {
            self.needs.push(need);
        }
    }

    fn pods(&mut self) -> Option<&'a [Pod]> {
        if self.input.pods.is_none() {
            self.need(Need::Pods);
        }
        self.input.pods
    }

    fn unready(&mut self, container: &str, written: &str) -> bool {
        let idle = written.is_empty() && self.input.pods.is_some_and(|pods| idle(pods, container));
        let moving = self.busy && !self.broken;
        let code = moving.then_some("NotSettled").or(idle.then_some("NotRunning"));
        if let Some(code) = code {
            self.code(rollout::skip(self.input.workload).unwrap_or(code), "");
        }
        code.is_some()
    }

    fn report(&mut self, reason: &'static str, text: String, report: Report) {
        self.reports.push(told(self.input.workload, self.input.now, reason, text, report));
    }

    fn say(&mut self, reason: &'static str, text: String) {
        self.report(reason, text, Report::default());
    }

    fn relevant(&self, content: &[String]) -> Vec<String> {
        state::relevant(content, self.input.platforms)
    }

    fn same(&self, one: &[String], other: &[String]) -> bool {
        let relevant = self.relevant(one);
        !relevant.is_empty() && relevant == self.relevant(other)
    }

    fn runs(&mut self, name: &str, reference: &Reference, written: &String, entry: &Entry, again: bool) -> bool {
        let Some(pods) = self.input.pods.filter(|_| !self.busy) else {
            return false;
        };
        let (digest, content, old) = if again {
            (&entry.applied, &entry.content, vec![entry.previous.clone()])
        } else {
            let old = [self.relevant(&entry.content), vec![entry.applied.clone(), entry.pin.clone()]].concat();
            (&entry.candidate, &entry.candidate_content, old)
        };
        let ids = self.ids(&loaded(pods, name), reference, digest, content).and_then(Result::ok).unwrap_or_default();
        let (seen, wanted) = (running(pods, name, &reference.name(), &ids), self.relevant(content));
        let mut current = |found: &String| {
            found == digest
                || again && *found == entry.pin
                || wanted.contains(found)
                || !old.contains(found)
                    && matches!(self.content(reference, found), Some(Ok(seen)) if self.same(&seen, content))
        };
        let stuck = again && waits(pods, name);
        let all = !stuck && !seen.is_empty() && seen.iter().all(|digest| digest.as_ref().is_some_and(&mut current));
        all && (again || written.is_empty() || current(written))
    }

    fn needed(&self, state: &State, members: &BTreeMap<String, Member>) -> Vec<Want<'a>> {
        let want = |(name, container): (&&str, &&'a Container)| {
            let ((reference, written), none) = (read(container)?, Vec::new());
            let entry = state.containers.get(*name).filter(|entry| entry.image == reference.tagged());
            let (digest, content) = match (members.get(*name), entry) {
                (Some(member), _) => target(&member.entry),
                (None, Some(entry)) if restarts(container) && !bare(entry) => (&entry.applied, &entry.content),
                (None, Some(entry)) if written == entry.applied || written == entry.pin => (&written, &entry.content),
                _ => (&written, &none),
            };
            let (name, digest, content) = (name.to_string(), digest.clone(), content.clone());
            reference::is_digest(&digest).then_some(Want { name, container, reference, written, digest, content })
        };
        self.selected.iter().filter_map(want).collect()
    }

    fn lacks(&self, pod: &Pod, want: &Want) -> bool {
        let wanted = self.relevant(&want.content);
        let there = |found: &String| *found == want.digest || wanted.contains(found);
        let seen = running(std::slice::from_ref(pod), &want.name, &want.reference.name(), &Ids::new());
        !seen.iter().flatten().any(there)
    }

    fn down(&mut self) -> bool {
        let now = self.input.now;
        let long = |(ready, changed): (bool, u64)| !ready && now >= changed.saturating_add(STEADY);
        let last = |pods: &[Pod]| pods.iter().map(|pod| (pod.ready, pod.changed)).max();
        rollout::up(self.input.workload) == 0 && self.pods().and_then(last).is_some_and(long)
    }

    fn fixed(&self, state: &State, members: &BTreeMap<String, Member>) -> Vec<(String, Reference)> {
        let ours = |want: &Want| {
            let entry = state.containers.get(&want.name);
            want.container.policy == "Always"
                && !want.written.is_empty()
                && self.ours(want.container, &want.written, entry)
        };
        let exact = |want: Want| (want.name, Reference { tag: want.digest, ..want.reference });
        self.needed(state, members).into_iter().filter(ours).map(exact).collect()
    }

    fn last(&self, name: &str, image: &str) -> Option<&'a Past> {
        let past = self.input.lost.get(&self.input.workload.uid)?.get(name)?;
        Some(past).filter(|past| past.image == seal(image))
    }

    fn eligible(&self, entry: &Entry) -> u64 {
        let first = if entry.first == 0 { entry.since } else { entry.first };
        let bound = first.saturating_add(self.cooldown.saturating_mul(COOLDOWNS));
        entry.since.saturating_add(self.cooldown).min(bound)
    }

    fn ours(&self, container: &Container, written: &str, entry: Option<&Entry>) -> bool {
        let recorded = self.records.get(&container.name).is_some_and(|digest| digest == written);
        entry.map_or(recorded, |entry| {
            [&entry.pin, &entry.previous].into_iter().any(|digest| digest == written)
                || recorded && (container.policy != "Always" || !entry.pin.is_empty())
        })
    }

    fn field(&self, container: &Container, written: &str, entry: &Entry) -> Field {
        let free = entry.pin.is_empty() || container.policy == "Always";
        let former = !written.is_empty() && written == entry.previous;
        let foreign = self.records.get(&container.name) != Some(&entry.pin);
        if written == entry.pin || written.is_empty() && free {
            Field::Kept
        } else if former || foreign || entry.verdict != Verdict::Good {
            Field::Undone
        } else {
            Field::Reverted
        }
    }

    fn delivered(&self, member: &Member, status: Status) -> Entry {
        let Member { container, written, entry, .. } = member;
        let (now, field, again) = (self.input.now, self.field(container, written, entry), repair(entry));
        let pin = if member.restarts() { String::new() } else { target(entry).0.clone() };
        let healed_at = if field == Field::Reverted { now } else { entry.healed_at };
        let previous = match field {
            Field::Kept if again || entry.verdict != Verdict::Good => &entry.previous,
            Field::Kept if written.is_empty() && !bare(entry) => &entry.applied,
            Field::Undone | Field::Reverted if written.is_empty() => &entry.previous,
            _ => written,
        };
        let entry = Entry { pin, healed_at, previous: previous.clone(), ..adopt(entry.clone(), now, status) };
        let undone = again || self.field(container, written, &entry) != Field::Kept;
        if status == Status::Current && undone {
            return Entry { verdict: Verdict::Undone, reason: ROLLED_BACK.to_string(), ..entry };
        }
        entry
    }

    fn stranded(&mut self, name: &str, reference: &Reference, written: &str, entry: &Entry) -> bool {
        let other = if entry.candidate.is_empty() { written != entry.applied } else { self.down() };
        let asked = !self.monitor && !written.is_empty() && other;
        let stuck = asked && self.pods().is_some_and(|pods| waits(pods, name));
        let exact = Reference { tag: written.to_string(), ..reference.clone() };
        stuck && matches!(self.digest(&exact), Some(Err(Class::NotFound | Class::Unauthorized)))
    }

    fn undone(&self, container: &Container, entry: Entry) -> Entry {
        let wrote = |past: &Past| past.pinned && past.same(&entry.applied, &self.relevant(&entry.content));
        let loose = container.policy != "Always" && entry.pin.is_empty();
        if loose && self.last(&container.name, &entry.image).is_some_and(wrote) {
            return Entry { pin: entry.applied.clone(), verdict: Verdict::Undone, ..entry };
        }
        entry
    }

    fn strayed(
        &mut self,
        container: &Container,
        reference: &Reference,
        written: &str,
        entry: &Entry,
    ) -> Option<String> {
        let loose = container.policy != "Always" && written.is_empty() && entry.pin.is_empty();
        let moving = self.busy && self.input.workload.observed >= self.input.workload.generation;
        let calm = !self.monitor && !moving && entry.candidate.is_empty() && entry.verdict == Verdict::Good;
        let usual = matches!(entry.status, Status::Current | Status::Pending) && entry.reason != ROLLED_BACK;
        let waited = self.input.now >= entry.applied_at.saturating_add(self.cooldown);
        let pods = (loose && calm && usual && waited).then(|| self.pods()).flatten()?;
        let (inside, wanted) = (state::digests(&entry.content), self.relevant(&entry.content));
        let seen = running(pods, &container.name, &reference.name(), &Ids::new());
        let seen: BTreeSet<String> = seen.into_iter().flatten().collect();
        let other = seen.into_iter().filter(|digest| *digest != entry.applied && !inside.contains(digest));
        let found: Vec<_> = other.take(LOOKUPS).map(|digest| (self.content(reference, &digest), digest)).collect();
        found.into_iter().find_map(|(content, digest)| {
            let old = self.relevant(&content?.ok()?);
            (!old.is_empty() && !old.iter().any(|part| wanted.contains(part))).then_some(digest)
        })
    }

    fn digest(&mut self, reference: &Reference) -> Option<Result<String, Class>> {
        match self.input.lookups.digests.get(&reference.tagged()) {
            None => self.need(Need::Digest(reference.clone())),
            Some(Ok(digest)) if reference::is_digest(digest) => return Some(Ok(digest.clone())),
            Some(Ok(_)) => return Some(Err(Class::Registry)),
            Some(Err(error)) => return Some(Err(error.class)),
        }
        None
    }

    fn tag(&mut self, reference: &Reference, container: &str) -> Option<String> {
        self.digest(reference)?.map_err(|class| self.failed(class, container)).ok()
    }

    fn content(&mut self, reference: &Reference, digest: &str) -> Option<Result<Vec<String>, Class>> {
        let shaped = |(platform, digest): (&str, &str)| !platform.is_empty() && reference::is_digest(digest);
        let valid = |entry: &String| entry.split_once('=').is_some_and(shaped);
        match self.input.lookups.contents.get(&(reference.name(), digest.to_string())) {
            None => self.need(Need::Content(reference.clone(), digest.to_string())),
            Some(Ok(content)) if content.iter().all(valid) => return Some(Ok(content.clone())),
            Some(Ok(_)) => return Some(Err(Class::Registry)),
            Some(Err(error)) => return Some(Err(error.class)),
        }
        None
    }

    fn known(&mut self, reference: &Reference, digest: &str, container: &str) -> Option<Vec<String>> {
        let content = self.content(reference, digest)?;
        content.map_err(|class| self.failed(class, container)).ok()
    }

    fn ids(
        &mut self,
        loaded: &[String],
        reference: &Reference,
        digest: &str,
        content: &[String],
    ) -> Option<Result<Ids, Class>> {
        let digests = self.relevant(content);
        let asked = digests.iter().filter(|_| !loaded.is_empty());
        let found: Vec<_> = asked.map(|digest| self.content(reference, digest)).collect();
        let found = found.into_iter().collect::<Option<Result<Vec<_>, _>>>()?;
        let named = |(content, digest): (&Vec<String>, &String)| Some((state::ids(content).pop()?, digest.clone()));
        let own = digests.iter().cloned().chain([digest.to_string()]).map(|digest| (digest.clone(), digest));
        Some(found.map(|found| own.chain(found.iter().zip(&digests).filter_map(named)).collect()))
    }

    fn hold(&mut self, code: &str, container: &str, entry: Entry) -> Option<Entry> {
        self.code(code, container);
        Some(Entry { status: Status::Held, reason: code.to_string(), ..entry })
    }

    fn keep(&mut self, entry: Entry) -> Option<Entry> {
        if entry.applied.is_empty() {
            return None;
        }
        let (pending, end) = (entry.status == Status::Pending, self.eligible(&entry).saturating_add(DAY));
        if pending && self.needs.is_empty() && self.input.now >= end {
            return Some(Entry { status: Status::Held, reason: STUCK.to_string(), ..entry });
        }
        self.blocked |= pending;
        Some(entry)
    }

    fn members(&self, state: &State, wanted: &dyn Fn(&Entry) -> bool) -> BTreeMap<String, Member<'a>> {
        let member = |(name, entry): (&String, &Entry)| {
            let container = self.input.workload.containers.iter().find(|container| container.name == *name)?;
            let (reference, written) = read(container)?;
            let field = self.field(container, &written, entry);
            let meant = match entry.status {
                Status::Pulling if repair(entry) => field != Field::Undone && written != entry.applied,
                Status::Pulling => true,
                _ => field != Field::Undone,
            };
            let ours = written.is_empty() || self.ours(container, &written, Some(entry));
            let followed = meant && ours && reference.tagged() == entry.image;
            followed.then(|| (name.clone(), Member { container, reference, written, entry: entry.clone() }))
        };
        state.containers.iter().filter(|(_, entry)| wanted(entry)).filter_map(member).collect()
    }

    fn verified(&mut self, pods: &[Pod], name: &str, member: &Member, late: bool) -> Option<bool> {
        let (reference, entry) = (&member.reference, &member.entry);
        let wanted = self.relevant(&entry.content);
        let seen = running(pods, name, &reference.name(), &Ids::new());
        let seen: BTreeSet<String> = seen.into_iter().flatten().collect();
        let runs = |digest: &String| *digest == entry.applied || wanted.contains(digest);
        if member.written == entry.applied || seen.is_empty() || seen.iter().any(runs) {
            return Some(true);
        }
        let found: Vec<_> = seen.iter().take(LOOKUPS).map(|digest| self.content(reference, digest)).collect();
        let found = found.into_iter().collect::<Option<Vec<_>>>()?;
        let shares = |content: &Vec<String>| self.relevant(content).iter().any(|digest| wanted.contains(digest));
        let same = |found: &Result<Vec<String>, Class>| found.as_ref().is_ok_and(shares);
        let answered = |found: &Result<Vec<String>, Class>| matches!(found, Ok(_) | Err(Class::NotFound));
        let verified = found.iter().any(same);
        (verified || late || found.iter().all(answered)).then_some(verified)
    }

    fn recall(&mut self, state: &mut State) {
        let Some(rollout) = state.rollout.clone().filter(|rollout| rollout.mark.is_empty()) else {
            return;
        };
        let selected = &self.selected;
        state.containers.retain(|name, _| selected.is_empty() || selected.contains_key(name.as_str()));
        let never = |name: &String| selected.get(name.as_str()).is_none_or(|container| container.policy == "Never");
        turn(state, |name, entry| entry.status == Status::Pulling && never(name), Status::Pending, "");
        let news =
            |entry: &Entry| entry.status == Status::Pulling && !repair(entry) && entry.candidate != entry.applied;
        let ran = |name: &str, entry: &Entry, digest: &str| {
            news(entry) && self.last(name, &entry.image).is_some_and(|past| past.applied == digest)
        };
        let followed = |(name, entry): (&String, &Entry)| ran(name, entry, &entry.applied);
        let rolled = |(name, entry): (&String, &Entry)| ran(name, entry, &entry.candidate);
        let steps = if rollout.revision > 0 { self.input.workload.history.saturating_sub(rollout.revision) } else { 0 };
        if steps > 1 && !state.containers.iter().any(followed) || state.containers.iter().any(rolled) {
            for (name, member) in self.members(state, &|entry| entry.status == Status::Pulling) {
                let back = if member.restarts() {
                    Entry { status: Status::Held, reason: ROLLED_BACK.to_string(), ..member.entry }
                } else {
                    self.delivered(&member, Status::Current)
                };
                state.containers.insert(name, back);
            }
            turn(state, at(Status::Pulling), Status::Pending, "");
            turn(state, |_, _| steps > 2, Status::Current, RECALLED);
            (self.recalled, state.rollout) = (steps > 2, None);
        }
    }

    fn pull(&mut self, state: &mut State, current: &Rollout, fresh: bool) -> bool {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let late = now.abs_diff(current.started) > input.settings.rollout_timeout.max(PULLING);
        let observed = w.observed >= w.generation;
        if observed {
            state.rollout = Some(Rollout { revision: w.history, ..current.clone() });
        }
        if !late && (!observed || self.busy && !current.failed) {
            return true;
        }
        let Some(pods) = self.pods() else {
            return true;
        };
        let (running, members): (BTreeMap<_, _>, BTreeMap<_, _>) =
            self.members(state, &|entry| entry.status == Status::Pulling).into_iter().partition(|(name, member)| {
                let Member { reference, written, entry, .. } = member;
                self.runs(name, reference, written, entry, repair(entry))
            });
        for (name, Member { written, entry, .. }) in running {
            self.code("AlreadyCurrent", &name);
            let pin = if repair(&entry) { entry.pin.clone() } else { written };
            state.containers.insert(name, Entry { pin, ..adopt(entry, now, Status::Current) });
        }
        turn(state, |name, entry| at(Status::Pulling)(name, entry) && !members.contains_key(name), Status::Pending, "");
        if members.is_empty() {
            state.rollout = former(w, current);
            return false;
        }
        let needed = self.needed(state, &members);
        let mut guarded: Vec<&Pod> = pods.iter().filter(|pod| pod.ready).collect();
        guarded.sort_by_key(|pod| &pod.name);
        guarded.truncate(GUARDED);
        let missing = self.missing(&guarded, &needed);
        if late {
            return self.unpulled(state, current, &members, &missing);
        }
        let early = |member: &Member| !repair(&member.entry) && now < self.eligible(&member.entry);
        if !fresh && !guarded.is_empty() && members.values().any(early) {
            close(w, state, current);
            return false;
        }
        if !input.pull || missing.is_empty() {
            let down = self.down();
            if fresh || input.pull && guarded.is_empty() && !down {
                return true;
            }
            return self.confirm(state, current, members, down);
        }
        for pod in guarded {
            let new = missing.iter().filter(|(_, pull)| pull.pod == pod.name && asked(pod, &pull.name).is_none());
            self.pulls.extend(new.take(free(pod)).map(|(_, pull)| pull.clone()));
        }
        if !self.pulls.is_empty() {
            let open = |want: &&Want| missing.iter().any(|(_, pull)| pull.name == pulls(&want.digest));
            let digests = pairs(needed.iter().filter(open).map(|want| (&want.name, &want.digest)));
            self.say(report::NOTE, format!("pulling {digests} before anything is restarted"));
        }
        true
    }

    fn missing<'p>(&self, pods: &[&'p Pod], needed: &[Want]) -> Vec<(&'p Pod, Pull)> {
        let image = |want: &Want| (pulls(&want.digest), reference::pinned(&want.container.image, &want.digest));
        let mut missing = Vec::new();
        for pod in pods {
            let pulls: BTreeMap<String, String> =
                needed.iter().filter(|want| self.lacks(pod, want)).map(image).collect();
            let open = pulls.into_iter().filter(|(name, _)| asked(pod, name) != Some(true));
            missing.extend(open.map(|(name, image)| (*pod, Pull { pod: pod.name.clone(), name, image })));
        }
        missing
    }

    fn unpulled(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: &BTreeMap<String, Member>,
        missing: &[(&Pod, Pull)],
    ) -> bool {
        let hit = |(pod, pull): &&(&Pod, Pull)| asked(pod, &pull.name).is_some() || full(pod, &pull.name);
        let hits: Vec<_> = missing.iter().filter(hit).collect();
        let failed: BTreeSet<&String> = hits.iter().map(|(_, pull)| &pull.name).collect();
        let own: BTreeSet<String> = members.values().map(|member| pulls(target(&member.entry).0)).collect();
        let other = failed.iter().any(|name| !own.contains(*name));
        let again = postpone(state, self.input.now, |entry| other || failed.contains(&pulls(target(entry).0)));
        state.rollout = former(self.input.workload, current);
        if hits.is_empty() {
            return false;
        }
        let hint = if hits.iter().any(|(pod, pull)| full(pod, &pull.name)) {
            ", a pod that holds 3 unfinished pulls takes no more: delete it to try again"
        } else {
            ""
        };
        let pods = some(hits.iter().map(|(_, pull)| &pull.pod).collect::<BTreeSet<_>>().into_iter());
        let text = format!("the image could not be pulled for {pods}, nothing was restarted{hint}");
        self.say(if again { report::NOTE } else { report::UPDATE_FAILED }, text);
        true
    }

    fn confirm(&mut self, state: &mut State, current: &Rollout, members: BTreeMap<String, Member>, down: bool) -> bool {
        let others = self.members(state, &|entry| entry.status != Status::Pulling && !entry.applied.is_empty());
        let new = |container: &&Container| {
            let image = read(container).map(|(reference, _)| reference.tagged());
            restarts(container) && state.containers.get(&container.name).map(|entry| entry.image.clone()) != image
        };
        let (mut moved, mut unsure) = (!down && self.selected.values().any(new), false);
        for (name, reference) in self.fixed(state, &members) {
            unsure |= self.tag(&reference, &name).is_none();
        }
        for (name, member) in members.iter().chain(&others).filter(|(_, member)| member.restarts()) {
            let entry = &member.entry;
            match self.tag(&member.reference, name) {
                Some(tag) if entry.status == Status::Pulling => moved |= tag != *target(entry).0,
                Some(tag) if tag == entry.applied => {}
                Some(tag) if tag == entry.candidate => moved |= !down,
                Some(tag) if self.known(&member.reference, &tag, name).is_some() => moved = true,
                _ => unsure = true,
            }
        }
        if moved {
            close(self.input.workload, state, current);
            return false;
        }
        if !unsure && self.needs.is_empty() {
            self.roll(state, current, members);
        }
        true
    }

    fn roll(&mut self, state: &mut State, current: &Rollout, members: BTreeMap<String, Member>) {
        let (w, now) = (self.input.workload, self.input.now);
        let (mut images, mut roll) = (self.records.clone(), Roll { mark: rollout::mark(w, now), ..Roll::default() });
        for (name, member) in members {
            let (entry, digest) = (self.delivered(&member, Status::Rolling), target(&member.entry).0.clone());
            let pinned = (name.clone(), reference::pinned(&member.container.image, &digest));
            roll.pins.extend((!entry.pin.is_empty()).then_some(pinned));
            images.insert(name.clone(), digest.clone());
            roll.rolled.push((name.clone(), digest));
            state.containers.insert(name, entry);
        }
        roll.images = pairs(&images);
        let (mark, want) = (roll.mark.clone(), if current.failed { current.want } else { rollout::up(w) });
        let failed_since = current.failed_since;
        state.rollout = Some(Rollout { started: now, mark, failed_since, want, ..Rollout::default() });
        self.say(report::UPDATING, pairs(roll.rolled.iter().map(|(name, digest)| (name, digest))));
        self.roll = Some(roll);
    }

    fn track(&mut self, state: &mut State, current: &Rollout) -> bool {
        let (input, w) = (self.input, self.input.workload);
        if current.mark.is_empty() {
            return self.pull(state, current, false);
        }
        let limit = rollout::limit(w, input.settings.rollout_timeout);
        let late = input.now.abs_diff(current.started) > limit;
        if w.template.get(RESTARTED_AT) != Some(&current.mark) {
            turn(state, at(Status::Rolling), Status::Unverified, "Superseded");
            state.rollout = None;
            if !current.failed {
                self.say(
                    report::UPDATE_FAILED,
                    "Superseded: the restart mark of the pod template was changed".to_string(),
                );
            }
            return false;
        }
        if rollout::wanted(w) <= 0 {
            if !current.failed {
                turn(state, at(Status::Rolling), Status::Unverified, "");
                state.rollout = None;
                let text = "the app was scaled to 0 before the new pods were checked".to_string();
                self.say(report::UPDATE_UNVERIFIED, text);
            }
            return false;
        }
        let complete = rollout::complete(w);
        if complete {
            let Some(pods) = self.pods() else {
                return true;
            };
            let least = rollout::least(w, current.want);
            let steady =
                |pod: &&Pod| pod.ready && pod.since.is_some_and(|since| since.saturating_add(STEADY) <= input.now);
            if rollout::up(w) >= least && pods.iter().filter(steady).count() as i64 >= least {
                let judged = |entry: &Entry| {
                    matches!(entry.status, Status::Rolling | Status::Failed) || entry.verdict == Verdict::Failed
                };
                let members = self.members(state, &judged);
                let checked: Vec<Option<(String, bool)>> = members
                    .iter()
                    .map(|(name, member)| {
                        self.verified(pods, name, member, late).map(|verified| (name.clone(), verified))
                    })
                    .collect();
                let Some(checked) = checked.into_iter().collect::<Option<BTreeMap<String, bool>>>() else {
                    return !current.failed;
                };
                let mut reset = "";
                for (name, member) in members {
                    let verified = checked.get(&name).copied().unwrap_or_default();
                    let status = if verified { Status::Current } else { Status::Unverified };
                    let mut entry = Entry { status, verdict: Verdict::Good, ..member.entry };
                    if self.field(member.container, &member.written, &entry) == Field::Reverted {
                        (entry.healed_at, reset) = (input.now, ", another tool put the image field back");
                    }
                    state.containers.insert(name, entry);
                }
                let names = |all: bool| {
                    let chosen = checked.iter().filter(|(_, verified)| all || !**verified);
                    chosen.map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ")
                };
                let (reason, text) = if checked.values().all(|verified| *verified) {
                    (report::UPDATED, names(true))
                } else {
                    (report::UPDATE_UNVERIFIED, format!("no pod reports the new image of: {}{reset}", names(false)))
                };
                state.rollout = None;
                if !checked.is_empty() {
                    self.say(reason, text);
                }
                return false;
            }
        }
        let stuck = rollout::deadline(w);
        if !current.failed && (stuck || late) {
            let away =
                if w.kind == Kind::DaemonSet { ", Kubernetes also waits for pods on nodes that are away" } else { "" };
            let cause = match (stuck, complete) {
                (_, true) => "the new pods do not come up or do not stay up".to_string(),
                (true, false) => "the progress deadline was exceeded".to_string(),
                (false, false) => format!("not finished after {}{away}", clock::span(limit)),
            };
            let text = format!("{cause}{}", self.back(state));
            for entry in state.containers.values_mut().filter(|entry| entry.status == Status::Rolling) {
                (entry.status, entry.verdict) = (Status::Failed, Verdict::Failed);
            }
            let failed_since = if current.failed_since > 0 { current.failed_since } else { current.started };
            state.rollout = Some(Rollout { failed: true, failed_since, ..current.clone() });
            self.say(report::UPDATE_FAILED, text);
            return false;
        }
        !current.failed
    }

    fn back(&self, state: &State) -> String {
        let w = self.input.workload;
        let part = |(name, Member { container, entry, .. }): (&String, &Member)| {
            let other = !entry.previous.is_empty() && entry.previous != entry.applied;
            other.then(|| format!(" {name}={}", reference::pinned(&container.image, &entry.previous)))
        };
        let rolling = self.members(state, &|entry| entry.status == Status::Rolling);
        let parts: String = rolling.iter().filter_map(part).collect();
        let kind = w.kind.name().to_lowercase();
        let more = if w.kind == Kind::StatefulSet { ", then delete the pods that do not come up" } else { "" };
        let command = format!("; to go back: kubectl set image -n {} {kind}/{}{parts}{more}", w.namespace, w.name);
        if parts.is_empty() || command.len() > COMMAND { String::new() } else { command }
    }

    fn first(
        &mut self,
        container: &Container,
        reference: &Reference,
        written: String,
        tag: &str,
        entry: Entry,
    ) -> Option<Entry> {
        let (input, name) = (self.input, container.name.as_str());
        if self.unready(name, &written) {
            return None;
        }
        let new = self.known(reference, tag, name);
        let pods = self.pods()?;
        let new = new?;
        let (shown, short) = if written.is_empty() { (pods, short(container, reference)) } else { (&[][..], false) };
        let (loaded, strange) = (loaded(shown, name), foreign(shown, name, &reference.name()));
        let mut ids = self.ids(&loaded, reference, tag, &new)?.map_err(|class| self.failed(class, name)).ok()?;
        ids.extend(strange.iter().map(|digest| (digest.clone(), digest.clone())));
        let (applied, content, applied_at) = (tag.to_string(), new.clone(), input.now);
        let baseline = Entry { applied, content, applied_at, ..entry.clone() };
        let older = loaded.into_iter().find(|id| !ids.contains_key(id));
        let base = match (&older, written.is_empty()) {
            (Some(_), _) => Vec::new(),
            (None, true) => running(pods, name, &reference.name(), &ids),
            (None, false) => vec![Some(written)],
        };
        let Some(base) = base.into_iter().collect::<Option<BTreeSet<String>>>() else {
            self.code("ImageIDUnknown", name);
            return Some(baseline);
        };
        if self.relevant(&new).is_empty() {
            return self.hold("NoPlatform", name, entry);
        }
        let mut outdated = older.map(|id| (id.clone(), vec![state::image(&id)]));
        let inside = state::digests(&new);
        let other: Vec<&String> = base.iter().filter(|digest| *digest != tag && !inside.contains(digest)).collect();
        let found: Vec<_> = other.into_iter().map(|digest| Some((digest, self.content(reference, digest)?))).collect();
        for (digest, old) in found.into_iter().collect::<Option<Vec<_>>>()? {
            match old {
                Ok(old) if self.same(&old, &new) => {}
                Ok(old) => outdated = Some((digest.clone(), old)),
                Err(Class::NotFound | Class::Unauthorized) if strange.contains(digest) => {
                    self.code("ImageIDUnknown", name);
                }
                Err(Class::NotFound | Class::Unauthorized) if short => {
                    return self.hold("ShortName", name, entry);
                }
                Err(Class::NotFound | Class::Unauthorized) => outdated = Some((digest.clone(), Vec::new())),
                Err(class) => {
                    self.failed(class, name);
                    return None;
                }
            }
        }
        let Some((applied, content)) = outdated else {
            return Some(baseline);
        };
        if self.last(name, &entry.image).is_some_and(|past| past.applied == tag) {
            self.code("StateLost", name);
            return Some(self.undone(container, baseline));
        }
        let (candidate, candidate_content, since) = (tag.to_string(), new, input.now);
        Some(Entry { applied, content, candidate, candidate_content, since, first: since, ..entry })
    }

    fn container(&mut self, container: &'a Container, stored: Option<&Entry>) -> Option<Entry> {
        let (input, now, name) = (self.input, self.input.now, container.name.as_str());
        let Some((reference, written)) = read(container) else {
            return self.hold("InvalidImage", name, Entry::default());
        };
        let image = reference.tagged();
        let recalled = stored.map_or(self.recalled, |entry| entry.image == image && entry.reason == RECALLED);
        let known = stored.filter(|entry| entry.image == image && !entry.applied.is_empty()).cloned();
        if !written.is_empty() && (reference.tag.is_empty() || !self.ours(container, &written, known.as_ref())) {
            return self.hold("DigestPinned", name, known.unwrap_or_default());
        }
        let mut entry = known.unwrap_or(Entry { image, ..Entry::default() });
        let refused = entry.status == Status::Held && entry.reason == ROLLED_BACK;
        if entry.applied.is_empty() || entry.applied == written {
            entry.pin.clone_from(&written);
        }
        entry = self.undone(container, entry);
        let times = [entry.since, entry.first, entry.failed_at, entry.healed_at, entry.repair_failed_at];
        let [since, first, failed_at, healed_at, repair_failed_at] = times.map(|time| time.min(now));
        let field = self.field(container, &written, &entry);
        let works = rollout::complete(input.workload) && rollout::up(input.workload) > 0;
        let verdict = match field {
            Field::Undone => Verdict::Undone,
            Field::Kept if works && entry.verdict == Verdict::Undone => Verdict::Good,
            _ => entry.verdict,
        };
        let mut entry = Entry { since, first, failed_at, healed_at, repair_failed_at, verdict, ..entry };
        if !self.monitor && container.policy == "Never" {
            return self.hold("PullPolicy", name, entry);
        }
        let field = if self.monitor { Field::Kept } else { field };
        if field == Field::Undone {
            self.code(ROLLED_BACK, name);
        }
        if written == entry.pin && now >= entry.applied_at.saturating_add(DAY) {
            entry.healed_at = 0;
        }
        let (reverted, fight) = (field == Field::Reverted, entry.healed_at > 0);
        if reverted && fight && now < entry.healed_at.saturating_add(WEEK) {
            return self.hold("Reverted", name, entry);
        }
        if short(container, &reference) && entry.applied.is_empty() {
            if self.unready(name, "") {
                return None;
            }
            let hub = |(repository, _): (String, String)| repository == reference.name();
            if !images(self.pods()?, name).all(|image| image.is_some_and(hub)) {
                return self.hold("ShortName", name, entry);
            }
        }
        let answered = matches!(input.lookups.digests.get(&reference.tagged()), Some(Ok(_)));
        if !answered
            && input.pods.is_some_and(<[Pod]>::is_empty)
            && let Some(code) = rollout::skip(input.workload)
        {
            self.code(code, "");
            return Some(entry).filter(|entry| !entry.applied.is_empty());
        }
        let Some(tag) = self.tag(&reference, name) else {
            return self.keep(entry);
        };
        let mut fresh = false;
        if entry.applied.is_empty() {
            entry = self.first(container, &reference, written.clone(), &tag, entry)?;
            if entry.applied.is_empty() {
                return Some(entry);
            }
            fresh = !entry.candidate.is_empty();
        } else if tag == entry.applied {
            entry = settle(entry);
        } else if tag != entry.candidate {
            let Some(new) = self.known(&reference, &tag, name) else {
                return self.keep(entry);
            };
            if self.same(&new, &entry.content) {
                entry = settle(Entry { applied: tag, content: new, ..entry });
            } else if !entry.candidate.is_empty() && self.same(&new, &entry.candidate_content) {
                entry = Entry { candidate: tag, candidate_content: new, ..entry };
            } else {
                let waits = matches!(entry.status, Status::Pending | Status::Current);
                let moving = waits && WAITS.contains(&entry.reason.as_str());
                let first = if moving && entry.first > 0 { entry.first } else { now };
                let (candidate, candidate_content, failed_at) = (tag, new, 0);
                entry = Entry { candidate, candidate_content, since: now, first, failed_at, ..entry };
                fresh = true;
            }
        } else if self.same(&entry.candidate_content, &entry.content) {
            entry = settle(Entry { applied: tag, content: entry.candidate_content.clone(), ..entry });
        }
        if reverted && fight && entry.candidate.is_empty() {
            return self.hold("Reverted", name, entry);
        }
        let wanted = self.relevant(&entry.candidate_content);
        let usable = !wanted.is_empty();
        if usable {
            self.pods()?;
        }
        if usable && self.runs(name, &reference, &written, &entry, false) {
            self.code("AlreadyCurrent", name);
            return Some(Entry { pin: written, ..adopt(entry, now, Status::Current) });
        }
        let taken = self.last(name, &entry.image).map_or(recalled, |past| past.same(&entry.candidate, &wanted));
        if usable && (refused && !fresh || !self.monitor && taken) {
            let held = restarts(container);
            if !held || !self.busy {
                self.code(ROLLED_BACK, name);
            }
            if held {
                return Some(Entry { status: Status::Held, reason: ROLLED_BACK.to_string(), ..entry });
            }
            return Some(self.delivered(&Member { container, reference, written, entry }, Status::Current));
        }
        let stranded = self.stranded(name, &reference, &written, &entry);
        if stranded && usable {
            self.stranded.insert(name.to_string());
        }
        if fresh && usable {
            let eligible = if stranded { now } else { self.eligible(&entry) };
            let when = match (self.reserve, self.monitor) {
                (Some(text), _) => text.to_string(),
                (None, true) => "monitor only".to_string(),
                (None, false) => format!("eligible at {}", clock::format(eligible)),
            };
            let (old, new, image) = (entry.applied.clone(), entry.candidate.clone(), entry.image.clone());
            let text = format!("{name}: {image} {old} to {new}, {when}");
            let container = name.to_string();
            self.report(report::UPDATE_AVAILABLE, text, Report { container, image, old, new, ..Report::default() });
        }
        let ripe = usable && now >= self.eligible(&entry).max(retry(&entry));
        let older = self.strayed(container, &reference, &written, &entry);
        let gone = stranded && entry.candidate.is_empty() && field != Field::Undone;
        if reverted && !fight && !ripe || gone || older.is_some() {
            if !self.runs(name, &reference, &written, &entry, true) {
                self.repairs.insert(name.to_string());
                let previous = older.unwrap_or(entry.previous);
                return Some(Entry { status: Status::Pending, reason: REPAIR.to_string(), previous, ..entry });
            }
            self.code("AlreadyCurrent", name);
            let whole = self.pods().is_some_and(|pods| images(pods, name).count() == pods.len());
            let pin = if whole { written } else { entry.pin.clone() };
            entry = Entry { status: Status::Current, pin, ..entry };
        }
        if entry.candidate.is_empty() {
            let (undone, lasting) =
                (field == Field::Undone, matches!(entry.status, Status::Failed | Status::Unverified));
            let reason = if undone { ROLLED_BACK.to_string() } else { String::new() };
            return Some(if lasting && !undone { entry } else { Entry { status: Status::Current, reason, ..entry } });
        }
        if !usable {
            return self.hold("NoPlatform", name, entry);
        }
        if self.monitor {
            return Some(Entry { status: Status::Available, reason: String::new(), ..entry });
        }
        let reason = if entry.failed_at > 0 { RETRY } else { "Cooldown" }.to_string();
        Some(Entry { status: Status::Pending, reason, ..entry })
    }

    fn start(&mut self, state: &mut State) {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let urgent = |name: &String| self.repairs.contains(name) || self.stranded.contains(name);
        let rest = |name: &String, entry: &Entry| {
            if self.repairs.contains(name) { entry.repair_failed_at.saturating_add(DAY) } else { retry(entry) }
        };
        let rested = |name: &String, entry: &Entry| entry.status == Status::Pending && now >= rest(name, entry);
        let ready =
            |(name, entry): &(&String, &Entry)| rested(name, entry) && (urgent(name) || now >= self.eligible(entry));
        let (ripe, others): (Vec<_>, Vec<_>) = state.containers.iter().partition(ready);
        let brought = self.members(state, &|entry| entry.reason == "NoPlatform" || !entry.candidate.is_empty());
        let early = others.iter().any(|(name, _)| brought.get(*name).is_some_and(Member::restarts));
        let cooling = others.iter().any(|(name, entry)| rested(name, entry));
        let hurry = ripe.iter().any(|(name, _)| urgent(name));
        if ripe.is_empty() || cooling && !hurry || early && !(hurry && self.down()) {
            return;
        }
        let since = ripe.iter().map(|(_, entry)| entry.since).min();
        let names: BTreeSet<String> = ripe.into_iter().map(|(name, _)| name.clone()).collect();
        let chosen = |name: &String, _: &Entry| names.contains(name);
        for (name, reference) in self.fixed(state, &BTreeMap::new()) {
            self.blocked |= !names.contains(&name) && self.tag(&reference, &name).is_none();
        }
        let unseen = w.observed < w.generation;
        let waits = self.blocked || unseen || !self.needs.is_empty();
        let free = state.rollout.is_none();
        let gate = rollout::skip(w)
            .or((free && self.busy && !unseen).then_some("NotSettled"))
            .or((free && input.halted).then_some("NamespaceHalted"));
        if gate.is_none() && !waits {
            let Some(pods) = self.pods() else {
                return;
            };
            let unknown =
                |(name, container): (&&str, &&Container)| restarts(container) && !state.containers.contains_key(*name);
            let strange = self.selected.iter().any(unknown) && !self.down();
            if !strange && names.iter().any(|name| placed(pods, name)) {
                self.go(state, chosen, since);
                return;
            }
        }
        if let Some(code) = gate.or((!waits).then_some("NotRunning")) {
            self.code(code, "");
            turn(state, chosen, Status::Pending, code);
        } else if input.capacity || unseen {
            self.ready = since;
        }
    }

    fn go(&mut self, state: &mut State, chosen: impl Fn(&String, &Entry) -> bool, since: Option<u64>) {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let repairs = |name: &String| self.repairs.contains(name);
        if !input.capacity {
            turn(state, chosen, Status::Pending, "RolloutLimit");
            self.ready = since;
            return;
        }
        turn(state, chosen, Status::Pulling, "");
        turn(state, |name, entry| repairs(name) && entry.status == Status::Pulling, Status::Pulling, REPAIR);
        if input.settings.dry_run {
            let mut rolled = Vec::new();
            for (name, entry) in state.containers.iter_mut().filter(|(_, entry)| entry.status == Status::Pulling) {
                rolled.push((name, target(entry).0.clone()));
                let repair_failed_at = if repair(entry) { now } else { 0 };
                *entry = Entry { repair_failed_at, ..adopt(std::mem::take(entry), now, Status::Current) };
            }
            let text = pairs(rolled.iter().map(|(name, digest)| (*name, digest)));
            self.say(report::UPDATING, format!("dry run: {text}"));
        } else {
            let before = state.rollout.take().unwrap_or_default();
            let want = rollout::up(w).max(before.want);
            let rollout = Rollout { started: now, mark: String::new(), want, ..before };
            state.rollout = Some(rollout.clone());
            self.pull(state, &rollout, true);
        }
    }

    fn finish(mut self, mut state: State, stored: &State, kept: bool) -> Output {
        if self.needs.contains(&Need::Pods) {
            return Output { needs: self.needs, state: stored.clone(), ..Output::default() };
        }
        let (input, settings, explicit) = (self.input, self.input.settings, self.explicit);
        let count = |code: &str| input.streaks.get(code).map_or(1, |runs| runs.saturating_add(1));
        let patient = |code: &str| code == "NotSettled" || code.starts_with("CheckFailed:");
        let quiet = |code: &str| {
            matches!(code, "ImageIDUnknown" | "AlreadyCurrent" | "NotRunning")
                || !explicit && matches!(code, "DigestPinned" | "Owned" | "PullPolicy" | "ScaledToZero")
                || patient(code) && count(code) < settings.patience && stored.warn.split(',').all(|known| known != code)
        };
        let codes = std::mem::take(&mut self.codes);
        let (silent, loud): (Vec<_>, Vec<_>) = codes.iter().partition(|(code, _)| quiet(code));
        let warn = loud.iter().map(|(code, _)| code.as_str()).collect::<Vec<_>>().join(",");
        let complete = !kept && self.needs.is_empty();
        let changed = if kept {
            loud.iter().any(|(code, _)| count(code) == 1 && !patient(code))
        } else {
            complete && warn != stored.warn
        };
        if complete {
            state.warn = warn;
        }
        for (list, reason) in [(loud, if changed { report::SKIPPED } else { report::NOTE }), (silent, report::NOTE)] {
            if !list.is_empty() {
                self.say(reason, describe(&list));
            }
        }
        let streaks = codes.keys().map(|code| (code.clone(), count(code))).collect();
        let Run { needs, ready, pulls, roll, reports, .. } = self;
        Output { write: state != *stored, needs, state, ready, pulls, roll, reports, streaks }
    }
}

pub fn evaluate(input: &Input) -> Output {
    let (w, settings) = (input.workload, input.settings);
    let decoded = w.annotations.get(STATE).map(|text| state::decode(text));
    let stored = decoded.clone().and_then(Result::ok).unwrap_or_default();
    if !watched(w, settings.all) {
        return Output { state: stored, ..Output::default() };
    }
    let flag = |key: &str| match w.annotations.get(key).map(String::as_str) {
        None | Some("false") => Some(false),
        Some("true") => Some(true),
        Some(_) => None,
    };
    let within = |text: &String| clock::duration(text).filter(|seconds| *seconds <= LONGEST);
    let cooldown = w.annotations.get(COOLDOWN).map_or(Some(settings.cooldown), within);
    let names: Vec<&str> = match w.annotations.get(CONTAINERS) {
        None => w.containers.iter().map(|container| container.name.as_str()).collect(),
        Some(list) => list.split(',').map(str::trim).collect(),
    };
    let named = |name: &&str| w.containers.iter().find(|container| container.name == *name);
    let keyed = |name: &&str| named(name).map(|container| (container.name.as_str(), container));
    let selected: Option<BTreeMap<&str, &Container>> = names.iter().map(keyed).collect();
    let (enable, only) = (flag(ENABLE), flag(MONITOR_ONLY));
    let invalid = [
        (ENABLE, enable.is_none()),
        (MONITOR_ONLY, only.is_none()),
        (CONTAINERS, selected.is_none()),
        (COOLDOWN, cooldown.is_none()),
    ];
    let explicit = w.annotations.contains_key(ENABLE);
    let asked = settings.monitor_only || only.unwrap_or_default();
    let any = |test: fn(&Container) -> bool| w.containers.iter().any(test);
    let resolver = any(|container| container.dns) && (!input.pull || any(|container| container.policy == "Always"));
    let reserve = (w.kind == Kind::StatefulSet).then_some(STATEFUL).or(resolver.then_some(RESOLVER));
    let reserve = reserve.filter(|_| !asked && !explicit);
    let mut run = Run {
        input,
        explicit,
        monitor: asked || reserve.is_some(),
        reserve,
        cooldown: cooldown.unwrap_or_default(),
        busy: rollout::busy(w),
        broken: false,
        selected: selected.unwrap_or_default(),
        blocked: false,
        recalled: false,
        records: records(w),
        stranded: BTreeSet::new(),
        repairs: BTreeSet::new(),
        needs: Vec::new(),
        ready: None,
        pulls: Vec::new(),
        roll: None,
        reports: Vec::new(),
        codes: BTreeMap::new(),
    };
    if decoded == Some(Err(Invalid::Version)) {
        run.code("StateVersion", "");
        return run.finish(stored.clone(), &stored, true);
    }
    let mut state = stored.clone();
    let refused = w.owned || invalid.iter().any(|(_, wrong)| *wrong);
    run.recall(&mut state);
    let barred = refused || run.monitor || settings.dry_run || rollout::skip(w).is_some();
    let called = |rollout: &&Rollout| rollout.mark.is_empty() && (barred || input.halted && !rollout.failed);
    if let Some(rollout) = state.rollout.clone().as_ref().filter(called) {
        close(w, &mut state, rollout);
    }
    if let Some(current) = state.rollout.clone()
        && run.track(&mut state, &current)
    {
        return run.finish(state, &stored, true);
    }
    for (annotation, _) in invalid.iter().filter(|(_, wrong)| *wrong) {
        run.code("InvalidConfig", annotation);
    }
    let own = [("StateInvalid", decoded == Some(Err(Invalid::Format))), ("Owned", w.owned)];
    let own = own.iter().filter(|(_, applies)| *applies).map(|(code, _)| *code);
    for code in own.chain(input.extra.iter().map(String::as_str)) {
        run.code(code, "");
    }
    run.broken = w.kind != Kind::Deployment && state.rollout.as_ref().is_some_and(|rollout| rollout.failed);
    if !refused {
        let before = std::mem::take(&mut state.containers);
        for (name, container) in run.selected.clone() {
            let entry = run.container(container, before.get(name));
            state.containers.extend(entry.map(|entry| (name.to_string(), entry)));
        }
        run.start(&mut state);
    }
    run.finish(state, &stored, false)
}
