use super::{HOLD, Part, Seat, TAKEN_BACK, UPDATED, Wait, available, key, release, steady};
use crate::decide::codes::{GROUP_WAITS, NO_WAY_BACK, PULL_NEEDED, PULL_POLICY};
use crate::decide::members::{eligible, read};
use crate::decide::pods::shown;
use crate::decide::stage::CONTAINERD;
use crate::decide::{NIGHT, Settings, Wishes, told};
use crate::kube::{Container, Kind};
use crate::report::Report;
use crate::rollout::{self, Roll};
use crate::state::{Entry, Group, Phase, Target};
use crate::{RESTARTED_AT, clock, reference};

impl<'a> Seat<'a> {
    pub(super) fn stamp(&self) -> Group {
        self.act.state.group.clone().unwrap_or_default()
    }

    pub(super) fn edit(&mut self, change: impl FnOnce(&mut Group)) {
        let mut group = self.stamp();
        change(&mut group);
        self.act.state.group = Some(group).filter(|group| *group != Group::default());
    }

    pub(super) fn say(&mut self, reason: &'static str, text: String) {
        self.reports.push(told(self.member.workload, self.now, reason, text, Report::default()));
    }

    pub(super) fn candidates(&self) -> Vec<(&'a str, &'a Entry)> {
        let member = self.member;
        let entry = |part: &'a Container| Some((part.name.as_str(), member.state.containers.get(&part.name)?));
        let known = member.workload.containers.iter().filter_map(entry);
        known.filter(|(_, entry)| !entry.candidate.is_empty()).collect()
    }

    fn aim(&self, container: &Container) -> Option<Target> {
        let entry = self.member.state.containers.get(&container.name)?;
        let (_, written) = read(container)?;
        let lags = !written.is_empty() && written == entry.pin && written != entry.applied;
        if !entry.candidate.is_empty() {
            Some(Target { digest: entry.candidate.clone(), content: entry.candidate_content.clone() })
        } else if lags && !entry.applied.is_empty() {
            Some(Target { digest: entry.applied.clone(), content: entry.content.clone() })
        } else {
            None
        }
    }

