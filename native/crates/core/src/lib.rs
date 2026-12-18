mod browser;
mod codex;
mod hooks;
mod http;
mod mcp;
mod notes;
mod remote;
mod prompts;
mod shell;
mod snapshot;
pub mod stats;
mod workspaces;

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Processor, Rgb, StdSyncHandler};
use interprocess::local_socket::traits::{ListenerExt, Stream as _};
use interprocess::local_socket::{GenericFilePath, GenericNamespaced, ListenerOptions, Stream, prelude::*};
use parking_lot::Mutex;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use stepbro_proto::{ClientMsg, CoreMsg, NewSession, Palette, SessionInfo, Status, VERSION, now_ms, read_frame, write_frame};

pub use snapshot::{screen_text, snapshot};

use crate::notes::Notes;

const HISTORY: usize = 10_000;
const SNAPSHOT_HISTORY: usize = 5_000;
const IDLE_EXIT: Duration = Duration::from_secs(60);
const WORKING_MS: u64 = 1_500;

/// Inherited from a Claude Code that started the app, these make agents think they are nested sessions.
const NESTED_AGENT_MARKERS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_BRIDGE_SESSION_ID",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
];

pub(crate) type Out = (CoreMsg, Vec<u8>);

pub(crate) struct Client {
    pub(crate) tx: mpsc::Sender<Out>,
    pub(crate) attached: HashSet<String>,
}

struct Shared {
    id: String,
    info: Mutex<SessionInfo>,
    writer: Mutex<Box<dyn Write + Send>>,
    size: Mutex<WindowSize>,
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let shared = &self.0;
        match event {
            Event::PtyWrite(text) => {
                let _ = shared.writer.lock().write_all(text.as_bytes());
            }
            Event::Title(title) => {
                let info = {
                    let mut info = shared.info.lock();
                    if info.title.as_deref() == Some(title.as_str()) {
                        return;
                    }
                    info.title = Some(title);
                    info.clone()
                };
                core().mark_dirty();
                core().broadcast((CoreMsg::Session { session: info }, Vec::new()));
            }
            Event::ColorRequest(index, reply) => {
                let rgb = core().color(index);
                let _ = shared.writer.lock().write_all(reply(rgb).as_bytes());
            }
            Event::TextAreaSizeRequest(reply) => {
                let size = *shared.size.lock();
                let _ = shared.writer.lock().write_all(reply(size).as_bytes());
            }
            _ => {}
        }
    }
}

struct Session {
    restarting: std::sync::atomic::AtomicBool,
    archiving: std::sync::atomic::AtomicBool,
    launch: NewSession,
    saved_at: Mutex<u64>,
    shared: Arc<Shared>,
    term: Mutex<(Term<Listener>, Processor<StdSyncHandler>)>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>,
    closing: std::sync::atomic::AtomicBool,
    /// What is being typed into a shell, to spot an agent started by hand.
    line: Mutex<shell::Line>,
    agent_since: AtomicU64,
}

impl Session {
    fn kill(&self) {
        if let Some(killer) = self.killer.lock().as_mut() {
            let _ = killer.kill();
        }
    }

    fn alive(&self) -> bool {
        self.shared.info.lock().alive
    }

    fn save_screen(&self) {
        let data = snapshot(&self.term.lock().0, 2_000);
        let _ = std::fs::create_dir_all(stepbro_proto::core_dir().join("screens"));
        let _ = std::fs::write(screen_file(&self.shared.id), data);
    }
}

#[derive(Default)]
struct Bus {
    waiting: HashSet<String>,
    inbox: HashMap<String, Vec<(String, String)>>,
    last_sender: HashMap<String, String>,
    sent_at: HashMap<String, Instant>,
}

pub struct Core {
    pub(crate) topito: std::sync::atomic::AtomicBool,
    pub(crate) dirty: std::sync::atomic::AtomicBool,
    sessions: Mutex<Vec<Arc<Session>>>,
    pub(crate) clients: Mutex<HashMap<u64, Client>>,
    palette: Mutex<Palette>,
    pub(crate) next_client: AtomicU64,
    pub(crate) quiet_since: Mutex<Option<Instant>>,
    endpoints: OnceLock<http::Endpoints>,
    notes: OnceLock<Notes>,
    workspaces: OnceLock<workspaces::Workspaces>,
    bus: Mutex<Bus>,
    archived: Mutex<Option<Vec<Shelved>>>,
}

static CORE: OnceLock<Core> = OnceLock::new();

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Saved {
    info: SessionInfo,
    launch: NewSession,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Shelved {
    saved: Saved,
    archived_ms: u64,
}

fn archived_file() -> std::path::PathBuf {
    stepbro_proto::core_dir().join("archived.json")
}

fn saved_file() -> std::path::PathBuf {
    stepbro_proto::core_dir().join("sessions.json")
}

fn screen_file(id: &str) -> std::path::PathBuf {
    stepbro_proto::core_dir().join("screens").join(format!("{id}.ans"))
}

/// Bytes from the system's secure random source, on every platform.
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    if getrandom::fill(&mut bytes).is_err() {
        let seed = (now_ms() as u128) << 32 ^ std::process::id() as u128;
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (seed.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835).rotate_left(i as u32 * 7) & 0xff) as u8;
        }
    }
    bytes
}

pub(crate) fn random_hex<const N: usize>() -> String {
    random_bytes::<N>().iter().map(|b| format!("{b:02x}")).collect()
}

fn uuid_v4() -> String {
    let mut bytes = random_bytes::<16>();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// Claude Code keeps each conversation in ~/.claude/projects/<folder with / and . as ->/<id>.jsonl.
fn claude_conversation_exists(cwd: &std::path::Path, conversation: &str) -> bool {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from).unwrap_or_default();
    let folder: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    home.join(".claude/projects").join(folder).join(format!("{conversation}.jsonl")).is_file()
}

pub(crate) fn core() -> &'static Core {
    CORE.get_or_init(|| Core {
        topito: std::sync::atomic::AtomicBool::new(false),
        dirty: std::sync::atomic::AtomicBool::new(false),
        sessions: Mutex::new(Vec::new()),
        clients: Mutex::new(HashMap::new()),
        palette: Mutex::new(Palette::default()),
        next_client: AtomicU64::new(1),
        quiet_since: Mutex::new(Some(Instant::now())),
        endpoints: OnceLock::new(),
        notes: OnceLock::new(),
        workspaces: OnceLock::new(),
        archived: Mutex::new(None),
        bus: Mutex::new(Bus::default()),
    })
}

