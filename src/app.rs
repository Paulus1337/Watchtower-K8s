use crate::config::{self, Config};
use crate::decide::{self, Input, Last, Lookups, Need, Output, Settings};
use crate::http::{self, Client, Options, Request, Response, Transport};
use crate::keyring::{Credential, Keyring};
use crate::kube::{Api, Cluster, Failure, Pod, Workload};
use crate::reference::Reference;
use crate::registry::{self, Class, Error, Registry, sha256};
use crate::report::{self, Metrics, Report};
use crate::rollout::{self, Roll};
use crate::server::{self, Health};
use crate::state::Status;
use crate::{NAME, STATE, VERSION, clock};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::low_level::pipe;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ureq::http::Uri;

const ACCOUNT: &str = "/var/run/secrets/kubernetes.io/serviceaccount";
const CLUSTER: &str = "KUBERNETES_SERVICE_HOST and KUBERNETES_SERVICE_PORT must hold the IP address or the DNS name \
                       and the port of the API server";
const RESOLVE: &str = "KUBERNETES_SERVICE_HOST does not resolve";
const NODES: &str = "listing the nodes is forbidden: bind the ClusterRole watchtower-k8s-nodes or set --platforms";
const WEBHOOK: &str = "--notify-url-file: the file must hold one http or https URL";
const FORBIDDEN: &str = "PullSecretForbidden";
const SPENT: &str = "the time or the number of lookups of this namespace is used up";
const UNPULLED: &str = "the app is restarted without pulling the image first, unless it is a DNS server";
const LATER: &str = "the run has used its time, the next run goes on";
const LEVELS: [&str; 4] = ["debug", "info", "warn", "error"];
const ROUNDS: u32 = 8;
const TRACK: u64 = 60;
const RETRY: u64 = 60;
const TIME: u64 = 600;
const LOOKUPS: u32 = 2000;
const TRIES: u32 = 3;
const PHASES: u64 = 4;
const TURN: u64 = 233;
const DAY: u64 = 86_400;
const FILE: u64 = 4 << 20;
const FIELD: usize = 512;
const STATES: usize = 16 << 20;
const UNSURE: usize = 100;
const SECRETS: usize = 16;
const SUBDOMAIN: usize = 253;

static START: OnceLock<Instant> = OnceLock::new();

pub struct Open {
    pub workload: Workload,
    pub until: u64,
    pub turn: u64,
}

pub struct Unsure {
    pub before: BTreeMap<String, String>,
    pub state: String,
    pub roll: Option<Roll>,
    pub reports: Vec<Report>,
}

#[derive(Default)]
pub struct Memory {
    pub homes: HashMap<String, String>,
    pub lost: Last,
    pub streaks: HashMap<String, HashMap<String, u32>>,
    pub states: HashMap<String, String>,
    pub statuses: BTreeMap<String, Vec<Status>>,
    pub platforms: Vec<String>,
    pub open: BTreeMap<String, Open>,
    pub unsure: HashMap<String, Unsure>,
    pub waiting: Vec<(Workload, u64)>,
    pub halted: BTreeMap<String, String>,
    pub shares: HashMap<String, usize>,
    pub refusing: HashMap<String, u64>,
    pub missed: HashMap<String, u32>,
    pub rolled: u64,
    pub partial: bool,
    pub end: u64,
}

impl Memory {
    pub fn busy(&self) -> bool {
        !self.open.is_empty() || !self.waiting.is_empty()
    }
}

pub struct Sink<'a> {
    pub out: &'a mut dyn Write,
    pub webhook: Option<Result<(&'a dyn Transport, &'a str), String>>,
    pub metrics: &'a Mutex<Metrics>,
    pub health: &'a Health,
    pub stop: &'a mut dyn FnMut() -> bool,
    pub wall: &'a dyn Fn() -> u64,
    pub uptime: &'a dyn Fn() -> u64,
}

#[derive(Debug, PartialEq)]
pub enum End {
    Done,
    Failed,
    Fatal,
    Stopped,
}

struct Log<'a> {
    out: &'a mut dyn Write,
    least: usize,
    now: u64,
}

impl Log<'_> {
    fn put(&mut self, level: &str, line: &str) {
        if rank(level) >= self.least {
            let _ = writeln!(self.out, "{line}");
        }
    }

    fn say(&mut self, level: &str, message: &str, pairs: &[(&str, &str)]) {
        let short: Vec<(&str, String)> = pairs.iter().map(|(key, value)| (*key, report::cut(value, FIELD))).collect();
        let pairs: Vec<(&str, &str)> =
            short.iter().map(|(key, value)| (*key, value.as_str())).filter(|(_, value)| !value.is_empty()).collect();
        self.put(level, &report::log(level, message, &pairs, self.now));
    }
}

struct Dial(Mutex<Result<Client, String>>);

