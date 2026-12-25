use crate::{clock, reference};
use std::net::{Ipv6Addr, SocketAddr};
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub interval: u64,
    pub run_once: bool,
    pub all: bool,
    pub namespaces: Vec<String>,
    pub exclude_namespaces: Vec<String>,
    pub monitor_only: bool,
    pub dry_run: bool,
    pub cooldown: u64,
    pub pull_first: bool,
    pub max_rollouts: u32,
    pub rollout_timeout: u64,
    pub platforms: Vec<String>,
    pub pull_secrets: bool,
    pub auth_file: String,
    pub ca_file: String,
    pub insecure_registries: Vec<String>,
    pub private_registries: Vec<String>,
    pub registry_endpoints: Vec<(String, String)>,
    pub realm_allow: Vec<(String, String)>,
    pub notify_url_file: String,
    pub notify_text: bool,
    pub listen: String,
    pub probe: String,
    pub log_level: String,
    pub version: bool,
    pub ignored: Vec<String>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            interval: 3600,
            run_once: false,
            all: true,
            namespaces: Vec::new(),
            exclude_namespaces: SYSTEM.map(String::from).to_vec(),
            monitor_only: false,
            dry_run: false,
            cooldown: clock::DAY,
            pull_first: true,
            max_rollouts: 1,
            rollout_timeout: 1800,
            platforms: Vec::new(),
            pull_secrets: false,
            auth_file: String::new(),
            ca_file: String::new(),
            insecure_registries: Vec::new(),
            private_registries: Vec::new(),
            registry_endpoints: Vec::new(),
            realm_allow: Vec::new(),
            notify_url_file: String::new(),
            notify_text: false,
            listen: "127.0.0.1:8080".to_string(),
            probe: String::new(),
            log_level: "info".to_string(),
            version: false,
            ignored: Vec::new(),
        }
    }
}

type Set = fn(&mut Config, &str) -> Result<(), String>;

pub(crate) const SYSTEM: [&str; 3] = ["kube-system", "kube-public", "kube-node-lease"];
const YEAR: u64 = 31_536_000;
const SWITCH: &str = "true or false";
const SPAN: &str = "a duration from 1m to 8760h (units s, m, h, d and w, such as 90s, 1h30m or 7d)";
const PAUSE: &str = "a duration from 0 to 720h (units s, m, h, d and w, such as 0, 30m or 1d)";
const COUNT: &str = "a number from 1 to 100";
const NAMESPACE: &str = "a namespace name (lower-case letters, digits and -, at most 63 characters)";
const PLATFORMS: &str = "auto or os/arch entries (such as linux/amd64,linux/arm64)";
const PATH: &str = "a file path (UTF-8, not a URL, no control characters)";
const HOST: &str = "an image host (host or host:port)";
const ENDPOINTS: &str = "host=url, one per host, with an http or https URL without userinfo, query or fragment";
const REALM: &str = "registryhost=realmhost";
const FORMAT: &str = "json or text";
const LISTEN: &str = "empty, :port or an IP address with a port (such as :8080 or [::1]:8080)";
const PROBE: &str = "live or ready";
const LEVEL: &str = "debug, info, warn or error";
const HIDDEN: &str = "a value (not shown)";
pub(crate) const LEVELS: [&str; 4] = ["debug", "info", "warn", "error"];