fn new_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mixed = nanos ^ ((std::process::id() as u128) << 64) ^ (core().next_client.load(Ordering::Relaxed) as u128).rotate_left(17);
    format!("{:012x}", (mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 64) as u64 & 0xffff_ffff_ffff)
}

impl Core {
    pub(crate) fn broadcast(&self, out: Out) {
        for client in self.clients.lock().values() {
            let _ = client.tx.send(out.clone());
        }
    }

    fn send_attached(&self, id: &str, msg: CoreMsg, bytes: &[u8]) {
        for client in self.clients.lock().values() {
            if client.attached.contains(id) {
                let _ = client.tx.send((msg.clone(), bytes.to_vec()));
            }
        }
    }

    fn color(&self, index: usize) -> Rgb {
        let palette = self.palette.lock();
        let rgb = |c: [u8; 3]| Rgb { r: c[0], g: c[1], b: c[2] };
        match index {
            0..=15 => palette.ansi.get(index).copied().map(rgb).unwrap_or(Rgb { r: 128, g: 128, b: 128 }),
            16..=255 => {
                let i = (index - 16) as u8;
                if index < 232 {
                    let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                    Rgb { r: level(i / 36), g: level((i / 6) % 6), b: level(i % 6) }
                } else {
                    let v = 8 + (index as u8 - 232) * 10;
                    Rgb { r: v, g: v, b: v }
                }
            }
            257 => rgb(palette.background),
            258 => rgb(palette.cursor),
            _ => rgb(palette.foreground),
        }
    }

    fn notes(&self) -> &Notes {
        self.notes.get_or_init(|| Notes::open(stepbro_proto::core_dir().join("notes.json")))
    }

    /// A session whose program ended: it keeps its screen and waits to be restarted or closed.
    fn exited(&self, session: &Arc<Session>, code: Option<i32>) {
        let info = {
            let mut info = session.shared.info.lock();
            info.alive = false;
            info.pid = None;
            info.exit_code = if info.paused { None } else { code };
            info.status = Status::Idle;
            info.tool = None;
            if info.agent.take().is_some() {
                info.hooked = false;
            }
            info.clone()
        };
        session.save_screen();
        self.mark_dirty();
        self.broadcast((CoreMsg::Session { session: info }, Vec::new()));
        if self.sessions.lock().iter().all(|s| !s.alive()) && self.clients.lock().is_empty() {
            *self.quiet_since.lock() = Some(Instant::now());
        }
    }

    /// Starts an ended session's program again, in the same place, keeping what it showed.
    fn revive(&self, session: &Arc<Session>) {
        self.sessions.lock().retain(|s| !Arc::ptr_eq(s, session));
        let size = *session.shared.size.lock();
        let launch = NewSession { cols: size.num_cols, rows: size.num_lines, ..session.launch.clone() };
        let mut info = session.shared.info.lock().clone();
        info.paused = false;
        info.exit_code = None;
        info.alive = true;
        let id = info.id.clone();
        match self.spawn(launch.clone(), Some(Saved { info, launch })) {
            Ok(_) => self.resend(&id),
            Err(err) => {
                eprintln!("stepbro core: could not restart {id}: {err:#}");
                self.sessions.lock().push(session.clone());
            }
        }
    }

    /// An ended session brought back from disk: its last screen, and no program running.
    fn ghost(&self, saved: Saved) {
        let size = TermSize::new(saved.launch.cols.max(2) as usize, saved.launch.rows.max(1) as usize);
        let window = WindowSize { num_lines: saved.launch.rows.max(1), num_cols: saved.launch.cols.max(2), cell_width: 8, cell_height: 17 };
        let shared = Arc::new(Shared {
            id: saved.info.id.clone(),
            info: Mutex::new(saved.info.clone()),
            writer: Mutex::new(Box::new(std::io::sink())),
            size: Mutex::new(window),
        });
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        let mut term = Term::new(config, &size, Listener(shared.clone()));
        let mut parser = Processor::new();
        if let Ok(screen) = std::fs::read(screen_file(&saved.info.id)) {
            parser.advance(&mut term, &screen);
        }
        self.sessions.lock().push(Arc::new(Session {
            shared,
            term: Mutex::new((term, parser)),
            master: Mutex::new(None),
            killer: Mutex::new(None),
            closing: std::sync::atomic::AtomicBool::new(false),
            launch: saved.launch,
            restarting: std::sync::atomic::AtomicBool::new(false),
            archiving: std::sync::atomic::AtomicBool::new(false),
            saved_at: Mutex::new(u64::MAX),
            line: Mutex::default(),
            agent_since: AtomicU64::new(0),
        }));
    }

