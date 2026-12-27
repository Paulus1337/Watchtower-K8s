use super::{BACK_FAILED, FAILED, HELD, Seat, Step, TAKEN_BACK, UPDATED, available, key};
use crate::decide::codes::some;
use crate::kube::Workload;
use crate::report;
use crate::state::Phase;

const GROUP_HELD: &str = "GroupHeld";
const OVERDUE: &str = "the update of the group did not finish in time";
const TAGGING: u64 = 2;

impl Step<'_> {
    fn stopped(&mut self) -> bool {
        let found = self.seats.iter().find_map(|seat| Some((seat.member.key.clone(), seat.stopped()?)));
        let Some((key, (reason, undone))) = found else {
            return false;
        };
        if undone && self.input.rollback {
            self.fail(&key, reason);
        } else {
            self.seats.iter_mut().filter(|_| undone).for_each(Seat::refuse);
            self.halt(&key, &reason);
        }
        true
    }

    pub(super) fn halt(&mut self, key: &str, reason: &str) {
        let restarted = self.seats.iter().filter(|seat| seat.stamp().restarted != 0);
        let keys: Vec<&String> = restarted.map(|seat| &seat.member.key).collect();
        let so_far = if keys.is_empty() { "nothing".to_string() } else { some(keys.into_iter()) };
        let ways = self.ways();
        let text = format!("{GROUP_HELD}: the update of the group stopped, {reason}; restarted so far: {so_far}{ways}");
        self.report(key, report::UPDATE_FAILED, text);
        self.seats.iter_mut().for_each(Seat::settle);
        self.close(HELD);
    }

    fn fail(&mut self, key: &str, cause: String) {
        if self.input.rollback {
            let text = format!("{cause}; the group is taken back to the images of before");
            self.report(key, report::UPDATE_FAILED, text);
            self.raise(Phase::Back);
            return self.back();
        }
        let text = format!("{cause}{}", self.ways());
        self.report(key, report::UPDATE_FAILED, text);
        for seat in &mut self.seats {
            seat.refuse();
            seat.settle();
        }
        self.close(FAILED);
    }

    pub(super) fn tag(&mut self) {
        if self.stopped() {
            return;
        }
        if self.late(self.turns()) {
            return self.fail(&self.first(), OVERDUE.to_string());
        }
        let mut marked = false;
        for seat in self.seats.iter_mut().filter(|seat| !seat.moved() && !seat.parts().is_empty()) {
            seat.edit(|stamp| stamp.moved = true);
            marked = true;
        }
        if marked {
            return;
        }
        let run = self.open().0;
        let (open, strange) = self.tags(run);
        let (late, first) = (self.late(TAGGING), self.first());
        if !strange.is_empty() {
            let pods = some(strange.iter());
            self.fail(&first, format!("the nodes of {pods} got another image for the tag than the registry names"));
        } else if open.is_empty() {
            self.raise(Phase::Roll);
        } else if late {
            self.fail(&first, format!("the nodes did not pull the tag in time: {}", some(open.iter())));
        }
    }

    fn faults(&self) -> Vec<(String, String)> {
        let input = self.input;
        let known = input.members.iter().map(|member| member.workload).chain(input.witnesses.iter().copied());
        let known: Vec<(String, &Workload)> = known.map(|w| (key(w), w)).collect();
        let fault = |unit: &String| {
            let text = match unit.strip_prefix("ready/") {
                Some(name) => {
                    let lost = known.iter().any(|(key, w)| key == name && !available(w));
                    lost.then(|| format!("{name} is no longer available as wanted"))
                }
                None => {
                    let failed = input.units.iter().any(|(name, result)| name == unit && *result == Some(false));
                    failed.then(|| format!("the check {unit} fails"))
                }
            };
            Some((unit.clone(), text?))
        };
        let base = self.seats.iter().map(|seat| seat.stamp().base).find(|base| !base.is_empty());
        base.unwrap_or_default().iter().filter_map(fault).collect()
    }

    pub(super) fn roll(&mut self) {
        if self.stopped() {
            return;
        }
        let (late, timeout, faults) = (self.late(self.turns()), self.input.settings.rollout_timeout, self.faults());
        let begun = self.seats.iter().any(|seat| seat.stamp().restarted != 0);
        let mut failed = None;
        for seat in self.seats.iter_mut().filter(|seat| seat.due()).take(1) {
            let own = format!("ready/{}", seat.member.key);
            let broken = faults.iter().find(|(unit, _)| *unit != own).map(|(_, text)| text.clone());
            let cause = if late { Some(OVERDUE.to_string()) } else { seat.advance(timeout, broken, begun) };
            failed = cause.map(|cause| (seat.member.key.clone(), cause));
        }
        if let Some((key, cause)) = failed {
            return self.fail(&key, cause);
        }
        if !self.seats.iter().any(Seat::due) {
            for seat in &mut self.seats {
                seat.edit(|stamp| stamp.refused.clear());
            }
            self.close(UPDATED);
        }
    }

    pub(super) fn back(&mut self) {
        self.reverse = true;
        let (now, limit) = (self.input.now, self.limit());
        let (mut waits, mut latest) = (false, 0);
        for seat in self.seats.iter_mut().filter(|seat| seat.moved()) {
            if seat.reverted() {
                waits |= !seat.returned();
            } else {
                seat.revert();
                waits = true;
            }
            latest = latest.max(seat.stamp().restarted);
        }
        let late = now > latest.saturating_add(limit) || self.late(self.turns() + 1);
        if waits && !late {
            return;
        }
        let ways = self.ways();
        for seat in self.seats.iter_mut().filter(|seat| seat.moved()) {
            let pins = seat.pins();
            if waits {
                let text = format!("the images of before did not come back in time{ways}");
                seat.say(report::ROLLBACK_FAILED, text);
            } else {
                let text = format!("the images of before were put back:{pins}; they stay until the next new image");
                seat.say(report::UPDATE_ROLLED_BACK, text);
            }
        }
        self.seats.iter_mut().for_each(Seat::refuse);
        self.close(if waits { BACK_FAILED } else { TAKEN_BACK });
    }
}
