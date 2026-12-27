use crate::clock;
use crate::kube::{Event, Kind, NOTE as NOTE_LIMIT, cut};
use crate::registry::Counts;
use crate::state::Status;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub const UPDATE_AVAILABLE: &str = "UpdateAvailable";
pub const UPDATING: &str = "Updating";
pub const UPDATED: &str = "Updated";
pub const UPDATE_UNVERIFIED: &str = "UpdateUnverified";
pub const UPDATE_FAILED: &str = "UpdateFailed";
pub const UPDATE_ROLLED_BACK: &str = "UpdateRolledBack";
pub const ROLLBACK_FAILED: &str = "RollbackFailed";
pub const SKIPPED: &str = "Skipped";
pub const NOTE: &str = "Note";

pub(crate) const FIELD_LIMIT: usize = 512;
const WEBHOOK_LIMIT: usize = 16_000;
const TEXT_LIMIT: usize = 4000;
const CONTENT_LIMIT: usize = 2000;
const MORE: usize = 32;
pub(crate) const SHARE: usize = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub reason: &'static str,
    pub kind: Kind,
    pub namespace: String,
    pub name: String,
    pub uid: String,
    pub container: String,
    pub image: String,
    pub old: String,
    pub new: String,
    pub text: String,
    pub time: u64,
}

impl Report {
    pub fn failure(&self) -> bool {
        matches!(self.reason, UPDATE_UNVERIFIED | UPDATE_FAILED | UPDATE_ROLLED_BACK | ROLLBACK_FAILED)
    }

    pub fn warning(&self) -> bool {
        self.failure() || self.reason == SKIPPED
    }

    pub fn level(&self) -> &'static str {
        match self.reason {
            NOTE => "debug",
            _ if self.warning() => "warn",
            _ => "info",
        }
    }

    pub fn action(&self) -> &'static str {
        match self.reason {
            UPDATING => "Update",
            UPDATED | UPDATE_UNVERIFIED | UPDATE_FAILED | UPDATE_ROLLED_BACK | ROLLBACK_FAILED => "Track",
            _ => "Check",
        }
    }

    fn bounded(&self) -> Report {
        let short = |value: &str| cut(value, FIELD_LIMIT);
        Report {
            reason: self.reason,
            kind: self.kind,
            namespace: short(&self.namespace),
            name: short(&self.name),
            uid: short(&self.uid),
            container: short(&self.container),
            image: short(&self.image),
            old: short(&self.old),
            new: short(&self.new),
            text: cut(&self.text, NOTE_LIMIT),
            time: self.time,
        }
    }

    pub fn line(&self) -> String {
        let report = self.bounded();
        let kind = if report.name.is_empty() { "" } else { report.kind.name() };
        let pairs = [
            ("kind", kind),
            ("namespace", report.namespace.as_str()),
            ("name", report.name.as_str()),
            ("container", report.container.as_str()),
            ("image", report.image.as_str()),
            ("old", report.old.as_str()),
            ("new", report.new.as_str()),
            ("text", report.text.as_str()),
        ];
        let pairs: Vec<(&str, &str)> = pairs.into_iter().filter(|(_, value)| !value.is_empty()).collect();
        log(self.level(), self.reason, &pairs, self.time)
    }

    pub fn event(&self) -> Event {
        let Report { kind, namespace, name, uid, text: note, time, .. } = self.bounded();
        let (reason, action, warning) = (self.reason.to_string(), self.action().to_string(), self.warning());
        Event { kind, namespace, name, uid, reason, action, warning, note, time }
    }

    fn class(&self) -> &'static str {
        if self.warning() { "Warning" } else { "Normal" }
    }

    fn summary(&self) -> String {
        let container = if self.container.is_empty() { String::new() } else { format!(" [{}]", self.container) };
        let (kind, namespace, name) = (self.kind.name(), &self.namespace, &self.name);
        let line = format!("{} {kind} {namespace}/{name}{container}: {}", self.reason, self.text);
        line.chars().map(|symbol| if symbol.is_control() { ' ' } else { symbol }).collect()
    }
}

fn plain(symbol: char) -> bool {
    symbol.is_ascii_graphic() && !matches!(symbol, '"' | '=' | '\\')
}

fn quoted(value: &str) -> String {
    if !value.is_empty() && value.chars().all(plain) {
        return value.to_string();
    }
    let mut text = String::from('"');
    for symbol in value.chars() {
        match symbol {
            '"' | '\\' => text.extend(['\\', symbol]),
            ' '..='~' => text.push(symbol),
            _ => text.extend(symbol.escape_default()),
        }
    }
    text + "\""
}

pub fn log(level: &str, message: &str, pairs: &[(&str, &str)], time: u64) -> String {
    let stamp = clock::format(time);
    let head = [("time", stamp.as_str()), ("level", level), ("msg", message)];
    let pair = |(key, value): &(&str, &str)| {
        let key: String = key.chars().map(|symbol| if plain(symbol) { symbol } else { '_' }).collect();
        format!("{key}={}", quoted(value))
    };
    head.iter().chain(pairs).map(pair).collect::<Vec<_>>().join(" ")
}