impl Transport for Dial {
    fn send(&self, request: &Request) -> Result<Response, http::Failure> {
        lock(&self.0).as_ref().map_err(|text| http::Failure::Network(text.clone()))?.send(request)
    }
}

struct Unit {
    workload: Workload,
    pods: Option<Vec<Pod>>,
    lookups: Lookups,
    extra: Vec<String>,
    keyring: Option<Keyring>,
}

struct Pass<'a, 'r> {
    api: &'a dyn Api,
    registry: &'a mut Registry<'r>,
    config: &'a Config,
    memory: &'a mut Memory,
    log: Log<'a>,
    health: &'a Health,
    stop: &'a mut dyn FnMut() -> bool,
    wall: &'a dyn Fn() -> u64,
    uptime: &'a dyn Fn() -> u64,
    full: bool,
    stopped: bool,
    settings: Settings,
    auth: Keyring,
    accounts: HashMap<String, (u64, u32)>,
    charged: u64,
    kept: HashMap<(String, bool), usize>,
    mute: HashSet<String>,
    reports: Vec<Report>,
    counts: HashMap<&'static str, u64>,
    started: u64,
}

impl Pass<'_, '_> {
    fn trouble(&mut self, message: &str, workload: &Workload, failure: &Failure) {
        let (level, error) = (if *failure == Failure::Conflict { "debug" } else { "warn" }, cause(failure));
        let (kind, namespace, name) = (workload.kind.name(), &workload.namespace, &workload.name);
        self.log.say(level, message, &[("kind", kind), ("namespace", namespace), ("name", name), ("error", &error)]);
    }

    fn halt(&mut self) -> bool {
        self.health.last.store((self.uptime)(), Ordering::Relaxed);
        self.stopped = self.stopped || (self.stop)();
        self.stopped
    }

    fn gather(&mut self) -> Result<Vec<Workload>, End> {
        let (api, config, now) = (self.api, self.config, self.log.now);
        let nodes = if config.platforms.is_empty() { api.platforms() } else { Ok(config.platforms.clone()) };
        if nodes == Err(Failure::Forbidden) {
            self.log.say("error", "stopped", &[("error", NODES)]);
            return Err(End::Fatal);
        }
        let halted = RefCell::new(BTreeMap::new());
        let wanted = |workload: &Workload| {
            let excluded = config.namespaces.is_empty() && config.exclude_namespaces.contains(&workload.namespace);
            let wanted = !excluded && decide::watched(workload, config.all);
            if wanted && decide::halting(workload, &decide::stored(workload), now) {
                halted.borrow_mut().insert(workload.uid.clone(), workload.namespace.clone());
            }
            wanted
        };
        let everywhere = [String::new()];
        let scopes = if config.namespaces.is_empty() { everywhere.as_slice() } else { config.namespaces.as_slice() };
        let (mut found, mut closed) = (Vec::new(), Vec::new());
        let lists = nodes.map_err(|failure| ("", failure)).and_then(|platforms| {
            for scope in scopes {
                match api.workloads(scope, &wanted) {
                    Err(Failure::Forbidden) if closed.len() + 1 < scopes.len() => closed.push(scope),
                    listed => found.extend(listed.map_err(|failure| (scope.as_str(), failure))?),
                }
            }
            Ok(platforms)
        });
        let platforms = lists.map_err(|(namespace, failure)| {
            self.log.say("error", "run failed", &[("namespace", namespace), ("error", &cause(&failure))]);
            End::Failed
        })?;
        for namespace in &closed {
            self.log.say("error", "namespace not read", &[("namespace", namespace), ("error", "forbidden")]);
        }
        let turn = usize::try_from(now / TURN).unwrap_or_default().checked_rem(found.len()).unwrap_or_default();
        found.rotate_left(turn);
        let (memory, uptime) = (&mut *self.memory, (self.uptime)());
        memory.homes.retain(|_, namespace| closed.contains(&&*namespace));
        memory.homes.extend(found.iter().map(|workload| (workload.uid.clone(), workload.namespace.clone())));
        let homes = &memory.homes;
        memory.lost.retain(|uid, _| homes.contains_key(uid));
        memory.streaks.retain(|uid, _| homes.contains_key(uid));
        memory.states.retain(|uid, _| homes.contains_key(uid));
        memory.statuses.retain(|uid, _| homes.contains_key(uid));
        memory.open.retain(|uid, _| homes.contains_key(uid));
        memory.unsure.retain(|uid, _| homes.contains_key(uid));
        memory.refusing.retain(|uid, until| homes.contains_key(uid) && uptime < *until);
        memory.halted.retain(|_, namespace| closed.contains(&&*namespace));
        memory.halted.extend(halted.into_inner());
        memory.waiting.clear();
        memory.missed.clear();
        memory.shares.clear();
        (memory.platforms, memory.rolled) = (platforms, 0);
        (memory.partial, memory.end) =
            (!closed.is_empty(), uptime.saturating_add(config.rollout_timeout.saturating_mul(PHASES)));
        self.registry.begin(now);
        Ok(found)
    }

