use super::pods::Ids;
use super::{Need, Run};
use crate::reference::{self, Reference};
use crate::registry::{Class, Error};
use crate::state;

fn checked<T: Clone>(answer: &Result<T, Error>, valid: impl Fn(&T) -> bool) -> Result<T, Class> {
    match answer {
        Ok(value) if valid(value) => Ok(value.clone()),
        Ok(_) => Err(Class::Registry),
        Err(error) => Err(error.class),
    }
}

pub(super) enum Like {
    Same,
    Other,
    Unknown,
    Unread,
}

impl Run<'_> {
    pub(super) fn relevant(&self, content: &[String]) -> Vec<String> {
        state::relevant(content, self.input.platforms)
    }

    pub(super) fn same(&self, one: &[String], other: &[String]) -> bool {
        let relevant = self.relevant(one);
        !relevant.is_empty() && relevant == self.relevant(other)
    }

    pub(super) fn digest(&mut self, reference: &Reference) -> Option<Result<String, Class>> {
        let answer = self.input.lookups.digests.get(&reference.tagged());
        if answer.is_none() {
            self.need(Need::Digest(reference.clone()));
        }
        answer.map(|answer| checked(answer, |digest| reference::is_digest(digest)))
    }

    pub(super) fn tag(&mut self, reference: &Reference, container: &str) -> Option<String> {
        self.digest(reference)?.map_err(|class| self.failed(class, container)).ok()
    }

    pub(super) fn answered(&self, reference: &Reference, digest: &str) -> Option<Result<Vec<String>, Class>> {
        let answer = self.input.lookups.contents.get(&(reference.name(), digest.to_string()));
        answer.map(|answer| checked(answer, |content| content.iter().all(|entry| state::valid(entry))))
    }

    pub(super) fn content(&mut self, reference: &Reference, digest: &str) -> Option<Result<Vec<String>, Class>> {
        let answer = self.answered(reference, digest);
        if answer.is_none() {
            self.need(Need::Content(reference.clone(), digest.to_string()));
        }
        answer
    }

    pub(super) fn refused(&self, reference: &Reference) -> bool {
        matches!(self.input.lookups.digests.get(&reference.tagged()), Some(Err(_)))
    }

    fn looked(&mut self, reference: &Reference, digest: &str, ask: bool) -> Option<Result<Vec<String>, Class>> {
        if ask { self.content(reference, digest) } else { self.answered(reference, digest) }
    }

    fn configs(&mut self, reference: &Reference, content: &[String], ask: bool) -> Option<Result<Vec<String>, Class>> {
        let own = state::ids(content);
        if !own.is_empty() {
            return Some(Ok(own));
        }
        let parts = self.relevant(content);
        let found: Vec<_> = parts.iter().map(|part| self.looked(reference, part, ask)).collect();
        let found = found.into_iter().collect::<Option<Result<Vec<_>, _>>>()?;
        Some(found.map(|found| found.iter().flat_map(|content| state::ids(content)).collect()))
    }

    pub(super) fn named(&self, content: &[String]) -> Vec<String> {
        [self.relevant(content), state::aliases(content)].concat()
    }

    pub(super) fn akin(&mut self, reference: &Reference, digest: &str, content: &[String], ask: bool) -> Option<Like> {
        let wanted = self.relevant(content);
        if self.named(content).iter().any(|part| part == digest) {
            return Some(Like::Same);
        }
        let unread = |class: Class| if matches!(class, Class::NotFound) { Like::Unknown } else { Like::Unread };
        let seen = match self.looked(reference, digest, ask)? {
            Ok(seen) => seen,
            Err(class) => return Some(unread(class)),
        };
        if self.relevant(&seen).iter().any(|part| wanted.contains(part)) {
            return Some(Like::Same);
        }
        let (mine, theirs) = (self.configs(reference, content, ask), self.configs(reference, &seen, ask));
        Some(match (mine?, theirs?) {
            (Err(_), _) => Like::Unread,
            (Ok(mine), Ok(theirs)) if theirs.iter().any(|id| mine.contains(id)) => Like::Same,
            (Ok(mine), Ok(theirs)) if mine.is_empty() || theirs.is_empty() => Like::Unknown,
            (_, Ok(_)) => Like::Other,
            (_, Err(class)) => unread(class),
        })
    }

    pub(super) fn known(&mut self, reference: &Reference, digest: &str, container: &str) -> Option<Vec<String>> {
        let content = self.content(reference, digest)?;
        content.map_err(|class| self.failed(class, container)).ok()
    }

    pub(super) fn ids(
        &mut self,
        loaded: &[String],
        reference: &Reference,
        digest: &str,
        content: &[String],
    ) -> Option<Result<Ids, Class>> {
        let digests = self.relevant(content);
        let asked = digests.iter().filter(|_| !loaded.is_empty());
        let found: Vec<_> = asked.map(|digest| self.content(reference, digest)).collect();
        let found = found.into_iter().collect::<Option<Result<Vec<_>, _>>>()?;
        let named = |(content, digest): (&Vec<String>, &String)| Some((state::ids(content).pop()?, digest.clone()));
        let own = digests.iter().cloned().chain([digest.to_string()]).map(|digest| (digest.clone(), digest));
        Some(found.map(|found| own.chain(found.iter().zip(&digests).filter_map(named)).collect()))
    }
}
