use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::Value;
use stepbro_proto::{Workspace, WorkspacePane, now_ms};

pub struct Workspaces {
    file: PathBuf,
    list: Mutex<Vec<Workspace>>,
}

pub const AGENTS: &[(&str, &str)] = &[
    ("shell", "Shell"),
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("gemini", "Gemini CLI"),
    ("cursor", "Cursor Agent"),
    ("opencode", "OpenCode"),
    ("clyra", "Clyra"),
    ("kimi", "Kimi Code"),
    ("deepcode", "Deep Code"),
    ("codewhale", "Codewhale"),
];

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// A folder as an agent wrote it: absolute, ~/…, or relative to where it works.
pub fn resolve_folder(text: &str, base: &Path) -> Result<PathBuf, String> {
    let t = text.trim();
    let path = if let Some(rest) = t.strip_prefix("~/") {
        home().join(rest)
    } else if t == "~" {
        home()
    } else if Path::new(t).is_absolute() {
        PathBuf::from(t)
    } else {
        base.join(t)
    };
    let path = path.canonicalize().map(plain).unwrap_or(path);
    if path.is_dir() { Ok(path) } else { Err(format!("The folder {} does not exist.", path.display())) }
}

/// Windows canonical paths start with \\?\, which cmd.exe and many tools refuse as a working folder.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

pub fn resolve_run(text: Option<&str>) -> Result<String, String> {
    let t = text.unwrap_or("shell").trim().to_lowercase();
    if t.is_empty() {
        return Ok("shell".into());
    }
    AGENTS
        .iter()
        .find(|(id, name)| *id == t || name.to_lowercase() == t)
        .map(|(id, _)| id.to_string())
        .ok_or_else(|| format!("{t} is not something stepbro terminal can run. Use shell or one of: {}.", AGENTS.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ")))
}

pub fn pane_from(value: &Value, base: &Path) -> Result<WorkspacePane, String> {
    let folder = value.get("folder").and_then(Value::as_str).ok_or("Every pane needs a folder.")?;
    Ok(WorkspacePane {
        folder: resolve_folder(folder, base)?,
        run: resolve_run(value.get("run").and_then(Value::as_str))?,
        start: value.get("start_command").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
    })
}

pub fn describe(w: &Workspace) -> String {
    let panes: Vec<String> = w
        .panes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = AGENTS.iter().find(|(id, _)| *id == p.run).map(|(_, n)| *n).unwrap_or("Shell");
            let start = p.start.as_ref().map(|s| format!(" — then types: {s}")).unwrap_or_default();
            format!("  {}. {} in {}{}", i + 1, name, p.folder.display(), start)
        })
        .collect();
    format!(
        "{} ({}; link step://workspace/{}; id {})\n{}",
        w.name,
        if w.stacked { "stacked" } else { "side by side" },
        slug(&w.name),
        w.id,
        panes.join("\n")
    )
}

impl Workspaces {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, list: Mutex::new(list) }
    }

    fn save(&self, list: &[Workspace]) {
        if let Ok(json) = serde_json::to_vec_pretty(list) {
            let tmp = self.file.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &self.file);
            }
        }
    }

    pub fn all(&self) -> Vec<Workspace> {
        self.list.lock().clone()
    }

    pub fn find(&self, key: &str) -> Option<Workspace> {
        let k = key.trim().trim_start_matches("step://workspace/").to_lowercase();
        let list = self.list.lock();
        list.iter()
            .find(|w| w.id == k || slug(&w.name) == slug(&k) || w.name.to_lowercase() == k)
            .cloned()
    }

    pub fn put(&self, mut workspace: Workspace) -> Workspace {
        let mut list = self.list.lock();
        if workspace.id.is_empty() {
            workspace.id = format!("w{:x}", now_ms());
        }
        match list.iter_mut().find(|w| w.id == workspace.id) {
            Some(slot) => *slot = workspace.clone(),
            None => list.push(workspace.clone()),
        }
        self.save(&list);
        workspace
    }

    pub fn delete(&self, id: &str) -> Option<Workspace> {
        let mut list = self.list.lock();
        let index = list.iter().position(|w| w.id == id)?;
        let removed = list.remove(index);
        self.save(&list);
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::plain;
    use std::path::PathBuf;

    #[test]
    fn drops_the_windows_verbatim_prefix() {
        assert_eq!(plain(PathBuf::from(r"\\?\C:\Users\Juan Pérez\app")), PathBuf::from(r"C:\Users\Juan Pérez\app"));
        assert_eq!(plain(PathBuf::from(r"\\?\UNC\server\share\x")), PathBuf::from(r"\\server\share\x"));
        assert_eq!(plain(PathBuf::from("/home/juan/app")), PathBuf::from("/home/juan/app"));
    }
}
