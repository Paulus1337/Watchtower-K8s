use super::{BACK, BACK_FAILED, FAILED, HELD, PULL_FAILED, QUIET, Seat, Step, Wait, available, key};
use crate::decide::PULLING;
use crate::decide::codes::{GROUP_WAITS, PIN_LOST, describe, some};
use crate::state::{Group, Phase};
use crate::{STATE, report, rollout};
use std::collections::{BTreeMap, BTreeSet};

const PHASES: u64 = 3;
const TURNS: u64 = 2;

impl Step<'_> {
    pub(super) fn open(&self) -> (u64, Phase) {
        let stamps: Vec<Group> = self.seats.iter().map(Seat::stamp).collect();
        let run = stamps.iter().map(|stamp| stamp.run).max().unwrap_or(0);
        let phases = stamps.iter().filter(|stamp| run != 0 && stamp.run == run).map(|stamp| stamp.phase);
        (run, phases.max().unwrap_or_default())
    }

    pub(super) fn first(&self) -> String {
        self.seats.first().map(|seat| seat.member.key.clone()).unwrap_or_default()
    }

    pub(super) fn report(&mut self, key: &str, reason: &'static str, text: String) {
        for seat in self.seats.iter_mut().filter(|seat| seat.member.key == key) {
            seat.say(reason, text.clone());
        }
    }

    pub(super) fn align(&mut self, run: u64, phase: Phase) {
        for seat in &mut self.seats {
            if seat.stamp().run != run {
                let group = seat.begin(run);
                seat.edit(|stamp| *stamp = group);
            }
            seat.edit(|stamp| stamp.phase = phase);
        }
    }

    pub(super) fn raise(&mut self, phase: Phase) {
        for seat in &mut self.seats {
            seat.edit(|stamp| (stamp.phase, stamp.failing, stamp.seen) = (phase, 0, 0));
        }
    }

    pub(super) fn close(&mut self, outcome: &str) {
        let keep = matches!(outcome, FAILED | BACK_FAILED | HELD);
        for seat in &mut self.seats {
            seat.edit(|stamp| {
                let before = if keep { std::mem::take(&mut stamp.before) } else { BTreeMap::new() };
                let refused = std::mem::take(&mut stamp.refused);
                let (last, last_run) = (outcome.to_string(), stamp.run);
                *stamp = Group { before, refused, last, last_run, ..Group::default() };
            });
        }
    }

    fn tell(&mut self, code: &str, detail: &str) {
        let details: BTreeSet<String> = (!detail.is_empty()).then(|| detail.to_string()).into_iter().collect();
        let text = describe(&[(&code.to_string(), &details)]);
        for seat in &mut self.seats {
            let reason = if seat.stamp().said == code { report::NOTE } else { report::SKIPPED };
            seat.edit(|stamp| stamp.said = code.to_string());
            if !code.is_empty() {
                seat.say(reason, text.clone());
            }
        }
    }

    pub(super) fn limit(&self) -> u64 {
        let timeout = self.input.settings.rollout_timeout.max(PULLING);
        self.input.members.iter().map(|member| rollout::limit(member.workload, timeout)).max().unwrap_or(timeout)
    }

    pub(super) fn late(&self, limits: u64) -> bool {
        self.input.now > self.open().0.saturating_add(self.limit().saturating_mul(limits))
    }

    pub(super) fn turns(&self) -> u64 {
        PHASES + TURNS * self.input.members.len() as u64
    }

    pub(super) fn ways(&self) -> String {
        let commands: Vec<String> = self.seats.iter().filter_map(Seat::command).collect();
        let text = commands.join("; ");
        match (commands.is_empty(), text.len() > BACK) {
            (true, _) => String::new(),
            (_, true) => {
                format!("; to go back by hand: the digests of before are \"before\" in the annotation {STATE}")
            }
            _ => format!("; to go back by hand: {text}"),
        }
    }

    fn whole(&self) -> Result<(), Wait> {
        for seat in &self.seats {
            seat.whole()?;
        }
        match self.input.witnesses.iter().find(|witness| !available(witness)) {
            Some(witness) => Err((GROUP_WAITS, format!("{} is not available as wanted", key(witness)))),
            None => Ok(()),
        }
    }

    fn ripe(&self) -> bool {
        let input = self.input;
        let newest: Option<Vec<u64>> = self.seats.iter().map(|seat| seat.ripe(input.settings)).collect();
        let newest = newest.and_then(|times| times.into_iter().max());
        let quiet = newest.is_some_and(|newest| input.now >= newest.saturating_add(QUIET));
        quiet && !self.seats.iter().all(Seat::stale)
    }

    pub(super) fn idle(&mut self) {
        let input = self.input;
        if input.monitor {
            return;
        }
        if self.seats.iter().all(|seat| seat.candidates().is_empty()) {
            let lost: Vec<&String> =
                self.seats.iter().filter(|seat| seat.bare()).map(|seat| &seat.member.key).collect();
            let lost = some(lost.into_iter());
            return self.tell(if lost.is_empty() { "" } else { PIN_LOST }, &lost);
        }
        if input.members.iter().any(|member| member.failed) {
            return;
        }
        if !self.ripe() {
            return self.tell("", "");
        }
        if let Err((code, reason)) = self.whole() {
            return self.tell(code, &reason);
        }
        self.tell("", "");
        if input.capacity {
            for seat in &mut self.seats {
                let group = seat.begin(input.now);
                seat.edit(|stamp| *stamp = group);
            }
            let text = "the group pulls its images, nothing is restarted yet";
            self.report(&self.first(), report::NOTE, text.to_string());
        }
    }

    pub(super) fn pull(&mut self) {
        let open = self.pulls();
        let late = self.late(1);
        let blocked = if open.is_empty() {
            self.whole().err().map(|(code, reason)| format!("the group cannot go on: {code} [{reason}]"))
        } else {
            Some(format!("the image could not be pulled for {}", some(open.iter())))
        };
        match blocked {
            None => self.baseline(),
            Some(cause) if late => self.unpulled(&cause),
            Some(_) => {}
        }
    }

    fn unpulled(&mut self, cause: &str) {
        let again = self.seats.iter().all(|seat| seat.stamp().last == PULL_FAILED);
        let reason = if again { report::NOTE } else { report::UPDATE_FAILED };
        self.report(&self.first(), reason, format!("{cause}, nothing was restarted"));
        self.close(PULL_FAILED);
    }

    fn baseline(&mut self) {
        let input = self.input;
        let passed = input.units.iter().filter(|(_, result)| *result == Some(true)).map(|(unit, _)| unit.clone());
        let workloads = input.members.iter().map(|member| member.workload).chain(input.witnesses.iter().copied());
        let base: BTreeSet<String> = passed.chain(workloads.map(|w| format!("ready/{}", key(w)))).collect();
        let base: Vec<String> = base.into_iter().collect();
        for seat in &mut self.seats {
            let base = base.clone();
            seat.edit(|stamp| stamp.base = base);
        }
        let keys: Vec<&str> = input.members.iter().map(|member| member.key.as_str()).collect();
        let text = format!("the group is updated as one release: {}", keys.join(", "));
        self.report(&self.first(), report::UPDATING, text);
        self.raise(Phase::Tag);
    }
}
