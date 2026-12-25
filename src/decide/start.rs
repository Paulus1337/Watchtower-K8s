use super::codes::{NAMESPACE_HALTED, NO_PLATFORM, NOT_RUNNING, NOT_SETTLED, REPAIR, ROLLOUT_LIMIT};
use super::entries::{adopt, repair, retry, target, turn};
use super::members::restarts;
use super::pods::placed;
use super::pull::pairs;
use super::{Member, NIGHT, Run};
use crate::kube::Container;
use crate::state::{Entry, Rollout, State, Status};
use crate::{report, rollout};
use std::collections::{BTreeMap, BTreeSet};

impl Run<'_> {
    pub(super) fn start(&mut self, state: &mut State) {
        let (input, w) = (self.input, self.input.workload);
        let Some((names, since)) = self.ripe(state) else {
            return;
        };
        let chosen = |name: &String, _: &Entry| names.contains(name);
        for (name, reference) in self.fixed(state, &BTreeMap::new()) {
            self.blocked |= !names.contains(&name) && self.tag(&reference, &name).is_none();
        }
        let (unseen, free) = (w.observed < w.generation, state.rollout.is_none());
        let later = self.blocked || unseen || !self.out.needs.is_empty();
        let gate = rollout::skip(w)
            .or((free && self.busy && !unseen).then_some(NOT_SETTLED))
            .or((free && input.halted).then_some(NAMESPACE_HALTED));
        if gate.is_none() && !later {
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
        if let Some(code) = gate.or((!later).then_some(NOT_RUNNING)) {
            self.code(code, "");
            turn(state, chosen, Status::Pending, code);
        } else if input.capacity || unseen {
            self.out.ready = Some(since);
        }
    }

    fn ripe(&mut self, state: &State) -> Option<(BTreeSet<String>, u64)> {
        let now = self.input.now;
        let urgent = |name: &String| self.repairs.contains(name) || self.stranded.contains(name);
        let rest = |name: &String, entry: &Entry| {
            if self.repairs.contains(name) { entry.repair_failed_at.saturating_add(NIGHT) } else { retry(entry) }
        };
        let rested = |name: &String, entry: &Entry| entry.status == Status::Pending && now >= rest(name, entry);
        let ready =
            |(name, entry): &(&String, &Entry)| rested(name, entry) && (urgent(name) || now >= self.eligible(entry));
        let (ripe, others): (Vec<_>, Vec<_>) = state.containers.iter().partition(ready);
        let brought = self.members(state, &|entry| entry.reason == NO_PLATFORM || !entry.candidate.is_empty());
        let early = others.iter().any(|(name, _)| brought.get(*name).is_some_and(Member::restarts));
        let cooling = others.iter().any(|(name, entry)| rested(name, entry));
        let hurry = ripe.iter().any(|(name, _)| urgent(name));
        if cooling && !hurry || early && !(hurry && self.down()) {
            return None;
        }
        let tried = |entry: &Entry| entry.since.max(entry.failed_at).max(entry.repair_failed_at);
        let since = ripe.iter().map(|(_, entry)| tried(entry)).min()?;
        Some((ripe.into_iter().map(|(name, _)| name.clone()).collect(), since))
    }

    fn go(&mut self, state: &mut State, chosen: impl Fn(&String, &Entry) -> bool, since: u64) {
        let (input, w) = (self.input, self.input.workload);
        if !input.capacity {
            turn(state, chosen, Status::Pending, ROLLOUT_LIMIT);
            self.out.ready = Some(since);
            return;
        }
        let repairs = |name: &String| self.repairs.contains(name);
        turn(state, chosen, Status::Pulling, "");
        turn(state, |name, entry| repairs(name) && entry.status == Status::Pulling, Status::Pulling, REPAIR);
        if input.settings.dry_run {
            self.rehearse(state);
            return;
        }
        let before = state.rollout.take().unwrap_or_default();
        let want = rollout::up(w).max(before.want);
        let rollout = Rollout { started: input.now, mark: String::new(), want, ..before };
        state.rollout = Some(rollout.clone());
        self.pull(state, &rollout, true);
    }

    fn rehearse(&mut self, state: &mut State) {
        let (now, mut rolled) = (self.input.now, Vec::new());
        for (name, entry) in state.containers.iter_mut().filter(|(_, entry)| entry.status == Status::Pulling) {
            rolled.push((name, target(entry).0.clone()));
            *entry = if repair(entry) {
                Entry { status: Status::Pending, repair_failed_at: now, ..std::mem::take(entry) }
            } else {
                adopt(std::mem::take(entry), now, Status::Current)
            };
        }
        let text = pairs(rolled.iter().map(|(name, digest)| (*name, digest)));
        self.say(report::UPDATING, format!("dry run: {text}"));
    }
}
