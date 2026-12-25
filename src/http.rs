use std::fmt::{Debug, Formatter};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rustls::RootCertStore;
use ureq::config::{AutoHeaderValue, Config};
use ureq::http::uri::Authority;
use ureq::http::{HeaderValue, Uri};
use ureq::tls::{Certificate, PemItem, RootCerts, TlsConfig, TlsProvider, parse_pem};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, AsSendBody, Error};

use crate::guard::{Class, classify, inner};
use crate::{NAME, VERSION};

#[derive(Clone, Default, PartialEq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub limit: usize,
    pub timeout: u64,
}

#[derive(Clone, Default, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Debug for Response {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Response").field("status", &self.status).finish_non_exhaustive()
    }
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Refused,
    TooLarge,
    Network(String),
}

pub trait Transport: Send + Sync {
    fn send(&self, request: &Request) -> Result<Response, Failure>;
}

#[derive(Clone, Default)]
pub struct Options {
    pub public_roots: bool,
    pub ca: Vec<u8>,
    pub guard: bool,
    pub rooted: bool,
    pub private: Vec<String>,
    pub open: Vec<String>,
    pub blocked: Vec<IpAddr>,
}

impl Debug for Options {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Options").finish_non_exhaustive()
    }
}

pub(crate) fn agent() -> String {
    format!("{NAME}/{VERSION}")
}

