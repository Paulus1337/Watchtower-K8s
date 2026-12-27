mod commit;
mod group;
mod tell;
mod visit;

use super::clients::read;
use super::health::Net;
use super::log::{Level, Log, cause};
use super::{TRACK, lock};
use crate::GROUP;
use crate::config::{Config, SYSTEM};
use crate::decide::group::Place;
use crate::decide::{self, Last, Settings};
use crate::http::Transport;
use crate::keyring::Keyring;
use crate::kube::{Api, Failure, Workload};
use crate::registry::{Registry, sha256};
use crate::report::{Metrics, Report};
use crate::rollout::Roll;
use crate::server::Health;
use crate::state::{State, Status};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

const NODES: &str = "listing the nodes is forbidden: bind the ClusterRole watchtower-k8s-nodes or set --platforms";
const SPENT: &str = "the time or the number of lookups of this namespace is used up";
const LATER: &str = "the run has used its time, the next run goes on";
const NOBODY: &str = "no Deployment, DaemonSet or StatefulSet found in it, check the name";
const TIME: u64 = 600;
const LOOKUPS: u32 = 2000;
const TRIES: u32 = 3;
const PASTS: usize = 4096;
const PHASES: u64 = 4;

pub struct Open {
    pub workload: Workload,
    pub since: u64,
    pub until: u64,
    pub turn: u64,
}

pub struct Unsure {
    pub before: BTreeMap<String, String>,
    pub state: String,
    pub roll: Option<Roll>,
    pub reports: Vec<Report>,
}

pub struct Team {
    pub members: Vec<Workload>,
    pub open: bool,
}

#[derive(Default)]
pub struct Memory {
    pub key: Vec<u8>,
    pub homes: HashMap<String, String>,
    pub lost: Last,
    pub pasts: HashMap<String, usize>,
    pub streaks: HashMap<String, HashMap<String, u32>>,
    pub states: HashMap<String, String>,
    pub statuses: BTreeMap<String, Vec<Status>>,
    pub platforms: Vec<String>,
    pub open: BTreeMap<String, Open>,
    pub teams: BTreeMap<Place, Team>,
    pub unsure: HashMap<String, Unsure>,
    pub waiting: Vec<(Workload, u64)>,
    pub halted: BTreeMap<String, String>,
    pub shares: HashMap<String, usize>,
    pub refusing: HashMap<String, u64>,
    pub missed: HashMap<String, u32>,
    pub rolled: u64,
    pub partial: bool,
    pub named: bool,
    pub end: u64,
}

impl Memory {
    pub fn busy(&self) -> bool {
        !self.open.is_empty() || !self.waiting.is_empty() || self.teams.values().any(|team| team.open)
    }

    fn learn(&mut self, workload: &Workload, before: &BTreeMap<String, String>, state: &State) {
        let known = |lost: &Last| lost.get(&workload.uid).map_or(0, BTreeMap::len);
        let old = known(&self.lost);
        decide::remember(&workload.uid, before, state, &self.platforms, &mut self.lost);
        let pasts = self.pasts.entry(workload.namespace.clone()).or_default();
        *pasts = pasts.saturating_sub(old) + known(&self.lost);
        if *pasts > PASTS {
            *pasts -= known(&self.lost);
            self.lost.remove(&workload.uid);
        }
    }

    fn unlearn(&mut self, workload: &Workload) {
        let gone = self.lost.remove(&workload.uid).map_or(0, |known| known.len());
        let pasts = self.pasts.entry(workload.namespace.clone()).or_default();
        *pasts = pasts.saturating_sub(gone);
    }

    fn queue(&mut self, workload: &Workload, ready: u64) {
        if !self.waiting.iter().any(|(waiting, _)| waiting.uid == workload.uid) {
            self.waiting.push((workload.identity(), ready));
        }
    }

