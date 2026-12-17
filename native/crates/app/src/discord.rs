use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const APP_ID: &str = "1565029231925264516";
const MIN_GAP: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(30);

trait Pipe: Read + Write + Send {}
impl<T: Read + Write + Send> Pipe for T {}

fn frame(op: i32, payload: &Value) -> Vec<u8> {
    let json = payload.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + json.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(json.len() as i32).to_le_bytes());
    out.extend_from_slice(&json);
    out
}

fn read_frame(pipe: &mut dyn Pipe) -> std::io::Result<(i32, Value)> {
    let mut head = [0u8; 8];
    pipe.read_exact(&mut head)?;
    let op = i32::from_le_bytes(head[..4].try_into().unwrap());
    let len = i32::from_le_bytes(head[4..].try_into().unwrap()).clamp(0, 1 << 20) as usize;
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body)?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

#[cfg(unix)]
fn open() -> Option<Box<dyn Pipe>> {
    let mut bases: Vec<String> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    bases.push("/tmp".into());
    for i in 0..10 {
        for base in &bases {
            for dir in [base.clone(), format!("{base}/app/com.discordapp.Discord"), format!("{base}/snap.discord")] {
                let path = format!("{}/discord-ipc-{i}", dir.trim_end_matches('/'));
                if let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    return Some(Box::new(stream));
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn open() -> Option<Box<dyn Pipe>> {
    (0..10).find_map(|i| {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\?\pipe\discord-ipc-{i}"))
            .ok()
            .map(|f| Box::new(f) as Box<dyn Pipe>)
    })
}

fn connect() -> Option<Box<dyn Pipe>> {
    let mut pipe = open()?;
    pipe.write_all(&frame(0, &json!({ "v": 1, "client_id": APP_ID }))).ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match read_frame(pipe.as_mut()) {
            Ok((1, data)) if data["evt"] == "READY" => return Some(pipe),
            Ok((2, _)) | Err(_) => return None,
            Ok((3, data)) => {
                let _ = pipe.write_all(&frame(4, &data));
            }
            _ => {}
        }
    }
    None
}

/// Keeps the user's Discord profile showing what stepbro terminal is up to. Send `None` to clear it.
pub fn start() -> mpsc::Sender<Option<Value>> {
    let (tx, rx) = mpsc::channel::<Option<Value>>();
    std::thread::Builder::new()
        .name("discord".into())
        .spawn(move || {
            let mut pipe: Option<Box<dyn Pipe>> = None;
            let mut wanted: Option<Value> = None;
            let mut sent: Option<Value> = None;
            let mut sent_at = Instant::now() - MIN_GAP;
            let mut retry_at = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(activity) => wanted = activity,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                while let Ok(activity) = rx.try_recv() {
                    wanted = activity;
                }
                if wanted.is_none() {
                    if pipe.take().is_some() {
                        sent = None;
                    }
                    continue;
                }
                if pipe.is_none() {
                    if Instant::now() < retry_at {
                        continue;
                    }
                    pipe = connect();
                    sent = None;
                    if pipe.is_none() {
                        retry_at = Instant::now() + RETRY;
                        continue;
                    }
                }
                if wanted == sent || sent_at.elapsed() < MIN_GAP {
                    continue;
                }
                let payload = json!({
                    "cmd": "SET_ACTIVITY",
                    "args": { "pid": std::process::id(), "activity": wanted },
                    "nonce": format!("{}", stepbro_proto::now_ms()),
                });
                let ok = pipe.as_mut().is_some_and(|p| p.write_all(&frame(1, &payload)).is_ok());
                if ok {
                    sent = wanted.clone();
                    sent_at = Instant::now();
                } else {
                    pipe = None;
                    retry_at = Instant::now() + RETRY;
                }
            }
        })
        .ok();
    tx
}