    fn with_archived<R>(&self, f: impl FnOnce(&mut Vec<Shelved>) -> R) -> R {
        let mut guard = self.archived.lock();
        let list = guard.get_or_insert_with(|| {
            std::fs::read(archived_file()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
        });
        f(list)
    }

    fn archived_changed(&self) {
        let (data, sessions) = self.with_archived(|list| {
            let sessions = list.iter().map(|s| stepbro_proto::ArchivedSession { info: s.saved.info.clone(), archived_ms: s.archived_ms }).collect();
            (serde_json::to_vec(list).unwrap_or_default(), sessions)
        });
        let _ = std::fs::write(archived_file(), data);
        self.broadcast((CoreMsg::Archived { sessions }, Vec::new()));
    }

    fn archived_list(&self) -> Vec<stepbro_proto::ArchivedSession> {
        self.with_archived(|list| list.iter().map(|s| stepbro_proto::ArchivedSession { info: s.saved.info.clone(), archived_ms: s.archived_ms }).collect())
    }

    /// Puts a session away: its program ends, its screen and launch are kept to bring it back later.
    fn archive(&self, id: &str) {
        let Some(session) = self.session(id) else { return };
        let data = snapshot(&session.term.lock().0, 2_000);
        let _ = std::fs::create_dir_all(stepbro_proto::core_dir().join("screens"));
        let _ = std::fs::write(screen_file(id), data);
        let mut info = session.shared.info.lock().clone();
        info.status = Status::Idle;
        info.unread = false;
        info.pid = None;
        let size = *session.shared.size.lock();
        let launch = NewSession { cols: size.num_cols, rows: size.num_lines, start: None, ..session.launch.clone() };
        self.with_archived(|list| {
            list.retain(|s| s.saved.info.id != id);
            list.insert(0, Shelved { saved: Saved { info, launch }, archived_ms: now_ms() });
        });
        self.archived_changed();
        session.archiving.store(true, Ordering::Relaxed);
        if session.alive() {
            session.kill();
        } else {
            self.forget(id, true);
        }
    }

    fn unarchive(&self, id: &str, cols: u16, rows: u16) -> Option<SessionInfo> {
        let shelved = self.with_archived(|list| {
            let index = list.iter().position(|s| s.saved.info.id == id)?;
            Some(list.remove(index))
        })?;
        self.archived_changed();
        let mut saved = shelved.saved;
        if cols > 1 && rows > 0 {
            saved.launch.cols = cols;
            saved.launch.rows = rows;
        }
        self.spawn(saved.launch.clone(), Some(saved)).ok()
    }

    fn delete_archived(&self, id: &str) {
        let found = self.with_archived(|list| {
            let before = list.len();
            list.retain(|s| s.saved.info.id != id);
            before != list.len()
        });
        if found {
            let _ = std::fs::remove_file(screen_file(id));
            self.archived_changed();
        }
    }

    /// Sends a fresh copy of the screen to every window showing this session.
    fn resend(&self, id: &str) {
        let Some(session) = self.session(id) else { return };
        let guard = session.term.lock();
        let data = snapshot(&guard.0, SNAPSHOT_HISTORY);
        let (cols, rows) = (guard.0.columns() as u16, guard.0.screen_lines() as u16);
        drop(guard);
        for client in self.clients.lock().values() {
            if client.attached.contains(id) {
                let _ = client.tx.send((CoreMsg::Snapshot { id: id.to_string(), cols, rows }, data.clone()));
            }
        }
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Writes the session list, and the screens that changed, so they come back after a restart.
    fn save(&self, screens: bool) {
        let sessions: Vec<Arc<Session>> = self.sessions.lock().clone();
        if self.dirty.swap(false, Ordering::Relaxed) {
            let list: Vec<Saved> = sessions.iter().map(|s| Saved { info: s.shared.info.lock().clone(), launch: s.launch.clone() }).collect();
            if let Ok(json) = serde_json::to_vec_pretty(&list) {
                let file = saved_file();
                let tmp = file.with_extension("json.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(&tmp, &file);
                }
            }
        }
        if !screens {
            return;
        }
        let dir = stepbro_proto::core_dir().join("screens");
        let _ = std::fs::create_dir_all(&dir);
        for session in sessions {
            let last = session.shared.info.lock().last_output_ms;
            let mut saved_at = session.saved_at.lock();
            if last <= *saved_at {
                continue;
            }
            let data = snapshot(&session.term.lock().0, 2_000);
            if std::fs::write(screen_file(&session.shared.id), data).is_ok() {
                *saved_at = last;
            }
        }
    }

    fn restore(&self) {
        let Ok(bytes) = std::fs::read(saved_file()) else { return };
        let Ok(list) = serde_json::from_slice::<Vec<Saved>>(&bytes) else { return };
        for saved in list {
            if !saved.launch.cwd.is_dir() {
                continue;
            }
            if !saved.info.alive || stepbro_proto::core_dir().join("resume-off").exists() {
                let mut saved = saved;
                saved.info.alive = false;
                saved.info.pid = None;
                saved.info.status = Status::Idle;
                saved.info.agent = None;
                self.ghost(saved);
                continue;
            }
            let launch = saved.launch.clone();
            if let Err(err) = self.spawn(launch, Some(saved)) {
                eprintln!("stepbro core: could not bring a session back: {err:#}");
            }
        }
    }

    fn workspaces(&self) -> &workspaces::Workspaces {
        self.workspaces.get_or_init(|| workspaces::Workspaces::open(stepbro_proto::core_dir().join("workspaces.json")))
    }

    fn workspaces_changed(&self) {
        self.broadcast((CoreMsg::Workspaces { workspaces: self.workspaces().all() }, Vec::new()));
    }

    /// Types a start command once the program has drawn its first screen and gone quiet.
    fn type_when_ready(&self, id: String, text: String) {
        std::thread::spawn(move || {
            let started = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(150));
                let Some(session) = core().session(&id) else { return };
                let last = session.shared.info.lock().last_output_ms;
                let quiet = last > 0 && now_ms().saturating_sub(last) > 700;
                if quiet || started.elapsed() > Duration::from_secs(15) {
                    break;
                }
            }
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                core().type_into(&id, line, true);
                std::thread::sleep(Duration::from_millis(400));
            }
        });
    }

    fn notes_changed(&self, added: Option<String>) {
        self.broadcast((CoreMsg::Notes { notes: self.notes().all(), added }, Vec::new()));
    }

    fn screen(&self, id: &str, lines: usize) -> Vec<String> {
        let Some(session) = self.session(id) else { return Vec::new() };
        let guard = session.term.lock();
        let mut rows = screen_text(&guard.0);
        while rows.last().is_some_and(|r| r.trim().is_empty()) {
            rows.pop();
        }
        let start = rows.len().saturating_sub(lines);
        rows.split_off(start)
    }

    fn type_into(&self, id: &str, text: &str, submit: bool) {
        let Some(session) = self.session(id) else { return };
        let bracketed = session.term.lock().0.mode().contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE);
        let body = if bracketed { format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")) } else { text.replace('\n', "\r") };
        let _ = session.shared.writer.lock().write_all(body.as_bytes());
        let shell = session.launch.preset == "shell";
        if shell {
            self.typed(&session, body.as_bytes());
        }
        if submit {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                let _ = session.shared.writer.lock().write_all(b"\r");
                if shell {
                    core().typed(&session, b"\r");
                }
            });
        }
        self.bus.lock().sent_at.insert(id.to_string(), Instant::now());
    }

    fn note_sender(&self, to: &str, from: &str) {
        let mut bus = self.bus.lock();
        bus.last_sender.insert(to.to_string(), from.to_string());
        bus.sent_at.insert(to.to_string(), Instant::now());
    }

    fn reply_target(&self, me: &str) -> Option<String> {
        self.bus.lock().last_sender.get(me).cloned()
    }

    /// Queues a message for another agent and delivers it if they are free. True when delivered now.
    fn post(&self, from: &str, to: &str, text: &str) -> bool {
        self.bus.lock().inbox.entry(to.to_string()).or_default().push((from.to_string(), text.to_string()));
        self.try_deliver(to)
    }

    fn set_waiting(&self, id: &str, on: bool) {
        let mut bus = self.bus.lock();
        if on {
            bus.waiting.insert(id.to_string());
        } else {
            bus.waiting.remove(id);
        }
    }

    fn take_messages(&self, id: &str) -> Vec<(String, String)> {
        self.bus.lock().inbox.remove(id).unwrap_or_default()
    }

    fn try_deliver(&self, to: &str) -> bool {
        if self.bus.lock().waiting.contains(to) {
            return false;
        }
        let Some(session) = self.session(to) else { return false };
        let info = session.shared.info.lock().clone();
        if info.preset == "shell" || !matches!(info.status, Status::Idle | Status::Done) {
            return false;
        }
        let messages = {
            let mut bus = self.bus.lock();
            if bus.sent_at.get(to).is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
                return false;
            }
            match bus.inbox.remove(to) {
                Some(m) if !m.is_empty() => m,
                _ => return false,
            }
        };
        let infos = self.infos();
        let who = |id: &str| {
            infos
                .iter()
                .find(|s| s.id == id)
                .map(|s| format!("{} ({}, {})", s.name.clone().or(s.title.clone()).unwrap_or_else(|| "a session".into()), s.preset, &s.id[..8.min(s.id.len())]))
                .unwrap_or_else(|| id.to_string())
        };
        let text = messages.iter().map(|(from, text)| format!("Message from {}: {}", who(from), text)).collect::<Vec<_>>().join("\n\n");
        let last = messages.last().map(|(from, _)| from.clone()).unwrap_or_default();
        self.note_sender(to, &last);
        let suffix = format!(" — reply with the stepbro tool \"report\", to: \"{}\".", &last[..8.min(last.len())]);
        self.type_into(to, &format!("{text}{suffix}"), true);
        true
    }

    fn apply_hook(&self, id: &str, name: &str, payload: &serde_json::Value) {
        let Some(session) = self.session(id) else { return };
        if name == "UserPromptSubmit"
            && let Some(text) = payload.get("prompt").and_then(serde_json::Value::as_str).filter(|t| !t.trim().is_empty())
        {
            let info = session.shared.info.lock();
            prompts::add(&stepbro_proto::PromptRecord {
                ts: now_ms(),
                session: id.to_string(),
                project: info.project.clone(),
                preset: info.preset.clone(),
                text: text.to_string(),
            });
        }
        let info = {
            let mut info = session.shared.info.lock();
            let conversation = payload.get("session_id").and_then(serde_json::Value::as_str).map(str::to_string);
            let new_conversation = conversation.is_some() && conversation != info.agent_session;
            if new_conversation {
                info.agent_session = conversation;
                self.mark_dirty();
            }
            // Claude typed by hand in a shell reports here too, through the shell's agent commands.
            let mut agent_changed = false;
            if info.preset == "shell" {
                if name == "SessionEnd" {
                    agent_changed = info.agent.take().is_some();
                } else if info.agent.as_deref() != Some("claude") {
                    info.agent = Some("claude".into());
                    agent_changed = true;
                }
            }
            if agent_changed && info.agent.is_some() {
                session.agent_since.store(now_ms(), Ordering::Relaxed);
            }
            let applied = hooks::apply(&mut info, name, payload);
            if info.preset == "shell" && info.agent.is_none() {
                info.hooked = false;
            }
            if !applied && !new_conversation && !agent_changed {
                return;
            }
            info.clone()
        };
        let free = matches!(info.status, Status::Idle | Status::Done);
        self.broadcast((CoreMsg::Session { session: info }, Vec::new()));
        if free {
            self.try_deliver(id);
        }
    }

    fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.sessions.lock().iter().find(|s| s.shared.id == id).cloned()
    }

    fn infos(&self) -> Vec<SessionInfo> {
        self.sessions.lock().iter().map(|s| s.shared.info.lock().clone()).collect()
    }

    fn create(&self, opts: NewSession) -> anyhow::Result<SessionInfo> {
        self.spawn(opts, None)
    }

    fn spawn(&self, opts: NewSession, restore: Option<Saved>) -> anyhow::Result<SessionInfo> {
        let size = PtySize { rows: opts.rows.max(1), cols: opts.cols.max(2), pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size)?;
        let id = restore.as_ref().map(|r| r.info.id.clone()).unwrap_or_else(new_id);
        let mut template = opts.args.clone();
        let mut agent_session = None;
        if template.iter().any(|a| a.contains("{agentSession}")) {
            let previous = restore.as_ref().and_then(|r| r.info.agent_session.clone()).or_else(|| opts.resume.clone());
            match previous.filter(|conversation| claude_conversation_exists(&opts.cwd, conversation)) {
                Some(conversation) => {
                    for arg in template.iter_mut() {
                        *arg = arg.replace("--session-id '{agentSession}'", "--resume '{agentSession}'").replace("--session-id {agentSession}", "--resume {agentSession}");
                    }
                    // The same flag when each argument comes on its own, as on Windows.
                    for i in 1..template.len() {
                        if template[i - 1] == "--session-id" && template[i].contains("{agentSession}") {
                            template[i - 1] = "--resume".into();
                        }
                    }
                    agent_session = Some(conversation);
                }
                None => agent_session = Some(uuid_v4()),
            }
        } else if let Some(saved) = restore.as_ref().filter(|_| !opts.resume_args.is_empty()) {
            // Other agents pick up their own last conversation: Codex by its id, the rest by folder.
            let by_id = opts.resume_args.iter().any(|a| a.contains("{agentSession}"));
            let mut previous = saved.info.agent_session.clone();
            if by_id && previous.is_none() && opts.preset == "codex" {
                previous = self.codex_thread(&opts.env, &saved.info, None);
            }
            if !by_id || previous.is_some() {
                template = opts.resume_args.clone();
                agent_session = previous;
            }
        }
        let mut args = self.substitute(&id, &template)?;
        if let Some(conversation) = &agent_session {
            for arg in args.iter_mut() {
                *arg = arg.replace("{agentSession}", conversation);
            }
        }
        let hooked = opts.args.iter().any(|a| a.contains("{hooksSettings}"));
        let mut env = opts.env.clone();
        if opts.preset == "shell" {
            args = self.wrap_shell(&id, &opts.program, args, &mut env);
        }
        let mut cmd = CommandBuilder::new(&opts.program);
        cmd.args(&args);
        cmd.cwd(&opts.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "stepbro");
        cmd.env_remove("TERM_PROGRAM_VERSION");
        for key in NESTED_AGENT_MARKERS {
            cmd.env_remove(key);
        }
        // Apps opened from the Dock get no LANG, and without it shells mangle accents and emoji.
        if !cfg!(windows) && std::env::var_os("LANG").is_none() {
            cmd.env("LANG", "en_US.UTF-8");
        }
        for (k, v) in &env {
            cmd.env(k, v);
        }
        cmd.env("STEPBRO_SESSION_ID", &id);
        if let Some(endpoints) = self.endpoints.get() {
            cmd.env("STEPBRO_MCP_URL", format!("{}{id}", endpoints.mcp));
        }
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let killer = child.clone_killer();
        let now = now_ms();
        let info = SessionInfo {
            id: id.clone(),
            project: opts.project.clone(),
            preset: opts.preset.clone(),
            cwd: opts.cwd.clone(),
            title: None,
            name: None,
            status: Status::Idle,
            unread: false,
            created_ms: now,
            last_output_ms: 0,
            pid: child.process_id(),
            hooked,
            last_message: None,
            tool: None,
            agent_session,
            alive: true,
            exit_code: None,
            paused: false,
            pinned: false,
            changed_files: Vec::new(),
            preview_url: None,
            agent: None,
        };
        let info = match &restore {
            Some(saved) => SessionInfo {
                name: saved.info.name.clone(),
                title: saved.info.title.clone(),
                created_ms: saved.info.created_ms,
                pinned: saved.info.pinned,
                changed_files: saved.info.changed_files.clone(),
                preview_url: saved.info.preview_url.clone(),
                ..info
            },
            None => info,
        };
        let window = WindowSize { num_lines: size.rows, num_cols: size.cols, cell_width: 8, cell_height: 17 };
        let shared = Arc::new(Shared { id: id.clone(), info: Mutex::new(info.clone()), writer: Mutex::new(writer), size: Mutex::new(window) });
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        let mut term = Term::new(config, &TermSize::new(size.cols as usize, size.rows as usize), Listener(shared.clone()));
        let mut parser = Processor::new();
        if let Some(screen) = restore.as_ref().and_then(|r| std::fs::read(screen_file(&r.info.id)).ok()) {
            parser.advance(&mut term, &screen);
            parser.advance(&mut term, b"\x1b[0m\r\n");
        }
        let session = Arc::new(Session {
            shared: shared.clone(),
            term: Mutex::new((term, parser)),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(Some(killer)),
            closing: std::sync::atomic::AtomicBool::new(false),
            launch: opts.clone(),
            restarting: std::sync::atomic::AtomicBool::new(false),
            archiving: std::sync::atomic::AtomicBool::new(false),
            saved_at: Mutex::new(0),
            line: Mutex::default(),
            agent_since: AtomicU64::new(0),
        });
        self.sessions.lock().push(session.clone());
        self.mark_dirty();
        *self.quiet_since.lock() = None;

        if restore.is_none()
            && let Some(start) = opts.start.clone().filter(|s| !s.trim().is_empty())
        {
            self.type_when_ready(id.clone(), start);
        }
        std::thread::Builder::new().name(format!("pty-{id}")).spawn(move || {
            read_loop(session.clone(), reader);
            let code = child.wait().ok().map(|status| status.exit_code() as i32);
            if session.restarting.load(Ordering::Relaxed) {
                core().sessions.lock().retain(|s| !Arc::ptr_eq(s, &session));
                let size = *session.shared.size.lock();
                let launch = NewSession { cols: size.num_cols, rows: size.num_lines, ..session.launch.clone() };
                let saved = Saved { info: session.shared.info.lock().clone(), launch: launch.clone() };
                if core().spawn(launch, Some(saved)).is_ok() {
                    core().resend(&session.shared.id);
                    return;
                }
            }
            if session.archiving.load(Ordering::Relaxed) {
                core().forget(&session.shared.id, true);
            } else if session.closing.load(Ordering::Relaxed) {
                core().remove(&session.shared.id);
            } else {
                core().exited(&session, code);
            }
        })?;
        Ok(info)
    }

    fn substitute(&self, id: &str, args: &[String]) -> anyhow::Result<Vec<String>> {
        let needs = |key: &str| args.iter().any(|a| a.contains(key));
        let mut out: Vec<String> = args.to_vec();
        let mut put = |key: &str, value: &str| {
            for a in out.iter_mut() {
                *a = a.replace(key, value);
            }
        };
        put("{sessionId}", id);
        let Some(endpoints) = self.endpoints.get() else { return Ok(out) };
        let mcp_url = format!("{}{id}", endpoints.mcp);
        put("{mcpUrl}", &mcp_url);
        if needs("{hooksSettings}") {
            put("{hooksSettings}", &self.hooks_file(id, &endpoints.hooks)?.to_string_lossy());
        }
        if needs("{mcpConfig}") {
            put("{mcpConfig}", &self.mcp_file(id, &mcp_url)?.to_string_lossy());
        }
        Ok(out)
    }

    /// Claude Code settings that send every hook of this session to the core.
    fn hooks_file(&self, id: &str, hooks_url: &str) -> anyhow::Result<std::path::PathBuf> {
        let dir = stepbro_proto::core_dir().join("sessions");
        std::fs::create_dir_all(&dir)?;
        let url = format!("{hooks_url}{id}");
        let mut hooks = serde_json::Map::new();
        for event in hooks::EVENTS {
            hooks.insert((*event).into(), serde_json::json!([{ "hooks": [{ "type": "http", "url": url, "timeout": 5 }] }]));
        }
        let file = dir.join(format!("{id}.json"));
        std::fs::write(&file, serde_json::to_vec_pretty(&serde_json::json!({ "hooks": hooks }))?)?;
        Ok(file)
    }

    fn mcp_file(&self, id: &str, mcp_url: &str) -> anyhow::Result<std::path::PathBuf> {
        let dir = stepbro_proto::core_dir().join("sessions");
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{id}.mcp.json"));
        let config = serde_json::json!({ "mcpServers": { "stepbro": { "type": "http", "url": mcp_url } } });
        std::fs::write(&file, serde_json::to_vec_pretty(&config)?)?;
        Ok(file)
    }

    /// Makes `claude` and `codex` typed in this shell report to the app, as the agents it starts do.
    fn wrap_shell(&self, id: &str, program: &str, args: Vec<String>, env: &mut Vec<(String, String)>) -> Vec<String> {
        let Some(endpoints) = self.endpoints.get() else { return args };
        let mcp_url = format!("{}{id}", endpoints.mcp);
        let (Ok(hooks), Ok(mcp)) = (self.hooks_file(id, &endpoints.hooks), self.mcp_file(id, &mcp_url)) else { return args };
        env.push(("STEP_HOOKS_SETTINGS".into(), hooks.to_string_lossy().into_owned()));
        env.push(("STEP_MCP_CONFIG".into(), mcp.to_string_lossy().into_owned()));
        env.push(("STEP_CODEX_MCP_ARG".into(), format!("mcp_servers.stepbro.url={mcp_url}")));
        env.push(("STEP_MCP_URL".into(), mcp_url));
        let dir = shell::bin_dir();
        if !cfg!(windows) {
            let path = env.iter().rev().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone()).or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
            env.push(("PATH".into(), format!("{}:{path}", dir.display())));
        }
        shell::wrap(program, args, env, &dir)
    }

    /// The Codex conversation a session is having: the one written just now when `now` is given,
    /// otherwise the newest in its folder since the session began.
    fn codex_thread(&self, env: &[(String, String)], info: &SessionInfo, now: Option<u64>) -> Option<String> {
        let home = codex::home(env)?;
        let taken: HashSet<String> = self
            .sessions
            .lock()
            .iter()
            .filter(|s| s.shared.id != info.id)
            .filter_map(|s| {
                let other = s.shared.info.lock();
                if other.preset == "codex" { other.agent_session.clone() } else { None }
            })
            .collect();
        match now {
            Some(now) => codex::just_written(&codex::threads_since(&home, now.saturating_sub(60_000), now), &info.cwd, &taken, now),
            None => codex::latest_since(&codex::threads_since(&home, info.created_ms, now_ms()), &info.cwd, info.created_ms, &taken),
        }
    }

    /// Follows the keys typed into a shell; an agent's name sent with Enter means it is now running there.
    fn typed(&self, session: &Session, bytes: &[u8]) {
        let Some(line) = session.line.lock().feed(bytes) else { return };
        let Some(agent) = shell::agent_of(&line) else { return };
        let info = {
            let mut info = session.shared.info.lock();
            if info.agent.is_some() {
                return;
            }
            info.agent = Some(agent.to_string());
            info.hooked = false;
            info.tool = None;
            info.last_message = None;
            info.status = Status::Idle;
            info.clone()
        };
        session.agent_since.store(now_ms(), Ordering::Relaxed);
        self.broadcast((CoreMsg::Session { session: info }, Vec::new()));
    }

    fn remove(&self, id: &str) {
        self.forget(id, false);
    }

    fn forget(&self, id: &str, keep_screen: bool) {
        let dir = stepbro_proto::core_dir().join("sessions");
        if !keep_screen {
            let _ = std::fs::remove_file(screen_file(id));
        }
        self.mark_dirty();
        let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
        let _ = std::fs::remove_file(dir.join(format!("{id}.mcp.json")));
        {
            let mut bus = self.bus.lock();
            bus.inbox.remove(id);
            bus.last_sender.remove(id);
            bus.sent_at.remove(id);
        }
        let removed = {
            let mut sessions = self.sessions.lock();
            let before = sessions.len();
            sessions.retain(|s| s.shared.id != id);
            before != sessions.len()
        };
        if removed {
            for client in self.clients.lock().values_mut() {
                client.attached.remove(id);
            }
            self.broadcast((CoreMsg::Removed { id: id.to_string() }, Vec::new()));
        }
        if self.sessions.lock().iter().all(|s| !s.alive()) && self.clients.lock().is_empty() {
            *self.quiet_since.lock() = Some(Instant::now());
        }
    }
}