fn fitting(lines: &[String], total: usize, limit: usize) -> (usize, String) {
    let mut size = MORE;
    let fits = |line: &&String| {
        size += line.len() + 1;
        size <= limit
    };
    let mut shown: Vec<String> = lines.iter().take_while(fits).cloned().collect();
    let (count, more) = (shown.len(), total.saturating_sub(shown.len()));
    shown.extend((more > 0).then(|| format!("and {more} more")));
    (count, shown.join("\n"))
}

pub fn webhook(reports: &[Report], total: usize, text: bool) -> (&'static str, Vec<u8>) {
    let mut wanted: Vec<&Report> = reports.iter().filter(|report| report.reason != NOTE).collect();
    wanted.sort_by_key(|report| !report.failure());
    let (mut shares, mut order) = (HashMap::<&str, usize>::new(), Vec::new());
    for report in wanted {
        let count = shares.entry(&report.namespace).or_default();
        *count += 1;
        order.extend((*count <= SHARE).then_some(((*count > 1, !report.failure(), *count), report)));
    }
    order.sort_by_key(|(place, _)| *place);
    let reports: Vec<Report> = order.into_iter().map(|(_, report)| report.bounded()).collect();
    let lines: Vec<String> = reports.iter().map(Report::summary).collect();
    if text {
        return ("text/plain; charset=utf-8", fitting(&lines, total, TEXT_LIMIT).1.into_bytes());
    }
    let (count, long) = fitting(&lines, total, WEBHOOK_LIMIT);
    let (_, short) = fitting(&lines, total, CONTENT_LIMIT);
    let event = |report: &Report| {
        json!({
            "reason": report.reason,
            "type": report.class(),
            "namespace": report.namespace,
            "kind": report.kind.name(),
            "name": report.name,
            "container": report.container,
            "image": report.image,
            "old": report.old,
            "new": report.new,
            "text": report.text,
            "time": clock::format(report.time),
        })
    };
    let events: Vec<Value> = reports.iter().take(count).map(event).collect();
    let document = json!({
        "version": 1,
        "title": crate::NAME,
        "text": long,
        "message": long,
        "content": short,
        "events": events,
    });
    ("application/json", document.to_string().into_bytes())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metrics {
    pub scans: u64,
    pub scans_failed: u64,
    pub last_scan: u64,
    pub duration: f64,
    pub scanned: u64,
    pub updated: u64,
    pub failed: u64,
    pub statuses: BTreeMap<Status, u64>,
    pub started: u64,
    pub completed: u64,
    pub unverified: u64,
    pub rollouts_failed: u64,
    pub registry: Counts,
    pub notify_errors: u64,
}

impl Metrics {
    pub fn render(&self) -> String {
        let number = |count: u64| count as f64;
        let statuses =
            Status::ALL.map(|status| (status.name(), number(self.statuses.get(&status).copied().unwrap_or_default())));
        let rollouts = [
            ("started", number(self.started)),
            ("completed", number(self.completed)),
            ("unverified", number(self.unverified)),
            ("failed", number(self.rollouts_failed)),
        ];
        let registry = [
            ("ok", number(self.registry.ok)),
            ("unauthorized", number(self.registry.unauthorized)),
            ("not_found", number(self.registry.not_found)),
            ("rate_limited", number(self.registry.rate_limited)),
            ("error", number(self.registry.error)),
        ];
        let one = |count: f64| [("", count)];
        [
            family("build_info", "gauge", "Version of this build", "version", &[(crate::VERSION, 1.0)]),
            family("scans_total", "counter", "Runs since the process started", "", &one(number(self.scans))),
            family("scans_failed_total", "counter", "Runs whose lists failed", "", &one(number(self.scans_failed))),
            family("last_scan_timestamp_seconds", "gauge", "End of the last run", "", &one(number(self.last_scan))),
            family("scan_duration_seconds", "gauge", "Duration of the last run", "", &one(self.duration)),
            family("containers_scanned", "gauge", "Containers checked in the last run", "", &one(number(self.scanned))),
            family("containers_updated", "gauge", "Containers rolled in the last run", "", &one(number(self.updated))),
            family(
                "containers_failed",
                "gauge",
                "Containers that failed in the last run",
                "",
                &one(number(self.failed)),
            ),
            family("containers", "gauge", "Followed containers by status", "status", &statuses),
            family("rollouts_total", "counter", "Rollouts by result since the process started", "result", &rollouts),
            family("registry_lookups_total", "counter", "Registry lookups by result", "result", &registry),
            family("notify_errors_total", "counter", "Failed webhook posts", "", &one(number(self.notify_errors))),
        ]
        .concat()
    }
}

fn family(name: &str, kind: &str, help: &str, label: &str, samples: &[(&str, f64)]) -> String {
    let sample = |(value, count): &(&str, f64)| {
        let labels = if label.is_empty() { String::new() } else { format!("{{{label}=\"{value}\"}}") };
        format!("watchtower_{name}{labels} {count}\n")
    };
    let samples: String = samples.iter().map(sample).collect();
    format!("# HELP watchtower_{name} {help}\n# TYPE watchtower_{name} {kind}\n{samples}")
}
