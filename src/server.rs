use crate::report::Metrics;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const WORKERS: usize = 8;
const HEAD: usize = 8192;
const END: &[u8] = b"\r\n\r\n";
const DEADLINE: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(100);
const PLAIN: &str = "text/plain; charset=utf-8";
const EXPOSITION: &str = "text/plain; version=0.0.4; charset=utf-8";

#[derive(Debug, Default)]
pub struct Health {
    pub started: u64,
    pub window: u64,
    pub last: AtomicU64,
    pub ready: AtomicBool,
}

impl Health {
    pub fn new(started: u64, interval: u64) -> Health {
        Health { started, window: 2 * interval + 900, ..Health::default() }
    }
}

pub(crate) fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        _ => "Service Unavailable",
    }
}

fn plain(status: u16) -> (u16, &'static str, String) {
    (status, PLAIN, format!("{}\n", reason(status)))
}

pub fn respond(head: &str, health: &Health, metrics: &Mutex<Metrics>, now: u64) -> (u16, &'static str, String) {
    let mut parts = head.split("\r\n").next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return plain(400);
    };
    if method.is_empty() || target.is_empty() {
        return plain(400);
    }
    if method != "GET" {
        return plain(405);
    }
    let up = |fine: bool| plain(if fine { 200 } else { 503 });
    let last = health.last.load(Ordering::Relaxed).max(health.started);
    match target.split('?').next().unwrap_or_default() {
        "/healthz" | "/livez" => up(now.abs_diff(last) <= health.window),
        "/readyz" => up(health.ready.load(Ordering::Relaxed)),
        "/metrics" => (200, EXPOSITION, lock(metrics).render()),
        _ => plain(404),
    }
}

fn read(stream: &TcpStream, room: usize, chunk: &mut [u8], until: Instant) -> Option<usize> {
    let left = until.saturating_duration_since(Instant::now());
    stream.set_read_timeout(Some(left)).and_then(|()| stream.take(room as u64).read(chunk)).ok()
}

fn handle(mut stream: TcpStream, health: &Health, metrics: &Mutex<Metrics>, clock: fn() -> u64) {
    let until = Instant::now() + DEADLINE;
    let (mut head, mut chunk) = (Vec::new(), [0u8; 512]);
    let (status, kind, body) = loop {
        match read(&stream, (HEAD + END.len()).saturating_sub(head.len()), &mut chunk, until) {
            None => break plain(408),
            Some(0) => return,
            Some(size) => head.extend(chunk.iter().take(size)),
        }
        if let Some(end) = head.windows(END.len()).position(|window| window == END) {
            let text = std::str::from_utf8(head.get(..end).unwrap_or_default()).unwrap_or_default();
            break respond(text, health, metrics, clock());
        }
        if head.len() >= HEAD + END.len() {
            break plain(431);
        }
    };
    let allow = if status == 405 { "Allow: GET\r\n" } else { "" };
    let answer = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{allow}Connection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    );
    let _ = stream.set_write_timeout(Some(DEADLINE));
    let _ = stream.write_all(answer.as_bytes());
    let _ = stream.shutdown(Shutdown::Write);
    while read(&stream, chunk.len(), &mut chunk, until).is_some_and(|size| size > 0) {}
}

fn work(listener: &TcpListener, health: &Health, metrics: &Mutex<Metrics>, clock: fn() -> u64) {
    loop {
        match listener.accept() {
            Ok((stream, _)) => handle(stream, health, metrics, clock),
            Err(_) => thread::sleep(PAUSE),
        }
    }
}

pub fn ask(addresses: &[SocketAddr], path: &str) -> io::Result<String> {
    let mut answer = String::new();
    let asked = TcpStream::connect(addresses).and_then(|mut stream| {
        let bounded = stream.set_read_timeout(Some(DEADLINE));
        let sent = bounded.and_then(|()| stream.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes()));
        sent.and_then(|()| stream.take(HEAD as u64).read_to_string(&mut answer))
    });
    asked.map(|_| answer.lines().next().unwrap_or_default().to_string())
}

pub fn serve(listener: TcpListener, health: Arc<Health>, metrics: Arc<Mutex<Metrics>>, clock: fn() -> u64) {
    thread::scope(|scope| {
        for _ in 1..WORKERS {
            let _ = thread::Builder::new().spawn_scoped(scope, || work(&listener, &health, &metrics, clock));
        }
        work(&listener, &health, &metrics, clock);
    });
}
