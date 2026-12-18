use std::path::{Path, PathBuf};

use serde_json::Value;
use stepbro_proto::{Note, Workspace, WorkspacePane};

use crate::prefs::{CursorPref, CustomLauncher, Prefs, StoredProject, ThemeMode};
use crate::store;

/// What the Electron app has on this computer.
pub struct Found {
    pub prefs: Value,
    pub workspaces: Vec<Workspace>,
    pub notes: Vec<Note>,
}

/// The Electron app's own folder, where its preferences are.
fn electron_data() -> PathBuf {
    if let Some(dir) = std::env::var_os("STEP_USER_DATA") {
        return dir.into();
    }
    let home = store::home_dir();
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"))
    };
    base.join("StepbroTerminal")
}

/// The folder of the Electron app's session host, where its notes are.
fn electron_home() -> PathBuf {
    std::env::var_os("STEP_HOME").map(PathBuf::from).unwrap_or_else(|| store::home_dir().join(".step"))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn find() -> Option<Found> {
    let prefs = read_json(&electron_data().join("prefs.json"))?;
    let workspaces = prefs["launchConfigs"].as_array().map(|list| list.iter().filter_map(workspace).collect()).unwrap_or_default();
    let notes = read_json(&electron_home().join("notes.json")).and_then(|v| v.as_array().map(|list| list.iter().filter_map(note).collect())).unwrap_or_default();
    Some(Found { prefs, workspaces, notes })
}

fn workspace(config: &Value) -> Option<Workspace> {
    let panes = config["panes"]
        .as_array()?
        .iter()
        .filter_map(|pane| {
            Some(WorkspacePane {
                folder: PathBuf::from(pane["cwd"].as_str()?),
                run: pane["presetId"].as_str().unwrap_or("shell").to_string(),
                start: pane["runOnStart"].as_str().map(str::to_string).filter(|s| !s.trim().is_empty()),
            })
        })
        .collect();
    Some(Workspace {
        id: config["id"].as_str()?.to_string(),
        name: config["name"].as_str().unwrap_or_default().to_string(),
        stacked: config["split"].as_str() == Some("column"),
        panes,
    })
}

fn note(value: &Value) -> Option<Note> {
    let source = &value["source"];
    Some(Note {
        id: value["id"].as_str()?.to_string(),
        text: value["text"].as_str()?.to_string(),
        done: value["done"].as_bool().unwrap_or(false),
        created_ms: value["createdAt"].as_u64().unwrap_or_default(),
        preset: source["presetId"].as_str().map(str::to_string),
        title: source["title"].as_str().map(str::to_string),
        session: None,
    })
}

/// A launcher's program and arguments as one command line, quoting what has spaces.
fn command_line(command: &str, args: &[Value]) -> String {
    let quote = |part: &str| {
        if part.is_empty() || part.contains(char::is_whitespace) || part.contains('"') {
            format!("\"{}\"", part.replace('"', "\\\""))
        } else {
            part.to_string()
        }
    };
    std::iter::once(quote(command)).chain(args.iter().filter_map(Value::as_str).map(quote)).collect::<Vec<_>>().join(" ")
}

/// Copies the Electron app's settings over these. Folders are added in its order, ahead of the ones
/// already here; folders that no longer exist are left out.
pub fn apply(p: &mut Prefs, e: &Value) {
    let text = |key: &str| e[key].as_str().map(str::to_string);
    let flag = |key: &str| e[key].as_bool();
    let number = |key: &str| e[key].as_f64();
    if let Some(theme) = text("theme") {
        p.theme = match theme.as_str() {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        };
    }
    if let Some(cursor) = text("cursorStyle") {
        p.cursor_style = match cursor.as_str() {
            "block" => CursorPref::Block,
            "underline" => CursorPref::Underline,
            _ => CursorPref::Bar,
        };
    }
    for (key, slot) in [
        ("accent", &mut p.accent),
        ("logo", &mut p.logo),
        ("fontFamily", &mut p.font_family),
        ("language", &mut p.language),
        ("shell", &mut p.shell),
        ("claudePath", &mut p.claude_path),
        ("deepseekApiKey", &mut p.deepseek_key),
        ("deepseekModel", &mut p.deepseek_model),
        ("deepseekModelId", &mut p.deepseek_model_id),
    ] {
        if let Some(value) = text(key) {
            *slot = value;
        }
    }
    for (key, slot) in [
        ("cursorBlink", &mut p.cursor_blink),
        ("copyOnSelect", &mut p.copy_on_select),
        ("notifications", &mut p.notifications),
        ("sound", &mut p.sound),
        ("barHides", &mut p.bar_hides),
        ("edgePeek", &mut p.edge_peek),
        ("discordPresence", &mut p.discord),
        ("closeToTray", &mut p.close_to_tray),
        ("topito", &mut p.topito),
        ("flagHints", &mut p.flag_hints),
        ("resumeOnLaunch", &mut p.resume_on_launch),
        ("fullAccess", &mut p.full_access),
    ] {
        if let Some(value) = flag(key) {
            *slot = value;
        }
    }
    for (key, slot) in [
        ("fontSize", &mut p.font_size),
        ("lineHeight", &mut p.line_height),
        ("sidebarWidth", &mut p.sidebar_width),
        ("frameOpacity", &mut p.frame_opacity),
        ("contentOpacity", &mut p.content_opacity),
    ] {
        if let Some(value) = number(key) {
            *slot = value as f32;
        }
    }
    if let Some(value) = number("scrollback") {
        p.scrollback = value as usize;
    }
    if let Some(value) = number("archivedShown") {
        p.archived_shown = value as usize;
    }
    if let Some(value) = number("soundVolume") {
        p.sound_volume = value.clamp(0., 100.) as u8;
    }
    if let Some(collapsed) = flag("sidebarCollapsed") {
        p.sidebar_open = !collapsed;
    }
    if let Some(map) = e["keybindings"].as_object() {
        for (id, chord) in map {
            p.keybindings.insert(id.clone(), chord.as_str().map(str::to_string));
        }
    }
    if let Some(list) = e["customPresets"].as_array() {
        for preset in list {
            let (Some(id), Some(name), Some(command)) = (preset["id"].as_str(), preset["name"].as_str(), preset["command"].as_str()) else { continue };
            let args = preset["args"].as_array().cloned().unwrap_or_default();
            let launcher = CustomLauncher { id: id.to_string(), name: name.to_string(), command: command_line(command, &args) };
            match p.launchers.iter_mut().find(|l| l.id == launcher.id) {
                Some(existing) => *existing = launcher,
                None => p.launchers.push(launcher),
            }
        }
    }
    let paths = |key: &str| -> Vec<PathBuf> { e[key].as_array().map(|l| l.iter().filter_map(Value::as_str).map(PathBuf::from).collect()).unwrap_or_default() };
    let (hidden, collapsed) = (paths("hiddenProjects"), paths("collapsedProjects"));
    let mut folders: Vec<StoredProject> = Vec::new();
    for path in paths("projectOrder").into_iter().chain(paths("addedProjects")) {
        if hidden.contains(&path) || folders.iter().any(|f| f.path == path) || !path.is_dir() {
            continue;
        }
        folders.push(StoredProject { collapsed: collapsed.contains(&path), path });
    }
    for project in std::mem::take(&mut p.projects) {
        if !folders.iter().any(|f| f.path == project.path) {
            folders.push(project);
        }
    }
    p.projects = folders;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brings_over_the_electron_settings() {
        let dir = std::env::temp_dir().join(format!("step-import-{}", std::process::id()));
        let (web, gone) = (dir.join("web"), dir.join("gone"));
        std::fs::create_dir_all(&web).unwrap();
        let e = serde_json::json!({
            "theme": "dark", "accent": "purple", "fontFamily": "Menlo", "fontSize": 14, "cursorStyle": "block",
            "sidebarCollapsed": true, "soundVolume": 40, "discordPresence": false, "language": "es",
            "keybindings": { "palette": "Mod+P", "find": null },
            "customPresets": [{ "id": "c1", "name": "Aider", "command": "aider", "args": ["--model", "my model"], "color": "#fff" }],
            "projectOrder": [web, gone], "addedProjects": [web], "collapsedProjects": [web],
        });
        let mut p = Prefs { projects: vec![StoredProject { path: "/home/me".into(), collapsed: false }], ..Prefs::default() };
        apply(&mut p, &e);
        assert_eq!((p.theme, p.cursor_style), (ThemeMode::Dark, CursorPref::Block));
        assert_eq!((p.accent.as_str(), p.font_family.as_str(), p.font_size), ("purple", "Menlo", 14.));
        assert!(!p.sidebar_open && !p.discord);
        assert_eq!(p.sound_volume, 40);
        assert_eq!(p.keybindings.get("palette"), Some(&Some("Mod+P".to_string())));
        assert_eq!(p.keybindings.get("find"), Some(&None));
        assert_eq!(p.launchers[0].command, "aider --model \"my model\"");
        let folders: Vec<(&Path, bool)> = p.projects.iter().map(|f| (f.path.as_path(), f.collapsed)).collect();
        assert_eq!(folders, [(web.as_path(), true), (Path::new("/home/me"), false)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_workspaces_and_notes() {
        let config = serde_json::json!({ "id": "w1", "name": "Stack", "split": "column", "panes": [{ "cwd": "/p", "presetId": "claude", "runOnStart": "" }] });
        let w = workspace(&config).unwrap();
        assert!(w.stacked);
        assert_eq!((w.panes[0].run.as_str(), w.panes[0].start.as_deref()), ("claude", None));
        let n = note(&serde_json::json!({ "id": "n1", "text": "ship it", "createdAt": 5, "done": true, "source": { "kind": "agent", "presetId": "codex", "title": "Codex" } })).unwrap();
        assert_eq!((n.done, n.created_ms, n.preset.as_deref()), (true, 5, Some("codex")));
    }
}