pub(crate) fn encode(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
    text.bytes().map(|byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

pub(crate) fn place(authority: &str) -> &str {
    authority.rsplit_once('@').map_or(authority, |(_, place)| place)
}

fn decoded(text: &str) -> Vec<u8> {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let hex = part.get(..2).filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let byte = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(byte.unwrap_or(b'%'));
        bytes.extend(part.bytes().skip(if byte.is_some() { 2 } else { 0 }));
    }
    bytes
}

fn login(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at_checked(end).unwrap_or((rest, ""));
    let (login, place) = authority.rsplit_once('@')?;
    let (name, password) = login.split_once(':').unwrap_or((login, ""));
    let login = STANDARD.encode([decoded(name), decoded(password)].join(&b':'));
    Some((format!("{scheme}://{place}{path}"), format!("Basic {login}")))
}

fn listed(list: &[String], authority: &str) -> bool {
    list.iter().any(|entry| entry.eq_ignore_ascii_case(place(authority)))
}

pub fn permitted(options: &Options, authority: &str, addresses: &[IpAddr]) -> bool {
    let open = listed(&options.open, authority);
    let private = open || listed(&options.private, authority);
    let blocked = |address: &IpAddr| options.blocked.iter().any(|entry| inner(*entry) == inner(*address));
    let allowed = |address: &IpAddr| match classify(*address) {
        Class::Public => true,
        Class::Private => private,
        Class::Never => open,
    };
    !options.guard || addresses.iter().all(|address| allowed(address) && !blocked(address))
}

pub fn rooted(options: &Options, uri: &Uri) -> Option<Uri> {
    let authority = uri.authority()?;
    let (_, last) = authority.host().rsplit_once('.')?;
    let own = [&options.private, &options.open].into_iter().any(|list| listed(list, authority.as_str()));
    let named = last.starts_with(|c: char| c.is_ascii_alphabetic()) && !last.eq_ignore_ascii_case("svc");
    let public = options.guard && (options.rooted || !own) && named;
    let port = authority.port().map(|port| format!(":{port}")).unwrap_or_default();
    format!("{}://{}.{port}/", uri.scheme_str()?, authority.host()).parse().ok().filter(|_| public)
}

pub fn mixed(addresses: &[SocketAddr]) -> Vec<SocketAddr> {
    let place = |address: &SocketAddr| {
        addresses.iter().filter(|other| other.is_ipv6() == address.is_ipv6()).position(|other| other == address)
    };
    let mut mixed = addresses.to_vec();
    mixed.sort_by_key(place);
    mixed
}

#[derive(Debug)]
struct Guard {
    options: Options,
    lookups: Arc<AtomicU64>,
    inner: DefaultResolver,
}

impl Resolver for Guard {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, Error> {
        self.lookups.fetch_add(1, Ordering::Relaxed);
        let ask = |uri: &Uri| self.inner.resolve(uri, config, timeout).ok();
        let names = [rooted(&self.options, uri), Some(uri.clone())];
        let mut found = names.iter().flatten().find_map(ask).ok_or(Error::HostNotFound)?;
        let order = mixed(&found);
        found.copy_from_slice(&order);
        let addresses: Vec<IpAddr> = found.iter().map(SocketAddr::ip).collect();
        if permitted(&self.options, uri.authority().map_or("", Authority::as_str), &addresses) {
            Ok(found)
        } else {
            Err(Error::Other("refused".into()))
        }
    }
}

fn failure(error: Error) -> Failure {
    Failure::Network(match error {
        Error::Other(_) => return Failure::Refused,
        Error::BodyExceedsLimit(_) => return Failure::TooLarge,
        Error::Timeout(_) => "timeout".to_owned(),
        Error::HostNotFound => "dns".to_owned(),
        Error::Io(error) => {
            error.get_ref().and_then(|inner| inner.downcast_ref()).map_or("connect".to_owned(), handshake)
        }
        _ => "protocol".to_owned(),
    })
}

fn handshake(error: &rustls::Error) -> String {
    let text = format!("{error:?}");
    let words = text.split(|c: char| !c.is_ascii_alphanumeric());
    let words = words.filter(|word| !["", "Other", "OtherError"].contains(word));
    format!("tls: {}", words.take(2).collect::<Vec<&str>>().join(" "))
}

pub struct Client {
    agent: Agent,
    lookups: Arc<AtomicU64>,
}

impl Client {
    pub fn new(options: &Options) -> Result<Client, String> {
        let public = if options.public_roots { webpki_root_certs::TLS_SERVER_ROOT_CERTS } else { &[] };
        let mut roots: Vec<Certificate<'static>> = public.iter().map(|root| Certificate::from_der(root)).collect();
        let mut store = RootCertStore::empty();
        for item in parse_pem(&options.ca) {
            if let PemItem::Certificate(certificate) = item.or(Err("invalid PEM in the CA data"))? {
                store.add(certificate.der().into()).or(Err("invalid certificate in the CA data"))?;
                roots.push(certificate);
            }
        }
        if store.is_empty() && !options.ca.is_empty() {
            return Err("no certificate in the CA data".to_owned());
        }
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::from(roots))
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let config = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_resolve(Some(Duration::from_secs(5)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(10)))
            .max_response_header_size(64 * 1024)
            .user_agent(agent())
            .accept(AutoHeaderValue::None)
            .tls_config(tls)
            .build();
        let lookups = Arc::new(AtomicU64::new(0));
        let guard =
            Guard { options: options.clone(), lookups: Arc::clone(&lookups), inner: DefaultResolver::default() };
        Ok(Client { agent: Agent::with_parts(config, DefaultConnector::default(), guard), lookups })
    }

    pub fn lookups(&self) -> u64 {
        self.lookups.load(Ordering::Relaxed)
    }

    fn exchange(&self, request: &Request, body: impl AsSendBody) -> Result<Response, Failure> {
        let (url, login) = login(&request.url).unzip();
        let builder = ureq::http::Request::builder().method(request.method).uri(url.as_ref().unwrap_or(&request.url));
        let builder = request.headers.iter().fold(builder, |builder, (name, value)| builder.header(name, value));
        let builder = login.iter().fold(builder, |builder, login| builder.header("Authorization", login));
        let web = |prepared: &ureq::http::Request<_>| matches!(prepared.uri().scheme_str(), Some("http" | "https"));
        let prepared = builder.body(body).ok().filter(web).ok_or_else(|| Failure::Network("protocol".to_owned()))?;
        let timeout = Duration::from_secs(if request.timeout == 0 { 30 } else { request.timeout.min(3600) });
        let prepared = self.agent.configure_request(prepared).timeout_global(Some(timeout)).build();
        let mut answer = self.agent.run(prepared).map_err(failure)?;
        let text = |value: &HeaderValue| String::from_utf8_lossy(value.as_bytes()).into_owned();
        let headers = answer.headers().iter().map(|(name, value)| (name.as_str().to_owned(), text(value))).collect();
        let (status, limit) = (answer.status().as_u16(), if request.limit == 0 { 1 << 20 } else { request.limit });
        let body = answer.body_mut().with_config().limit(limit as u64).read_to_vec().map_err(failure);
        let body = if request.method == "POST" { body.unwrap_or_default() } else { body? };
        Ok(Response { status, headers, body })
    }
}

impl Transport for Client {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        match request.method {
            "GET" | "HEAD" | "DELETE" => self.exchange(request, ()),
            "POST" | "PATCH" | "PUT" => self.exchange(request, &request.body),
            _ => Err(Failure::Network("protocol".to_owned())),
        }
    }
}
