use super::codes::{ALREADY_CURRENT, some};
use super::entries::{adopt, bare, close, former, postpone, repair, target, turn, unserved};
use super::members::{cached, read, restarts};
use super::pods::{asked, free, full, own, tried};
use super::stage::{Phase, Want, ephemeral};
use super::{Member, PULLING, Run, STEADY};
use crate::kube::{Container, Pod};
use crate::reference::{self, Reference};
use crate::report;
use crate::rollout::{self, Pull, Roll};
use crate::state::{Entry, Rollout, State, Status};
use std::collections::{BTreeMap, BTreeSet};

const GUARDED: usize = 8;

pub(super) fn ongoing(pods: &str) -> String {
    format!(
        "the pull of the tag in {pods} is not done and goes on, it brings what the tag names then: delete those pods \
         to end it, nothing was restarted"
    )
}

pub(super) fn pairs<'a>(items: impl IntoIterator<Item = (&'a String, &'a String)>) -> String {
    items.into_iter().map(|(name, digest)| format!("{name}={digest}")).collect::<Vec<_>>().join(",")
}

impl<'a> Run<'a> {
    pub(super) fn pull(&mut self, state: &mut State, current: &Rollout, fresh: bool) -> bool {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let (waited, limit) = (now.abs_diff(current.started), self.patience(state));
        let (late, observed) = (waited > limit, w.observed >= w.generation);
        if observed {
            state.rollout = Some(Rollout { revision: w.history, ..current.clone() });
        }
        let stalled = !observed || self.busy && !current.failed;
        if !late && stalled {
            return true;
        }
        let Some(pods) = self.pods() else {
            return true;
        };
        let members = self.waiting(state);
        if members.is_empty() {
            state.rollout = former(w, current);
            return false;
        }
        if members.values().any(|member| !member.container.always()) {
            return self.staged(state, current, members, &Phase { fresh, late, stalled, waited, limit });
        }
        let (ready, down) = (pods.iter().any(|pod| pod.ready), self.down());
        let needed = self.needed(state, &members, down);
        let mut guarded: Vec<&Pod> = pods.iter().filter(|pod| pod.ready || down).collect();
        if guarded.iter().any(|pod| !pod.unscheduled) {
            guarded.retain(|pod| !pod.unscheduled);
        }
        guarded.sort_by_key(|pod| &pod.name);
        guarded.truncate(GUARDED);
        let missing = self.missing(&guarded, &needed);
        if late {
            return self.unpulled(state, current, &members, &missing, None);
        }
        let early = |member: &Member| !repair(&member.entry) && now < self.eligible(&member.entry);
        if !fresh && ready && members.values().any(early) {
            close(w, state, current);
            return false;
        }
        let vain = || missing.iter().all(|(pod, pull)| pod.blind && tried(pod, &pull.name));
        let there = || guarded.iter().any(|pod| missing.iter().all(|(other, _)| other.name != pod.name));
        let enough = if self.dns { down && there() } else { down || vain() };
        let seen = now.saturating_sub(current.started.max(input.since));
        if !input.pull || missing.is_empty() || enough && waited >= limit / 2 && seen >= PULLING / 2 {
            if fresh || input.pull && !ready && !down {
                return true;
            }
            return self.confirm(state, current, members, down);
        }
        self.ask(guarded, &needed, &missing);
        true
    }