const FLAGS: [(&str, bool, &str, Set); 26] = [
    ("interval", false, SPAN, |config, text| span(text, 60, YEAR).map(|value| config.interval = value)),
    ("run-once", true, SWITCH, |config, text| switch(text).map(|value| config.run_once = value)),
    ("all", true, SWITCH, |config, text| switch(text).map(|value| config.all = value)),
    ("namespaces", false, NAMESPACE, |config, text| list(text, namespace).map(|value| config.namespaces = value)),
    ("system-namespaces", true, SWITCH, |config, text| {
        switch(text).map(|value| {
            if value {
                config.exclude_namespaces.clear()
            }
        })
    }),
    ("exclude-namespaces", false, NAMESPACE, |config, text| {
        let all = format!("{},{text}", config.exclude_namespaces.join(","));
        list(&all, namespace).map(|value| config.exclude_namespaces = value)
    }),
    ("monitor-only", true, SWITCH, |config, text| switch(text).map(|value| config.monitor_only = value)),
    ("dry-run", true, SWITCH, |config, text| switch(text).map(|value| config.dry_run = value)),
    ("cooldown", false, PAUSE, |config, text| span(text, 0, clock::MONTH).map(|value| config.cooldown = value)),
    ("pull-first", true, SWITCH, |config, text| switch(text).map(|value| config.pull_first = value)),
    ("max-rollouts", false, COUNT, |config, text| count(text).map(|value| config.max_rollouts = value)),
    ("rollout-timeout", false, SPAN, |config, text| span(text, 60, YEAR).map(|value| config.rollout_timeout = value)),
    ("platforms", false, PLATFORMS, |config, text| platforms(text).map(|value| config.platforms = value)),
    ("pull-secrets", true, SWITCH, |config, text| switch(text).map(|value| config.pull_secrets = value)),
    ("auth-file", false, PATH, |config, text| path(text).map(|value| config.auth_file = value)),
    ("ca-file", false, PATH, |config, text| path(text).map(|value| config.ca_file = value)),
    ("insecure-registries", false, HOST, |config, text| {
        list(text, host).map(|value| config.insecure_registries = value)
    }),
    ("private-registries", false, HOST, |config, text| list(text, host).map(|value| config.private_registries = value)),
    ("registry-endpoints", false, ENDPOINTS, |config, text| {
        endpoints(text).map(|value| config.registry_endpoints = value)
    }),
    ("realm-allow", false, REALM, |config, text| {
        list(text, |entry| pair(entry, host)).map(|value| config.realm_allow = value)
    }),
    ("notify-url-file", false, PATH, |config, text| path(text).map(|value| config.notify_url_file = value)),
    ("notify-format", false, FORMAT, |config, text| {
        choice(text, &["json", "text"]).map(|value| config.notify_text = value == "text")
    }),
    ("listen", false, LISTEN, |config, text| listen(text).map(|value| config.listen = value)),
    ("probe", false, PROBE, |config, text| choice(text, &["live", "ready"]).map(|value| config.probe = value)),
    ("log-level", false, LEVEL, |config, text| choice(text, &LEVELS).map(|value| config.log_level = value)),
    ("version", true, SWITCH, |config, text| switch(text).map(|value| config.version = value)),
];

pub fn parse(args: &[String], env: &[(String, String)]) -> Result<Config, String> {
    let mut given: Vec<(&str, &str)> = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let body = arg.strip_prefix("--").ok_or("an argument is not a flag: flags are --name or --name=value")?;
        let (name, inline) = body.split_once('=').map_or((body, None), |(name, value)| (name, Some(value)));
        let Some((flag, switch, ..)) = FLAGS.iter().find(|flag| flag.0 == name) else {
            return Err(format!("{}: unknown flag", quote(&format!("--{name}"))));
        };
        if given.iter().any(|(seen, _)| seen == flag) {
            return Err(format!("--{flag}: given more than once"));
        }
        let value = match inline {
            Some(value) => value,
            None if *switch => "true",
            None => rest
                .next()
                .map(String::as_str)
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("--{flag}: needs a value, as --{flag}=VALUE"))?,
        };
        given.push((*flag, value));
    }
    let mut config = Config::default();
    let probing = given.iter().any(|(flag, _)| *flag == "probe");
    for (flag, _, rule, set) in &FLAGS {
        let variable = variable(flag);
        let typed = given.iter().find(|(seen, _)| seen == flag).map(|(_, value)| (format!("--{flag}"), *value));
        let read = if probing { *flag == "listen" } else { !["probe", "version"].contains(flag) };
        let stored = || env.iter().find(|(key, _)| read && *key == variable).map(|(_, value)| value.as_str());
        if let Some((label, value)) = typed.or_else(|| Some((format!("--{flag} from {variable}"), stored()?))) {
            set(&mut config, value).map_err(|subject| format!("{label}: {subject} is not {rule}"))?;
        }
    }
    config.ignored = env.iter().map(|(key, _)| key).filter(|key| stray(key)).cloned().collect();
    config.ignored.sort();
    config.ignored.dedup();
    config.ignored.truncate(16);
    Ok(config)
}

fn variable(flag: &str) -> String {
    format!("WATCHTOWER_{}", flag.to_ascii_uppercase().replace('-', "_"))
}

fn stray(key: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_';
    let service = ["_SERVICE_HOST", "_PORT", "_PROTO"].iter().any(|end| key.ends_with(end))
        || ["_SERVICE_PORT", "_PORT_"].iter().any(|part| key.contains(part));
    let read = key == "WATCHTOWER_SERVICE_ACCOUNT_DIR" || FLAGS.iter().any(|flag| variable(flag.0) == key);
    key.starts_with("WATCHTOWER_") && key.len() <= 64 && key.bytes().all(plain) && !service && !read
}

fn secret(text: &str) -> bool {
    text.contains('@') || text.contains("://")
}

fn quote(text: &str) -> String {
    let shown = format!("\"{}\"", text.chars().take(60).collect::<String>().escape_default());
    if secret(text) { HIDDEN.to_string() } else { shown }
}

fn checked<T>(text: &str, value: Option<T>) -> Result<T, String> {
    value.ok_or_else(|| quote(text))
}

