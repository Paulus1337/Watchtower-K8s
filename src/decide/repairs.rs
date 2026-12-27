use super::answers::Like;
use super::codes::{ALREADY_CURRENT, PULL_NEEDED, REPAIR, ROLLED_BACK};
use super::container::Early;
use super::entries::marked;
use super::members::cached;
use super::pods::{images, own, waits};
use super::{Field, LOOKUPS, Member, Run, WEEK};
use crate::kube::{Container, Pod};
use crate::reference::Reference;
use crate::registry::Class;
use crate::state::{self, Entry, Status, Verdict};
use std::ops::ControlFlow::{Break, Continue};

impl Run<'_> {
    pub(super) fn mended(&mut self, member: &mut Member, field: Field, stranded: bool) -> Early<()> {
        let (name, newer) = (member.container.name.as_str(), !member.entry.candidate.is_empty());
        let astray = self.strayed(member);
        let gone = stranded && !newer && field != Field::Undone;
        if !gone && !astray && !self.unsettled(member) {
            let doubted = member.entry.status == Status::Unverified && !newer && !self.busy && !self.closing;
            if doubted && self.reported(member) {
                member.entry = marked(member.entry.clone(), Status::Current, "");
            }
            return Continue(());
        }
        if self.kept(member) {
            self.code(ALREADY_CURRENT, name);
            if self.pods().is_some_and(|pods| images(pods, name).count() == pods.len()) {
                member.entry.pin.clone_from(&member.written);
            }
            member.entry.status = Status::Current;
            return Continue(());
        }
        if self.unable(member.container) && !(gone && self.down()) {
            return Continue(());
        }
        self.repairs.insert(name.to_string());
        Break(Some(marked(member.entry.clone(), Status::Pending, REPAIR)))
    }

    fn reported(&mut self, member: &Member) -> bool {
        let (name, entry, repository) = (member.container.name.as_str(), &member.entry, member.reference.name());
        let known = [self.named(&entry.content), vec![entry.applied.clone()]].concat();
        let runs = |(found, digest): (String, String)| found == repository && known.contains(&digest);
        let all = |pods: &[Pod]| {
            !pods.is_empty() && images(pods, name).flatten().filter(|image| runs(image.clone())).count() == pods.len()
        };
        self.pods().is_some_and(all)
    }

    pub(super) fn unable(&mut self, container: &Container) -> bool {
        let needy = !container.always() && !self.served();
        if needy || !container.always() && self.told.contains(PULL_NEEDED) {
            self.code(PULL_NEEDED, &container.name);
        }
        needy
    }

    pub(super) fn stranded(&mut self, member: &Member) -> bool {
        let Member { container, reference, written, entry } = member;
        let other = if entry.candidate.is_empty() { *written != entry.applied } else { self.down() };
        let asked = !self.monitor && !written.is_empty() && other;
        let stuck = asked && self.pods().is_some_and(|pods| waits(pods, &container.name));
        let exact = Reference { tag: written.clone(), ..reference.clone() };
        stuck && matches!(self.digest(&exact), Some(Err(Class::NotFound | Class::Unauthorized)))
    }

    fn calm(&self, entry: &Entry) -> bool {
        let w = self.input.workload;
        let moving = self.busy && w.observed >= w.generation;
        let usual = matches!(entry.status, Status::Current | Status::Pending | Status::Unverified);
        !self.monitor && !moving && usual && entry.candidate.is_empty() && entry.reason != ROLLED_BACK
    }

    fn unsettled(&self, member: &Member) -> bool {
        let Member { container, written, entry, .. } = member;
        let left = written.is_empty() && !entry.pin.is_empty();
        cached(container) && left && self.calm(entry) && entry.verdict == Verdict::Good
    }

    fn strayed(&mut self, member: &Member) -> bool {
        let (now, Member { container, reference, entry, .. }) = (self.input.now, member);
        let fresh = entry.healed_at < entry.applied_at && !entry.previous.is_empty();
        let rested =
            now >= entry.applied_at.saturating_add(self.cooldown) && now >= entry.healed_at.saturating_add(WEEK);
        let due = entry.verdict == Verdict::Good && (fresh || rested);
        let Some(pods) = (cached(container) && self.calm(entry) && due).then(|| self.pods()).flatten() else {
            return false;
        };
        let inside = state::digests(&entry.content);
        let other = own(pods, &container.name, &reference.name())
            .into_iter()
            .filter(|digest| *digest != entry.applied && !inside.contains(digest));
        let found = other.take(LOOKUPS).map(|digest| self.akin(reference, &digest, &entry.content, true));
        found.collect::<Vec<_>>().into_iter().flatten().any(|like| match like {
            Like::Other => true,
            Like::Unknown => fresh,
            _ => false,
        })
    }
}
