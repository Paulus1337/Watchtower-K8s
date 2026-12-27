use super::answers::Like;
use super::codes::{NODE_TAG, some};
use super::entries::{close, former, repair};
use super::pods::{asked, free};
use super::pull::ongoing;
use super::{Member, PULLING, Run};
use crate::kube::{Container, Pod};
use crate::reference::{self, Reference};
use crate::registry::sha256;
use crate::rollout::{self, Pull};
use crate::state::{Entry, Rollout, State, Status};
use crate::{PULL, report};
use std::collections::{BTreeMap, BTreeSet};

const SHORT: std::ops::Range<usize> = 7..19;
const ASKED: usize = 24;
const UNTAGGED: &str = "the nodes did not pull the tag in time, nothing was restarted";
const UNANSWERED: &str = "the registry did not answer in time, nothing was restarted";
const UNREADY: &str = "no pod was ready in time, nothing was restarted";
pub(super) const CONTAINERD: &str = "containerd";

pub(super) struct Want<'a> {
    pub(super) name: String,
    pub(super) container: &'a Container,
    pub(super) reference: Reference,
    pub(super) digest: String,
    pub(super) content: Vec<String>,
    pub(super) tag: bool,
}

pub(super) struct Phase {
    pub(super) fresh: bool,
    pub(super) late: bool,
    pub(super) stalled: bool,
    pub(super) waited: u64,
    pub(super) limit: u64,
}

pub(super) struct Spot<'p> {
    pub(super) pods: Vec<&'p Pod>,
}

struct Stage<'s, 'p> {
    plan: Plan<'p>,
    needed: &'s [Want<'s>],
    over: bool,
    waits: bool,
    down: bool,
}

#[derive(Default)]
struct Plan<'p> {
    lacking: Vec<(&'p Pod, Pull)>,
    tagging: Vec<(&'p Pod, Pull)>,
    strange: Vec<(String, String)>,
    unsure: bool,
    unread: bool,
}

pub(super) fn ephemeral(digest: &str) -> String {
    format!("{PULL}{}", digest.get(SHORT).unwrap_or_default())
}

fn tagging(want: &Want, started: u64) -> String {
    ephemeral(&sha256(format!("{} {} {started}", want.reference.tagged(), want.digest)))
}

pub(super) fn nodes<'p, T>(items: impl Iterator<Item = T>, pod: impl Fn(&T) -> &'p Pod) -> Vec<Vec<T>> {
    let mut nodes: BTreeMap<&str, Vec<T>> = BTreeMap::new();
    for item in items.filter(|item| !pod(item).unscheduled) {
        nodes.entry(pod(&item).node.as_str()).or_default().push(item);
    }
    let mut nodes: Vec<Vec<T>> = nodes.into_values().collect();
    for node in &mut nodes {
        node.sort_by_key(|item| (!pod(item).ready, &pod(item).name));
    }
    nodes
}

pub(super) fn spots(pods: &[Pod]) -> Vec<Spot<'_>> {
    nodes(pods.iter(), |pod| *pod).into_iter().map(|pods| Spot { pods }).collect()
}

fn idle(spot: &Spot) -> bool {
    let mut asked = spot.pods.iter().filter(|pod| !pod.pulls.is_empty()).peekable();
    spot.pods.iter().all(|pod| !pod.ready) || asked.peek().is_some() && asked.all(|pod| pod.blind)
}

fn containerd(spot: &Spot) -> bool {
    let mut known = spot.pods.iter().map(|pod| pod.runtime.as_str()).filter(|runtime| !runtime.is_empty());
    known.next() == Some(CONTAINERD)
}

pub(super) fn fetched(spot: &Spot, name: &str, repository: &str) -> Option<String> {
    let ids = spot.pods.iter().flat_map(|pod| &pod.pulled).filter(|(pull, _)| pull == name);
    let mut own = ids.filter_map(|(_, id)| reference::image_id(id)).filter(|(found, _)| found == repository);
    own.next().map(|(_, digest)| digest)
}

fn carrier<'p>(spot: &Spot<'p>, name: &str) -> Option<&'p Pod> {
    let waiting = spot.pods.iter().find(|pod| asked(pod, name).is_some());
    let roomy = spot.pods.iter().find(|pod| free(pod) > 0);
    waiting.or(roomy).or(spot.pods.first()).copied()
}

impl<'a> Run<'a> {
    pub(super) fn patience(&self, state: &State) -> u64 {
        let w = self.input.workload;
        let slow = |name: &String| w.containers.iter().any(|part| part.name == *name && !part.always());
        let pulling = |(name, entry): (&String, &Entry)| entry.status == Status::Pulling && slow(name);
        let limit = self.input.settings.rollout_timeout.max(PULLING);
        if state.containers.iter().any(pulling) { rollout::limit(w, limit) } else { limit }
    }

