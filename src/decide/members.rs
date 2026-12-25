use super::codes::ROLLED_BACK;
use super::entries::{adopt, good, marked, repair, target};
use super::pods::{loaded, running, waits};
use super::{Field, Member, Past, Run};
use crate::kube::Container;
use crate::reference::{self, Reference};
use crate::registry::sha256;
use crate::state::{Entry, State, Status, Verdict};
use std::collections::BTreeMap;

const COOLDOWNS: u64 = 3;
const HUB: [&str; 2] = ["docker.io/", "index.docker.io/"];

pub(super) fn read(container: &Container) -> Option<(Reference, String)> {
    let mut reference = reference::parse(&container.image).ok()?;
    let written = std::mem::take(&mut reference.digest);
    Some((reference, written))
}

pub(super) fn restarts(container: &Container) -> bool {
    container.always() && read(container).is_some_and(|(_, written)| written.is_empty())
}

pub(super) fn short(container: &Container, reference: &Reference) -> bool {
    reference.host == "docker.io" && !HUB.iter().any(|host| container.image.starts_with(host))
}

impl Member<'_> {
    pub(super) fn restarts(&self) -> bool {
        restarts(self.container)
    }

    pub(super) fn short(&self) -> bool {
        short(self.container, &self.reference)
    }

    pub(super) fn arrived(self, now: u64) -> Entry {
        let previous = good(self.container, &self.entry);
        Entry { pin: self.written, previous, ..adopt(self.entry, now, Status::Current) }
    }
}

impl<'a> Run<'a> {
    pub(super) fn members(&self, state: &State, wanted: &dyn Fn(&Entry) -> bool) -> BTreeMap<String, Member<'a>> {
        let member = |(name, entry): (&String, &Entry)| {
            let container = self.input.workload.containers.iter().find(|container| container.name == *name)?;
            let (reference, written) = read(container)?;
            let member = Member { container, reference, written, entry: entry.clone() };
            let field = self.field(&member);
            let meant = match entry.status {
                Status::Pulling if repair(entry) => field != Field::Undone && member.written != entry.applied,
                Status::Pulling => true,
                _ => field != Field::Undone,
            };
            let ours = member.written.is_empty() || self.ours(container, &member.written, Some(entry));
            (meant && ours && member.reference.tagged() == entry.image).then(|| (name.clone(), member))
        };
        state.containers.iter().filter(|(_, entry)| wanted(entry)).filter_map(member).collect()
    }

    pub(super) fn last(&self, name: &str, image: &str) -> Option<&'a Past> {
        let past = self.input.lost.get(&self.input.workload.uid)?.get(name)?;
        Some(past).filter(|past| past.image == sha256(image))
    }

    pub(super) fn eligible(&self, entry: &Entry) -> u64 {
        let first = if entry.first == 0 { entry.since } else { entry.first };
        let bound = first.saturating_add(self.cooldown.saturating_mul(COOLDOWNS));
        entry.since.saturating_add(self.cooldown).min(bound)
    }

    pub(super) fn ours(&self, container: &Container, written: &str, entry: Option<&Entry>) -> bool {
        let recorded = self.records.get(&container.name).is_some_and(|digest| digest == written);
        entry.map_or(recorded, |entry| {
            [&entry.pin, &entry.previous].into_iter().any(|digest| digest == written)
                || recorded && (!container.always() || !entry.pin.is_empty())
        })
    }

    pub(super) fn field(&self, member: &Member) -> Field {
        let Member { container, written, entry, .. } = member;
        let free = entry.pin.is_empty() || container.always();
        let foreign = self.records.get(&container.name) != Some(&entry.pin);
        if *written == entry.pin || written.is_empty() && free {
            Field::Kept
        } else if !written.is_empty() || foreign || entry.verdict != Verdict::Good {
            Field::Undone
        } else {
            Field::Reverted
        }
    }

    pub(super) fn undone(&self, container: &Container, entry: Entry) -> Entry {
        let wrote = |past: &Past| past.pinned && past.same(&entry.applied, &self.relevant(&entry.content));
        let loose = !container.always() && entry.pin.is_empty() && !entry.applied.is_empty();
        if loose && self.last(&container.name, &entry.image).is_some_and(wrote) {
            return Entry { pin: entry.applied.clone(), verdict: Verdict::Undone, ..entry };
        }
        entry
    }

    pub(super) fn delivered(&self, member: Member, status: Status) -> Entry {
        let Member { container, written, entry, .. } = &member;
        let (now, field, repairs) = (self.input.now, self.field(&member), repair(entry));
        let pin = if member.restarts() { String::new() } else { target(entry).0.clone() };
        let healed_at = if field == Field::Reverted { now } else { entry.healed_at };
        let previous = match field {
            _ if repairs => entry.previous.clone(),
            Field::Undone if written.is_empty() => entry.previous.clone(),
            Field::Kept if written.is_empty() || entry.verdict != Verdict::Good => good(container, entry),
            Field::Reverted => good(container, entry),
            _ => written.clone(),
        };
        let entry = Entry { pin, healed_at, previous, ..adopt(entry.clone(), now, status) };
        let member = Member { entry, ..member };
        if status == Status::Current && (repairs || self.field(&member) != Field::Kept) {
            return Entry { verdict: Verdict::Undone, ..marked(member.entry, status, ROLLED_BACK) };
        }
        member.entry
    }

    pub(super) fn withdrawn(&self, member: Member) -> Entry {
        if member.restarts() {
            return marked(member.entry, Status::Held, ROLLED_BACK);
        }
        self.delivered(member, Status::Current)
    }

    pub(super) fn runs(&mut self, member: &Member) -> bool {
        self.shows(member, false)
    }

    pub(super) fn kept(&mut self, member: &Member) -> bool {
        self.shows(member, true)
    }

    fn shows(&mut self, member: &Member, applied: bool) -> bool {
        let Some(pods) = self.input.pods.filter(|_| !self.busy) else {
            return false;
        };
        let (Member { reference, written, entry, .. }, name) = (member, member.container.name.as_str());
        let (digest, content, old) = if applied {
            (&entry.applied, &entry.content, vec![entry.previous.clone()])
        } else {
            let old = [self.relevant(&entry.content), vec![entry.applied.clone(), entry.pin.clone()]].concat();
            (&entry.candidate, &entry.candidate_content, old)
        };
        let ids = self.ids(&loaded(pods, name), reference, digest, content).and_then(Result::ok).unwrap_or_default();
        let (seen, wanted) = (running(pods, name, &reference.name(), &ids), self.relevant(content));
        let mut current = |found: &String| {
            found == digest
                || applied && *found == entry.pin
                || wanted.contains(found)
                || !old.contains(found)
                    && matches!(self.content(reference, found), Some(Ok(seen)) if self.same(&seen, content))
        };
        let stuck = applied && waits(pods, name);
        let all = !stuck && !seen.is_empty() && seen.iter().all(|digest| digest.as_ref().is_some_and(&mut current));
        all && (applied || written.is_empty() || current(written))
    }
}