    fn start(&mut self) {
        let (most, mut again) = (self.config.max_rollouts as usize, Vec::new());
        let open = &self.memory.open;
        self.memory.waiting.retain(|(workload, _)| !open.contains_key(&workload.uid));
        let waiting = self.memory.waiting.len();
        if self.config.run_once && waiting > 0 && (self.uptime)() > self.memory.end {
            self.log.say("warn", "run ends", &[("waiting", &waiting.to_string()), ("text", LATER)]);
            self.memory.waiting.clear();
        }
        let taken = |memory: &Memory, now: u64| memory.open.values().filter(|open| now < open.turn).count();
        while taken(self.memory, (self.uptime)()) < most {
            let share = |workload: &Workload| self.memory.shares.get(&workload.namespace).copied().unwrap_or_default();
            let order = |(_, (workload, ready)): &(usize, &(Workload, u64))| (share(workload), *ready);
            let free = |(_, (workload, _)): &(usize, &(Workload, u64))| !self.spent(&workload.namespace);
            let Some((index, _)) = self.memory.waiting.iter().enumerate().filter(free).min_by_key(order) else {
                break;
            };
            let (workload, ready) = self.memory.waiting.remove(index);
            let tries = self.memory.missed.get(&workload.uid).copied().unwrap_or_default() + 1;
            if !self.step(&workload, true) && tries < TRIES {
                self.memory.missed.insert(workload.uid.clone(), tries);
                again.push((workload, ready));
            }
        }
        self.memory.waiting.extend(again);
    }

    fn spent(&self, namespace: &str) -> bool {
        let (time, lookups) = self.accounts.get(namespace).copied().unwrap_or_default();
        time > if self.full { TIME } else { 2 * TRACK } || lookups > LOOKUPS
    }

    fn charge(&mut self, namespace: &str, lookups: u32) -> bool {
        let (before, now) = (self.spent(namespace), (self.uptime)());
        let account = self.accounts.entry(namespace.to_string()).or_default();
        account.0 += now.saturating_sub(std::mem::replace(&mut self.charged, now));
        account.1 += lookups;
        let spent = self.spent(namespace);
        if spent && !before {
            self.log.say("warn", "namespace stopped", &[("namespace", namespace), ("error", SPENT)]);
        }
        spent
    }

    fn step(&mut self, known: &Workload, capacity: bool) -> bool {
        if self.halt() || self.spent(&known.namespace) {
            return false;
        }
        (self.log.now, self.charged) = ((self.wall)(), (self.uptime)());
        let decided = self.visit(known, capacity);
        self.charge(&known.namespace, 0);
        decided
    }

    fn visit(&mut self, known: &Workload, capacity: bool) -> bool {
        let mut workload = match self.api.get(known) {
            Ok(fresh) if fresh.uid == known.uid && decide::watched(&fresh, self.config.all) => fresh,
            Ok(_) | Err(Failure::Gone) => {
                self.memory.open.remove(&known.uid);
                self.memory.halted.remove(&known.uid);
                self.memory.statuses.remove(&known.uid);
                return true;
            }
            Err(failure) => {
                self.trouble("workload not read", known, &failure);
                return false;
            }
        };
        if let Some(unsure) = self.memory.unsure.remove(&workload.uid) {
            if workload.annotations.get(STATE).is_some_and(|text| sha256(text.as_bytes()) == unsure.state) {
                let state = decide::stored(&workload);
                let platforms = &self.memory.platforms;
                decide::remember(&workload.uid, &unsure.before, &state, platforms, &mut self.memory.lost);
                self.tell(unsure.roll, unsure.reports);
            } else if unsure.roll.is_some() {
                self.memory.lost.remove(&workload.uid);
            }
        }
        let kept = self.memory.states.get(&workload.uid).map(|state| (STATE.to_string(), state.clone()));
        workload.annotations.extend(kept);
        let mut unit = Unit { workload, pods: None, lookups: Lookups::default(), extra: Vec::new(), keyring: None };
        self.rounds(&mut unit, capacity).is_some_and(|out| self.commit(unit.workload, out, capacity))
    }

