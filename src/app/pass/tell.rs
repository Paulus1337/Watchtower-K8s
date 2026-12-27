use super::Pass;
use crate::app::lock;
use crate::app::log::{Level, cause};
use crate::http::{Failure, Request, Transport};
use crate::report::{self, Metrics, Report};
use crate::rollout::Roll;
use crate::state::Status;
use std::collections::BTreeMap;
use std::sync::Mutex;

fn tally(statuses: &BTreeMap<Status, u64>, status: Status) -> u64 {
    statuses.get(&status).copied().unwrap_or_default()
}

fn post(transport: &dyn Transport, url: &str, kind: &str, body: Vec<u8>) -> Result<(), String> {
    let headers = vec![("Content-Type".to_string(), kind.to_string())];
    let request = Request { method: "POST", url: url.to_string(), headers, body, timeout: 10, ..Request::default() };
    match transport.send(&request) {
        Ok(response) if (200..=299).contains(&response.status) => Ok(()),
        Ok(response) => Err(format!("status {}", response.status)),
        Err(Failure::Network(text)) => Err(text),
        Err(Failure::Refused) => Err("refused".to_string()),
        Err(Failure::TooLarge) => Err("toolarge".to_string()),
    }
}

impl Pass<'_, '_> {
    pub(super) fn tell(&mut self, roll: Option<Roll>, reports: Vec<Report>) {
        let rolled = roll.map_or(0, |roll| roll.rolled.len() as u64);
        self.told.started += u64::from(rolled > 0);
        self.memory.rolled += rolled;
        reports.into_iter().for_each(|report| self.emit(report));
    }

    fn emit(&mut self, report: Report) {
        self.log.put(Level::named(report.level()), &report.line());
        if report.reason == report::NOTE {
            return;
        }
        *self.told.counts.entry(report.reason).or_default() += 1;
        let kept = self.told.kept.entry((report.namespace.clone(), report.failure())).or_default();
        *kept += 1;
        if *kept > report::SHARE {
            return;
        }
        if !self.config.dry_run
            && let Err(failure) = self.api.event(&report.event())
            && self.told.mute.insert(report.namespace.clone())
        {
            let pairs = [("namespace", report.namespace.as_str()), ("error", &cause(&failure))];
            self.log.say(Level::Warn, "event not sent", &pairs);
        }
        self.told.reports.push(report);
    }

    pub(super) fn close(&mut self, metrics: &Mutex<Metrics>, hook: Option<Result<(&dyn Transport, &str), String>>) {
        let mut statuses: BTreeMap<Status, u64> = BTreeMap::new();
        for status in self.memory.statuses.values().flatten() {
            *statuses.entry(*status).or_default() += 1;
        }
        if self.full && !self.stopped {
            self.summary(&statuses);
        }
        let due = !self.told.reports.is_empty() && !self.config.dry_run;
        if let Some(Err(text)) = hook.as_ref().filter(|_| self.full && !due) {
            self.log.say(Level::Warn, "webhook not ready", &[("error", text)]);
        }
        let unsent = hook.filter(|_| due).map_or(0, |hook| self.notify(hook));
        let count = |reason: &str| self.told.counts.get(reason).copied().unwrap_or_default();
        let mut metrics = lock(metrics);
        metrics.started += self.told.started;
        metrics.completed += count(report::UPDATED);
        metrics.unverified += count(report::UPDATE_UNVERIFIED);
        metrics.rollouts_failed += count(report::UPDATE_FAILED);
        metrics.notify_errors += unsent;
        metrics.registry = self.registry.counts();
        metrics.scanned = statuses.values().sum();
        (metrics.updated, metrics.failed) = (self.memory.rolled, tally(&statuses, Status::Failed));
        metrics.statuses = statuses;
    }

    fn summary(&mut self, statuses: &BTreeMap<Status, u64>) {
        let numbers = Status::ALL.map(|status| (status.name(), tally(statuses, status).to_string()));
        let (workloads, containers) =
            (self.memory.statuses.len().to_string(), statuses.values().sum::<u64>().to_string());
        let head = [("workloads", workloads.as_str()), ("containers", containers.as_str())];
        let tail = numbers.iter().map(|(name, count)| (*name, count.as_str()));
        self.log.say(Level::Info, "summary", &head.into_iter().chain(tail).collect::<Vec<_>>());
    }

    fn notify(&mut self, hook: Result<(&dyn Transport, &str), String>) -> u64 {
        let total = self.told.counts.values().sum::<u64>() as usize;
        let (kind, body) = report::webhook(&self.told.reports, total, self.config.notify_text);
        let sent = hook.and_then(|(transport, url)| post(transport, url, kind, body));
        if let Err(text) = &sent {
            self.log.say(Level::Warn, "webhook not sent", &[("error", text)]);
        }
        u64::from(sent.is_err())
    }
}
