use super::{Pass, SPENT};
use crate::STATE;
use crate::app::log::{Level, cause};
use crate::decide::{self, Input, Lookups, Need, Output, PULL_SECRET_FORBIDDEN};
use crate::keyring::{Credential, Keyring};
use crate::kube::{Failure, Pod, Workload};
use crate::reference::Reference;
use crate::registry::{Class, Error, Registry};
use std::collections::{BTreeSet, HashMap};

const ROUNDS: u32 = 8;
const SECRETS: usize = 16;

pub(super) struct Unit {
    pub(super) workload: Workload,
    pub(super) pods: Option<Vec<Pod>>,
    lookups: Lookups,
    pub(super) extra: Vec<String>,
    keyring: Option<Keyring>,
    pub(super) grouped: bool,
}

impl Pass<'_, '_> {
    pub(super) fn visit(&mut self, known: &Workload, capacity: bool) -> bool {
        match self.unit(known) {
            Some(Some(mut unit)) => {
                let out = self.rounds(&mut unit, capacity);
                out.is_some_and(|out| self.commit(&unit.workload, out, capacity))
            }
            found => found.is_some(),
        }
    }

    pub(super) fn unit(&mut self, known: &Workload) -> Option<Option<Unit>> {
        let mut workload = match self.api.get(known) {
            Ok(fresh) if fresh.uid == known.uid && decide::watched(&fresh, self.config.all) => fresh,
            Ok(_) | Err(Failure::Gone) => {
                self.memory.open.remove(&known.uid);
                self.memory.halted.remove(&known.uid);
                self.memory.statuses.remove(&known.uid);
                return Some(None);
            }
            Err(failure) => {
                self.trouble("workload not read", known, &failure);
                return None;
            }
        };
        self.resolve(&workload);
        let kept = self.memory.states.get(&workload.uid).map(|state| (STATE.to_string(), state.clone()));
        workload.annotations.extend(kept);
        let (lookups, extra) = (Lookups::default(), Vec::new());
        Some(Some(Unit { workload, pods: None, lookups, extra, keyring: None, grouped: false }))
    }

    pub(super) fn rounds(&mut self, unit: &mut Unit, capacity: bool) -> Option<Output> {
        let (uid, namespace) = (unit.workload.uid.clone(), unit.workload.namespace.clone());
        let halted = self.memory.halted.iter().any(|(other, place)| *other != uid && *place == namespace);
        let pull = self.config.pull_first && !self.memory.refusing.contains_key(&uid);
        let asks = self.full || capacity || decide::pulling(&decide::stored(&unit.workload));
        let since = self.memory.open.get(&uid).map_or(self.log.now, |open| open.since);
        let (none, mut left) = (HashMap::new(), ROUNDS);
        loop {
            let out = decide::evaluate(&Input {
                now: self.log.now,
                since,
                workload: &unit.workload,
                pods: unit.pods.as_deref(),
                platforms: &self.memory.platforms,
                lookups: &unit.lookups,
                lost: &self.memory.lost,
                streaks: self.memory.streaks.get(&uid).unwrap_or(&none),
                extra: &unit.extra,
                halted,
                capacity,
                pull,
                grouped: unit.grouped,
                settings: &self.settings,
            });
            left -= 1;
            let wanted = |need: &&Need| left > 0 && (asks || !matches!(need, Need::Digest(_)));
            let needs: Vec<Need> = out.needs.iter().filter(wanted).cloned().collect();
            if needs.is_empty() {
                return Some(out);
            }
            for need in needs {
                self.answer(unit, need)?;
            }
        }
    }

    fn answer(&mut self, unit: &mut Unit, need: Need) -> Option<()> {
        match need {
            Need::Pods => self.pods(unit)?,
            Need::Digest(reference) => {
                let (credentials, name) = (self.unlock(unit, &reference)?, reference.tagged());
                let found = self.ask(&unit.workload.namespace, &name, |registry, now| {
                    registry.digest(&reference, &credentials, now)
                });
                unit.lookups.digests.insert(name, found);
            }
            Need::Content(reference, digest) => {
                let (credentials, name) = (self.unlock(unit, &reference)?, reference.name());
                let found = self.ask(&unit.workload.namespace, &format!("{name}@{digest}"), |registry, now| {
                    registry.content(&reference, &digest, &credentials, now)
                });
                unit.lookups.contents.insert((name, digest), found);
            }
        }
        Some(())
    }

    pub(super) fn pods(&mut self, unit: &mut Unit) -> Option<()> {
        if unit.pods.is_none() {
            let listed = self.api.pods(&unit.workload);
            unit.pods = listed.map_err(|failure| self.trouble("pods not listed", &unit.workload, &failure)).ok();
        }
        unit.pods.as_ref().map(|_| ())
    }

    fn unlock(&mut self, unit: &mut Unit, reference: &Reference) -> Option<Vec<Credential>> {
        if self.halt() {
            return None;
        }
        if unit.keyring.is_none() {
            let mut keyring = Keyring::default();
            if self.config.pull_secrets {
                self.pods(unit)?;
                self.secrets(unit, &mut keyring);
            }
            keyring.extend(self.auth.clone());
            unit.keyring = Some(keyring);
        }
        unit.keyring.as_ref().map(|keyring| keyring.lookup(reference))
    }

    fn secrets(&mut self, unit: &mut Unit, keyring: &mut Keyring) {
        let names: BTreeSet<&String> = unit.pods.iter().flatten().flat_map(|pod| &pod.secrets).collect();
        let (namespace, mut refused) = (unit.workload.namespace.as_str(), false);
        for name in names.into_iter().take(SECRETS) {
            let secret = self.api.secret(namespace, name);
            let found = secret.and_then(|secret| Keyring::parse(&secret.data, secret.legacy).map_err(Failure::Invalid));
            match found {
                Ok(found) => keyring.extend(found),
                Err(Failure::Forbidden) => refused = true,
                Err(failure) => {
                    let pairs = [("namespace", namespace), ("name", name), ("error", &cause(&failure))];
                    self.log.say(Level::Warn, "pull secret not read", &pairs);
                }
            }
        }
        unit.extra.extend(refused.then(|| PULL_SECRET_FORBIDDEN.to_string()));
    }

    fn ask<T>(
        &mut self,
        namespace: &str,
        image: &str,
        lookup: impl FnOnce(&mut Registry, u64) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.charge(namespace, 1) {
            return Err(Error { class: Class::Budget, detail: SPENT.to_string() });
        }
        let before = self.registry.counts();
        let found = lookup(self.registry, (self.wall)());
        let failed = |error: &Error| (Level::Warn, error.class.name(), error.detail.clone());
        let (level, result, detail) = found.as_ref().err().map_or((Level::Debug, "ok", String::new()), failed);
        if before != self.registry.counts() {
            self.log.say(level, "lookup", &[("image", image), ("result", result), ("detail", &detail)]);
        }
        found
    }
}