    fn rounds(&mut self, unit: &mut Unit, capacity: bool) -> Option<Output> {
        let (uid, namespace) = (unit.workload.uid.clone(), unit.workload.namespace.clone());
        let halted = self.memory.halted.iter().any(|(other, place)| *other != uid && *place == namespace);
        let pull = self.config.pull_first && !self.memory.refusing.contains_key(&uid);
        let asks = self.full || capacity || decide::pulling(&decide::stored(&unit.workload));
        let (none, mut left) = (HashMap::new(), ROUNDS);
        loop {
            let out = decide::evaluate(&Input {
                now: self.log.now,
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

    fn pods(&mut self, unit: &mut Unit) -> Option<()> {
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
                let names: BTreeSet<&String> = unit.pods.iter().flatten().flat_map(|pod| &pod.secrets).collect();
                let mut refused = false;
                for name in names.into_iter().take(SECRETS) {
                    let secret = self.api.secret(&unit.workload.namespace, name);
                    let found =
                        secret.and_then(|secret| Keyring::parse(&secret.data, secret.legacy).map_err(Failure::Invalid));
                    match found {
                        Ok(found) => keyring.extend(found),
                        Err(Failure::Forbidden) => refused = true,
                        Err(failure) => {
                            let (namespace, error) = (unit.workload.namespace.as_str(), cause(&failure));
                            let pairs = [("namespace", namespace), ("name", name), ("error", &error)];
                            self.log.say("warn", "pull secret not read", &pairs);
                        }
                    }
                }
                unit.extra.extend(refused.then(|| FORBIDDEN.to_string()));
            }
            keyring.extend(self.auth.clone());
            unit.keyring = Some(keyring);
        }
        unit.keyring.as_ref().map(|keyring| keyring.lookup(reference))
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
        let failed = |error: &Error| ("warn", error.class.name(), error.detail.clone());
        let (level, result, detail) = found.as_ref().err().map_or(("debug", "ok", String::new()), failed);
        if before != self.registry.counts() {
            self.log.say(level, "lookup", &[("image", image), ("result", result), ("detail", &detail)]);
        }
        found
    }

    fn write(&mut self, workload: &Workload, out: &Output) -> Result<(), Failure> {
        let text = out.state.encode();
        if !out.write {
            Ok(())
        } else if self.config.dry_run {
            let (states, uid) = (&mut self.memory.states, &workload.uid);
            states.remove(uid);
            if states.values().map(String::len).sum::<usize>() + text.len() <= STATES {
                states.insert(uid.clone(), text);
            }
            Ok(())
        } else {
            self.api.patch(workload, &rollout::patch(workload, &text, out.roll.as_ref()))
        }
    }

    fn commit(&mut self, workload: Workload, mut out: Output, capacity: bool) -> bool {
        let (uid, namespace) = (workload.uid.clone(), workload.namespace.clone());
        let mut written = self.write(&workload, &out);
        if let Err(failure) = written.as_ref().map_err(Clone::clone)
            && out.roll.is_some()
            && refused(&failure)
        {
            let (state, report) = decide::refused(&workload, self.log.now, &cause(&failure));
            out = Output { state, reports: vec![report], write: true, ..Output::default() };
            written = self.write(&workload, &out);
        }
        if self.full && !capacity {
            self.memory.streaks.insert(uid.clone(), out.streaks);
        }
        let clear = written.as_ref().err().is_none_or(refused);
        let unknown = !clear && written != Err(Failure::Conflict);
        let sent = unknown.then(|| sha256(out.state.encode().as_bytes()));
        let done = written.map_err(|failure| self.trouble("patch refused", &workload, &failure)).is_ok();
        let state = if done { out.state } else { decide::stored(&workload) };
        let statuses = state.containers.values().map(|entry| entry.status).collect();
        self.memory.statuses.insert(uid.clone(), statuses);
        self.memory.halted.remove(&uid);
        if decide::halting(&workload, &state, self.log.now) {
            self.memory.halted.insert(uid.clone(), namespace.clone());
        }
        if decide::open(&state) || capacity && unknown {
            let timeout = self.config.rollout_timeout.max(decide::PULLING);
            let end = |limit: u64| (self.uptime)().saturating_add(limit.saturating_mul(2));
            let (until, turn) = (end(rollout::limit(&workload, timeout)), end(timeout));
            *self.memory.shares.entry(namespace.clone()).or_default() += usize::from(self.full || capacity);
            let open = || Open { workload: workload.clone().identity(), until, turn: if capacity { turn } else { 0 } };
            let open = self.memory.open.entry(uid.clone()).or_insert_with(open);
            if out.roll.is_some() {
                (open.until, open.turn) = (until, if open.turn > 0 { turn } else { 0 });
            }
        } else {
            self.memory.open.remove(&uid);
        }
        if !done {
            let before = decide::applied(&state);
            match sent {
                Some(state) if self.memory.unsure.len() < UNSURE => {
                    let unsure = Unsure { before, state, roll: out.roll, reports: out.reports };
                    self.memory.unsure.insert(uid, unsure);
                }
                Some(_) => _ = self.memory.lost.remove(&uid),
                None => {}
            }
            return clear;
        }
        let (before, platforms) = (decide::applied(&decide::stored(&workload)), &self.memory.platforms);
        decide::remember(&uid, &before, &state, platforms, &mut self.memory.lost);
        for pull in &out.pulls {
            match self.api.pull(&namespace, &pull.pod, &rollout::pull(pull)) {
                Ok(()) | Err(Failure::Gone) => {}
                Err(failure) if refused(&failure) => {
                    let pairs = [
                        ("namespace", namespace.as_str()),
                        ("name", &workload.name),
                        ("pod", &pull.pod),
                        ("error", &cause(&failure)),
                        ("text", UNPULLED),
                    ];
                    self.log.say("warn", "pull refused", &pairs);
                    self.memory.refusing.insert(uid.clone(), (self.uptime)().saturating_add(DAY));
                    break;
                }
                Err(failure) => self.trouble("pull not started", &workload, &failure),
            }
        }
        self.tell(out.roll, out.reports);
        if !capacity {
            self.memory.waiting.extend(out.ready.map(|ready| (workload.identity(), ready)));
        }
        !capacity || out.ready.is_none()
    }

    fn tell(&mut self, roll: Option<Roll>, reports: Vec<Report>) {
        self.started += u64::from(roll.is_some());
        self.memory.rolled += roll.map_or(0, |roll| roll.rolled.len() as u64);
        reports.into_iter().for_each(|report| self.emit(report));
    }

    fn emit(&mut self, report: Report) {
        self.log.put(report.level(), &report.line());
        if report.reason == report::NOTE {
            return;
        }
        *self.counts.entry(report.reason).or_default() += 1;
        let kept = self.kept.entry((report.namespace.clone(), report.failure())).or_default();
        *kept += 1;
        if *kept > report::SHARE {
            return;
        }
        if !self.config.dry_run
            && let Err(failure) = self.api.event(&report.event())
            && self.mute.insert(report.namespace.clone())
        {
            let pairs = [("namespace", report.namespace.as_str()), ("error", &cause(&failure))];
            self.log.say("warn", "event not sent", &pairs);
        }
        self.reports.push(report);
    }

    fn notify(&mut self, hook: Result<(&dyn Transport, &str), String>) -> u64 {
        let total = self.counts.values().sum::<u64>() as usize;
        let (kind, body) = report::webhook(&self.reports, total, self.config.notify_text);
        let headers = vec![("Content-Type".to_string(), kind.to_string())];
        let sent = hook.and_then(|(transport, url)| {
            let request =
                Request { method: "POST", url: url.to_string(), headers, body, timeout: 10, ..Request::default() };
            let answer = transport.send(&request).map_err(|failure| match failure {
                http::Failure::Network(text) => text,
                other => format!("{other:?}").to_lowercase(),
            });
            answer.and_then(|response| match response.status {
                200..=299 => Ok(()),
                status => Err(format!("status {status}")),
            })
        });
        sent.map_or_else(
            |text| {
                self.log.say("warn", "webhook not sent", &[("error", &text)]);
                1
            },
            |()| 0,
        )
    }

    fn summary(&mut self, statuses: &BTreeMap<Status, u64>) {
        let numbers = Status::ALL.map(|status| (status.name(), tally(statuses, status).to_string()));
        let (workloads, containers) =
            (self.memory.statuses.len().to_string(), statuses.values().sum::<u64>().to_string());
        let head = [("workloads", workloads.as_str()), ("containers", containers.as_str())];
        let tail = numbers.iter().map(|(name, count)| (*name, count.as_str()));
        self.log.say("info", "summary", &head.into_iter().chain(tail).collect::<Vec<_>>());
    }
}

pub fn pass(
    api: &dyn Api,
    registry: &mut Registry,
    config: &Config,
    memory: &mut Memory,
    sink: Sink,
    full: bool,
) -> End {
    let Sink { out, webhook, metrics, health, stop, wall, uptime } = sink;
    let mut log = Log { out, least: rank(&config.log_level), now: wall() };
    let auth = if config.auth_file.is_empty() {
        Ok(Keyring::default())
    } else {
        read(Path::new(&config.auth_file), "--auth-file").and_then(|data| Keyring::parse(&data, false))
    };
    let auth = auth.unwrap_or_else(|text| {
        log.say("warn", "auth file not read", &[("error", &text)]);
        Keyring::default()
    });
    let settings = Settings {
        all: config.all,
        monitor_only: config.monitor_only,
        dry_run: config.dry_run,
        cooldown: config.cooldown,
        rollout_timeout: config.rollout_timeout,
        patience: if config.run_once { 1 } else { 3 },
    };
    let mut pass = Pass {
        api,
        registry,
        config,
        memory,
        log,
        health,
        stop,
        wall,
        uptime,
        full,
        stopped: false,
        settings,
        auth,
        accounts: HashMap::new(),
        charged: 0,
        kept: HashMap::new(),
        mute: HashSet::new(),
        reports: Vec::new(),
        counts: HashMap::new(),
        started: 0,
    };
    let now = uptime();
    pass.memory.open.retain(|_, open| now <= open.until);
    lock(metrics).scans += u64::from(full);
    let listed = if full {
        pass.gather()
    } else {
        pass.registry.resume();
        Ok(pass.memory.open.values().map(|open| open.workload.clone()).collect())
    };
    let listed = match listed {
        Ok(listed) => listed,
        Err(end) => {
            lock(metrics).scans_failed += 1;
            return end;
        }
    };
    health.ready.fetch_or(full, Ordering::Relaxed);
    lock(metrics).scans_failed += u64::from(full && pass.memory.partial);
    for workload in listed {
        if !pass.step(&workload, false) && !pass.spent(&workload.namespace) {
            let now = pass.log.now;
            pass.memory.waiting.push((workload.identity(), now));
        }
    }
    pass.start();
    let mut statuses: BTreeMap<Status, u64> = BTreeMap::new();
    for status in pass.memory.statuses.values().flatten() {
        *statuses.entry(*status).or_default() += 1;
    }
    if full && !pass.stopped {
        pass.summary(&statuses);
    }
    let due = !pass.reports.is_empty() && !config.dry_run;
    let unsent = webhook.filter(|_| due).map_or(0, |hook| pass.notify(hook));
    let count = |reason: &str| pass.counts.get(reason).copied().unwrap_or_default();
    let mut metrics = lock(metrics);
    metrics.started += pass.started;
    metrics.completed += count(report::UPDATED);
    metrics.unverified += count(report::UPDATE_UNVERIFIED);
    metrics.rollouts_failed += count(report::UPDATE_FAILED);
    metrics.notify_errors += unsent;
    metrics.registry = pass.registry.counts();
    metrics.scanned = statuses.values().sum();
    (metrics.updated, metrics.failed) = (pass.memory.rolled, tally(&statuses, Status::Failed));
    metrics.statuses = statuses;
    if pass.stopped { End::Stopped } else { End::Done }
}

fn tally(statuses: &BTreeMap<Status, u64>, status: Status) -> u64 {
    statuses.get(&status).copied().unwrap_or_default()
}

pub fn strikes(end: &End, failures: u32) -> u32 {
    if *end == End::Failed { failures.saturating_add(1) } else { 0 }
}

pub fn wait(interval: u64, jitter: u64, failures: u32, busy: bool) -> u64 {
    let pause = match failures.checked_sub(1) {
        None => interval.saturating_add(interval.saturating_mul(jitter) / 10_000),
        Some(doubled) => (RETRY << doubled.min(30)).min(interval),
    };
    if busy { pause.min(TRACK) } else { pause }
}

pub fn registry<'a>(transport: &'a dyn Transport, config: &Config) -> Registry<'a> {
    let settings = registry::Settings {
        insecure: config.insecure_registries.clone(),
        endpoints: config.registry_endpoints.clone(),
        realms: config.realm_allow.clone(),
    };
    let mut registry = Registry::new(transport, settings);
    registry.private(config.private_registries.clone());
    registry
}

