use super::codes::{IMAGE_ID_UNKNOWN, NO_PLATFORM, NOT_RUNNING, NOT_SETTLED, SHORT_NAME, STATE_LOST};
use super::container::{Early, sure};
use super::members::cached;
use super::pods::{foreign, idle, loaded, own, running};
use super::{Member, Run};
use crate::kube::Pod;
use crate::registry::Class;
use crate::rollout;
use crate::state::{self, Entry, Verdict};
use std::collections::BTreeSet;
use std::ops::ControlFlow::{Break, Continue};

type Image = (String, Vec<String>);

enum Seen {
    Older(String),
    Digests(Vec<String>),
}

impl Run<'_> {
    pub(super) fn unstarted(&self, container: &str) -> bool {
        self.input.pods.is_some_and(|pods| idle(pods, container))
    }

    pub(super) fn settling(&mut self, idle: bool) -> Early<()> {
        let skip = rollout::skip(self.input.workload);
        let moving = self.busy && !self.broken && !(self.monitor && skip.is_some());
        let Some(code) = moving.then_some(NOT_SETTLED).or(idle.then_some(NOT_RUNNING)) else {
            return Continue(());
        };
        self.code(skip.unwrap_or(code), "");
        Break(None)
    }

    pub(super) fn first(&mut self, member: &Member, tag: &str) -> Early<Entry> {
        let Member { container, reference, written, entry } = member;
        let (now, name) = (self.input.now, container.name.as_str());
        self.settling(written.is_empty() && self.unstarted(name))?;
        let new = self.known(reference, tag, name);
        let pods = sure(self.pods())?;
        let new = sure(new)?;
        let shown = if written.is_empty() { pods } else { &[] };
        let (applied, content) = (tag.to_string(), new.clone());
        let baseline = Entry { applied, content, applied_at: now, ..entry.clone() };
        let Some(seen) = self.seen(member, tag, &new, shown)? else {
            self.code(IMAGE_ID_UNKNOWN, name);
            return Continue(baseline);
        };
        if self.relevant(&new).is_empty() {
            return self.hold(NO_PLATFORM, name, entry.clone());
        }
        let older = match seen {
            Seen::Older(id) => Some((id.clone(), vec![state::image(&id)])),
            Seen::Digests(seen) => self.older(member, tag, &new, shown, &seen)?,
        };
        let Some((applied, content)) = older else {
            return Continue(baseline);
        };
        if self.last(name, &entry.image).is_some_and(|past| past.applied == tag) {
            self.code(STATE_LOST, name);
            let verdict = if cached(container) { Verdict::Undone } else { baseline.verdict };
            return Continue(Entry { verdict, ..baseline });
        }
        let (candidate, candidate_content) = (tag.to_string(), new);
        Continue(Entry { applied, content, candidate, candidate_content, since: now, first: now, ..entry.clone() })
    }

    fn seen(&mut self, member: &Member, tag: &str, new: &[String], pods: &[Pod]) -> Early<Option<Seen>> {
        let (name, repository) = (member.container.name.as_str(), member.reference.name());
        if !member.written.is_empty() {
            return Continue(Some(Seen::Digests(vec![member.written.clone()])));
        }
        let loaded = loaded(pods, name);
        let ids = sure(self.ids(&loaded, &member.reference, tag, new))?;
        let mut ids = sure(ids.map_err(|class| self.failed(class, name)).ok())?;
        ids.extend(foreign(pods, name, &repository).into_iter().map(|digest| (digest.clone(), digest)));
        if let Some(id) = loaded.into_iter().find(|id| !ids.contains_key(id)) {
            return Continue(Some(Seen::Older(id)));
        }
        let seen: Option<Vec<String>> = running(pods, name, &repository, &ids).into_iter().collect();
        Continue(seen.map(Seen::Digests))
    }

    fn older(
        &mut self,
        member: &Member,
        tag: &str,
        new: &[String],
        pods: &[Pod],
        seen: &[String],
    ) -> Early<Option<Image>> {
        let (name, repository, inside) = (member.container.name.as_str(), member.reference.name(), state::digests(new));
        let (own, strange) = (own(pods, name, &repository), foreign(pods, name, &repository));
        let alien = |digest: &String| strange.contains(digest) && !own.contains(digest);
        let other: BTreeSet<&String> =
            seen.iter().filter(|digest| *digest != tag && !inside.contains(digest)).collect();
        let found = other.into_iter().map(|digest| Some((digest, self.content(&member.reference, digest)?)));
        let found: Vec<_> = found.collect();
        let mut older: Vec<Image> = Vec::new();
        for (digest, old) in sure(found.into_iter().collect::<Option<Vec<_>>>())? {
            match old {
                Ok(old) if self.same(&old, new) => {}
                Ok(old) => older.push((digest.clone(), old)),
                Err(Class::NotFound | Class::Unauthorized) if alien(digest) => self.code(IMAGE_ID_UNKNOWN, name),
                Err(Class::NotFound | Class::Unauthorized) if member.written.is_empty() && member.short() => {
                    return self.hold(SHORT_NAME, name, member.entry.clone());
                }
                Err(Class::NotFound | Class::Unauthorized) => older.push((digest.clone(), Vec::new())),
                Err(class) => {
                    self.failed(class, name);
                    return Break(None);
                }
            }
        }
        let common =
            |(digest, content): &Image| (!content.is_empty(), seen.iter().filter(|seen| *seen == digest).count());
        Continue(older.into_iter().max_by_key(common))
    }
}
