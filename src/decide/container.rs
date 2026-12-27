use super::codes::{ALREADY_CURRENT, COOLING, INVALID_IMAGE, NO_PLATFORM, NODE_TAG, PINNED, PULL_NEEDED, PULL_POLICY};
use super::codes::{RECALLED, REPAIR, RETRY, ROLLED_BACK, ROLLOUT_LIMIT, SHORT_NAME, STUCK};
use super::entries::{marked, settle, withheld};
use super::members::{read, short};
use super::pods::images;
use super::{DAY, Field, Member, Run};
use crate::kube::{Container, Pod};
use crate::report::{self, Report};
use crate::state::{self, Entry, Status, Verdict};
use crate::{clock, rollout};
use std::ops::ControlFlow::{self, Break, Continue};

const WAITS: [&str; 4] = ["", COOLING, ROLLOUT_LIMIT, REPAIR];

pub(super) type Early<T> = ControlFlow<Option<Entry>, T>;

pub(super) fn sure<T>(answer: Option<T>) -> Early<T> {
    answer.map_or(Break(None), Continue)
}

impl<'a> Run<'a> {
    pub(super) fn container(&mut self, container: &'a Container, stored: Option<&Entry>) -> Option<Entry> {
        match self.look(container, stored) {
            Continue(entry) | Break(Some(entry)) => Some(entry),
            Break(None) => self.said(container, stored),
        }
    }

    fn said(&mut self, container: &Container, stored: Option<&Entry>) -> Option<Entry> {
        let known = read(container).map(|(reference, _)| (reference.tagged(), short(container, &reference)));
        let (image, bare) = known.unwrap_or_default();
        let lasting = |entry: &&Entry| entry.reason == NO_PLATFORM || entry.reason == SHORT_NAME && bare;
        let held = |entry: &&Entry| entry.image == image && entry.applied.is_empty() && entry.status == Status::Held;
        let entry = stored.filter(held).filter(lasting)?;
        self.code(&entry.reason, &container.name);
        Some(entry.clone())
    }

    fn look(&mut self, container: &'a Container, stored: Option<&Entry>) -> Early<Entry> {
        let name = container.name.as_str();
        let mut member = self.opened(container, stored)?;
        let field = self.allowed(&mut member)?;
        self.certain(&member)?;
        let tag = self.asked(&member)?;
        let fresh = self.compared(&mut member, tag)?;
        let usable = !self.relevant(&member.entry.candidate_content).is_empty();
        if usable {
            sure(self.pods())?;
            if self.runs(&member) {
                self.code(ALREADY_CURRENT, name);
                return Continue(member.arrived(self.input.now));
            }
            if self.taken_back(&member, stored, fresh) {
                return Continue(self.left(member));
            }
        }
        let stranded = self.stranded(&member);
        self.stranded.extend((usable && stranded).then(|| name.to_string()));
        if usable && fresh {
            self.announce(&member, stranded);
        }
        self.mended(&mut member, field, stranded)?;
        self.settled(member, field, usable, fresh)
    }

    pub(super) fn hold<T>(&mut self, code: &str, container: &str, entry: Entry) -> Early<T> {
        self.code(code, container);
        Break(Some(marked(entry, Status::Held, code)))
    }

    fn keep(&mut self, container: &Container, entry: Entry) -> Option<Entry> {
        if entry.applied.is_empty() {
            return None;
        }
        let (held, pulls) = (withheld(&entry), !container.always());
        for (code, more) in [(PULL_NEEDED, true), (NODE_TAG, entry.failed_at > 0)] {
            if held == Some(code) || pulls && more && self.told.contains(code) {
                self.code(code, &container.name);
            }
        }
        let (pending, end) = (entry.status == Status::Pending, self.eligible(&entry).saturating_add(DAY));
        if pending && self.out.needs.is_empty() && self.input.now >= end {
            return Some(marked(entry, Status::Held, STUCK));
        }
        self.blocked |= pending;
        Some(entry)
    }

