use super::{Open, Pass, Unsure};
use crate::STATE;
use crate::app::log::{Level, cause};
use crate::clock::DAY;
use crate::decide::{self, Output};
use crate::kube::{Failure, Workload};
use crate::registry::sha256;
use crate::rollout::{self, Pull};
use crate::state::State;

const UNPULLED: &str = "with imagePullPolicy Always the app is restarted without pulling the image first, unless it \
                        is a DNS server; with IfNotPresent it is not updated";
const STATES: usize = 16 << 20;
const UNSURE: usize = 100;

fn refused(failure: &Failure) -> bool {
    matches!(failure, Failure::Forbidden | Failure::Status(400..=407 | 410..=428 | 430..=499))
}

impl Pass<'_, '_> {
    pub(super) fn commit(&mut self, workload: &Workload, out: Output, capacity: bool) -> bool {
        let (out, written) = self.deliver(workload, out);
        if self.full && !capacity {
            self.memory.streaks.insert(workload.uid.clone(), out.streaks.clone());
        }
        let clear = written.as_ref().err().is_none_or(refused);
        let unknown = !clear && written != Err(Failure::Conflict);
        let old = decide::stored(workload);
        if let Err(failure) = written {
            self.trouble("patch refused", workload, &failure);
            self.follow(workload, &old, out.roll.is_some(), capacity, unknown);
            if unknown {
                self.doubt(workload, &old, out);
            }
            return clear;
        }
        self.follow(workload, &out.state, out.roll.is_some(), capacity, false);
        self.memory.learn(workload, &decide::applied(&old), &out.state);
        self.pull(workload, &out.pulls);
        self.tell(out.roll, out.reports);
        if let Some(ready) = out.ready.filter(|_| !capacity) {
            self.memory.queue(workload, ready);
        }
        !capacity || out.ready.is_none()
    }

    fn deliver(&mut self, workload: &Workload, out: Output) -> (Output, Result<(), Failure>) {
        match self.write(workload, &out) {
            Err(failure) if out.roll.is_some() && refused(&failure) => {
                let (state, report) = decide::refused(workload, self.log.now, &cause(&failure));
                let out = Output { state, reports: vec![report], write: true, ..Output::default() };
                let written = self.write(workload, &out);
                (out, written)
            }
            written => (out, written),
        }
    }

    fn write(&mut self, workload: &Workload, out: &Output) -> Result<(), Failure> {
        if !out.write {
            return Ok(());
        }
        let text = out.state.encode();
        if !self.config.dry_run {
            return self.api.patch(workload, &rollout::patch(workload, &text, out.roll.as_ref()));
        }
        let states = &mut self.memory.states;
        states.remove(&workload.uid);
        if states.values().map(String::len).sum::<usize>() + text.len() <= STATES {
            states.insert(workload.uid.clone(), text);
        }
        Ok(())
    }

    fn follow(&mut self, workload: &Workload, state: &State, rolled: bool, capacity: bool, unknown: bool) {
        let (memory, uid) = (&mut *self.memory, &workload.uid);
        memory.statuses.insert(uid.clone(), state.containers.values().map(|entry| entry.status).collect());
        memory.halted.remove(uid);
        if decide::halting(workload, state, self.log.now) {
            memory.halted.insert(uid.clone(), workload.namespace.clone());
        }
        if !decide::open(state) && !(capacity && unknown) {
            memory.open.remove(uid);
            return;
        }
        let timeout = self.config.rollout_timeout.max(decide::PULLING);
        let end = |limit: u64| (self.uptime)().saturating_add(limit.saturating_mul(2));
        let margin = if decide::pulling(state) { decide::PULLING } else { 0 };
        let until = end(rollout::limit(workload, timeout)).saturating_add(margin);
        let turn = end(timeout);
        *memory.shares.entry(workload.namespace.clone()).or_default() += usize::from(self.full || capacity);
        let (since, first) = (self.log.now, if capacity { turn } else { 0 });
        let open = || Open { workload: workload.identity(), since, until, turn: first };
        let open = memory.open.entry(uid.clone()).or_insert_with(open);
        if rolled {
            (open.until, open.turn) = (until, if open.turn > 0 { turn } else { 0 });
        }
    }

    fn doubt(&mut self, workload: &Workload, old: &State, out: Output) {
        let (uid, before) = (workload.uid.clone(), decide::applied(old));
        if self.memory.unsure.len() < UNSURE {
            let state = sha256(out.state.encode());
            self.memory.unsure.insert(uid, Unsure { before, state, roll: out.roll, reports: out.reports });
        } else {
            self.memory.unlearn(workload);
        }
    }

    pub(super) fn resolve(&mut self, workload: &Workload) {
        let Some(unsure) = self.memory.unsure.remove(&workload.uid) else {
            return;
        };
        if workload.annotations.get(STATE).is_some_and(|text| sha256(text) == unsure.state) {
            self.memory.learn(workload, &unsure.before, &decide::stored(workload));
            self.tell(unsure.roll, unsure.reports);
        } else if unsure.roll.is_some() {
            self.memory.unlearn(workload);
        }
    }

    fn pull(&mut self, workload: &Workload, pulls: &[Pull]) {
        for pull in pulls {
            let body = rollout::pull(pull, &workload.namespace, &self.memory.key);
            match self.api.pull(&workload.namespace, &pull.pod, &body) {
                Ok(()) | Err(Failure::Gone) => {}
                Err(failure) if refused(&failure) => {
                    let pairs = [
                        ("namespace", workload.namespace.as_str()),
                        ("name", &workload.name),
                        ("pod", &pull.pod),
                        ("error", &cause(&failure)),
                        ("text", UNPULLED),
                    ];
                    self.log.say(Level::Warn, "pull refused", &pairs);
                    self.memory.refusing.insert(workload.uid.clone(), (self.uptime)().saturating_add(DAY));
                    return;
                }
                Err(failure) => self.trouble("pull not started", workload, &failure),
            }
        }
    }
}
