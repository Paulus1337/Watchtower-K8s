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

    pub(super) fn content(&mut self, reference: &Reference, digest: &str) -> Option<Result<Vec<String>, Class>> {
        let answer = self.input.lookups.contents.get(&(reference.name(), digest.to_string()));
        if answer.is_none() {
            self.need(Need::Content(reference.clone(), digest.to_string()));
        }
        answer.map(|answer| checked(answer, |content| content.iter().all(|entry| state::valid(entry))))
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