fn switch(text: &str) -> Result<bool, String> {
    checked(
        text,
        match text {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
    )
}

fn span(text: &str, low: u64, high: u64) -> Result<u64, String> {
    checked(text, clock::duration(text).filter(|seconds| (low..=high).contains(seconds)))
}

fn count(text: &str) -> Result<u32, String> {
    checked(text, digits(text).filter(|count| (1..=100).contains(count)))
}

fn choice(text: &str, options: &[&str]) -> Result<String, String> {
    checked(text, options.contains(&text).then(|| text.to_string()))
}

fn path(text: &str) -> Result<String, String> {
    let plain = !text.contains("://") && !text.chars().any(|symbol| symbol.is_control() || symbol == '\u{FFFD}');
    plain.then(|| text.to_string()).ok_or_else(|| HIDDEN.to_string())
}

fn listen(text: &str) -> Result<String, String> {
    let bound = text.is_empty() || text.strip_prefix(':').is_some_and(number) || text.parse::<SocketAddr>().is_ok();
    checked(text, bound.then(|| text.to_string()))
}

fn platforms(text: &str) -> Result<Vec<String>, String> {
    let auto = (text.trim() == "auto").then(Vec::new);
    checked(text, auto.or_else(|| list(text, platform).ok().filter(|items| !items.is_empty())))
}

fn endpoints(text: &str) -> Result<Vec<(String, String)>, String> {
    let once = |pairs: &Vec<(String, String)>| {
        pairs.iter().all(|(host, _)| pairs.iter().filter(|(other, _)| other == host).count() == 1)
    };
    list(text, |entry| pair(entry, url)).ok().filter(once).ok_or_else(|| HIDDEN.to_string())
}

fn list<T: PartialEq>(text: &str, item: fn(&str) -> Option<T>) -> Result<Vec<T>, String> {
    let mut items = Vec::new();
    for entry in text.split(',').map(str::trim).filter(|entry| !entry.is_empty()) {
        let value = item(entry).ok_or_else(|| quote(if secret(text) { text } else { entry }))?;
        if !items.contains(&value) {
            items.push(value);
        }
    }
    Ok(items)
}

fn namespace(entry: &str) -> Option<String> {
    label(entry).then(|| entry.to_string())
}

pub(crate) fn usual(os: &str, architecture: &str) -> (String, String) {
    let architecture = architecture.to_ascii_lowercase();
    let usual = match architecture.as_str() {
        "x86_64" | "x86-64" => "amd64",
        "aarch64" => "arm64",
        "i386" => "386",
        "armhf" | "armel" => "arm",
        other => other,
    };
    (os.to_ascii_lowercase(), usual.to_string())
}

fn platform(entry: &str) -> Option<String> {
    let word =
        |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let (os, architecture) = entry.split_once('/').map(|(os, architecture)| usual(os, architecture))?;
    (word(&os) && word(&architecture)).then(|| format!("{os}/{architecture}"))
}

fn pair(entry: &str, target: fn(&str) -> Option<String>) -> Option<(String, String)> {
    let (source, rest) = entry.split_once('=')?;
    Some((registry(source)?, target(rest)?))
}

fn registry(entry: &str) -> Option<String> {
    host(entry).map(|host| if host == "index.docker.io" { "docker.io".to_string() } else { host })
}

fn url(text: &str) -> Option<String> {
    let (scheme, rest) = text.split_once("://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let scheme = Some(scheme.to_ascii_lowercase()).filter(|scheme| scheme == "http" || scheme == "https")?;
    let host =
        host(authority).filter(|_| path.bytes().all(|byte| byte.is_ascii_graphic() && !b"?#@\\<>`".contains(&byte)))?;
    Some(format!("{scheme}://{host}/{path}").trim_end_matches('/').to_string())
}

fn host(text: &str) -> Option<String> {
    let text = text.to_ascii_lowercase();
    let (name, port) = reference::split(&text);
    (named(name) && number(port.unwrap_or("0"))).then(|| text.clone())
}

fn named(name: &str) -> bool {
    match name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        Some(address) => address.parse::<Ipv6Addr>().is_ok(),
        None => name.replace('_', "-").split('.').all(label),
    }
}

fn number(port: &str) -> bool {
    digits::<u16>(port).is_some()
}

fn digits<T: FromStr>(text: &str) -> Option<T> {
    text.parse().ok().filter(|_| text.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(crate) fn label(text: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let (first, last) = (text.bytes().next(), text.bytes().last());
    text.len() <= 63
        && text.bytes().all(|byte| plain(byte) || byte == b'-')
        && first.zip(last).is_some_and(|ends| plain(ends.0) && plain(ends.1))
}