    fn before(&self, container: &Container, target: &Target) -> Result<String, &'static str> {
        let member = self.member;
        let repository = read(container).map(|(reference, _)| reference.name()).unwrap_or_default();
        let seen = shown(member.pods, &container.name, &repository).ok_or(NO_WAY_BACK)?;
        let new = release(target);
        let old: Vec<&String> = seen.iter().filter(|digest| !new.contains(digest)).collect();
        let applied = member.state.containers.get(&container.name).map(|entry| &entry.applied);
        let before = match old.len() {
            0 => seen.first(),
            1 => old.first().copied(),
            _ => old.iter().copied().find(|digest| Some(*digest) == applied),
        };
        before.cloned().ok_or(GROUP_WAITS)
    }

    pub(super) fn begin(&self, run: u64) -> Group {
        let old = self.stamp();
        let (refused, last, last_run) = (old.refused, old.last, old.last_run);
        let mut group = Group { run, phase: Phase::Pull, refused, last, last_run, ..Group::default() };
        for container in &self.member.workload.containers {
            let Some(target) = self.aim(container) else {
                continue;
            };
            if let Ok(before) = self.before(container, &target) {
                group.before.insert(container.name.clone(), before);
            }
            group.target.insert(container.name.clone(), target);
        }
        group
    }

    pub(super) fn parts(&self) -> Vec<Part<'a>> {
        let (member, stamp) = (self.member, self.stamp());
        let part = |container: &'a Container| {
            let target = stamp.target.get(&container.name)?.clone();
            let (reference, _) = read(container)?;
            let before = stamp.before.get(&container.name).cloned().unwrap_or_default();
            let (repository, tagged) = (reference.name(), reference.tagged());
            let plain = reference::plain(&container.image).to_string();
            Some(Part { container, repository, tagged, plain, target, before })
        };
        member.workload.containers.iter().filter_map(part).collect()
    }

    pub(super) fn due(&self) -> bool {
        !self.parts().is_empty() && !self.stamp().done
    }

    pub(super) fn moved(&self) -> bool {
        !self.parts().is_empty() && self.stamp().moved
    }

    pub(super) fn pins(&self) -> String {
        let pin = |part: &Part| format!(" {}={}", part.container.name, reference::pinned(&part.plain, &part.before));
        self.parts().iter().filter(|part| !part.before.is_empty()).map(pin).collect()
    }

    pub(super) fn command(&self) -> Option<String> {
        let (w, pins) = (self.member.workload, self.pins());
        (!pins.is_empty()).then(|| format!("kubectl set image -n {} {}{pins}", w.namespace, key(w)))
    }

    pub(super) fn stale(&self) -> bool {
        let refused = self.stamp().refused;
        self.candidates().iter().all(|(name, entry)| refused.contains(&format!("{name}={}", entry.candidate)))
    }

    pub(super) fn ripe(&self, settings: &Settings) -> Option<u64> {
        let cooldown = Wishes::read(self.member.workload, settings).cooldown;
        let (stamp, candidates) = (self.stamp(), self.candidates());
        let fine = stamp.last.is_empty() || stamp.last == UPDATED;
        let rested = fine || self.now >= stamp.last_run.saturating_add(NIGHT);
        let due = |(_, entry): &(&str, &Entry)| self.now >= eligible(entry, cooldown);
        let newest = candidates.iter().map(|(_, entry)| entry.since).max().unwrap_or(0);
        (rested && candidates.iter().all(due)).then_some(newest)
    }

    pub(super) fn bare(&self) -> bool {
        let (member, stamp) = (self.member, self.stamp());
        let bare = |pair: &String| {
            let name = pair.split_once('=').map_or("", |(name, _)| name);
            let plain = |container: &Container| container.name == name && !container.image.contains('@');
            member.workload.containers.iter().any(plain)
        };
        stamp.last == TAKEN_BACK && stamp.refused.iter().any(bare)
    }

    fn code(&self) -> Option<&'a str> {
        let member = self.member;
        member.codes.first().map(String::as_str).or(rollout::skip(member.workload))
    }

    pub(super) fn whole(&self) -> Result<(), Wait> {
        let (member, now, wait) = (self.member, self.now, |reason: String| Err((GROUP_WAITS, reason)));
        let (w, name) = (member.workload, &member.key);
        let pods = || member.pods.iter().filter(|pod| !pod.unscheduled);
        if let Some(code) = self.code() {
            return wait(format!("{name}={code}"));
        }
        if !available(w) {
            return wait(format!("{name} is not available as wanted"));
        }
        if pods().any(|pod| pod.runtime != CONTAINERD) {
            return wait(format!("{name}={PULL_NEEDED}"));
        }
        let held = w.kind == Kind::DaemonSet && rollout::wanted(w) > 1;
        if held && pods().any(|pod| !steady(pod, now, HOLD.unsigned_abs())) {
            return wait(format!("{name} has a pod that became ready in the last ten minutes"));
        }
        for container in &w.containers {
            let Some(target) = self.aim(container) else {
                continue;
            };
            if container.never() {
                return wait(format!("{name}/{}={PULL_POLICY}", container.name));
            }
            if let Err(code) = self.before(container, &target) {
                return Err((code, format!("{name}/{}", container.name)));
            }
        }
        Ok(())
    }

    pub(super) fn stopped(&self) -> Option<(String, bool)> {
        let (member, stamp) = (self.member, self.stamp());
        let mark = member.workload.template.get(RESTARTED_AT).and_then(|text| clock::parse(text));
        let code = self.code();
        let undone = stamp.restarted != 0 && mark != Some(stamp.restarted);
        match code {
            Some(code) => Some((format!("{}={code}", member.key), false)),
            None if undone => Some((format!("the restart of {} was undone", member.key), true)),
            None => None,
        }
    }

    pub(super) fn settle(&mut self) {
        if let Some(old) = self.stamp().hold {
            self.act.roll = Some(Roll { min_ready: Some(old), ..Roll::default() });
            self.edit(|stamp| stamp.hold = None);
        }
    }

    pub(super) fn refuse(&mut self) {
        let pair = |part: &Part| format!("{}={}", part.container.name, part.target.digest);
        let refused: Vec<String> = self.parts().iter().map(pair).collect();
        self.edit(|stamp| stamp.refused = refused);
    }
}
