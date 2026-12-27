mod clients;
mod health;
mod log;
mod pass;

use crate::config::{self, Config};
use crate::http::{Client, Options, Transport};
use crate::kube::{Cluster, SUBDOMAIN};
use crate::registry::Registry;
use crate::report::{self, Metrics};
use crate::server::{self, Health, lock};
use crate::{NAME, VERSION, clock};
use clients::{Dial, fault, hook, roots};
use log::{Level, Log};
use ring::rand::{SecureRandom, SystemRandom};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::low_level::pipe;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use clients::{receiver, registries, registry};
pub use health::{Net, Real, units};
pub use pass::{End, Memory, Open, Sink, Team, pass, turn};

const ACCOUNT: &str = "/var/run/secrets/kubernetes.io/serviceaccount";
const CLUSTER: &str = "KUBERNETES_SERVICE_HOST and KUBERNETES_SERVICE_PORT must hold the IP address or the DNS name \
                       and the port of the API server";
const RESOLVE: &str = "KUBERNETES_SERVICE_HOST does not resolve";
const RANDOM: &str = "random numbers: the system gives none";
const KEY: usize = 32;
const TRACK: u64 = 60;
const RETRY: u64 = 60;

static START: OnceLock<Instant> = OnceLock::new();

fn moment() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn seconds() -> u64 {
    moment().as_secs()
}

fn uptime() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_secs()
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

fn signals() -> io::Result<UnixStream> {
    UnixStream::pair().and_then(|(reader, writer)| {
        let first = writer.try_clone().and_then(|copy| pipe::register(SIGINT, copy));
        first.and_then(|_| pipe::register(SIGTERM, writer)).map(|_| reader)
    })
}

fn signalled(signal: &mut UnixStream, wait: Duration) -> bool {
    let _ = signal.set_nonblocking(wait.is_zero());
    let _ = signal.set_read_timeout(Some(wait));
    signal.read_exact(&mut [0]).is_ok()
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

struct Place<'a> {
    host: &'a str,
    port: u16,
    account: PathBuf,
    instance: String,
}

impl<'a> Place<'a> {
    fn find(env: &'a [(String, String)]) -> Option<Place<'a>> {
        let find = |name: &str| env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.';
        let named = |host: &str| (1..=SUBDOMAIN).contains(&host.len()) && host.bytes().all(plain);
        let host = find("KUBERNETES_SERVICE_HOST").filter(|host| host.parse::<IpAddr>().is_ok() || named(host))?;
        let port = find("KUBERNETES_SERVICE_PORT").and_then(|port| port.parse().ok())?;
        let account = PathBuf::from(find("WATCHTOWER_SERVICE_ACCOUNT_DIR").unwrap_or(ACCOUNT));
        let instance = find("HOSTNAME").filter(|name| !name.is_empty()).unwrap_or(NAME).to_string();
        Some(Place { host, port, account, instance })
    }

    fn base(&self) -> String {
        let Place { host, port, .. } = self;
        if host.contains(':') { format!("https://[{host}]:{port}") } else { format!("https://{host}:{port}") }
    }

    fn addresses(&self) -> Result<Vec<IpAddr>, String> {
        let found = (self.host, self.port).to_socket_addrs();
        let found = found.map(|found| found.map(|address| address.ip()).collect::<Vec<_>>());
        found.ok().filter(|found| !found.is_empty()).ok_or_else(|| RESOLVE.to_string())
    }
}

fn settings(config: &Config, listener: String) -> [(&'static str, String); 23] {
    let endpoints: Vec<&str> = config.registry_endpoints.iter().map(|(host, _)| host.as_str()).collect();
    let realms: Vec<String> = config.realm_allow.iter().map(|(from, to)| format!("{from}={to}")).collect();
    let given = |file: &String| (!file.is_empty()).to_string();
    [
        ("version", VERSION.to_string()),
        ("listen", listener),
        ("interval", clock::span(config.interval)),
        ("run_once", config.run_once.to_string()),
        ("all", config.all.to_string()),
        ("namespaces", config.namespaces.join(",")),
        ("exclude_namespaces", config.exclude_namespaces.join(",")),
        ("monitor_only", config.monitor_only.to_string()),
        ("dry_run", config.dry_run.to_string()),
        ("cooldown", clock::span(config.cooldown)),
        ("pull_first", config.pull_first.to_string()),
        ("max_rollouts", config.max_rollouts.to_string()),
        ("rollout_timeout", clock::span(config.rollout_timeout)),
        ("platforms", if config.platforms.is_empty() { "auto".to_string() } else { config.platforms.join(",") }),
        ("pull_secrets", config.pull_secrets.to_string()),
        ("auth_file", given(&config.auth_file)),
        ("ca_file", given(&config.ca_file)),
        ("insecure_registries", config.insecure_registries.join(",")),
        ("private_registries", config.private_registries.join(",")),
        ("registry_endpoints", endpoints.join(",")),
        ("realm_allow", realms.join(",")),
        ("notify", given(&config.notify_url_file)),
        ("log_level", config.log_level.clone()),
    ]
}

struct Process<'a> {
    config: &'a Config,
    place: Place<'a>,
    options: Options,
    health: Arc<Health>,
    metrics: Arc<Mutex<Metrics>>,
    memory: Memory,
    due: u64,
    failures: u32,
    jitter: u64,
}

impl Process<'_> {
    fn cycle(
        &mut self,
        dial: &Dial,
        registry: &mut Registry,
        log: &mut Log,
        signal: &mut UnixStream,
    ) -> Result<Option<u8>, String> {
        let (begun, full, config, place) = (Instant::now(), uptime() >= self.due, self.config, &self.place);
        log.now = seconds();
        let ca = roots(&place.account.join("ca.crt"), "ca.crt")?;
        let client = Client::new(&Options { ca, ..Options::default() })?;
        let blocked = place.addresses();
        let net = Real { service: blocked.as_ref().ok().and_then(|found| found.first().copied()) };
        let transport = Dial(Mutex::new(blocked.clone().map(|_| client)));
        *lock(&dial.0) = blocked.and_then(|blocked| Client::new(&Options { blocked, ..self.options.clone() }));
        let cluster = Cluster::new(&transport, place.base(), place.account.join("token"), place.instance.clone());
        let named = !config.notify_url_file.is_empty();
        let hook = named.then(|| hook(&config.notify_url_file, self.options.ca.clone()));
        let webhook = hook.as_ref().map(|hook| match hook {
            Ok((client, url)) => Ok((client as &dyn Transport, url.as_str())),
            Err(text) => Err(text.clone()),
        });
        let stop = &mut || signalled(signal, Duration::ZERO);
        let (metrics, health, wall, uptime) = (&*self.metrics, &*self.health, &seconds, &uptime);
        let sink = Sink { out: &mut *log.out, webhook, metrics, health, stop, wall, uptime, net: &net };
        let end = pass(&cluster, registry, config, &mut self.memory, sink, full);
        Ok(self.rest(&end, full.then(|| begun.elapsed()), signal))
    }

