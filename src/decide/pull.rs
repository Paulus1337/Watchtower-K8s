use super::codes::{ALREADY_CURRENT, some};
use super::entries::{adopt, bare, close, former, postpone, repair, target, turn};
use super::members::{read, restarts};
use super::pods::{asked, free, full, own, tried};
use super::{Member, PULLING, Run, STEADY};
use crate::kube::{Container, Pod};
use crate::reference::{self, Reference};
use crate::rollout::{self, Pull, Roll};
use crate::state::{Entry, Rollout, State, Status};
use crate::{PULL, report};
use std::collections::{BTreeMap, BTreeSet};

const GUARDED: usize = 8;
const SHORT: std::ops::Range<usize> = 7..19;

struct Want<'a> {
    name: String,
    container: &'a Container,
    reference: Reference,
    digest: String,
    content: Vec<String>,
}

fn ephemeral(digest: &str) -> String {
    format!("{PULL}{}", digest.get(SHORT).unwrap_or_default())
}

pub(super) fn pairs<'a>(items: impl IntoIterator<Item = (&'a String, &'a String)>) -> String {
    items.into_iter().map(|(name, digest)| format!("{name}={digest}")).collect::<Vec<_>>().join(",")
}

impl<'a> Run<'a> {
    pub(super) fn pull(&mut self, state: &mut State, current: &Rollout, fresh: bool) -> bool {
        let (input, w, now) = (self.input, self.input.workload, self.input.now);
        let (waited, limit) = (now.abs_diff(current.started), input.settings.rollout_timeout.max(PULLING));
        let (late, observed) = (waited > limit, w.observed >= w.generation);
        if observed {
            state.rollout = Some(Rollout { revision: w.history, ..current.clone() });
        }
        if !late && (!observed || self.busy && !current.failed) {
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
            return self.unpulled(state, current, &members, &missing);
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
            let now = self.input.now;
            let repairs = repair(&member.entry);
            let entry = if repairs { adopt(member.entry, now, Status::Current) } else { member.arrived(now) };
            state.containers.insert(name, entry);
        }
        let left = |name: &String, entry: &Entry| entry.status == Status::Pulling && !members.contains_key(name);
        turn(state, left, Status::Pending, "");
        members
    }

    fn needed(&self, state: &State, members: &BTreeMap<String, Member>, down: bool) -> Vec<Want<'a>> {
        let want = |(name, container): (&&str, &&'a Container)| {
            let ((reference, written), none) = (read(container)?, Vec::new());
            let entry = state.containers.get(*name).filter(|entry| entry.image == reference.tagged());
            let (digest, content) = match (members.get(*name), entry) {
                (Some(member), _) => target(&member.entry),
                (None, Some(entry)) if restarts(container) && down && !entry.candidate.is_empty() => target(entry),
                (None, Some(entry)) if restarts(container) && !bare(entry) => (&entry.applied, &entry.content),
                (None, Some(entry)) if written == entry.applied || written == entry.pin => (&written, &entry.content),
                _ => (&written, &none),
            };
            let (name, digest, content) = (name.to_string(), digest.clone(), content.clone());
            reference::is_digest(&digest).then_some(Want { name, container, reference, digest, content })
        };
        self.selected.iter().filter_map(want).collect()
    }

    fn lacks(&self, pod: &Pod, want: &Want) -> bool {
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
            let digest = members.get(*name).map_or(&written, |member| target(&member.entry).0);
            let exact = ours && reference::is_digest(digest);
            exact.then(|| (name.to_string(), Reference { tag: digest.clone(), ..reference }))
        };
        self.selected.iter().filter_map(exact).collect()
    }

    fn missing<'p>(&self, pods: &[&'p Pod], needed: &[Want]) -> Vec<(&'p Pod, Pull)> {
        let image = |want: &Want| (ephemeral(&want.digest), reference::pinned(&want.container.image, &want.digest));
        let mut missing = Vec::new();
        for pod in pods {
            let pulls: BTreeMap<String, String> =
                needed.iter().filter(|want| self.lacks(pod, want)).map(image).collect();
            let open = pulls.into_iter().filter(|(name, _)| asked(pod, name) != Some(true));
            missing.extend(open.map(|(name, image)| (*pod, Pull { pod: pod.name.clone(), name, image })));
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

    fn unpulled(
        &mut self,
        state: &mut State,
        current: &Rollout,
        members: &BTreeMap<String, Member>,
        missing: &[(&Pod, Pull)],
    ) -> bool {
        let followed = self.input.since <= current.started;
        let hit = |(pod, pull): &&(&Pod, Pull)| followed && tried(pod, &pull.name);
        let hits: Vec<_> = missing.iter().filter(hit).collect();
        let failed: BTreeSet<&String> = hits.iter().map(|(_, pull)| &pull.name).collect();
        let targets: BTreeSet<String> = members.values().map(|member| ephemeral(target(&member.entry).0)).collect();
        let other = failed.iter().any(|name| !targets.contains(*name));
        let again = postpone(state, self.input.now, |entry| other || failed.contains(&ephemeral(target(entry).0)));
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
                Some(tag) if tag == entry.applied => moved |= down && !entry.candidate.is_empty(),
                Some(tag) if tag == entry.candidate => moved |= !down,
                Some(tag) if self.known(&member.reference, &tag, name).is_some() => moved = true,
                _ => unsure = true,
            }
        }
        if moved {
            close(self.input.workload, state, current);
            return false;
        }
        if !unsure && self.out.needs.is_empty() {
            self.roll(state, current, members);
        }
        true
    }

    fn roll(&mut self, state: &mut State, current: &Rollout, members: BTreeMap<String, Member>) {
        let (w, now) = (self.input.workload, self.input.now);
        let (mut images, mut roll) = (self.records.clone(), Roll { mark: rollout::mark(w, now), ..Roll::default() });
        for (name, member) in members {
            let digest = target(&member.entry).0.clone();
            let pinned = (name.clone(), reference::pinned(&member.container.image, &digest));
            let entry = self.delivered(member, Status::Rolling);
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
        self.out.roll = Some(roll);
    }
}