fn rank(level: &str) -> usize {
    LEVELS.iter().position(|known| *known == level).unwrap_or_default()
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn cause(failure: &Failure) -> String {
    match failure {
        Failure::Status(status) => format!("status {status}"),
        Failure::Network(text) | Failure::Invalid(text) => text.clone(),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn refused(failure: &Failure) -> bool {
    matches!(failure, Failure::Forbidden | Failure::Status(400..=407 | 410..=428 | 430..=499))
}

fn fault(label: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{label}: {}", error.kind())
}

fn read(path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let done = File::open(path).and_then(|file| file.take(FILE).read_to_end(&mut data));
    done.map(|_| data).map_err(fault(label))
}

fn moment() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn seconds() -> u64 {
    moment().as_secs()
}

fn uptime() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_secs()
}

fn signals() -> io::Result<UnixStream> {
    UnixStream::pair().and_then(|(reader, writer)| {
        let first = writer.try_clone().and_then(|copy| pipe::register(SIGINT, copy));
        first.and_then(|_| pipe::register(SIGTERM, writer)).map(|_| reader)
    })
}

fn signalled(signal: &mut UnixStream, wait: Duration) -> bool {
    let _ = signal.set_nonblocking(wait.is_zero());
    let _ = signal.set_read_timeout(Some(wait));
    signal.read(&mut [0]).is_ok()
}

fn addresses(text: &str) -> Vec<SocketAddr> {
    ["[::]", "0.0.0.0", ""].iter().filter_map(|prefix| format!("{prefix}{text}").parse().ok()).collect()
}

fn listen(address: &str, health: &Arc<Health>, metrics: &Arc<Mutex<Metrics>>) -> Result<String, String> {
    let (health, metrics) = (Arc::clone(health), Arc::clone(metrics));
    let bound = TcpListener::bind(addresses(address).as_slice()).and_then(|listener| {
        let address = listener.local_addr().map(|address| address.to_string());
        thread::Builder::new().spawn(move || server::serve(listener, health, metrics, uptime)).and(address)
    });
    bound.map_err(fault("--listen"))
}

fn probe(config: &Config) -> (u8, String) {
    if config.listen.is_empty() {
        return (0, "the listener is off".to_string());
    }
    let answer = server::ask(&addresses(&config.listen), &format!("/{}z", config.probe));
    answer.map_or_else(|error| (1, error.kind().to_string()), |line| (u8::from(!line.ends_with(" 200 OK")), line))
}

pub fn receiver(url: &str, ca: Vec<u8>) -> Option<Options> {
    let uri = url.parse::<Uri>().ok()?;
    let (private, scheme) = (vec![http::place(uri.authority()?.as_str()).to_string()], uri.scheme_str()?);
    let options = Options { public_roots: true, ca, guard: true, private, ..Options::default() };
    ["http", "https"].contains(&scheme).then_some(Options { rooted: scheme == "https", ..options })
}

pub fn registries(config: &Config, ca: Vec<u8>) -> Options {
    let authority = |uri: Uri| uri.authority().map(ToString::to_string);
    let endpoints = config.registry_endpoints.iter().filter_map(|(_, url)| url.parse().ok().and_then(authority));
    let private = [config.private_registries.clone(), config.insecure_registries.clone()].concat();
    Options { public_roots: true, ca, guard: true, private, open: endpoints.collect(), ..Options::default() }
}

fn hook(path: &str, ca: Vec<u8>) -> Result<(Client, String), String> {
    let text = read(Path::new(path), "--notify-url-file")?;
    let url = String::from_utf8_lossy(&text).trim().to_string();
    let options = receiver(&url, ca).ok_or(WEBHOOK)?;
    Client::new(&options).map(|client| (client, url))
}

fn operate(config: &Config, env: &[(String, String)], log: &mut Log, signal: &mut UnixStream) -> Result<u8, String> {
    let find = |name: &str| env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.';
    let named = |host: &&str| (1..=SUBDOMAIN).contains(&host.len()) && host.bytes().all(plain);
    let host = find("KUBERNETES_SERVICE_HOST").filter(|host| host.parse::<IpAddr>().is_ok() || named(host));
    let port = find("KUBERNETES_SERVICE_PORT").and_then(|port| port.parse::<u16>().ok());
    let (host, port) = host.zip(port).ok_or(CLUSTER)?;
    let base = if host.contains(':') { format!("https://[{host}]:{port}") } else { format!("https://{host}:{port}") };
    let account = PathBuf::from(find("WATCHTOWER_SERVICE_ACCOUNT_DIR").unwrap_or(ACCOUNT));
    let instance = find("HOSTNAME").filter(|name| !name.is_empty()).unwrap_or(NAME).to_string();
    let ca = if config.ca_file.is_empty() { Vec::new() } else { read(Path::new(&config.ca_file), "--ca-file")? };
    let options = registries(config, ca.clone());
    let dial = Dial(Mutex::new(Ok(Client::new(&options).map_err(|text| format!("--ca-file: {text}"))?)));
    let mut registry = registry(&dial, config);
    let health = Arc::new(Health::new(uptime(), config.interval));
    let metrics = Arc::new(Mutex::new(Metrics::default()));
    let served = !config.run_once && !config.listen.is_empty();
    let listener = if served { listen(&config.listen, &health, &metrics)? } else { String::new() };
    let endpoints: Vec<&str> = config.registry_endpoints.iter().map(|(host, _)| host.as_str()).collect();
    let realms: Vec<String> = config.realm_allow.iter().map(|(from, to)| format!("{from}={to}")).collect();
    let platforms = if config.platforms.is_empty() { "auto".to_string() } else { config.platforms.join(",") };
    let pairs = [
        ("version", VERSION),
        ("listen", &listener),
        ("interval", &clock::span(config.interval)),
        ("run_once", &config.run_once.to_string()),
        ("all", &config.all.to_string()),
        ("namespaces", &config.namespaces.join(",")),
        ("exclude_namespaces", &config.exclude_namespaces.join(",")),
        ("monitor_only", &config.monitor_only.to_string()),
        ("dry_run", &config.dry_run.to_string()),
        ("cooldown", &clock::span(config.cooldown)),
        ("pull_first", &config.pull_first.to_string()),
        ("max_rollouts", &config.max_rollouts.to_string()),
        ("rollout_timeout", &clock::span(config.rollout_timeout)),
        ("platforms", &platforms),
        ("pull_secrets", &config.pull_secrets.to_string()),
        ("auth_file", &(!config.auth_file.is_empty()).to_string()),
        ("ca_file", &(!config.ca_file.is_empty()).to_string()),
        ("insecure_registries", &config.insecure_registries.join(",")),
        ("private_registries", &config.private_registries.join(",")),
        ("registry_endpoints", &endpoints.join(",")),
        ("realm_allow", &realms.join(",")),
        ("notify", &(!config.notify_url_file.is_empty()).to_string()),
        ("log_level", &config.log_level),
    ];
    let shown: Vec<(&str, &str)> = pairs.into_iter().filter(|(_, value)| !value.is_empty()).collect();
    log.put("info", &report::log("info", "started", &shown, log.now));
    let token = account.join("token");
    let (mut memory, mut due, mut failures, mut jitter) = (Memory::default(), 0, 0, 0);
    let cycle = || -> Result<Option<u8>, String> {
        let (begun, full) = (Instant::now(), uptime() >= due);
        log.now = seconds();
        let trusted = read(&account.join("ca.crt"), "ca.crt");
        let client = trusted.and_then(|ca| Client::new(&Options { ca, ..Options::default() }))?;
        let found = (host, port).to_socket_addrs().map(|found| found.map(|address| address.ip()).collect::<Vec<_>>());
        let blocked = found.ok().filter(|found| !found.is_empty()).ok_or_else(|| RESOLVE.to_string());
        let transport = Dial(Mutex::new(blocked.clone().map(|_| client)));
        *lock(&dial.0) = blocked.and_then(|blocked| Client::new(&Options { blocked, ..options.clone() }));
        let cluster = Cluster::new(&transport, base.clone(), token.clone(), instance.clone());
        let built = (!config.notify_url_file.is_empty()).then(|| hook(&config.notify_url_file, ca.clone()));
        let webhook = built.as_ref().map(|built| match built {
            Ok((client, url)) => Ok((client as &dyn Transport, url.as_str())),
            Err(text) => Err(text.clone()),
        });
        let stop = &mut || signalled(signal, Duration::ZERO);
        let (wall, steady) = (&seconds, &uptime);
        let sink = Sink { out: &mut *log.out, webhook, metrics: &metrics, health: &health, stop, wall, uptime: steady };
        let end = pass(&cluster, &mut registry, config, &mut memory, sink, full);
        let (ended, spent) = (moment(), uptime());
        health.last.store(spent, Ordering::Relaxed);
        let scan = full.then(|| (ended.as_secs(), begun.elapsed().as_secs_f64()));
        let mut gauges = lock(&metrics);
        (gauges.last_scan, gauges.duration) = scan.unwrap_or((gauges.last_scan, gauges.duration));
        drop(gauges);
        (failures, jitter, due) = scan.map_or((failures, jitter, due), |_| {
            let failures = strikes(&end, failures);
            let jitter = u64::from(ended.subsec_millis());
            let pause = if config.run_once { u64::MAX } else { wait(config.interval, jitter, failures, false) };
            (failures, jitter, spent.saturating_add(pause))
        });
        let busy = memory.busy();
        let nap = wait(config.interval, jitter, failures, busy).min(due.saturating_sub(spent));
        Ok(match end {
            End::Fatal => Some(1),
            End::Stopped => Some(0),
            End::Failed if config.run_once => Some(1),
            End::Done if config.run_once && !busy => Some(u8::from(memory.partial)),
            _ => signalled(signal, Duration::from_secs(nap)).then_some(0),
        })
    };
    std::iter::repeat_with(cycle).find_map(Result::transpose).unwrap_or(Ok(0))
}

pub fn run(args: &[String], env: &[(String, String)], out: &mut dyn Write) -> u8 {
    let mut log = Log { out, least: 0, now: seconds() };
    let config = match config::parse(args, env) {
        Ok(config) if config.version => {
            let _ = writeln!(log.out, "{NAME} {VERSION}");
            return 0;
        }
        Ok(config) if !config.probe.is_empty() => {
            let (code, text) = probe(&config);
            let _ = writeln!(log.out, "{text}");
            return code;
        }
        Ok(config) => config,
        Err(text) => {
            log.say("error", "configuration", &[("error", &text)]);
            return 2;
        }
    };
    log.least = rank(&config.log_level);
    if !config.ignored.is_empty() {
        log.say("warn", "variables ignored", &[("names", &config.ignored.join(","))]);
    }
    let ready = signals().map_err(fault("signals"));
    let code = ready.and_then(|mut signal| operate(&config, env, &mut log, &mut signal));
    code.unwrap_or_else(|text| {
        log.say("error", "stopped", &[("error", &text)]);
        1
    })
}

pub fn main(args: &[String], env: &[(String, String)]) -> u8 {
    run(args, env, &mut io::stdout())
}
