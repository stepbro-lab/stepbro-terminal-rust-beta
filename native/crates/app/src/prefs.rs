use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{App, Global};
use serde::{Deserialize, Serialize};

use crate::store;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CursorPref {
    #[default]
    Bar,
    Block,
    Underline,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredProject {
    pub path: PathBuf,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub theme: ThemeMode,
    pub language: String,
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor_style: CursorPref,
    pub cursor_blink: bool,
    pub scrollback: usize,
    pub copy_on_select: bool,
    pub notifications: bool,
    pub sound: bool,
    pub sound_volume: u8,
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    pub projects: Vec<StoredProject>,
    pub full_access: bool,
    pub frame_opacity: f32,
    pub content_opacity: f32,
    pub shell: String,
    pub topito: bool,
    pub discord: bool,
    pub edge_peek: bool,
    pub flag_hints: bool,
    pub bar_hides: bool,
    pub accent: String,
    pub logo: String,
    pub resume_on_launch: bool,
    pub archived_shown: usize,
    pub drop_to_split: bool,
    pub keybindings: std::collections::HashMap<String, Option<String>>,
    pub close_to_tray: bool,
    pub claude_path: String,
    pub deepseek_key: String,
    pub deepseek_model: String,
    pub deepseek_model_id: String,
    pub launchers: Vec<CustomLauncher>,
    pub seen_version: Option<String>,
    /// Set once the Electron app's settings were brought over, so it happens once by itself.
    pub imported_electron: bool,
    pub window: Option<[f32; 4]>,
    pub window_maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomLauncher {
    pub id: String,
    pub name: String,
    pub command: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            language: if crate::i18n::system_prefers_spanish() { "es".into() } else { "en".into() },
            font_family: "JetBrains Mono".into(),
            font_size: 13.,
            line_height: 1.,
            cursor_style: CursorPref::Bar,
            cursor_blink: true,
            scrollback: 5000,
            copy_on_select: true,
            notifications: true,
            sound: true,
            sound_volume: 80,
            sidebar_width: 240.,
            sidebar_open: true,
            projects: Vec::new(),
            full_access: true,
            frame_opacity: 0.,
            content_opacity: 0.9,
            shell: String::new(),
            topito: false,
            discord: true,
            edge_peek: true,
            flag_hints: true,
            bar_hides: true,
            accent: "graphite".into(),
            logo: "light".into(),
            resume_on_launch: true,
            archived_shown: 5,
            drop_to_split: true,
            keybindings: Default::default(),
            close_to_tray: true,
            claude_path: String::new(),
            deepseek_key: String::new(),
            deepseek_model: "pro".into(),
            deepseek_model_id: String::new(),
            launchers: Vec::new(),
            seen_version: None,
            imported_electron: false,
            window: None,
            window_maximized: false,
        }
    }
}

impl Global for Prefs {}

fn file() -> PathBuf {
    store::data_dir().join("prefs.json")
}

/// The saved preferences, and whether this is the first launch.
pub fn load() -> (Prefs, bool) {
    match std::fs::read(file()) {
        Ok(bytes) => (serde_json::from_slice(&bytes).unwrap_or_default(), false),
        Err(_) => (Prefs::default(), true),
    }
}

pub fn save(prefs: &Prefs) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(json) = serde_json::to_vec_pretty(prefs) else { return };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn prefs(cx: &App) -> &Prefs {
    cx.global::<Prefs>()
}

/// Changes the preferences, saves them and redraws every window.
pub fn update(cx: &mut App, change: impl FnOnce(&mut Prefs)) {
    let mut next = cx.global::<Prefs>().clone();
    change(&mut next);
    if &next == cx.global::<Prefs>() {
        return;
    }
    crate::i18n::set_spanish(next.language == "es");
    save(&next);
    cx.set_global(next);
    cx.refresh_windows();
}

static PENDING_SAVE: AtomicU64 = AtomicU64::new(0);

/// Changes preferences that need no redraw, such as the window frame, and saves them a moment later.
pub fn update_quiet(cx: &mut App, change: impl FnOnce(&mut Prefs)) {
    let mut next = cx.global::<Prefs>().clone();
    change(&mut next);
    if &next == cx.global::<Prefs>() {
        return;
    }
    cx.set_global(next);
    let generation = PENDING_SAVE.fetch_add(1, Ordering::Relaxed) + 1;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(500)).await;
        if PENDING_SAVE.load(Ordering::Relaxed) == generation {
            let _ = cx.update(|cx| save(cx.global::<Prefs>()));
        }
    })
    .detach();
}
