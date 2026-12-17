use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stepbro_proto::{ClientMsg, CoreMsg};

use crate::{Client, Out, core, handle};

const PAGE: &str = include_str!("../../../assets/web/remote.html");
const XTERM_JS: &str = include_str!("../../../assets/web/xterm.js");
const XTERM_CSS: &str = include_str!("../../../assets/web/xterm.css");
const DEFAULT_PORT: u16 = 47_600;

#[derive(Clone, Serialize, Deserialize)]
struct Config {
    token: String,
    port: u16,
    on: bool,
}

static SERVER: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn config_file() -> std::path::PathBuf {
    stepbro_proto::core_dir().join("remote.json")
}

fn config() -> Config {
    if let Ok(bytes) = std::fs::read(config_file())
        && let Ok(config) = serde_json::from_slice::<Config>(&bytes)
    {
        return config;
    }
    let config = Config { token: crate::random_hex::<24>(), port: DEFAULT_PORT, on: false };
    save(&config);
    config
}

fn save(config: &Config) {
    if let Ok(json) = serde_json::to_vec_pretty(config) {
        let _ = std::fs::write(config_file(), json);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(config_file(), std::fs::Permissions::from_mode(0o600));
        }
    }
}

/// The address other devices reach this machine at: the one the default route leaves from.
fn lan_address() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("1.1.1.1:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

pub fn status() -> CoreMsg {
    let config = config();
    let on = SERVER.lock().is_some();
    let urls = if on {
        lan_address().into_iter().map(|ip| format!("http://{ip}:{}/r/{}/", config.port, config.token)).collect()
    } else {
        Vec::new()
    };
    CoreMsg::Remote { on, urls }
}

pub fn set(on: bool) {
    let mut config = config();
    config.on = on;
    save(&config);
    if on { start(&config) } else { stop() }
    core().broadcast((status(), Vec::new()));
}

pub fn resume() {
    let config = config();
    if config.on {
        start(&config);
    }
}

fn stop() {
    if let Some(running) = SERVER.lock().take() {
        running.store(false, Ordering::Relaxed);
    }
}

fn start(config: &Config) {
    let mut slot = SERVER.lock();
    if slot.is_some() {
        return;
    }
    let listener = match TcpListener::bind(("0.0.0.0", config.port)) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("stepbro core: phone access could not start: {err}");
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    let running = Arc::new(AtomicBool::new(true));
    *slot = Some(running.clone());
    let prefix = format!("/r/{}/", config.token);
    std::thread::Builder::new()
        .name("remote".into())
        .spawn(move || {
            while running.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let prefix = prefix.clone();
                        std::thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = serve(stream, &prefix);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(150)),
                    Err(_) => std::thread::sleep(Duration::from_millis(150)),
                }
            }
        })
        .ok();
}

struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

fn read_request(stream: &mut TcpStream) -> io::Result<HttpRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 || head.len() > 16 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let method = first.next().unwrap_or_default().to_string();
    let path = first.next().unwrap_or_default().split('?').next().unwrap_or_default().to_string();
    let length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(4 * 1024 * 1024);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body)?;
    Ok(HttpRequest { method, path, body })
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn serve(mut stream: TcpStream, prefix: &str) -> io::Result<()> {
    let request = read_request(&mut stream)?;
    let base = prefix.trim_end_matches('/');
    let rest = if request.path == base { Some("") } else { request.path.strip_prefix(prefix) };
    let Some(rest) = rest else { return respond(&mut stream, "404 Not Found", "text/plain", b"Not found") };
    match (request.method.as_str(), rest) {
        ("GET", "") if request.path == base => {
            let head = format!("HTTP/1.1 302 Found\r\nLocation: {prefix}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes())
        }
        ("GET", "") => respond(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes()),
        ("GET", "xterm.js") => respond(&mut stream, "200 OK", "text/javascript", XTERM_JS.as_bytes()),
        ("GET", "xterm.css") => respond(&mut stream, "200 OK", "text/css", XTERM_CSS.as_bytes()),
        ("GET", "events") => {
            stream.set_read_timeout(None)?;
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n")?;
            let mut events = EventStream::open();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = events.read(&mut buf)?;
                if n == 0 {
                    return Ok(());
                }
                stream.write_all(&buf[..n])?;
                stream.flush()?;
            }
        }
        ("POST", "send") => {
            if receive(&request.body) {
                respond(&mut stream, "200 OK", "application/json", b"{}")
            } else {
                respond(&mut stream, "400 Bad Request", "application/json", b"{\"error\":true}")
            }
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", b"Not found"),
    }
}

/// Messages from the phone. It can watch, type and answer, but never resizes a terminal or stops the core.
fn receive(body: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return false };
    let Some(client) = value.get("client").and_then(Value::as_u64) else { return false };
    let Some(msg) = value.get("m").cloned().and_then(|m| serde_json::from_value::<ClientMsg>(m).ok()) else { return false };
    let data = value.get("d").and_then(Value::as_str).and_then(|d| BASE64.decode(d).ok()).unwrap_or_default();
    let allowed = matches!(
        msg,
        ClientMsg::Attach { .. }
            | ClientMsg::Detach { .. }
            | ClientMsg::Input { .. }
            | ClientMsg::Viewed { .. }
            | ClientMsg::NoteAdd { .. }
            | ClientMsg::NoteUpdate { .. }
    );
    if !allowed {
        return false;
    }
    let Some(tx) = core().clients.lock().get(&client).map(|c| c.tx.clone()) else { return false };
    handle(client, msg, data, &tx);
    true
}

/// One phone's live feed: core messages as Server-Sent Events, until the phone goes away.
struct EventStream {
    id: u64,
    rx: mpsc::Receiver<Out>,
    pending: Vec<u8>,
    sent: usize,
}

impl EventStream {
    fn open() -> Self {
        let core = core();
        let id = core.next_client.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel::<Out>();
        core.clients.lock().insert(id, Client { tx: tx.clone(), attached: HashSet::new() });
        *core.quiet_since.lock() = None;
        let _ = tx.send((CoreMsg::Hello { version: stepbro_proto::VERSION.into(), pid: id as u32 }, Vec::new()));
        handle(id, ClientMsg::Hello { version: "web".into() }, Vec::new(), &tx);
        Self { id, rx, pending: format!("retry: 2000\nevent: client\ndata: {id}\n\n").into_bytes(), sent: 0 }
    }

    fn encode(msg: &CoreMsg, bytes: &[u8]) -> Vec<u8> {
        let payload = if bytes.is_empty() { json!({ "m": msg }) } else { json!({ "m": msg, "d": BASE64.encode(bytes) }) };
        format!("data: {payload}\n\n").into_bytes()
    }
}

impl Read for EventStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.sent >= self.pending.len() {
            self.pending.clear();
            self.sent = 0;
            match self.rx.recv_timeout(Duration::from_secs(15)) {
                Ok((msg, bytes)) => {
                    self.pending = Self::encode(&msg, &bytes);
                    while let Ok((msg, bytes)) = self.rx.try_recv() {
                        if self.pending.len() > 512 * 1024 {
                            break;
                        }
                        self.pending.extend(Self::encode(&msg, &bytes));
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => self.pending = b": keepalive\n\n".to_vec(),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = (self.pending.len() - self.sent).min(buf.len());
        buf[..n].copy_from_slice(&self.pending[self.sent..self.sent + n]);
        self.sent += n;
        Ok(n)
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        core().clients.lock().remove(&self.id);
    }
}