/// A local dev server address printed by the program, for the preview pill.
fn preview_url_in(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let hosts = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"];
    if !hosts.iter().any(|h| text.contains(h)) {
        return None;
    }
    let own = core().endpoints.get().map(|e| e.mcp.clone()).unwrap_or_default();
    let mut rest = text.as_ref();
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let scheme = if tail.starts_with("https://") { 8 } else if tail.starts_with("http://") { 7 } else { 4 };
        if scheme == 4 {
            rest = &tail[4..];
            continue;
        }
        let end = tail.find(|c: char| c.is_whitespace() || "\"'<>)]\u{1b}".contains(c)).unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ';', ':']);
        let host = &url[scheme..];
        if let Some(h) = hosts.iter().find(|h| host.starts_with(**h)) {
            let after = &host[h.len()..];
            if after.is_empty() || after.starts_with(':') || after.starts_with('/') {
                let port_ok = after.strip_prefix(':').map(|p| p.chars().take_while(char::is_ascii_digit).count() >= 2).unwrap_or(true);
                let own_endpoint = url.contains("/mcp/") || url.contains("/hooks/") || url.contains('$') || (!own.is_empty() && own.starts_with(&url[..scheme + h.len() + after.find('/').unwrap_or(after.len())]));
                if port_ok && !own_endpoint {
                    let local = url.replacen("0.0.0.0", "localhost", 1).replacen("[::1]", "localhost", 1).replacen("[::]", "localhost", 1);
                    return Some(local);
                }
            }
        }
        rest = &tail[scheme..];
    }
    None
}

