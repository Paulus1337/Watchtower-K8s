use super::answers::Like;
use super::codes::{RECALLED, SUPERSEDED, some};
use super::entries::{at, close, repair, turn};
use super::pods::own;
use super::{LOOKUPS, Member, PULLING, Run, STEADY};
use crate::kube::{Kind, Pod};
use crate::reference;
use crate::state::{Entry, Rollout, State, Status, Verdict};
use crate::{RESTARTED_AT, STATE, clock, report, rollout};
use std::collections::BTreeSet;

const BACK: usize = 900;
const STUCK: &str = ", then delete the pods that do not come up";
const STRAYS: &str = "these pods started another image than the one that was rolled, their node had it under the tag: ";
const UNSEEN: &str = "no pod reports the new image of: ";
const VAGUE: &str = "not every pod could be compared with the new image of: ";

impl Run<'_> {
    pub(super) fn recall(&mut self, state: &mut State) {
        let Some(rollout) = state.rollout.clone().filter(Rollout::pulling) else {
            return;
        };
        let selected = &self.selected;
        state.containers.retain(|name, _| selected.is_empty() || selected.contains_key(name.as_str()));
        let never = |name: &String| selected.get(name.as_str()).is_none_or(|container| container.never());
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
                let back = self.withdrawn(member);
                state.containers.insert(name, back);
            }
            turn(state, at(Status::Pulling), Status::Pending, "");
            turn(state, |_, _| steps > 2, Status::Current, RECALLED);
            (self.recalled, state.rollout) = (steps > 2, None);
        }
    }

    pub(super) fn abandon(&self, state: &mut State, refused: bool) {
        let (input, w) = (self.input, self.input.workload);
        let barred = refused || self.monitor || input.settings.dry_run || rollout::skip(w).is_some();
        let called = |rollout: &Rollout| rollout.pulling() && (barred || input.halted && !rollout.failed);
        if let Some(rollout) = state.rollout.clone().filter(called) {
            close(w, state, &rollout);
        }
    }

    pub(super) fn track(&mut self, state: &mut State, current: &Rollout) -> bool {
        let (input, w) = (self.input, self.input.workload);
        if current.pulling() {
            let failed = |rollout: &Rollout| !rollout.pulling();
            return self.pull(state, current, false)
                || state.rollout.clone().filter(failed).is_some_and(|former| self.track(state, &former));
        }
        if w.template.get(RESTARTED_AT) != Some(&current.mark) {
            self.forget(state, SUPERSEDED);
            if !current.failed {
                let text = format!("{SUPERSEDED}: the restart mark of the pod template was changed");
                self.say(report::UPDATE_FAILED, text);
            }
            return false;
        }
        if rollout::wanted(w) <= 0 {
            if !current.failed {
                self.forget(state, "");
                let text = "the app was scaled to 0 before the new pods were checked";
                self.say(report::UPDATE_UNVERIFIED, text.to_string());
            }
            return false;
        }
        let limit = rollout::limit(w, input.settings.rollout_timeout);
        let late = input.now.abs_diff(current.started.max(input.since)) > limit;
        let complete = rollout::complete(w);
        if complete {
            let Some(pods) = self.pods() else {
                return true;
            };
            if self.steady(pods, rollout::least(w, current.want)) {
                return self.judge(state, current, pods, late);
            }
        }
        let booting = input.since > current.started && input.now < input.since.saturating_add(PULLING);
        let stuck = rollout::deadline(w) && !booting;
        if current.failed || !stuck && !late {
            return !current.failed;
        }
        let away =
            if w.kind == Kind::DaemonSet { ", Kubernetes also waits for pods on nodes that are away" } else { "" };
        let cause = match (stuck, complete) {
            (_, true) => "the new pods do not come up or do not stay up".to_string(),
            (true, false) => "the progress deadline was exceeded".to_string(),
            (false, false) => format!("not finished after {}{away}", clock::span(limit)),
        };
        self.lose(state, current, &cause);
        false
    }

    fn forget(&self, state: &mut State, reason: &str) {
        for entry in state.containers.values_mut().filter(|entry| entry.status == Status::Rolling) {
            entry.verdict = if reason == SUPERSEDED { Verdict::Undone } else { entry.verdict };
        }
        turn(state, at(Status::Rolling), Status::Unverified, reason);
        state.rollout = None;
    }

    fn steady(&self, pods: &[Pod], least: i64) -> bool {
        let long = |since: u64| since.saturating_add(STEADY) <= self.input.now;
        let steady = |pod: &&Pod| pod.ready && pod.since.is_some_and(long);
        rollout::up(self.input.workload) >= least && pods.iter().filter(steady).count() as i64 >= least
    }

    fn judge(&mut self, state: &mut State, current: &Rollout, pods: &[Pod], late: bool) -> bool {
        let judged = |entry: &Entry| {
            matches!(entry.status, Status::Rolling | Status::Failed) || entry.verdict == Verdict::Failed
        };
        let members = self.members(state, &judged);
        let back = self.back(state, "", members.keys().map(|name| name.len() + 2).sum());
        let checked = members.iter().map(|(name, member)| self.verified(pods, name, member, late));
        let checked: Vec<Option<bool>> = checked.collect();
        let Some(checked) = checked.into_iter().collect::<Option<Vec<bool>>>() else {
            return !current.failed;
        };
        state.rollout = None;
        let (mut names, mut strays) = (Vec::new(), BTreeSet::new());
        let (mut unseen, mut vague) = (Vec::new(), Vec::new());
        for ((name, member), verified) in members.into_iter().zip(checked) {
            let cached = !verified && !member.container.always();
            let (astray, fine) = if cached { self.astray(pods, &name, &member) } else { (Vec::new(), verified) };
            let verdict = if fine { Verdict::Good } else { member.entry.verdict };
            let status = if verified { Status::Current } else { Status::Unverified };
            let open = (!verified && astray.is_empty()).then(|| name.clone());
            if fine {
                vague.extend(open)
            } else {
                unseen.extend(open)
            }
            strays.extend(astray);
            names.push(name.clone());
            state.containers.insert(name, Entry { status, verdict, ..member.entry });
        }
        let lists = [(STRAYS, some(strays.iter())), (UNSEEN, unseen.join(", ")), (VAGUE, vague.join(", "))];
        let doubts: Vec<_> = lists.into_iter().filter(|(_, list)| !list.is_empty()).collect();
        for (text, list) in &doubts {
            self.say(report::UPDATE_UNVERIFIED, format!("{text}{list}"));
        }
        if doubts.is_empty() && !names.is_empty() {
            self.say(report::UPDATED, format!("{}{back}", names.join(", ")));
        }
        false
    }

    fn verified(&mut self, pods: &[Pod], name: &str, member: &Member, late: bool) -> Option<bool> {
        let (reference, entry, every) = (&member.reference, &member.entry, !member.container.always());
        let known = self.named(&entry.content);
        let seen = own(pods, name, &reference.name());
        let runs = |digest: &&String| **digest == entry.applied || known.contains(*digest);
        let (there, rest): (Vec<&String>, Vec<&String>) = seen.iter().partition(runs);
        if member.written == entry.applied || rest.is_empty() || !every && !there.is_empty() {
            return Some(true);
        }
        let found = rest.iter().take(LOOKUPS).map(|digest| self.akin(reference, digest, &entry.content, true));
        let found = found.collect::<Vec<_>>().into_iter().collect::<Option<Vec<_>>>()?;
        let same = |found: &Like| matches!(found, Like::Same);
        let answered = |found: &Like| !matches!(found, Like::Unread);
        let verified = if every { rest.len() <= LOOKUPS && found.iter().all(same) } else { found.iter().any(same) };
        (verified || late || found.iter().all(answered)).then_some(verified)
    }

    fn astray(&mut self, pods: &[Pod], name: &str, member: &Member) -> (Vec<String>, bool) {
        let (reference, entry) = (&member.reference, &member.entry);
        let mut same = |digest: String| {
            if digest == entry.applied {
                return Some(true);
            }
            match self.akin(reference, &digest, &entry.content, false)? {
                Like::Same => Some(true),
                Like::Other => Some(false),
                _ => None,
            }
        };
        let shown = |pod: &Pod| own(std::slice::from_ref(pod), name, &reference.name()).into_iter().next();
        let judged: Vec<(&Pod, Option<bool>)> = pods.iter().filter_map(|pod| Some((pod, same(shown(pod)?)))).collect();
        let strays = judged.iter().filter(|(_, same)| *same == Some(false)).map(|(pod, _)| pod.name.clone());
        (strays.collect(), judged.iter().any(|(_, same)| *same == Some(true)))
    }

    fn lose(&mut self, state: &mut State, current: &Rollout, cause: &str) {
        let more = if self.input.workload.kind == Kind::StatefulSet { STUCK } else { "" };
        let text = format!("{cause}{}", self.back(state, more, cause.len()));
        for entry in state.containers.values_mut().filter(|entry| entry.status == Status::Rolling) {
            (entry.status, entry.verdict) = (Status::Failed, Verdict::Failed);
        }
        let failed_since = if current.failed_since > 0 { current.failed_since } else { current.started };
        state.rollout = Some(Rollout { failed: true, failed_since, ..current.clone() });
        self.say(report::UPDATE_FAILED, text);
    }

    fn back(&self, state: &State, more: &str, used: usize) -> String {
        let w = self.input.workload;
        let part = |(name, Member { container, entry, .. }): (&String, &Member)| {
            let other = !entry.previous.is_empty() && entry.previous != entry.applied;
            other.then(|| format!(" {name}={}", reference::pinned(&container.image, &entry.previous)))
        };
        let broken = |entry: &Entry| entry.status == Status::Rolling || entry.verdict == Verdict::Failed;
        let parts: String = self.members(state, &broken).iter().filter_map(part).collect();
        let kind = w.kind.name().to_lowercase();
        let command = format!("; to go back: kubectl set image -n {} {kind}/{}{parts}{more}", w.namespace, w.name);
        match (parts.is_empty(), used + command.len() > BACK) {
            (true, _) => String::new(),
            (_, true) => format!("; to go back: the old digests are \"previous\" in the annotation {STATE}"),
            _ => command,
        }
    }
}