    fn opened(&mut self, container: &'a Container, stored: Option<&Entry>) -> Early<Member<'a>> {
        let name = container.name.as_str();
        let Some((reference, written)) = read(container) else {
            return self.hold(INVALID_IMAGE, name, Entry::default());
        };
        let image = reference.tagged();
        let known = stored.filter(|entry| entry.image == image && !entry.applied.is_empty()).cloned();
        if !written.is_empty() && (reference.tag.is_empty() || !self.ours(container, &written, known.as_ref())) {
            self.frozen |= known.is_some();
            let undone = |entry: Entry| {
                let verdict = if written == entry.applied { entry.verdict } else { Verdict::Undone };
                Entry { verdict, ..entry }
            };
            return self.hold(PINNED, name, known.map(undone).unwrap_or_default());
        }
        let mut entry = known.unwrap_or(Entry { image, ..Entry::default() });
        if entry.applied.is_empty() || entry.applied == written || written.is_empty() && container.always() {
            entry.pin.clone_from(&written);
        }
        let Entry { applied_at, since, first, failed_at, healed_at, repair_failed_at, .. } = &mut entry;
        for time in [applied_at, since, first, failed_at, healed_at, repair_failed_at] {
            *time = self.input.now.min(*time);
        }
        Continue(Member { container, reference, written, entry })
    }

    fn allowed(&mut self, member: &mut Member) -> Early<Field> {
        let (w, name) = (self.input.workload, member.container.name.as_str());
        let (field, never) = (self.field(member), !self.monitor && member.container.never());
        let works = rollout::complete(w) && rollout::up(w) > 0 && !member.written.is_empty();
        let entry = &mut member.entry;
        entry.verdict = match field {
            Field::Kept if works && entry.verdict == Verdict::Undone => Verdict::Good,
            Field::Undone => Verdict::Undone,
            Field::Kept => entry.verdict,
        };
        if never {
            return self.hold(PULL_POLICY, name, entry.clone());
        }
        let field = if self.monitor { Field::Kept } else { field };
        if field == Field::Undone {
            self.code(ROLLED_BACK, name);
        }
        Continue(field)
    }

    fn certain(&mut self, member: &Member) -> Early<()> {
        let name = member.container.name.as_str();
        if !member.short() || !member.entry.applied.is_empty() {
            return Continue(());
        }
        self.settling(self.unstarted(name))?;
        let hub = |(repository, _): (String, String)| repository == member.reference.name();
        if images(sure(self.pods())?, name).all(|image| image.is_some_and(hub)) {
            return Continue(());
        }
        self.hold(SHORT_NAME, name, member.entry.clone())
    }

    fn asked(&mut self, member: &Member) -> Early<String> {
        let (input, entry) = (self.input, &member.entry);
        let answered = matches!(input.lookups.digests.get(&member.reference.tagged()), Some(Ok(_)));
        let none = !answered && input.pods.is_some_and(<[Pod]>::is_empty);
        if let Some(code) = rollout::skip(input.workload).filter(|_| none) {
            self.code(code, "");
            return Break(Some(entry.clone()).filter(|entry| !entry.applied.is_empty()));
        }
        if let Some(tag) = self.tag(&member.reference, &member.container.name) {
            return Continue(tag);
        }
        Break(self.keep(member.container, entry.clone()))
    }

    fn compared(&mut self, member: &mut Member, tag: String) -> Early<bool> {
        if member.entry.applied.is_empty() {
            member.entry = self.first(member, &tag)?;
            return Continue(!member.entry.candidate.is_empty());
        }
        let entry = member.entry.clone();
        if tag == entry.applied {
            member.entry = settle(entry);
            return Continue(false);
        }
        let stays = tag == entry.candidate;
        let known = if stays {
            Some(entry.candidate_content.clone())
        } else {
            self.known(&member.reference, &tag, &member.container.name)
        };
        let Some(content) = known else {
            return Break(self.keep(member.container, entry));
        };
        if self.same(&content, &entry.content) {
            let content = state::aliased(content, &entry, &tag);
            member.entry = settle(Entry { applied: tag, content, ..entry });
            return Continue(false);
        }
        let fresh = !stays && (entry.candidate.is_empty() || !self.same(&content, &entry.candidate_content));
        let entry = Entry { candidate: tag, candidate_content: content, ..entry };
        member.entry = if fresh { self.renewed(entry) } else { entry };
        Continue(fresh)
    }

    fn renewed(&self, entry: Entry) -> Entry {
        let (now, usual) = (self.input.now, matches!(entry.status, Status::Pending | Status::Current));
        let moving = usual && WAITS.contains(&entry.reason.as_str()) && entry.first > 0;
        Entry { since: now, first: if moving { entry.first } else { now }, failed_at: 0, ..entry }
    }

    fn taken_back(&self, member: &Member, stored: Option<&Entry>, fresh: bool) -> bool {
        let entry = &member.entry;
        let refused = entry.status == Status::Held && entry.reason == ROLLED_BACK;
        let recalled = |stored: &Entry| stored.image == entry.image && stored.reason == RECALLED;
        let taken = match self.last(&member.container.name, &entry.image) {
            Some(past) => past.same(&entry.candidate, &self.relevant(&entry.candidate_content)),
            None => stored.map_or(self.recalled, recalled),
        };
        refused && !fresh || !self.monitor && taken
    }

    fn left(&mut self, member: Member) -> Entry {
        if !member.restarts() || !self.busy {
            self.code(ROLLED_BACK, &member.container.name);
        }
        self.withdrawn(member)
    }

    fn announce(&mut self, member: &Member, stranded: bool) {
        let (container, entry) = (member.container.name.clone(), &member.entry);
        let eligible = if stranded { self.input.now } else { self.eligible(entry) };
        let when = match (self.reserve, self.monitor) {
            (Some(text), _) => text.to_string(),
            (None, true) if self.input.grouped => "with its group".to_string(),
            (None, true) => "monitor only".to_string(),
            (None, false) => format!("eligible at {}", clock::format(eligible)),
        };
        let (old, new, image) = (entry.applied.clone(), entry.candidate.clone(), entry.image.clone());
        let text = format!("{container}: {image} {old} to {new}, {when}");
        self.report(report::UPDATE_AVAILABLE, text, Report { container, image, old, new, ..Report::default() });
    }

    fn settled(&mut self, member: Member, field: Field, usable: bool, fresh: bool) -> Early<Entry> {
        let (name, pulls, entry) = (member.container.name.as_str(), !member.container.always(), member.entry);
        if entry.candidate.is_empty() {
            let lasting = matches!(entry.status, Status::Failed | Status::Unverified);
            return Continue(match field {
                Field::Undone => marked(entry, Status::Current, ROLLED_BACK),
                _ if lasting => entry,
                _ => marked(entry, Status::Current, ""),
            });
        }
        if !usable {
            return self.hold(NO_PLATFORM, name, entry);
        }
        if self.monitor {
            return Continue(marked(entry, Status::Available, ""));
        }
        if self.unable(member.container) && !self.stranded.contains(name) {
            return Break(Some(marked(entry, Status::Held, PULL_NEEDED)));
        }
        let (now, held) = (self.input.now, entry.status == Status::Held && entry.reason == NODE_TAG);
        if !fresh && pulls && entry.failed_at > 0 && (held || self.told.contains(NODE_TAG)) {
            self.code(NODE_TAG, name);
        }
        if !fresh && pulls && held && now < self.again(name, &entry) {
            return Break(Some(entry));
        }
        let reason = if entry.failed_at > 0 { RETRY } else { COOLING };
        Continue(marked(entry, Status::Pending, reason))
    }
}