    fn renew(&mut self, found: &Found, uptime: u64) {
        let Found { workloads, platforms, closed, halted, .. } = found;
        self.homes.retain(|_, namespace| closed.contains(namespace));
        self.homes.extend(workloads.iter().map(|workload| (workload.uid.clone(), workload.namespace.clone())));
        let homes = &self.homes;
        self.lost.retain(|uid, _| homes.contains_key(uid));
        self.pasts.clear();
        for (uid, known) in &self.lost {
            *self.pasts.entry(homes.get(uid).cloned().unwrap_or_default()).or_default() += known.len();
        }
        self.streaks.retain(|uid, _| homes.contains_key(uid));
        self.states.retain(|uid, _| homes.contains_key(uid));
        self.statuses.retain(|uid, _| homes.contains_key(uid));
        self.open.retain(|uid, _| homes.contains_key(uid));
        self.unsure.retain(|uid, _| homes.contains_key(uid));
        self.refusing.retain(|uid, until| homes.contains_key(uid) && uptime < *until);
        self.halted.retain(|_, namespace| closed.contains(namespace));
        self.halted.extend(halted.clone());
        self.waiting.clear();
        self.missed.clear();
        self.platforms.clone_from(platforms);
        (self.rolled, self.partial) = (0, !closed.is_empty());
        let mut teams: BTreeMap<Place, Team> = BTreeMap::new();
        for (place, member) in found.teams.values() {
            let open = self.teams.get(place).is_some_and(|team| team.open);
            let team = teams.entry(place.clone()).or_insert_with(|| Team { members: Vec::new(), open });
            team.members.push(member.clone());
        }
        self.teams = teams;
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
    pub net: &'a dyn Net,
}

#[derive(Debug, PartialEq)]
pub enum End {
    Done,
    Failed,
    Fatal,
    Stopped,
}

struct Found {
    workloads: Vec<Workload>,
    platforms: Vec<String>,
    closed: Vec<String>,
    inhabited: BTreeSet<String>,
    halted: BTreeMap<String, String>,
    teams: BTreeMap<String, (Place, Workload)>,
}

#[derive(Default)]
struct Told {
    kept: HashMap<(String, bool), usize>,
    mute: HashSet<String>,
    reports: Vec<Report>,
    counts: HashMap<&'static str, u64>,
    started: u64,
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
    net: &'a dyn Net,
    full: bool,
    stopped: bool,
    settings: Settings,
    auth: Keyring,
    accounts: HashMap<String, (u64, u32)>,
    charged: u64,
    told: Told,
}

impl Pass<'_, '_> {
    fn trouble(&mut self, message: &str, workload: &Workload, failure: &Failure) {
        let level = if *failure == Failure::Conflict { Level::Debug } else { Level::Warn };
        let error = cause(failure);
        let (kind, namespace, name) = (workload.kind.name(), &workload.namespace, &workload.name);
        self.log.say(level, message, &[("kind", kind), ("namespace", namespace), ("name", name), ("error", &error)]);
    }

    fn halt(&mut self) -> bool {
        self.health.last.store((self.uptime)(), Ordering::Relaxed);
        self.stopped = self.stopped || (self.stop)();
        self.stopped
    }

    fn list(&mut self) -> Result<Found, End> {
        let (api, config, now) = (self.api, self.config, self.log.now);
        let nodes = if config.platforms.is_empty() { api.platforms() } else { Ok(config.platforms.clone()) };
        if nodes == Err(Failure::Forbidden) {
            self.log.say(Level::Error, "stopped", &[("error", NODES)]);
            return Err(End::Fatal);
        }
        let (halted, inhabited) = (RefCell::new(BTreeMap::new()), RefCell::new(BTreeSet::new()));
        let teams = RefCell::new(BTreeMap::new());
        let wanted = |workload: &Workload| {
            inhabited.borrow_mut().insert(workload.namespace.clone());
            let excluded = config.namespaces.is_empty() && config.exclude_namespaces.contains(&workload.namespace);
            let wanted = !excluded && decide::watched(workload, config.all);
            let halts = wanted && decide::halting(workload, &decide::stored(workload), now);
            let mut marked = halted.borrow_mut();
            marked.remove(&workload.uid);
            marked.extend(halts.then(|| (workload.uid.clone(), workload.namespace.clone())));
            let member = wanted && workload.annotations.contains_key(GROUP);
            let mut teams = teams.borrow_mut();
            teams.remove(&workload.uid);
            teams.extend(member.then(|| (workload.uid.clone(), (decide::group::place(workload), workload.identity()))));
            wanted
        };
        let everywhere = [String::new()];
        let scopes = if config.namespaces.is_empty() { everywhere.as_slice() } else { config.namespaces.as_slice() };
        let (mut workloads, mut closed) = (Vec::new(), Vec::new());
        let lists = nodes.map_err(|failure| ("", failure)).and_then(|platforms| {
            for scope in scopes {
                match api.workloads(scope, &wanted) {
                    Err(Failure::Forbidden) if closed.len() + 1 < scopes.len() => closed.push(scope.clone()),
                    listed => workloads.extend(listed.map_err(|failure| (scope.as_str(), failure))?),
                }
            }
            Ok(platforms)
        });
        let platforms = lists.map_err(|(namespace, failure)| {
            self.log.say(Level::Error, "run failed", &[("namespace", namespace), ("error", &cause(&failure))]);
            End::Failed
        })?;
        let mut halted = halted.into_inner();
        let listed: HashSet<&String> = workloads.iter().map(|workload| &workload.uid).collect();
        halted.retain(|uid, _| listed.contains(uid));
        let mut teams = teams.into_inner();
        teams.retain(|uid, _| listed.contains(uid));
        Ok(Found { workloads, platforms, closed, inhabited: inhabited.into_inner(), halted, teams })
    }

