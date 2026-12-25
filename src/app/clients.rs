use super::lock;
use crate::config::Config;
use crate::http::{self, Client, Options, Request, Response, Transport};
use crate::registry::{Registry, Settings};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;
use ureq::http::Uri;

const FILE: u64 = 4 << 20;
const WEBHOOK: &str = "--notify-url-file: the file must hold one http or https URL";

pub(super) struct Dial(pub(super) Mutex<Result<Client, String>>);

impl Transport for Dial {
    fn send(&self, request: &Request) -> Result<Response, http::Failure> {
        lock(&self.0).as_ref().map_err(|text| http::Failure::Network(text.clone()))?.send(request)
    }
}

pub fn registry<'a>(transport: &'a dyn Transport, config: &Config) -> Registry<'a> {
    let settings = Settings {
        private: config.private_registries.clone(),
        insecure: config.insecure_registries.clone(),
        endpoints: config.registry_endpoints.clone(),
        realms: config.realm_allow.clone(),
    };
    Registry::new(transport, settings)
}

pub fn registries(config: &Config, ca: Vec<u8>) -> Options {
    let authority = |uri: Uri| uri.authority().map(ToString::to_string);
    let endpoints = config.registry_endpoints.iter().filter_map(|(_, url)| url.parse().ok().and_then(authority));
    let private = [config.private_registries.clone(), config.insecure_registries.clone()].concat();
    Options { public_roots: true, ca, guard: true, private, open: endpoints.collect(), ..Options::default() }
}

pub fn receiver(url: &str, ca: Vec<u8>) -> Option<Options> {
    let uri = url.parse::<Uri>().ok()?;
    let (authority, scheme) = (uri.authority()?, uri.scheme_str()?);
    let place = http::place(authority.as_str());
    if place != authority.host() && authority.port_u16().is_none() {
        return None;
    }
    let private = vec![place.to_string()];
    let options = Options { public_roots: true, ca, guard: true, private, ..Options::default() };
    ["http", "https"].contains(&scheme).then_some(Options { rooted: scheme == "https", ..options })
}

pub(super) fn hook(path: &str, ca: Vec<u8>) -> Result<(Client, String), String> {
    let text = read(Path::new(path), "--notify-url-file")?;
    let url = String::from_utf8_lossy(&text).trim().to_string();
    let options = receiver(&url, ca).ok_or(WEBHOOK)?;
    Client::new(&options).map(|client| (client, url))
}

pub(super) fn fault(label: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{label}: {}", error.kind())
}

pub(super) fn read(path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let done = File::open(path).and_then(|file| file.take(FILE).read_to_end(&mut data));
    done.map(|_| data).map_err(fault(label))
}

pub(super) fn roots(path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let data = read(path, label)?;
    if data.is_empty() { Err(format!("{label}: the file is empty")) } else { Ok(data) }
}
