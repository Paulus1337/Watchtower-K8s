use super::codes::{ALREADY_CURRENT, REPAIR, ROLLED_BACK};
use super::container::Early;
use super::entries::{marked, retry};
use super::pods::{images, own, waits};
use super::{Field, LOOKUPS, Member, Run};
use crate::reference::Reference;
use crate::registry::Class;
use crate::state::{self, Entry, Status, Verdict};
use std::ops::ControlFlow::{Break, Continue};

impl Run<'_> {
    pub(super) fn mended(&mut self, member: &mut Member, field: Field, usable: bool, stranded: bool) -> Early<()> {
        let (name, newer) = (member.container.name.as_str(), !member.entry.candidate.is_empty());
        let ripe = usable && self.input.now >= self.eligible(&member.entry).max(retry(&member.entry));
        let older = self.strayed(member);
        let gone = stranded && !newer && field != Field::Undone;
        let again = field == Field::Reverted && member.entry.healed_at == 0 && !ripe;
        if again && newer && self.last(name, &member.entry.image).is_none() {
            self.code(ROLLED_BACK, name);
            member.entry.verdict = Verdict::Undone;
        } else if again || gone || older.is_some() {
            if !self.kept(member) {
                self.repairs.insert(name.to_string());
                let entry = member.entry.clone();
                let previous = older.unwrap_or(entry.previous);
                return Break(Some(marked(Entry { previous, ..entry }, Status::Pending, REPAIR)));
            }
            self.code(ALREADY_CURRENT, name);
            if self.pods().is_some_and(|pods| images(pods, name).count() == pods.len()) {
                member.entry.pin.clone_from(&member.written);
            }
            member.entry.status = Status::Current;
        }
        Continue(())
    }

    pub(super) fn stranded(&mut self, member: &Member) -> bool {
        let Member { container, reference, written, entry } = member;
        let other = if entry.candidate.is_empty() { *written != entry.applied } else { self.down() };
        let asked = !self.monitor && !written.is_empty() && other;
        let stuck = asked && self.pods().is_some_and(|pods| waits(pods, &container.name));
        let exact = Reference { tag: written.clone(), ..reference.clone() };
        stuck && matches!(self.digest(&exact), Some(Err(Class::NotFound | Class::Unauthorized)))
    }

    fn strayed(&mut self, member: &Member) -> Option<String> {
        let (input, Member { container, reference, written, entry }) = (self.input, member);
        let loose = !container.always() && written.is_empty() && entry.pin.is_empty();
        let moving = self.busy && input.workload.observed >= input.workload.generation;
        let calm = !self.monitor && !moving && entry.candidate.is_empty() && entry.verdict == Verdict::Good;
        let usual = matches!(entry.status, Status::Current | Status::Pending) && entry.reason != ROLLED_BACK;
        let waited = input.now >= entry.applied_at.saturating_add(self.cooldown);
        let pods = (loose && calm && usual && waited).then(|| self.pods()).flatten()?;
        let (inside, wanted) = (state::digests(&entry.content), self.relevant(&entry.content));
        let other = own(pods, &container.name, &reference.name())
            .into_iter()
            .filter(|digest| *digest != entry.applied && !inside.contains(digest));
        let found: Vec<_> = other.take(LOOKUPS).map(|digest| (self.content(reference, &digest), digest)).collect();
        found.into_iter().find_map(|(content, digest)| {
            let old = self.relevant(&content?.ok()?);
            (!old.is_empty() && !old.iter().any(|part| wanted.contains(part))).then_some(digest)
        })
    }
}