    pub(super) fn staged(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: BTreeMap<String, Member<'a>>,
        phase: &Phase,
    ) -> bool {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let pods = input.pods.unwrap_or_default();
        let (ready, down) = (pods.iter().any(|pod| pod.ready), self.down());
        let early = |member: &Member| !repair(&member.entry) && now < self.eligible(&member.entry);
        let unseen = phase.late && input.since > current.started;
        if unseen || !phase.fresh && ready && members.values().any(early) {
            close(w, state, current);
            return false;
        }
        if !self.served() {
            return self.helpless(state, current, members, phase.fresh, down);
        }
        if phase.late && phase.stalled {
            return self.unpulled(state, current, &members, &[], None);
        }
        let needed = self.needed(state, &members, down);
        let all = spots(pods);
        let whole: Vec<bool> = all.iter().map(|spot| needed.iter().all(|want| self.has(spot, want))).collect();
        let seen = now.saturating_sub(current.started.max(input.since));
        let half = phase.waited >= phase.limit / 2 && seen >= PULLING / 2;
        let spared = |spot: &Spot| if self.dns { down && whole.contains(&true) } else { idle(spot) };
        let mending = members.values().all(|member| repair(&member.entry));
        let left = |spot: &Spot| !mending && (phase.late || half && spared(spot));
        let counts = |(spot, whole): &(&Spot, &bool)| **whole || !left(spot);
        let counted: Vec<&Spot> = all.iter().zip(&whole).filter(counts).map(|(spot, _)| spot).collect();
        let news = |pod: &&Pod| needed.iter().any(|want| members.contains_key(&want.name) && self.lacks(pod, want));
        let vain = counted.len() < all.len() && !counted.iter().any(|spot| spot.pods.iter().any(news));
        if counted.is_empty() || vain || mending && phase.late && whole.contains(&false) {
            let every: Vec<&Spot> = all.iter().collect();
            let lacking = self.plan(&every, &needed, &members, current.started).lacking;
            return !phase.late || self.unpulled(state, current, &members, &lacking, None);
        }
        let plan = self.plan(&counted, &needed, &members, current.started);
        let (over, waits) = (phase.waited > phase.limit.saturating_mul(2), phase.fresh || !ready && !down);
        self.advance(state, current, members, &Stage { plan, needed: &needed, over, waits, down })
    }

    fn helpless(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: BTreeMap<String, Member<'a>>,
        fresh: bool,
        down: bool,
    ) -> bool {
        let cached = members.values().filter(|member| !member.container.always());
        let stranded: Vec<bool> = cached.map(|member| self.stranded(member)).collect();
        if stranded.contains(&false) {
            close(self.input.workload, state, current);
            return false;
        }
        fresh || self.confirm(state, current, members, down)
    }

    fn unfinished(&mut self, state: &State, pairs: &[(&Pod, Pull)]) {
        let open = pairs.iter().filter(|(pod, pull)| asked(pod, &pull.name) == Some(false));
        let pods: BTreeSet<&String> = open.map(|(pod, _)| &pod.name).collect();
        if !pods.is_empty() {
            let pulling = |entry: &&Entry| entry.status == Status::Pulling;
            let tried = state.containers.values().filter(pulling).all(|entry| entry.failed_at > 0);
            let reason = if tried || self.told.contains(NODE_TAG) { report::NOTE } else { report::UPDATE_FAILED };
            self.say(reason, ongoing(&some(pods.into_iter())));
        }
    }

    fn advance(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: BTreeMap<String, Member<'a>>,
        stage: &Stage,
    ) -> bool {
        let (w, Stage { plan, needed, over, waits, down }) = (self.input.workload, stage);
        if !plan.lacking.is_empty() {
            self.request(&plan.lacking, needed, false);
            return true;
        }
        let asked = plan.unsure || !plan.tagging.is_empty();
        let (odd, open, late) =
            (!plan.strange.is_empty(), asked || plan.unread, if asked { UNTAGGED } else { UNANSWERED });
        match self.clear(state, &members, *down) {
            Some(false) => {
                self.unfinished(state, &plan.tagging);
                close(w, state, current);
                false
            }
            Some(true) if odd => {
                self.unfinished(state, &plan.tagging);
                self.strange(state, current, &plan.strange)
            }
            None if *over => self.unpulled(state, current, &members, &plan.tagging, Some(UNANSWERED)),
            Some(true) if *over && open => self.unpulled(state, current, &members, &plan.tagging, Some(late)),
            Some(true) if *over && *waits => self.unpulled(state, current, &members, &[], Some(UNREADY)),
            Some(true) if open => {
                self.request(&plan.tagging, needed, true);
                true
            }
            Some(true) if !*waits => {
                self.roll(state, current, members);
                true
            }
            _ => true,
        }
    }

    fn has(&self, spot: &Spot, want: &Want) -> bool {
        let name = ephemeral(&want.digest);
        spot.pods.iter().any(|pod| !self.lacks(pod, want) || asked(pod, &name) == Some(true))
    }