fn read_loop(session: Arc<Session>, mut reader: Box<dyn Read + Send>) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let bytes = &buf[..n];
        let mut guard = session.term.lock();
        let (term, parser) = &mut *guard;
        parser.advance(term, bytes);
        core().send_attached(&session.shared.id, CoreMsg::Output { id: session.shared.id.clone() }, bytes);
        drop(guard);
        let shell = session.launch.preset == "shell";
        let prompt = if shell { shell::prompt_mark(bytes) } else { None };
        let at_prompt = prompt.is_some();
        let spotted = preview_url_in(bytes);
        let changed = {
            let mut info = session.shared.info.lock();
            info.last_output_ms = now_ms();
            let mut changed = prompt.is_some_and(|cwd| back_at_prompt(&mut info, Some(cwd)));
            if let Some(url) = spotted.filter(|u| info.preview_url.as_deref() != Some(u.as_str())) {
                info.preview_url = Some(url);
                core().mark_dirty();
                changed = true;
            }
            let agent = (!shell || info.agent.is_some()) && !info.hooked;
            let started = if shell { session.agent_since.load(Ordering::Relaxed) } else { info.created_ms };
            if agent && !at_prompt && info.last_output_ms.saturating_sub(started) > 1_500 && info.status != Status::Working {
                info.status = Status::Working;
                changed = true;
            }
            changed.then(|| info.clone())
        };
        if let Some(info) = changed {
            core().broadcast((CoreMsg::Session { session: info }, Vec::new()));
        }
    }
}

