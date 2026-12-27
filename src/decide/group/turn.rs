use super::{BACK, GRACE, HOLD, Part, Seat, available, release, steady};
use crate::decide::STEADY;
use crate::decide::codes::ROLLED_BACK;
use crate::decide::pods::shown;
use crate::decide::pull::pairs;
use crate::kube::{Kind, Pod};
use crate::rollout::{self, Roll};
use crate::state::{Entry, Verdict};
use crate::{STATE, clock, reference, report};

const SLACK: u64 = 60;
const STEPS: u32 = 3;

fn entry(part: &Part, now: u64) -> Entry {
    let (image, previous) = (part.tagged.clone(), part.before.clone());
    let (applied, content) = (part.target.digest.clone(), part.target.content.clone());
    Entry { image, applied, content, previous, applied_at: now, ..Entry::default() }
}

impl<'a> Seat<'a> {
    pub(super) fn advance(&mut self, timeout: u64, broken: Option<String>, begun: bool) -> Option<String> {
        if self.stamp().restarted == 0 {
            return match broken {
                None => {
                    self.restart();
                    None
                }
                Some(cause) if begun => self.judge(Some(cause)),
                Some(_) => None,
            };
        }
        let cause = self.evidence(timeout, broken);
        if cause.is_none() {
            self.loosen();
            if self.arrived() {
                self.done();
            }
        }
        self.judge(cause)
    }

    fn restart(&mut self) {
        let (w, parts) = (self.member.workload, self.parts());
        let mark = rollout::mark(w, self.now);
        let restarted = clock::parse(&mark).unwrap_or(self.now);
        let pinned = parts.iter().filter(|part| part.container.image != part.plain);
        let pins = pinned.map(|part| (part.container.name.clone(), part.plain.clone())).collect();
        let digest = |part: &Part| (part.container.name.clone(), part.target.digest.clone());
        let rolled: Vec<(String, String)> = parts.iter().map(digest).collect();
        let hold = (w.kind == Kind::DaemonSet && rollout::wanted(w) > 1 && w.min_ready < HOLD).then_some(w.min_ready);
        let text = pairs(rolled.iter().map(|(name, digest)| (name, digest)));
        self.act.roll = Some(Roll { mark, pins, rolled, min_ready: hold.map(|_| HOLD), ..Roll::default() });
        self.edit(|stamp| (stamp.restarted, stamp.hold, stamp.failing, stamp.seen) = (restarted, hold, 0, 0));
        self.say(report::UPDATING, text);
    }

    fn fresh(&self) -> Vec<&'a Pod> {
        let since = self.stamp().restarted.saturating_sub(SLACK);
        self.member.pods.iter().filter(|pod| pod.created >= since).collect()
    }

    fn loosen(&mut self) {
        let ready = self.fresh().iter().any(|pod| steady(pod, self.now, STEADY));
        if let Some(old) = self.stamp().hold.filter(|_| ready) {
            self.act.roll = Some(Roll { min_ready: Some(old), ..Roll::default() });
            self.edit(|stamp| stamp.hold = None);
        }
    }

    fn runs(&self, wanted: impl Fn(&Part) -> Vec<String>) -> bool {
        let pods = self.member.pods;
        let shows = |part: &Part| {
            let allowed = wanted(part);
            let seen = shown(pods, &part.container.name, &part.repository);
            allowed.is_empty() || seen.is_some_and(|seen| seen.iter().all(|digest| allowed.contains(digest)))
        };
        self.parts().iter().all(shows)
    }

    fn arrived(&self) -> bool {
        let (member, now) = (self.member, self.now);
        let calm = member.pods.iter().filter(|pod| !pod.unscheduled).all(|pod| steady(pod, now, STEADY));
        let loose = self.stamp().hold.is_none();
        loose && available(member.workload) && calm && self.runs(|part| release(&part.target))
    }

    fn done(&mut self) {
        let (now, parts) = (self.now, self.parts());
        let back = match self.command() {
            Some(command) if command.len() <= BACK => format!("; to go back: {command}"),
            Some(_) => format!("; to go back: the old digests are \"previous\" in the annotation {STATE}"),
            None => String::new(),
        };
        for part in &parts {
            self.act.state.containers.insert(part.container.name.clone(), entry(part, now));
        }
        let names: Vec<&str> = parts.iter().map(|part| part.container.name.as_str()).collect();
        self.edit(|stamp| (stamp.done, stamp.failing, stamp.seen) = (true, 0, 0));
        self.say(report::UPDATED, format!("{}{back}", names.join(", ")));
    }

    fn evidence(&self, timeout: u64, broken: Option<String>) -> Option<String> {
        let (member, now, stamp) = (self.member, self.now, self.stamp());
        let name = &member.key;
        let sick = |pod: &&Pod| {
            let waited = now >= pod.created.saturating_add(GRACE);
            let why = match (pod.crashed, pod.empty && waited) {
                (true, _) => "crashes",
                (_, true) => "starts no container",
                _ => return None,
            };
            Some(format!("the new pod {} of {name} {why}", pod.name))
        };
        let late = now > stamp.restarted.saturating_add(rollout::limit(member.workload, timeout));
        let gave_up = rollout::deadline(member.workload);
        let found = self.fresh().iter().find_map(sick);
        found
            .or_else(|| gave_up.then(|| format!("Kubernetes gave up on the rollout of {name}")))
            .or(broken)
            .or_else(|| late.then(|| format!("{name} was not ready in time")))
    }

    fn judge(&mut self, cause: Option<String>) -> Option<String> {
        let (now, stamp) = (self.now, self.stamp());
        let Some(cause) = cause else {
            self.edit(|stamp| (stamp.failing, stamp.seen) = (0, 0));
            return None;
        };
        let failing = if stamp.failing == 0 { now } else { stamp.failing };
        let seen = stamp.seen.saturating_add(1);
        self.edit(|stamp| (stamp.failing, stamp.seen) = (failing, seen));
        (seen >= STEPS && now >= failing.saturating_add(GRACE)).then_some(cause)
    }

    pub(super) fn reverted(&self) -> bool {
        let shows = |part: &Part| part.container.image == reference::pinned(&part.plain, &part.before);
        self.parts().iter().filter(|part| !part.before.is_empty()).all(shows)
    }

    pub(super) fn returned(&self) -> bool {
        let before = |part: &Part| Some(part.before.clone()).filter(|digest| !digest.is_empty());
        available(self.member.workload) && self.runs(|part| before(part).into_iter().collect())
    }

    pub(super) fn revert(&mut self) {
        let (w, now, parts) = (self.member.workload, self.now, self.parts());
        let kept: Vec<&Part> = parts.iter().filter(|part| !part.before.is_empty()).collect();
        let mark = rollout::mark(w, now);
        let restarted = clock::parse(&mark).unwrap_or(now);
        let pin = |part: &&Part| (part.container.name.clone(), reference::pinned(&part.plain, &part.before));
        let record = |part: &&Part| (part.container.name.clone(), part.before.clone());
        let (pins, records) = (kept.iter().map(pin).collect(), kept.iter().map(record).collect());
        self.act.roll = Some(Roll { mark, pins, records, min_ready: self.stamp().hold, ..Roll::default() });
        for part in kept {
            let (reason, verdict, pin) = (ROLLED_BACK.to_string(), Verdict::Undone, part.before.clone());
            let fields = Entry { reason, verdict, pin, ..entry(part, now) };
            self.act.state.containers.insert(part.container.name.clone(), fields);
        }
        self.edit(|stamp| (stamp.restarted, stamp.hold) = (restarted, None));
    }
}