    fn plan<'p>(
        &mut self,
        spots: &[&Spot<'p>],
        needed: &[Want],
        members: &BTreeMap<String, Member>,
        started: u64,
    ) -> Plan<'p> {
        let mut plan = Plan::default();
        let pairs = |tags: bool| {
            let wanted = move |want: &&Want| !tags || want.tag;
            spots.iter().flat_map(move |spot| needed.iter().filter(wanted).map(move |want| (*spot, want)))
        };
        for (spot, want) in pairs(false) {
            let name = ephemeral(&want.digest);
            let (image, digest) = (reference::pinned(&want.container.image, &want.digest), want.digest.clone());
            let pod = carrier(spot, &name).filter(|_| !self.has(spot, want));
            plan.lacking.extend(pod.map(|pod| (pod, Pull { pod: pod.name.clone(), name, image, digest })));
        }
        if !plan.lacking.is_empty() {
            return plan;
        }
        for (spot, want) in pairs(true) {
            let (name, repository) = (tagging(want, started), want.reference.name());
            if let Some(pod) = spot.pods.iter().find(|pod| asked(pod, &name) == Some(true)) {
                let twin = fetched(spot, &ephemeral(&want.digest), &repository);
                let seen = fetched(spot, &name, &repository).filter(|digest| Some(digest) != twin.as_ref());
                let entry = members.get(&want.name).map(|member| &member.entry);
                let shown = seen.map_or(Some(None), |digest| self.shown(digest, want, entry));
                plan.unread |= shown.is_none();
                plan.strange.extend(shown.flatten().map(|digest| (pod.name.clone(), digest)));
            } else if let Some(pod) = carrier(spot, &name).filter(|_| containerd(spot)) {
                let image = reference::plain(&want.container.image).to_string();
                plan.tagging.push((pod, Pull { pod: pod.name.clone(), name, image, digest: String::new() }));
            } else {
                plan.unsure = true;
            }
        }
        plan
    }

    fn shown(&mut self, digest: String, want: &Want, entry: Option<&Entry>) -> Option<Option<String>> {
        let wanted = self.relevant(&want.content);
        if digest == want.digest || wanted.contains(&digest) {
            return Some(None);
        }
        let old = entry.map(|entry| self.relevant(&entry.content)).unwrap_or_default();
        let known = entry.is_some_and(|entry| digest == entry.applied) || old.contains(&digest);
        if known && old.iter().any(|part| wanted.contains(part)) {
            return Some(None);
        }
        match self.akin(&want.reference, &digest, &want.content, true)? {
            Like::Same => Some(None),
            Like::Other | Like::Unknown => Some(Some(digest)),
            Like::Unread => None,
        }
    }

    fn strange(&mut self, state: &mut State, current: &Rollout, found: &[(String, String)]) -> bool {
        let (now, w) = (self.input.now, self.input.workload);
        let cached = |name: &String| w.containers.iter().any(|part| part.name == *name && !part.always());
        let (mut again, told) = (true, self.told.contains(NODE_TAG));
        for (name, entry) in state.containers.iter_mut().filter(|(_, entry)| entry.status == Status::Pulling) {
            let (reason, pin, held) = (String::new(), String::new(), NODE_TAG.to_string());
            again &= !repair(entry) && (!cached(name) || told);
            *entry = match (repair(entry), cached(name)) {
                (true, _) => Entry { status: Status::Unverified, reason, pin, healed_at: now, ..entry.clone() },
                (false, true) => Entry { status: Status::Held, reason: held, failed_at: now, ..entry.clone() },
                (false, false) => Entry { status: Status::Pending, reason, ..entry.clone() },
            };
        }
        state.rollout = former(self.input.workload, current);
        let pods: BTreeSet<&String> = found.iter().map(|(pod, _)| pod).collect();
        let digest = found.first().map(|(_, digest)| digest.as_str()).unwrap_or_default();
        let pods = some(pods.into_iter());
        let text = format!(
            "the node of {pods} got {digest} for the tag, not the image that the registry names, nothing was restarted"
        );
        self.say(if again { report::NOTE } else { report::UPDATE_FAILED }, text);
        true
    }

    fn request(&mut self, pairs: &[(&Pod, Pull)], needed: &[Want], tags: bool) {
        let mut room: BTreeMap<&str, usize> = BTreeMap::new();
        for (pod, pull) in pairs.iter().filter(|(pod, pull)| asked(pod, &pull.name).is_none()) {
            let sent = self.out.pulls.iter().any(|other| other.pod == pull.pod && other.name == pull.name);
            let left = room.entry(pod.name.as_str()).or_insert_with(|| free(pod));
            if !sent && *left > 0 && self.out.pulls.len() < ASKED {
                *left -= 1;
                self.out.pulls.push(pull.clone());
            }
        }
        if !self.out.pulls.is_empty() {
            let asked = needed.iter().filter(|want| !tags || want.tag);
            let digests = super::pull::pairs(asked.map(|want| (&want.name, &want.digest)));
            let what = if tags { "pulling the tag of" } else { "pulling" };
            self.say(report::NOTE, format!("{what} {digests} before anything is restarted"));
        }
    }
}