fn status_loop() {
    let mut ticks: u64 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(400));
        ticks += 1;
        core().save(ticks % 10 == 0);
        let now = now_ms();
        let sessions: Vec<Arc<Session>> = core().sessions.lock().clone();
        for session in sessions {
            let mut changed = {
                let mut info = session.shared.info.lock();
                if !info.hooked && info.status == Status::Working && now.saturating_sub(info.last_output_ms) > WORKING_MS {
                    info.status = Status::Done;
                    info.unread = true;
                    Some(info.clone())
                } else {
                    None
                }
            };
            if let Some(info) = changed.as_mut().filter(|i| i.preset == "codex")
                && let Some(found) = core().codex_thread(&session.launch.env, info, Some(now)).filter(|f| info.agent_session.as_ref() != Some(f))
            {
                session.shared.info.lock().agent_session = Some(found.clone());
                info.agent_session = Some(found);
                core().mark_dirty();
            }
            if changed.is_none() && agent_left(&session, now) {
                let mut info = session.shared.info.lock();
                if back_at_prompt(&mut info, None) {
                    changed = Some(info.clone());
                }
            }
            if let Some(info) = changed {
                core().broadcast((CoreMsg::Session { session: info }, Vec::new()));
            }
            core().try_deliver(&session.shared.id);
        }
        let quiet = *core().quiet_since.lock();
        if quiet.is_some_and(|t| t.elapsed() > IDLE_EXIT) {
            eprintln!("stepbro core: idle, exiting");
            std::process::exit(0);
        }
    }
}

