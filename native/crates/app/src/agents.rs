use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::prefs::{CustomLauncher, Prefs};


pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub binaries: &'static [&'static str],
    pub full_access: Option<&'static str>,
}

pub const SHELL: &str = "shell";

pub const PRESETS: &[Preset] = &[
    Preset { id: "claude", name: "Claude Code", binaries: &["claude"], full_access: Some("--dangerously-skip-permissions") },
    Preset { id: "codex", name: "Codex", binaries: &["codex"], full_access: Some("--dangerously-bypass-approvals-and-sandbox") },
    Preset { id: "gemini", name: "Gemini CLI", binaries: &["gemini"], full_access: Some("--yolo") },
    Preset { id: "cursor", name: "Cursor Agent", binaries: &["cursor-agent", "agent"], full_access: None },
    Preset { id: "opencode", name: "OpenCode", binaries: &["opencode"], full_access: Some("--auto") },
    Preset { id: "clyra", name: "Clyra", binaries: &["clyra"], full_access: None },
    Preset { id: "kimi", name: "Kimi Code", binaries: &["kimi"], full_access: None },
    Preset { id: "deepcode", name: "Deep Code", binaries: &["deepcode"], full_access: None },
    Preset { id: "codewhale", name: "Codewhale", binaries: &["codewhale", "codew"], full_access: None },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

pub fn color(id: &str) -> gpui::Hsla {
    crate::theme::hex(match id {
        "claude" => 0xd97757,
        "deepseek" => 0x4d6bfe,
        "codex" => 0x7aa2ff,
        "gemini" => 0x4c8bf5,
        "cursor" => 0x22c55e,
        "opencode" => 0xf2c94c,
        "clyra" => 0xa78bfa,
        "kimi" => 0x9b8cff,
        "deepcode" => 0x4d6bfe,
        "codewhale" => 0x2f9bd6,
        _ => 0x8a8a90,
    })
}

static CUSTOM_NAMES: std::sync::RwLock<Vec<(String, &'static str)>> = std::sync::RwLock::new(Vec::new());

/// Keeps the names of the user's own launchers, so sessions started from one show its name.
pub fn remember_launchers(list: &[CustomLauncher]) {
    let Ok(mut names) = CUSTOM_NAMES.write() else { return };
    for launcher in list {
        let leak = || -> &'static str { Box::leak(launcher.name.clone().into_boxed_str()) };
        match names.iter_mut().find(|(id, _)| *id == launcher.id) {
            Some(entry) if entry.1 == launcher.name => {}
            Some(entry) => entry.1 = leak(),
            None => names.push((launcher.id.clone(), leak())),
        }
    }
}

pub fn display_name(id: &str) -> &'static str {
    if id == "deepseek" {
        return "DeepSeek";
    }
    if let Some(preset) = preset(id) {
        return preset.name;
    }
    CUSTOM_NAMES.read().ok().and_then(|names| names.iter().find(|(i, _)| i == id).map(|(_, name)| *name)).unwrap_or("Shell")
}

#[derive(Clone, PartialEq)]
pub struct Launcher {
    pub id: String,
    pub name: String,
}

/// Everything a new session can run here: the shell, the agents found, DeepSeek with a key, and the user's own launchers.
pub fn launchers(env: &Environment, prefs: &Prefs) -> Vec<Launcher> {
    let mut out = vec![Launcher { id: SHELL.into(), name: "Shell".into() }];
    let claude = env.installed.contains(&"claude") || !prefs.claude_path.trim().is_empty();
    for preset in PRESETS {
        let found = if preset.id == "claude" { claude } else { env.installed.contains(&preset.id) };
        if found {
            out.push(Launcher { id: preset.id.into(), name: preset.name.into() });
        }
        if preset.id == "claude" && claude && !prefs.deepseek_key.trim().is_empty() {
            out.push(Launcher { id: "deepseek".into(), name: "DeepSeek".into() });
        }
    }
    out.extend(prefs.launchers.iter().map(|l| Launcher { id: l.id.clone(), name: l.name.clone() }));
    out
}

pub fn deepseek_model(prefs: &Prefs) -> String {
    let custom = prefs.deepseek_model_id.trim();
    match prefs.deepseek_model.as_str() {
        "custom" if !custom.is_empty() => custom.to_string(),
        "flash" => "deepseek-v4-flash".into(),
        _ => "deepseek-v4-pro".into(),
    }
}

fn deepseek_env(prefs: &Prefs) -> Vec<(String, String)> {
    let main = deepseek_model(prefs);
    [
        ("ANTHROPIC_BASE_URL", "https://api.deepseek.com/anthropic".to_string()),
        ("ANTHROPIC_AUTH_TOKEN", prefs.deepseek_key.trim().to_string()),
        ("ANTHROPIC_MODEL", main.clone()),
        ("ANTHROPIC_DEFAULT_OPUS_MODEL", main.clone()),
        ("ANTHROPIC_DEFAULT_SONNET_MODEL", main),
        ("ANTHROPIC_DEFAULT_HAIKU_MODEL", "deepseek-v4-flash".into()),
        ("CLAUDE_CODE_SUBAGENT_MODEL", "deepseek-v4-flash".into()),
        ("CLAUDE_CODE_EFFORT_LEVEL", "max".into()),
        ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "786432".into()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

#[derive(Clone, Default)]
pub struct Environment {
    pub shell: String,
    pub path: Option<String>,
    pub installed: Vec<&'static str>,
    /// Where each installed agent's binary was found.
    pub paths: Vec<(&'static str, PathBuf)>,
}

impl Environment {
    pub fn path_of(&self, id: &str) -> Option<&Path> {
        self.paths.iter().find(|(p, _)| *p == id).map(|(_, path)| path.as_path())
    }
}

pub fn login_shell() -> String {
    if cfg!(windows) {
        let path = std::env::var("PATH").ok();
        return ["pwsh.exe", "powershell.exe"]
            .into_iter()
            .find(|shell| which(shell, path.as_deref()).is_some())
            .map(str::to_string)
            .unwrap_or_else(|| std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()));
    }
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        if cfg!(target_os = "macos") { "/bin/zsh".into() } else { "/bin/bash".into() }
    })
}

fn which(binary: &str, path: Option<&str>) -> Option<PathBuf> {
    let path = path?;
    let sep = if cfg!(windows) { ';' } else { ':' };
    path.split(sep).filter(|d| !d.is_empty()).map(|d| Path::new(d).join(binary)).find(|p| p.is_file())
}

/// Reads PATH from an interactive login shell, since apps opened from the Dock or Finder
/// don't get the one the user set up in their shell profile.
fn shell_path(shell: &str) -> Option<String> {
    if cfg!(windows) {
        return std::env::var("PATH").ok();
    }
    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c", "printf '\\n__STEP_PATH__%s\\n' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(6) => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                return std::env::var("PATH").ok();
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|l| l.strip_prefix("__STEP_PATH__").map(str::to_string)).or_else(|| std::env::var("PATH").ok())
}

