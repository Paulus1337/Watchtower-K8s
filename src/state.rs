use crate::{clock, config, json, reference};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const CONTAINERS: usize = 64;
const CONFIG: &str = "config";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    #[default]
    Current,
    Pending,
    Available,
    Held,
    Pulling,
    Rolling,
    Failed,
    Unverified,
}

impl Status {
    pub const ALL: [Status; 8] = [
        Status::Current,
        Status::Pending,
        Status::Available,
        Status::Held,
        Status::Pulling,
        Status::Rolling,
        Status::Failed,
        Status::Unverified,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Status::Current => "current",
            Status::Pending => "pending",
            Status::Available => "available",
            Status::Held => "held",
            Status::Pulling => "pulling",
            Status::Rolling => "rolling",
            Status::Failed => "failed",
            Status::Unverified => "unverified",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Verdict {
    #[default]
    Good,
    Failed,
    Undone,
}

impl Verdict {
    pub const ALL: [Verdict; 3] = [Verdict::Good, Verdict::Failed, Verdict::Undone];

    pub fn name(self) -> &'static str {
        match self {
            Verdict::Good => "",
            Verdict::Failed => "failed",
            Verdict::Undone => "undone",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rollout {
    pub started: u64,
    pub mark: String,
    pub failed: bool,
    pub failed_since: u64,
    pub want: i64,
    pub revision: i64,
}

impl Rollout {
    pub fn pulling(&self) -> bool {
        self.mark.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub image: String,
    pub status: Status,
    pub reason: String,
    pub applied: String,
    pub applied_at: u64,
    pub verdict: Verdict,
    pub content: Vec<String>,
    pub candidate: String,
    pub candidate_content: Vec<String>,
    pub since: u64,
    pub first: u64,
    pub failed_at: u64,
    pub pin: String,
    pub healed_at: u64,
    pub repair_failed_at: u64,
    pub previous: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub warn: String,
    pub rollout: Option<Rollout>,
    pub containers: BTreeMap<String, Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Version,
    Format,
}

type Object = Map<String, Value>;

fn get<'a, T: Default>(object: &'a Object, key: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Option<T> {
    object.get(key).map_or(Some(T::default()), read)
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn time(value: &Value) -> Option<u64> {
    value.as_str().and_then(clock::parse)
}

fn digest(value: &Value) -> Option<String> {
    string(value).filter(|digest| reference::is_digest(digest))
}

pub(crate) fn valid(entry: &str) -> bool {
    entry.split_once('=').is_some_and(|(platform, digest)| !platform.is_empty() && reference::is_digest(digest))
}

fn content(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|entry| string(entry).filter(|entry| valid(entry))).collect()
}

fn status(value: &Value) -> Option<Status> {
    Status::ALL.into_iter().find(|status| value.as_str() == Some(status.name()))
}

fn verdict(value: &Value) -> Option<Verdict> {
    Verdict::ALL.into_iter().find(|verdict| value.as_str() == Some(verdict.name()))
}

fn count(value: &Value) -> Option<i64> {
    value.as_i64().filter(|count| *count >= 0)
}

fn rollout(value: &Value) -> Option<Option<Rollout>> {
    let object = value.as_object()?;
    Some(Some(Rollout {
        started: get(object, "startedAt", time)?,
        mark: get(object, "mark", string)?,
        failed: get(object, "failed", Value::as_bool)?,
        failed_since: get(object, "failedSince", time)?,
        want: get(object, "want", count)?,
        revision: get(object, "revision", count)?,
    }))
}

fn entry(value: &Value) -> Option<Entry> {
    let object = value.as_object()?;
    Some(Entry {
        image: get(object, "image", string)?,
        status: get(object, "status", status)?,
        reason: get(object, "reason", string)?,
        applied: get(object, "applied", digest)?,
        applied_at: get(object, "appliedAt", time)?,
        verdict: get(object, "verdict", verdict)?,
        content: get(object, "content", content)?,
        candidate: get(object, "candidate", digest)?,
        candidate_content: get(object, "candidateContent", content)?,
        since: get(object, "since", time)?,
        first: get(object, "first", time)?,
        failed_at: get(object, "failedAt", time)?,
        pin: get(object, "pin", digest)?,
        healed_at: get(object, "healedAt", time)?,
        repair_failed_at: get(object, "repairFailedAt", time)?,
        previous: get(object, "previous", digest)?,
    })
}

fn containers(value: &Value) -> Option<BTreeMap<String, Entry>> {
    let named = |(name, value): (&String, &Value)| Some((config::label(name).then(|| name.clone())?, entry(value)?));
    value.as_object().filter(|entries| entries.len() <= CONTAINERS)?.iter().map(named).collect()
}

fn state(object: &Object) -> Option<State> {
    Some(State {
        warn: get(object, "warn", string)?,
        rollout: get(object, "rollout", rollout)?,
        containers: get(object, "c", containers)?,
    })
}

pub fn decode(text: &str) -> Result<State, Invalid> {
    let value = json::parse(text.as_bytes(), json::NODES).unwrap_or_default();
    match value.get("v").and_then(Value::as_f64) {
        Some(version) if version > 1.0 => Err(Invalid::Version),
        Some(1.0) => value.as_object().and_then(state).ok_or(Invalid::Format),
        _ => Err(Invalid::Format),
    }
}

pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let empty = [Value::Null, json!(false), json!(""), json!(0), json!([]), json!({})];
    fields.into_iter().filter(|(_, value)| !empty.contains(value)).collect()
}

fn stamp(seconds: u64) -> Value {
    Some(seconds).filter(|seconds| *seconds > 0).map(clock::format).into()
}

impl State {
    pub fn encode(&self) -> String {
        let rollout = self.rollout.as_ref().map(|rollout| {
            object([
                ("startedAt", stamp(rollout.started)),
                ("mark", rollout.mark.as_str().into()),
                ("failed", rollout.failed.into()),
                ("failedSince", stamp(rollout.failed_since)),
                ("want", rollout.want.into()),
                ("revision", rollout.revision.into()),
            ])
        });
        let entry = |entry: &Entry| {
            object([
                ("image", entry.image.as_str().into()),
                ("status", entry.status.name().into()),
                ("reason", entry.reason.as_str().into()),
                ("applied", entry.applied.as_str().into()),
                ("appliedAt", stamp(entry.applied_at)),
                ("verdict", entry.verdict.name().into()),
                ("content", entry.content.as_slice().into()),
                ("candidate", entry.candidate.as_str().into()),
                ("candidateContent", entry.candidate_content.as_slice().into()),
                ("since", stamp(entry.since)),
                ("first", stamp(entry.first)),
                ("failedAt", stamp(entry.failed_at)),
                ("pin", entry.pin.as_str().into()),
                ("healedAt", stamp(entry.healed_at)),
                ("repairFailedAt", stamp(entry.repair_failed_at)),
                ("previous", entry.previous.as_str().into()),
            ])
        };
        let entries: Value = self.containers.iter().map(|(name, value)| (name.as_str(), entry(value))).collect();
        object([("v", json!(1)), ("warn", self.warn.as_str().into()), ("rollout", rollout.into()), ("c", entries)])
            .to_string()
    }
}

fn select(content: &[String], wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let entries = content.iter().filter_map(|entry| entry.split_once('='));
    let chosen: BTreeSet<&str> = entries.filter(|(platform, _)| wanted(platform)).map(|(_, digest)| digest).collect();
    chosen.into_iter().map(str::to_string).collect()
}

pub fn relevant(content: &[String], platforms: &[String]) -> Vec<String> {
    let has = |platform: &str, wanted: &str| platform.split('/').take(2).eq(wanted.split('/').take(2));
    let offered = |wanted: &str| {
        content.iter().any(|entry| entry.split_once('=').is_some_and(|(platform, _)| has(platform, wanted)))
    };
    let runs = |platform: &str, wanted: &String| {
        let other = [("linux/amd64", "linux/386"), ("linux/arm64", "linux/arm")];
        has(platform, wanted)
            || !offered(wanted) && other.iter().any(|(own, other)| has(wanted, own) && has(platform, other))
    };
    select(content, |platform| platform == "*" || platforms.iter().any(|wanted| runs(platform, wanted)))
}

pub fn digests(content: &[String]) -> Vec<String> {
    select(content, |_| true)
}

pub fn ids(content: &[String]) -> Vec<String> {
    select(content, |platform| platform == CONFIG)
}

pub fn image(id: &str) -> String {
    format!("{CONFIG}={id}")
}