/// The shell drew its prompt again: an agent started in it by hand has ended.
fn back_at_prompt(info: &mut SessionInfo, cwd: Option<std::path::PathBuf>) -> bool {
    let mut changed = false;
    if let Some(cwd) = cwd.filter(|c| c.is_absolute() && *c != info.cwd) {
        info.cwd = cwd;
        changed = true;
    }
    if info.agent.take().is_some() {
        info.hooked = false;
        info.tool = None;
        if matches!(info.status, Status::Working | Status::NeedsYou) {
            info.status = Status::Idle;
        }
        changed = true;
    }
    changed
}

/// Whether the shell is back in the foreground of its terminal, after an agent started by hand.
/// Shells that draw no prompt mark still show it this way.
fn agent_left(session: &Session, now: u64) -> bool {
    if now.saturating_sub(session.agent_since.load(Ordering::Relaxed)) < 2_000 {
        return false;
    }
    let pid = {
        let info = session.shared.info.lock();
        if info.agent.is_none() {
            return false;
        }
        info.pid
    };
    #[cfg(unix)]
    {
        let leader = session.master.lock().as_ref().and_then(|m| m.process_group_leader());
        pid.zip(leader).is_some_and(|(pid, leader)| pid as i32 == leader)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

pub(crate) fn handle(client_id: u64, msg: ClientMsg, bin: Vec<u8>, tx: &mpsc::Sender<Out>) {
    let core = core();
    match msg {
        ClientMsg::Hello { .. } => {
            let _ = tx.send((CoreMsg::Hello { version: VERSION.into(), pid: std::process::id() }, Vec::new()));
            let _ = tx.send((CoreMsg::Sessions { sessions: core.infos() }, Vec::new()));
            let _ = tx.send((CoreMsg::Notes { notes: core.notes().all(), added: None }, Vec::new()));
            let _ = tx.send((remote::status(), Vec::new()));
            let _ = tx.send((CoreMsg::Workspaces { workspaces: core.workspaces().all() }, Vec::new()));
            let _ = tx.send((CoreMsg::Archived { sessions: core.archived_list() }, Vec::new()));
        }
        ClientMsg::Archive { id } => core.archive(&id),
        ClientMsg::Unarchive { id, req, cols, rows } => {
            if let Some(session) = core.unarchive(&id, cols, rows) {
                core.broadcast((CoreMsg::Created { session, req }, Vec::new()));
            }
        }
        ClientMsg::DeleteArchived { id } => core.delete_archived(&id),
        ClientMsg::Relay { url } => {
            let others: Vec<_> = core.clients.lock().iter().filter(|(id, _)| **id != client_id).map(|(_, c)| c.tx.clone()).collect();
            for tx in &others {
                let _ = tx.send((CoreMsg::OpenLink { url: url.clone() }, Vec::new()));
            }
            let _ = tx.send((CoreMsg::Relayed { handled: !others.is_empty() }, Vec::new()));
        }
        ClientMsg::Prompts => {
            let _ = tx.send((CoreMsg::Prompts { prompts: prompts::list() }, Vec::new()));
        }
        ClientMsg::Stats => {
            let running: Vec<(String, u32)> = core.infos().into_iter().filter_map(|s| Some((s.id, s.pid?))).collect();
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send((CoreMsg::Stats { stats: stats::collect(&running) }, Vec::new()));
            });
        }
        ClientMsg::BrowserResult { req, ok, result } => browser::answered(req, ok, result),
        ClientMsg::Restart { id } => {
            if let Some(session) = core.session(&id) {
                session.save_screen();
                if session.alive() {
                    session.restarting.store(true, Ordering::Relaxed);
                    session.kill();
                } else {
                    core.revive(&session);
                }
            }
        }
        ClientMsg::Close { id } => {
            if let Some(session) = core.session(&id) {
                if session.alive() {
                    session.closing.store(true, Ordering::Relaxed);
                    session.kill();
                } else {
                    core.remove(&id);
                }
            }
        }
        ClientMsg::Pause { id } => {
            if let Some(session) = core.session(&id)
                && session.alive()
            {
                session.shared.info.lock().paused = true;
                session.save_screen();
                session.kill();
            }
        }
        ClientMsg::Pin { id, pinned } => {
            if let Some(session) = core.session(&id) {
                let info = {
                    let mut info = session.shared.info.lock();
                    info.pinned = pinned;
                    info.clone()
                };
                core.mark_dirty();
                core.broadcast((CoreMsg::Session { session: info }, Vec::new()));
            }
        }
        ClientMsg::WorkspaceSave { workspace } => {
            core.workspaces().put(workspace);
            core.workspaces_changed();
        }
        ClientMsg::WorkspaceDelete { id } => {
            if core.workspaces().delete(&id).is_some() {
                core.workspaces_changed();
            }
        }
        ClientMsg::Remote { on } => remote::set(on),
        ClientMsg::Topito { on } => core.topito.store(on, Ordering::Relaxed),
        ClientMsg::NoteAdd { text } => {
            if !text.trim().is_empty() {
                let note = core.notes().add(&text, None, None, None);
                core.notes_changed(Some(note.id));
            }
        }
        ClientMsg::NotesImport { notes } => {
            if core.notes().import(notes) {
                core.notes_changed(None);
            }
        }
        ClientMsg::NoteUpdate { id, text, done } => {
            if core.notes().update(&id, text.as_deref(), done) {
                core.notes_changed(None);
            }
        }
        ClientMsg::NoteDelete { id } => {
            if core.notes().delete(&id) {
                core.notes_changed(None);
            }
        }
        ClientMsg::New { opts, req } => match core.create(opts) {
            Ok(session) => core.broadcast((CoreMsg::Created { session, req }, Vec::new())),
            Err(err) => {
                let _ = tx.send((CoreMsg::Error { message: format!("{err:#}"), req: Some(req) }, Vec::new()));
            }
        },
        ClientMsg::Attach { id } => {
            let Some(session) = core.session(&id) else { return };
            let guard = session.term.lock();
            let data = snapshot(&guard.0, SNAPSHOT_HISTORY);
            let (cols, rows) = (guard.0.columns() as u16, guard.0.screen_lines() as u16);
            if let Some(client) = core.clients.lock().get_mut(&client_id) {
                client.attached.insert(id.clone());
                let _ = client.tx.send((CoreMsg::Snapshot { id, cols, rows }, data));
            }
            drop(guard);
        }
        ClientMsg::Detach { id } => {
            if let Some(client) = core.clients.lock().get_mut(&client_id) {
                client.attached.remove(&id);
            }
        }
        ClientMsg::Input { id } => {
            if let Some(session) = core.session(&id) {
                let _ = session.shared.writer.lock().write_all(&bin);
                if session.launch.preset == "shell" {
                    core.typed(&session, &bin);
                }
            }
        }
        ClientMsg::Resize { id, cols, rows, cell_width, cell_height } => {
            let Some(session) = core.session(&id) else { return };
            let (cols, rows) = (cols.max(2), rows.max(1));
            {
                let mut size = session.shared.size.lock();
                if size.num_cols == cols && size.num_lines == rows {
                    return;
                }
                *size = WindowSize { num_lines: rows, num_cols: cols, cell_width, cell_height };
            }
            let _ = session.master.lock().as_ref().map(|m| m.resize(PtySize {
                rows,
                cols,
                pixel_width: cols * cell_width,
                pixel_height: rows * cell_height,
            }));
            let mut guard = session.term.lock();
            if guard.0.columns() != cols as usize || guard.0.screen_lines() != rows as usize {
                guard.0.resize(TermSize::new(cols as usize, rows as usize));
            }
        }
        ClientMsg::Kill { id } => {
            if let Some(session) = core.session(&id) {
                session.kill();
            }
        }
        ClientMsg::Rename { id, name } => {
            if let Some(session) = core.session(&id) {
                let info = {
                    let mut info = session.shared.info.lock();
                    info.name = name.filter(|n| !n.trim().is_empty());
                    info.clone()
                };
                core.mark_dirty();
                core.broadcast((CoreMsg::Session { session: info }, Vec::new()));
            }
        }
        ClientMsg::Viewed { id } => {
            if let Some(session) = core.session(&id) {
                let info = {
                    let mut info = session.shared.info.lock();
                    if !info.unread && info.status != Status::Done {
                        return;
                    }
                    info.unread = false;
                    if info.status == Status::Done {
                        info.status = Status::Idle;
                    }
                    info.clone()
                };
                core.broadcast((CoreMsg::Session { session: info }, Vec::new()));
            }
        }
        ClientMsg::Palette { palette } => *core.palette.lock() = palette,
        ClientMsg::Shutdown => {
            core.mark_dirty();
            core.save(true);
            for session in core.sessions.lock().iter() {
                session.kill();
            }
            std::process::exit(0);
        }
    }
}