    fn waiting(&mut self, state: &mut State) -> BTreeMap<String, Member<'a>> {
        let pulling = self.members(state, &|entry| entry.status == Status::Pulling);
        let (running, members): (BTreeMap<_, _>, BTreeMap<_, _>) = pulling
            .into_iter()
            .partition(|(_, member)| if repair(&member.entry) { self.kept(member) } else { self.runs(member) });
        for (name, member) in running {
            self.code(ALREADY_CURRENT, &name);
            let (now, pin) = (self.input.now, member.written.clone());
            let repairs = repair(&member.entry);
            let entry = if repairs { adopt(member.entry, now, Status::Current) } else { member.arrived(now) };
            state.containers.insert(name, Entry { pin, ..entry });
        }
        let left = |name: &String, entry: &Entry| entry.status == Status::Pulling && !members.contains_key(name);
        turn(state, left, Status::Pending, "");
        members
    }

    pub(super) fn needed(&self, state: &State, members: &BTreeMap<String, Member>, down: bool) -> Vec<Want<'a>> {
        let want = |(name, container): (&&str, &&'a Container)| {
            let ((reference, written), none) = (read(container)?, Vec::new());
            let entry = state.containers.get(*name).filter(|entry| entry.image == reference.tagged());
            let asks = container.always() && written.is_empty();
            let (digest, content) = match (members.get(*name), entry) {
                (Some(member), _) => target(&member.entry),
                (None, Some(entry)) if asks && down && !entry.candidate.is_empty() => target(entry),
                (None, Some(entry)) if asks && !bare(entry) => (&entry.applied, &entry.content),
                (None, Some(entry)) if written == entry.applied || written == entry.pin => (&written, &entry.content),
                _ => (&written, &none),
            };
            let (tag, name) = (members.contains_key(*name) && !container.always(), name.to_string());
            let (digest, content) = (digest.clone(), content.clone());
            reference::is_digest(&digest).then_some(Want { name, container, reference, digest, content, tag })
        };
        self.selected.iter().filter_map(want).collect()
    }

    pub(super) fn lacks(&self, pod: &Pod, want: &Want) -> bool {
        let wanted = self.relevant(&want.content);
        let there = |found: &String| *found == want.digest || wanted.contains(found);
        !own(std::slice::from_ref(pod), &want.name, &want.reference.name()).iter().any(there)
    }

    pub(super) fn down(&mut self) -> bool {
        let now = self.input.now;
        let long = |(ready, changed): (bool, u64)| !ready && now >= changed.saturating_add(STEADY);
        let last = |pods: &[Pod]| pods.iter().map(|pod| (pod.ready, pod.changed)).max();
        rollout::up(self.input.workload) == 0 && self.pods().and_then(last).is_some_and(long)
    }

    pub(super) fn fixed(&self, state: &State, members: &BTreeMap<String, Member>) -> Vec<(String, Reference)> {
        let exact = |(name, container): (&&str, &&Container)| {
            let (reference, written) = read(container)?;
            let fixed = container.always() && !written.is_empty();
            let ours = fixed && self.ours(container, &written, state.containers.get(*name));
            let exact = ours && !members.contains_key(*name) && reference::is_digest(&written);
            exact.then(|| (name.to_string(), Reference { tag: written, ..reference }))
        };
        self.selected.iter().filter_map(exact).collect()
    }

    fn missing<'p>(&self, pods: &[&'p Pod], needed: &[Want]) -> Vec<(&'p Pod, Pull)> {
        let image = |want: &Want| {
            let image = reference::pinned(&want.container.image, &want.digest);
            (ephemeral(&want.digest), (image, want.digest.clone()))
        };
        let mut missing = Vec::new();
        for pod in pods {
            let pulls: BTreeMap<String, (String, String)> =
                needed.iter().filter(|want| self.lacks(pod, want)).map(image).collect();
            let open = pulls.into_iter().filter(|(name, _)| asked(pod, name) != Some(true));
            let pull = |(name, (image, digest))| Pull { pod: pod.name.clone(), name, image, digest };
            missing.extend(open.map(|found| (*pod, pull(found))));
        }
        missing
    }

    fn ask(&mut self, pods: Vec<&Pod>, needed: &[Want], missing: &[(&Pod, Pull)]) {
        for pod in pods {
            let new = missing.iter().filter(|(_, pull)| pull.pod == pod.name && asked(pod, &pull.name).is_none());
            self.out.pulls.extend(new.take(free(pod)).map(|(_, pull)| pull.clone()));
        }
        if !self.out.pulls.is_empty() {
            let open = |want: &&Want| missing.iter().any(|(_, pull)| pull.name == ephemeral(&want.digest));
            let digests = pairs(needed.iter().filter(open).map(|want| (&want.name, &want.digest)));
            self.say(report::NOTE, format!("pulling {digests} before anything is restarted"));
        }
    }

    pub(super) fn unpulled(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: &BTreeMap<String, Member>,
        missing: &[(&Pod, Pull)],
        tags: Option<&str>,
    ) -> bool {
        let followed = tags.is_some() || self.input.since <= current.started;
        let hit = |(pod, pull): &&(&Pod, Pull)| followed && tried(pod, &pull.name);
        let hits: Vec<_> = missing.iter().filter(hit).collect();
        let failed: BTreeSet<&String> = hits.iter().map(|(_, pull)| &pull.name).collect();
        let targets: BTreeSet<String> = members.values().map(|member| ephemeral(target(&member.entry).0)).collect();
        let other = tags.is_some() || failed.iter().any(|name| !targets.contains(*name));
        let again = postpone(state, self.input.now, |entry| other || failed.contains(&ephemeral(target(entry).0)));
        state.rollout = former(self.input.workload, current);
        let pods = some(hits.iter().map(|(_, pull)| &pull.pod).collect::<BTreeSet<_>>().into_iter());
        let text = match tags {
            None if hits.is_empty() => return false,
            Some(text) if hits.is_empty() => text.to_string(),
            _ if hits.iter().any(|(pod, pull)| full(pod, &pull.name)) => format!(
                "the image could not be pulled for {pods}, nothing was restarted, a pod that holds 3 unfinished pulls \
                 takes no more: delete it to try again"
            ),
            Some(_) => ongoing(&pods),
            None => format!("the image could not be pulled for {pods}, nothing was restarted"),
        };
        self.say(if again { report::NOTE } else { report::UPDATE_FAILED }, text);
        true
    }

    pub(super) fn confirm(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: BTreeMap<String, Member<'a>>,
        down: bool,
    ) -> bool {
        match self.clear(state, &members, down) {
            Some(true) => self.roll(state, current, members),
            Some(false) => {
                close(self.input.workload, state, current);
                return false;
            }
            None => {}
        }
        true
    }

    pub(super) fn clear(&mut self, state: &State, members: &BTreeMap<String, Member<'a>>, down: bool) -> Option<bool> {
        let beside = |entry: &Entry| entry.status != Status::Pulling && !entry.applied.is_empty() && !unserved(entry);
        let others = self.members(state, &beside);
        let new = |container: &&Container| {
            let image = read(container).map(|(reference, _)| reference.tagged());
            let other = state.containers.get(&container.name).map(|entry| Some(&entry.image) != image.as_ref());
            restarts(container) && other.unwrap_or(container.always())
        };
        let (mut moved, mut unsure) = (!down && self.selected.values().any(new), false);
        for (name, reference) in self.fixed(state, members) {
            unsure |= self.tag(&reference, &name).is_none();
        }
        let asked = |(_, member): &(&String, &Member)| member.restarts() || member.entry.status == Status::Pulling;
        for (name, member) in members.iter().chain(&others).filter(asked) {
            let entry = &member.entry;
            let lax = beside(entry) && cached(member.container);
            match self.tag(&member.reference, name) {
                Some(tag) if entry.status == Status::Pulling => moved |= tag != *target(entry).0,
                Some(tag) if tag == entry.applied => moved |= down && !entry.candidate.is_empty(),
                Some(tag) if tag == entry.candidate => moved |= !down,
                Some(tag) if self.known(&member.reference, &tag, name).is_some() => moved = true,
                Some(tag) if lax && matches!(self.answered(&member.reference, &tag), Some(Err(_))) => {}
                None if lax && self.refused(&member.reference) => {}
                _ => unsure = true,
            }
        }
        if moved {
            return Some(false);
        }
        (!unsure && self.out.needs.is_empty()).then_some(true)
    }

    pub(super) fn roll(&mut self, state: &mut State, current: &Rollout, members: BTreeMap<String, Member>) {
        let (w, now) = (self.input.workload, self.input.now);
        let mending = members.values().all(|member| repair(&member.entry));
        let mut roll = Roll { mark: rollout::mark(w, now), ..Roll::default() };
        for (name, member) in members {
            let digest = target(&member.entry).0.clone();
            let plain = (name.clone(), reference::plain(&member.container.image).to_string());
            roll.pins.extend((!member.written.is_empty()).then_some(plain));
            let entry = self.delivered(member, Status::Rolling);
            roll.rolled.push((name.clone(), digest));
            state.containers.insert(name, entry);
        }
        let (mark, want) = (roll.mark.clone(), if current.failed { current.want } else { rollout::up(w) });
        let failed_since = current.failed_since;
        state.rollout = Some(Rollout { started: now, mark, failed_since, want, ..Rollout::default() });
        let text = pairs(roll.rolled.iter().map(|(name, digest)| (name, digest)));
        self.say(report::UPDATING, if mending { format!("repair: {text}") } else { text });
        self.out.roll = Some(roll);
    }
}