    fn scanned(&mut self, end: &End, now: Duration, spent: u64, duration: Duration) {
        let (mut metrics, interval) = (lock(&self.metrics), self.config.interval);
        (metrics.last_scan, metrics.duration) = (now.as_secs(), duration.as_secs_f64());
        (self.failures, self.jitter) = (strikes(end, self.failures), u64::from(now.subsec_millis()));
        let pause = if self.config.run_once { u64::MAX } else { wait(interval, self.jitter, self.failures, false) };
        self.due = spent.saturating_add(pause);
    }

    fn rest(&mut self, end: &End, scan: Option<Duration>, signal: &mut UnixStream) -> Option<u8> {
        let (config, now, spent, busy) = (self.config, moment(), uptime(), self.memory.busy());
        self.health.last.store(spent, Ordering::Relaxed);
        scan.into_iter().for_each(|duration| self.scanned(end, now, spent, duration));
        let nap = wait(config.interval, self.jitter, self.failures, busy).min(self.due.saturating_sub(spent));
        match end {
            End::Fatal => Some(1),
            End::Stopped => Some(0),
            End::Failed if config.run_once => Some(1),
            End::Done if config.run_once && !busy => Some(u8::from(self.memory.partial)),
            _ => signalled(signal, Duration::from_secs(nap)).then_some(0),
        }
    }
}

type Random<'a> = &'a dyn Fn(&mut [u8]) -> bool;

fn system(bytes: &mut [u8]) -> bool {
    SystemRandom::new().fill(bytes).is_ok()
}

fn operate(
    config: &Config,
    env: &[(String, String)],
    log: &mut Log,
    random: Random,
    signal: &mut UnixStream,
) -> Result<u8, String> {
    let mut key = vec![0; KEY];
    if !random(&mut key) {
        return Err(RANDOM.to_string());
    }
    let place = Place::find(env).ok_or(CLUSTER)?;
    let ca = if config.ca_file.is_empty() { Vec::new() } else { roots(Path::new(&config.ca_file), "--ca-file")? };
    let options = registries(config, ca);
    let dial = Dial(Mutex::new(Ok(Client::new(&options).map_err(|text| format!("--ca-file: {text}"))?)));
    let mut registry = registry(&dial, config);
    let health = Arc::new(Health::new(uptime(), config.interval));
    let metrics = Arc::new(Mutex::new(Metrics::default()));
    let served = !config.run_once && !config.listen.is_empty();
    let listener = if served { listen(&config.listen, &health, &metrics)? } else { String::new() };
    let settings = settings(config, listener);
    let shown = settings.iter().map(|(name, value)| (*name, value.as_str()));
    let shown: Vec<(&str, &str)> = shown.filter(|(_, value)| !value.is_empty()).collect();
    log.put(Level::Info, &report::log(Level::Info.name(), "started", &shown, log.now));
    let (memory, due, failures, jitter) = (Memory { key, ..Memory::default() }, 0, 0, 0);
    let mut process = Process { config, place, options, health, metrics, memory, due, failures, jitter };
    let cycle = || process.cycle(&dial, &mut registry, log, signal);
    std::iter::repeat_with(cycle).find_map(Result::transpose).unwrap_or(Ok(0))
}

pub fn run(args: &[String], env: &[(String, String)], out: &mut dyn Write) -> u8 {
    begin(args, env, out, &system)
}

pub fn begin(args: &[String], env: &[(String, String)], out: &mut dyn Write, random: Random) -> u8 {
    let mut log = Log { out, least: Level::Debug, now: seconds() };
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
            log.say(Level::Error, "configuration", &[("error", &text)]);
            return 2;
        }
    };
    log.least = Level::named(&config.log_level);
    if !config.ignored.is_empty() {
        log.say(Level::Warn, "variables ignored", &[("names", &config.ignored.join(","))]);
    }
    let ready = signals().map_err(fault("signals"));
    let code = ready.and_then(|mut signal| operate(&config, env, &mut log, random, &mut signal));
    code.unwrap_or_else(|text| {
        log.say(Level::Error, "stopped", &[("error", &text)]);
        1
    })
}

pub fn main(args: &[String], env: &[(String, String)]) -> u8 {
    run(args, env, &mut io::stdout())
}