pub fn detect() -> Environment {
    let shell = login_shell();
    let path = shell_path(&shell);
    let paths: Vec<(&'static str, PathBuf)> = PRESETS
        .iter()
        .filter_map(|p| {
            let found = p.binaries.iter().find_map(|b| {
                let name = if cfg!(windows) { format!("{b}.cmd") } else { b.to_string() };
                which(&name, path.as_deref()).or_else(|| if cfg!(windows) { which(&format!("{b}.exe"), path.as_deref()) } else { None })
            });
            found.map(|f| (p.id, f))
        })
        .collect();
    let installed = paths.iter().map(|(id, _)| *id).collect();
    Environment { shell, path, installed, paths }
}

fn quote(arg: &str) -> String {
    if arg.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@".contains(c)) {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// What runs instead of `args` to pick the last conversation back up, when the agent can.
    pub resume_args: Vec<String>,
}

pub fn launch(env: &Environment, preset_id: &str, prefs: &Prefs) -> Launch {
    let mut vars = vec![("STEPBRO_TERMINAL".to_string(), "1".to_string())];
    if let Some(path) = &env.path {
        vars.push(("PATH".to_string(), path.clone()));
    }
    let shell = if env.shell.is_empty() { login_shell() } else { env.shell.clone() };
    if let Some(custom) = prefs.launchers.iter().find(|l| l.id == preset_id) {
        if cfg!(windows) {
            return Launch { program: "cmd.exe".into(), args: vec!["/c".into(), custom.command.clone()], env: vars, resume_args: Vec::new() };
        }
        return Launch { program: shell, args: vec!["-l".into(), "-i".into(), "-c".into(), custom.command.clone()], env: vars, resume_args: Vec::new() };
    }
    let deepseek = preset_id == "deepseek";
    if deepseek {
        vars.extend(deepseek_env(prefs));
    }
    let full_access = prefs.full_access;
    let Some(preset) = preset(if deepseek { "claude" } else { preset_id }) else {
        let args = if cfg!(windows) {
            let lower = shell.to_lowercase();
            if lower.contains("pwsh") || lower.contains("powershell") { vec!["-NoLogo".into()] } else { vec![] }
        } else {
            vec!["-l".into()]
        };
        // The real agents behind the `claude` and `codex` commands the shell gets.
        let claude = Some(prefs.claude_path.trim().to_string()).filter(|p| !p.is_empty()).or_else(|| env.path_of("claude").map(|p| p.display().to_string()));
        vars.extend(claude.map(|p| ("STEP_REAL_CLAUDE".to_string(), p)));
        vars.extend(env.path_of("codex").map(|p| ("STEP_REAL_CODEX".to_string(), p.display().to_string())));
        return Launch { program: shell, args, env: vars, resume_args: Vec::new() };
    };
    let claude_path = prefs.claude_path.trim().to_string();
    let custom_path = (preset.id == "claude" && !claude_path.is_empty()).then_some(claude_path);
    let found = env.path_of(preset.id);
    let binary = custom_path.clone().unwrap_or_else(|| {
        found.and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| preset.binaries[0].to_string())
    });
    let mut command = vec![binary];
    if full_access && let Some(flag) = preset.full_access {
        command.push(flag.to_string());
    }
    match preset.id {
        "claude" => command.extend([
            "--session-id".into(),
            "{agentSession}".into(),
            "--settings".into(),
            "{hooksSettings}".into(),
            "--mcp-config={mcpConfig}".into(),
        ]),
        "codex" => command.extend(["-c".into(), "mcp_servers.stepbro.url=\"{mcpUrl}\"".into()]),
        _ => {}
    }
    let resume: &[&str] = match preset.id {
        "codex" => &["resume", "{agentSession}"],
        "gemini" => &["--resume"],
        "opencode" | "clyra" => &["--continue"],
        _ => &[],
    };
    let resume = (!resume.is_empty()).then(|| [command.clone(), resume.iter().map(|a| a.to_string()).collect()].concat());
    if cfg!(windows) {
        // Started by its own path, each argument apart, so a space in the user's folder can't split one.
        if let Some(program) = custom_path.or_else(|| found.map(|p| p.display().to_string())) {
            let resume_args = resume.map(|mut r| r.split_off(1)).unwrap_or_default();
            return Launch { program, args: command.split_off(1), env: vars, resume_args };
        }
        let resume_args = resume.map(|r| vec!["/c".into(), r.join(" ")]).unwrap_or_default();
        return Launch { program: "cmd.exe".into(), args: vec!["/c".into(), command.join(" ")], env: vars, resume_args };
    }
    let line = |command: &[String]| format!("exec {}", command.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
    let resume_args = resume.map(|r| vec!["-l".into(), "-i".into(), "-c".into(), line(&r)]).unwrap_or_default();
    Launch { program: shell.clone(), args: vec!["-l".into(), "-i".into(), "-c".into(), line(&command)], env: vars, resume_args }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn agents_pick_their_last_conversation_back_up() {
        let env = Environment { shell: "/bin/zsh".into(), ..Default::default() };
        let prefs = Prefs::default();
        assert!(launch(&env, "codex", &prefs).resume_args.last().unwrap().ends_with(" resume '{agentSession}'"));
        assert!(launch(&env, "gemini", &prefs).resume_args.last().unwrap().ends_with(" --resume"));
        assert!(launch(&env, "opencode", &prefs).resume_args.last().unwrap().ends_with(" --continue"));
        assert!(launch(&env, "kimi", &prefs).resume_args.is_empty());
        assert!(launch(&env, "shell", &prefs).resume_args.is_empty());
    }
}