fn serve(stream: Stream) {
    let core = core();
    let id = core.next_client.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<Out>();
    core.clients.lock().insert(id, Client { tx: tx.clone(), attached: HashSet::new() });
    *core.quiet_since.lock() = None;
    let stream = Arc::new(stream);
    let send = stream.clone();
    let writer = std::thread::spawn(move || {
        while let Ok((msg, bin)) = rx.recv() {
            if write_frame(&mut &*send, &msg, &bin).is_err() {
                break;
            }
        }
    });
    while let Ok((msg, bin)) = read_frame::<_, ClientMsg>(&mut &*stream) {
        handle(id, msg, bin, &tx);
    }
    core.clients.lock().remove(&id);
    drop(tx);
    let _ = writer.join();
    if core.clients.lock().is_empty() && core.sessions.lock().iter().all(|s| !s.alive()) {
        *core.quiet_since.lock() = Some(Instant::now());
    }
}

fn listener_name() -> std::io::Result<interprocess::local_socket::Name<'static>> {
    let name = stepbro_proto::socket_name();
    if cfg!(windows) { name.to_ns_name::<GenericNamespaced>() } else { name.to_fs_name::<GenericFilePath>() }
}

pub fn connect() -> std::io::Result<Stream> {
    Stream::connect(listener_name()?)
}

/// Runs the core until it has been idle (no sessions, no windows) for a minute.
pub fn run() -> anyhow::Result<()> {
    let dir = stepbro_proto::core_dir();
    std::fs::create_dir_all(&dir)?;
    if !cfg!(windows) {
        if connect().is_ok() {
            anyhow::bail!("another core is running");
        }
        let _ = std::fs::remove_file(stepbro_proto::socket_name());
    }
    let listener = ListenerOptions::new().name(listener_name()?).create_sync()?;
    match http::start() {
        Ok(endpoints) => {
            let _ = core().endpoints.set(endpoints);
        }
        Err(err) => eprintln!("stepbro core: hooks and MCP are off: {err:#}"),
    }
    if let Err(err) = shell::write_shims(&shell::bin_dir()) {
        eprintln!("stepbro core: agent commands for shells are off: {err:#}");
    }
    eprintln!("stepbro core {VERSION} pid {} listening", std::process::id());
    core().restore();
    remote::resume();
    std::thread::spawn(status_loop);
    for stream in listener.incoming().filter_map(Result::ok) {
        std::thread::spawn(move || serve(stream));
    }
    Ok(())
}
