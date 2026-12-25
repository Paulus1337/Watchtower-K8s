use crate::kube::{Failure, cut};
use crate::report::{self, FIELD_LIMIT};
use std::io::Write;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub(super) fn named(name: &str) -> Level {
        match name {
            "info" => Level::Info,
            "warn" => Level::Warn,
            "error" => Level::Error,
            _ => Level::Debug,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

pub(super) struct Log<'a> {
    pub(super) out: &'a mut dyn Write,
    pub(super) least: Level,
    pub(super) now: u64,
}

impl Log<'_> {
    pub(super) fn put(&mut self, level: Level, line: &str) {
        if level >= self.least {
            let _ = writeln!(self.out, "{line}");
        }
    }

    pub(super) fn say(&mut self, level: Level, message: &str, pairs: &[(&str, &str)]) {
        let short: Vec<(&str, String)> = pairs.iter().map(|(key, value)| (*key, cut(value, FIELD_LIMIT))).collect();
        let pairs: Vec<(&str, &str)> =
            short.iter().map(|(key, value)| (*key, value.as_str())).filter(|(_, value)| !value.is_empty()).collect();
        self.put(level, &report::log(level.name(), message, &pairs, self.now));
    }
}

pub(super) fn cause(failure: &Failure) -> String {
    match failure {
        Failure::Conflict => "conflict".to_string(),
        Failure::Gone => "gone".to_string(),
        Failure::Forbidden => "forbidden".to_string(),
        Failure::Status(status) => format!("status {status}"),
        Failure::Network(text) | Failure::Invalid(text) => text.clone(),
    }
}