    fn gather(&mut self) -> Result<Vec<Workload>, End> {
        let (mut found, config, uptime) = (self.list()?, self.config, (self.uptime)());
        for namespace in &found.closed {
            let pairs = [("namespace", namespace.as_str()), ("error", &cause(&Failure::Forbidden))];
            self.log.say(Level::Error, "namespace not read", &pairs);
        }
        let named = if config.namespaces.is_empty() { &config.exclude_namespaces } else { &config.namespaces };
        let usual = |name: &String| SYSTEM.contains(&name.as_str());
        let known = |name: &String| found.inhabited.contains(name) || usual(name) || found.closed.contains(name);
        if !std::mem::replace(&mut self.memory.named, true) {
            for namespace in named.iter().filter(|name| !known(name)) {
                self.log.say(Level::Warn, "namespace without apps", &[("namespace", namespace), ("text", NOBODY)]);
            }
        }
        let first = turn(self.log.now, found.workloads.len());
        found.workloads.rotate_left(first);
        self.memory.renew(&found, uptime);
        self.memory.end = uptime.saturating_add(config.rollout_timeout.saturating_mul(PHASES));
        self.registry.begin(self.log.now);
        Ok(found.workloads)
    }

    fn work(&mut self, listed: Vec<Workload>) {
        let grouped = self.teams();
        for workload in listed.into_iter().filter(|workload| !grouped.contains(&workload.uid)) {
            if !self.step(&workload, false) && !self.spent(&workload.namespace) {
                self.memory.queue(&workload, self.log.now);
            }
        }
        self.start();
    }

    fn start(&mut self) {
        let (most, mut again) = (self.config.max_rollouts as usize, Vec::new());
        let open = &self.memory.open;
        self.memory.waiting.retain(|(workload, _)| !open.contains_key(&workload.uid));
        let waiting = self.memory.waiting.len();
        if self.config.run_once && waiting > 0 && (self.uptime)() > self.memory.end {
            self.log.say(Level::Warn, "run ends", &[("waiting", &waiting.to_string()), ("text", LATER)]);
            self.memory.waiting.clear();
        }
        while !self.stopped && self.taken() < most {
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
        if self.memory.waiting.is_empty() {
            self.memory.shares.clear();
        }
    }

    fn taken(&self) -> usize {
        let now = (self.uptime)();
        let single = self.memory.open.values().filter(|open| now < open.turn).count();
        single + self.memory.teams.values().filter(|team| team.open).count()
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
            self.log.say(Level::Warn, "namespace stopped", &[("namespace", namespace), ("error", SPENT)]);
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
}

fn auth(config: &Config, log: &mut Log) -> Keyring {
    if config.auth_file.is_empty() {
        return Keyring::default();
    }
    let data = read(Path::new(&config.auth_file), "--auth-file");
    data.and_then(|data| Keyring::parse(&data, false)).unwrap_or_else(|text| {
        log.say(Level::Warn, "auth file not read", &[("error", &text)]);
        Keyring::default()
    })
}

pub fn pass(
    api: &dyn Api,
    registry: &mut Registry,
    config: &Config,
    memory: &mut Memory,
    sink: Sink,
    full: bool,
) -> End {
    let Sink { out, webhook, metrics, health, stop, wall, uptime, net } = sink;
    let mut log = Log { out, least: Level::named(&config.log_level), now: wall() };
    let auth = auth(config, &mut log);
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
        net,
        full,
        stopped: false,
        settings,
        auth,
        accounts: HashMap::new(),
        charged: 0,
        told: Told::default(),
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
    pass.work(listed);
    pass.close(metrics, webhook);
    if pass.stopped { End::Stopped } else { End::Done }
}

pub fn turn(now: u64, count: usize) -> usize {
    let hash = sha256(now.to_string());
    let number = hash.get(7..15).and_then(|digits| usize::from_str_radix(digits, 16).ok());
    number.and_then(|number| number.checked_rem(count)).unwrap_or_default()
}
