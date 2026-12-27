use super::codes::{NODE_TAG, PULL_NEEDED, REPAIR, RETRY};
use crate::RESTARTED_AT;
use crate::kube::{Container, Workload};
use crate::state::{self, Entry, Rollout, State, Status, Verdict};

pub(super) fn marked(entry: Entry, status: Status, reason: &str) -> Entry {
    Entry { status, reason: reason.to_string(), ..entry }
}

pub(super) fn bare(entry: &Entry) -> bool {
    state::ids(&entry.content).contains(&entry.applied)
}

pub(super) fn settle(entry: Entry) -> Entry {
    Entry { candidate: String::new(), candidate_content: Vec::new(), since: 0, first: 0, failed_at: 0, ..entry }
}

pub(super) fn repair(entry: &Entry) -> bool {
    entry.status == Status::Pulling && entry.reason == REPAIR
}

pub(super) fn unserved(entry: &Entry) -> bool {
    entry.status == Status::Held && entry.reason == PULL_NEEDED
}

pub(super) fn withheld(entry: &Entry) -> Option<&'static str> {
    let held = |code: &&str| entry.status == Status::Held && entry.reason == **code;
    [PULL_NEEDED, NODE_TAG].into_iter().find(held)
}

pub(super) fn target(entry: &Entry) -> (&String, &Vec<String>) {
    if repair(entry) { (&entry.applied, &entry.content) } else { (&entry.candidate, &entry.candidate_content) }
}

pub(super) fn adopt(entry: Entry, now: u64, status: Status) -> Entry {
    let (repair, applied, content) = (repair(&entry), target(&entry).0.clone(), target(&entry).1.clone());
    let (reason, verdict, repair_failed_at) = (String::new(), Verdict::Good, 0);
    let entry = Entry { applied, content, applied_at: now, status, reason, verdict, repair_failed_at, ..entry };
    if repair { entry } else { settle(entry) }
}

pub(super) fn good(container: &Container, entry: &Entry) -> String {
    let gone = entry.content.is_empty() && container.always();
    match entry.verdict {
        Verdict::Good if bare(entry) || gone => String::new(),
        Verdict::Good => entry.applied.clone(),
        _ => entry.previous.clone(),
    }
}

pub(super) fn at(status: Status) -> impl Fn(&String, &Entry) -> bool {
    move |_, entry| entry.status == status
}

pub(super) fn turn(state: &mut State, which: impl Fn(&String, &Entry) -> bool, status: Status, reason: &str) {
    for (_, entry) in state.containers.iter_mut().filter(|(name, entry)| which(name, entry)) {
        (entry.status, entry.reason) = (status, reason.to_string());
    }
}

pub(super) fn postpone(state: &mut State, now: u64, hit: impl Fn(&Entry) -> bool) -> bool {
    let mut again = true;
    for entry in state.containers.values_mut().filter(|entry| entry.status == Status::Pulling) {
        if hit(entry) {
            let failed_at = if repair(entry) { &mut entry.repair_failed_at } else { &mut entry.failed_at };
            again = std::mem::replace(failed_at, now) > 0 && again;
            entry.reason = RETRY.to_string();
        }
        entry.status = Status::Pending;
    }
    again
}

pub(super) fn former(workload: &Workload, rollout: &Rollout) -> Option<Rollout> {
    let mark = workload.template.get(RESTARTED_AT).filter(|mark| rollout.failed && !mark.is_empty())?;
    Some(Rollout { mark: mark.clone(), ..rollout.clone() })
}

pub(super) fn close(workload: &Workload, state: &mut State, rollout: &Rollout) {
    turn(state, at(Status::Pulling), Status::Pending, "");
    state.rollout = former(workload, rollout);
}
