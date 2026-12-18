use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The app version plus a protocol revision: a window and a core only talk when both match.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+p12");
const MAX_FRAME: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Idle,
    Working,
    NeedsYou,
    Done,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PromptRecord {
    pub ts: u64,
    pub session: String,
    pub project: PathBuf,
    pub preset: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionStats {
    pub id: String,
    pub pid: u32,
    pub cpu: f32,
    pub memory: u64,
    pub processes: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HostStats {
    pub pid: u32,
    pub memory: u64,
    pub sessions: Vec<SessionStats>,
    pub scrollback_bytes: u64,
    pub sessions_on_disk: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchivedSession {
    pub info: SessionInfo,
    pub archived_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub project: PathBuf,
    pub preset: String,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub name: Option<String>,
    pub status: Status,
    pub unread: bool,
    pub created_ms: u64,
    pub last_output_ms: u64,
    pub pid: Option<u32>,
    #[serde(default)]
    pub hooked: bool,
    #[serde(default)]
    pub last_message: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub agent_session: Option<String>,
    #[serde(default = "yes")]
    pub alive: bool,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub preview_url: Option<String>,
    /// An agent started by hand in a shell session, while it runs.
    #[serde(default)]
    pub agent: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    pub created_ms: u64,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspacePane {
    pub folder: PathBuf,
    #[serde(default = "shell")]
    pub run: String,
    #[serde(default)]
    pub start: Option<String>,
}

fn shell() -> String {
    "shell".into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub stacked: bool,
    pub panes: Vec<WorkspacePane>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewSession {
    pub project: PathBuf,
    pub preset: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub resume: Option<String>,
    /// What to run instead of `args` to pick the last conversation back up; `{agentSession}` stands for its id.
    #[serde(default)]
    pub resume_args: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Palette {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub ansi: Vec<[u8; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { version: String },
    New { opts: NewSession, req: u64 },
    Attach { id: String },
    Detach { id: String },
    Input { id: String },
    Resize { id: String, cols: u16, rows: u16, cell_width: u16, cell_height: u16 },
    Kill { id: String },
    Rename { id: String, name: Option<String> },
    Viewed { id: String },
    Palette { palette: Palette },
    NoteAdd { text: String },
    /// Notes brought over from the Electron app; those already here are skipped.
    NotesImport { notes: Vec<Note> },
    NoteUpdate { id: String, text: Option<String>, done: Option<bool> },
    NoteDelete { id: String },
    Remote { on: bool },
    Topito { on: bool },
    WorkspaceSave { workspace: Workspace },
    WorkspaceDelete { id: String },
    BrowserResult { req: u64, ok: bool, result: String },
    Restart { id: String },
    Close { id: String },
    Pause { id: String },
    Pin { id: String, pinned: bool },
    Archive { id: String },
    Unarchive { id: String, req: u64, cols: u16, rows: u16 },
    DeleteArchived { id: String },
    Stats,
    Prompts,
    /// A step:// link opened while a window may already be running somewhere.
    Relay { url: String },
    Shutdown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum CoreMsg {
    Hello { version: String, pid: u32 },
    Sessions { sessions: Vec<SessionInfo> },
    Session { session: SessionInfo },
    Created { session: SessionInfo, req: u64 },
    Removed { id: String },
    Snapshot { id: String, cols: u16, rows: u16 },
    Output { id: String },
    Notes { notes: Vec<Note>, added: Option<String> },
    Remote { on: bool, urls: Vec<String> },
    Preview { session: String, url: Option<String> },
    Topito { session: String, message: String, mood: String },
    Workspaces { workspaces: Vec<Workspace> },
    OpenWorkspace { id: String },
    Browser { req: u64, session: String, script: String },
    PreviewShot { req: u64, session: String },
    Archived { sessions: Vec<ArchivedSession> },
    Stats { stats: HostStats },
    Prompts { prompts: Vec<PromptRecord> },
    OpenLink { url: String },
    /// One agent handed something to another: the window shows it flying between them.
    Handoff { from: String, to: String, text: String },
    Relayed { handled: bool },
    Error { message: String, req: Option<u64> },
}

pub fn write_frame<W: Write>(w: &mut W, msg: &impl Serialize, bin: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(msg).map_err(io::Error::other)?;
    let mut out = Vec::with_capacity(8 + json.len() + bin.len());
    out.extend_from_slice(&(json.len() as u32).to_be_bytes());
    out.extend_from_slice(&(bin.len() as u32).to_be_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(bin);
    w.write_all(&out)?;
    w.flush()
}

pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<(T, Vec<u8>)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head)?;
    let json_len = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
    let bin_len = u32::from_be_bytes(head[4..].try_into().unwrap()) as usize;
    if json_len + bin_len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut json = vec![0u8; json_len];
    r.read_exact(&mut json)?;
    let mut bin = vec![0u8; bin_len];
    r.read_exact(&mut bin)?;
    let msg = serde_json::from_slice(&json).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((msg, bin))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// Folder for the core's socket, log and saved state. Kept short: Unix socket paths are limited to ~100 bytes.
pub fn core_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("STEPBRO_CORE_HOME") {
        return PathBuf::from(dir);
    }
    home().join(".stepbro")
}

pub fn socket_name() -> String {
    if cfg!(windows) {
        let user = std::env::var("USERNAME").unwrap_or_default();
        format!("stepbro-core-{user}")
    } else {
        core_dir().join("core.sock").to_string_lossy().into_owned()
    }
}
