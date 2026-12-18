use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, PathPromptOptions, Pixels, Point, Rgba, SharedString, Subscription,
    Window, WindowBackgroundAppearance, actions, div, prelude::*, px,
};
use stepbro_proto::{ClientMsg, CoreMsg, NewSession as NewSessionOpts, Note, SessionInfo, Status};
use stepbro_term::{Agent, CursorShape, Palette, Remote, Request, Settings as TermSettings, TerminalEvent, TerminalView};

use crate::agents::{self, Environment, SHELL};
use crate::client::CoreClient;
use crate::i18n::{tf, tr};
use crate::input::{InputEvent, TextInput};
use crate::layout::Layout;
use crate::menu::{self, Menu, MenuItem};
use crate::notify;
use crate::prefs::{self, CursorPref, Prefs, StoredProject, prefs};
use crate::settings::SettingsPage;
use crate::store;
use crate::theme::{self, FRAME, Theme, theme};

actions!(
    stepbro,
    [
        NewShell,
        NewSession,
        CloseSession,
        RenameSession,
        NextSession,
        PrevSession,
        NextAttention,
        OpenFolder,
        ToggleSidebar,
        OpenSettings,
        OpenNotes,
        OpenPalette,
        CloseOverlay,
        Quit,
        PaletteUp,
        PaletteDown,
        FindInTerminal,
        SplitRight,
        SplitDown,
        DetachPane,
        ShowChanges,
        OpenPreview,
        RestartSession,
        NextView,
        PrevView,
        OpenPromptHistory,
        RedrawScreen
    ]
);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = stepbro, no_json)]
pub struct GoToSession(pub usize);

pub struct Project {
    pub path: PathBuf,
    pub name: SharedString,
    pub collapsed: bool,
}

pub struct Session {
    pub info: SessionInfo,
    pub view: Option<Entity<TerminalView>>,
    _subscription: Option<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    Notes,
    Palette,
}

pub struct Workspace {
    pub(crate) projects: Vec<Project>,
    pub(crate) sessions: Vec<Session>,
    pub(crate) active: Option<String>,
    pub(crate) client: Rc<CoreClient>,
    next_req: u64,
    pending: HashSet<u64>,
    pub(crate) synced: bool,
    grid: (u16, u16),
    pub(crate) env: Environment,
    pub(crate) launchers: Vec<agents::Launcher>,
    pub(crate) setting_inputs: HashMap<&'static str, Entity<TextInput>>,
    pub(crate) ws_inputs: HashMap<String, Entity<TextInput>>,
    pub(crate) editing_workspace: Option<String>,
    pending_link: Option<String>,
    pub(crate) recording: Option<(&'static str, Subscription)>,
    pub(crate) whats_new: Option<Vec<crate::whats_new::Entry>>,
    pub(crate) greet_step: usize,
    pub(crate) update: crate::updates::Update,
    pub(crate) spots: crate::flight::Spots,
    pub(crate) flight: Option<(crate::flight::Flight, f32)>,
    pub(crate) flight_seq: u64,
    pub(crate) preview_using: Option<String>,
    preview_using_task: Option<gpui::Task<()>>,
    pub(crate) shortcut_note: Option<(&'static str, SharedString, bool)>,
    first_launch: bool,
    pub(crate) menu: Option<Menu>,
    pending_open: Option<(PathBuf, &'static str)>,
    pub(crate) pending_preview: Option<(String, String)>,
    focus: FocusHandle,
    pub(crate) notes: Vec<Note>,
    pub(crate) workspaces: Vec<stepbro_proto::Workspace>,
    pub(crate) archived: Vec<stepbro_proto::ArchivedSession>,
    pub(crate) archived_all: HashSet<PathBuf>,
    pub(crate) history: std::sync::Arc<Vec<crate::history::Conversation>>,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    tray: Option<crate::tray::Tray>,
    pub(crate) palette_resume: Option<PathBuf>,
    pub(crate) palette_prompts: Option<Vec<stepbro_proto::PromptRecord>>,
    chain: Option<(u64, std::collections::VecDeque<stepbro_proto::WorkspacePane>, bool)>,
    pub(crate) overlay: Overlay,
    pub(crate) settings_open: bool,
    pub(crate) settings_page: SettingsPage,
    pub(crate) card_clip: &'static str,
    pub(crate) card_step: usize,
    pub(crate) card_playing: bool,
    pub(crate) rename: Option<(String, Entity<TextInput>)>,
    pub(crate) note_draft: Option<Entity<TextInput>>,
    pub(crate) note_edit: Option<(String, Entity<TextInput>)>,
    pub(crate) palette_input: Option<Entity<TextInput>>,
    pub(crate) palette_index: usize,
    pub(crate) shell_input: Option<Entity<TextInput>>,
    pub(crate) font_input: Option<Entity<TextInput>>,
    pub(crate) search_input: Option<Entity<TextInput>>,
    pub(crate) search_miss: bool,
    pub(crate) core_pid: Option<u32>,
    pub(crate) core_lost: bool,
    pub(crate) toasts: Vec<(u64, SharedString, Tone)>,
    toast_seq: u64,
    refocus: bool,
    pub(crate) drop_zone: Option<(String, Zone)>,
    /// A session dragged over a sidebar row: (dragged, row, what dropping does).
    pub(crate) row_drop: Option<(String, String, crate::row_drop::RowDrop)>,
    /// The session that just moved in the sidebar, while it plays its entrance.
    pub(crate) landed: Option<(String, u64)>,
    land_seq: u64,
    land_task: Option<gpui::Task<()>>,
    pub(crate) strip_open: Option<PathBuf>,
    pub(crate) cluster_open: bool,
    cluster_linger: Option<gpui::Task<()>>,
    pub(crate) empty_step: usize,
    empty_task: Option<gpui::Task<()>>,
    pub(crate) bar: crate::topbar::Bar,
    applied_logo: Option<bool>,
    applied_keys: Option<std::collections::HashMap<String, Option<String>>>,
    pub(crate) activity_x: f32,
    pub(crate) host_stats: Option<stepbro_proto::HostStats>,
    pub(crate) app_memory: u64,
    resync: bool,
    pub(crate) remote: (bool, Vec<String>),
    term_settings: TermSettings,
    pub(crate) spinner_frame: usize,
    pub(crate) views: Vec<Layout>,
    pub(crate) changes: Option<crate::changes::ChangesPanel>,
    pub(crate) preview: Option<crate::preview::Preview>,
    pub(crate) topito: crate::topito::Topito,
    discord: std::sync::mpsc::Sender<Option<serde_json::Value>>,
    started_ms: u64,
    pending_split: HashMap<u64, (String, bool)>,
    pub(crate) gutter: Option<(usize, Vec<bool>, bool)>,
    pub(crate) split_bounds: Rc<RefCell<HashMap<(usize, Vec<bool>), gpui::Bounds<Pixels>>>>,
    applied: Option<(Prefs, gpui::WindowAppearance)>,
    pub(crate) peek: bool,
    peek_task: Option<gpui::Task<()>>,
    pub(crate) resizing_sidebar: bool,
    _subscriptions: Vec<Subscription>,
}

pub fn project_name(path: &Path) -> SharedString {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string()).into()
}

fn tidy_title(title: &str) -> String {
    title.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '~' && c != '/').trim().to_string()
}

fn rgb(color: gpui::Hsla) -> [u8; 3] {
    let c: Rgba = color.into();
    [(c.r * 255.).round() as u8, (c.g * 255.).round() as u8, (c.b * 255.).round() as u8]
}

fn proto_palette(p: &Palette) -> stepbro_proto::Palette {
    stepbro_proto::Palette {
        foreground: rgb(p.foreground),
        background: rgb(p.background),
        cursor: rgb(p.cursor),
        ansi: p.ansi.iter().map(|c| rgb(*c)).collect(),
    }
}

fn term_settings(prefs: &Prefs) -> TermSettings {
    TermSettings {
        font_family: if prefs.font_family.trim().is_empty() { "JetBrains Mono".into() } else { prefs.font_family.clone().into() },
        font_size: prefs.font_size.clamp(9., 28.),
        line_height: prefs.line_height.clamp(0.8, 2.),
        cursor: match prefs.cursor_style {
            CursorPref::Bar => CursorShape::Beam,
            CursorPref::Block => CursorShape::Block,
            CursorPref::Underline => CursorShape::Underline,
        },
        blink: prefs.cursor_blink,
        copy_on_select: prefs.copy_on_select,
        scrollback: prefs.scrollback.clamp(500, 100_000),
        flag_hints: prefs.flag_hints,
    }
}

fn views_file() -> PathBuf {
    store::data_dir().join("views.json")
}

fn load_views() -> Vec<Layout> {
    std::fs::read(views_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Zone {
    pub fn at(x: f32, y: f32) -> Zone {
        let edges = [(x, Zone::Left), (1. - x, Zone::Right), (y, Zone::Top), (1. - y, Zone::Bottom)];
        let (distance, zone) = edges.into_iter().fold((f32::MAX, Zone::Center), |best, e| if e.0 < best.0 { e } else { best });
        if distance < 0.3 { zone } else { Zone::Center }
    }
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(7.))
            .bg(t.elevated)
            .border_1()
            .border_color(t.border_strong)
            .shadow_md()
            .text_size(px(12.))
            .text_color(t.text)
            .child(self.0.clone())
    }
}

/// A small label shown when the pointer rests on a control.
pub fn tooltip(text: SharedString, cx: &mut App) -> gpui::AnyView {
    cx.new(|_| Tip(text)).into()
}

/// A session row being dragged, and what follows the pointer meanwhile.
#[derive(Clone)]
pub struct DraggedSession {
    pub id: String,
    pub title: SharedString,
    pub icon: SharedString,
}

impl Render for DraggedSession {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(9.))
            .bg(t.elevated)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .text_size(px(13.))
            .text_color(t.text)
            .child(gpui::svg().path(self.icon.clone()).size(px(14.)).text_color(t.text_secondary))
            .child(self.title.clone())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Success,
    Error,
}

/// Sessions that pick their conversation up again after a restart: Claude and Codex by its id,
/// Gemini, OpenCode and Clyra by the last one in the folder.
pub fn can_resume(info: &SessionInfo) -> bool {
    match info.preset.as_str() {
        "claude" | "deepseek" | "codex" => info.agent_session.is_some(),
        "gemini" | "opencode" | "clyra" => true,
        _ => false,
    }
}

/// The agent a session shows: one started by hand in a shell while it runs, otherwise its own.
pub fn shown_preset(info: &SessionInfo) -> &str {
    info.agent.as_deref().unwrap_or(&info.preset)
}

pub fn can_suspend(info: &SessionInfo) -> bool {
    info.alive && can_resume(info)
}

pub fn session_title(info: &SessionInfo) -> SharedString {
    if let Some(name) = &info.name {
        return name.clone().into();
    }
    let preset = shown_preset(info);
    if preset != SHELL
        && let Some(title) = &info.title
    {
        let title = tidy_title(title);
        if !title.is_empty() && !title.contains('@') && title != agents::display_name(preset) {
            return title.into();
        }
    }
    tr(agents::display_name(preset))
}

impl Workspace {
    pub fn new(
        first_launch: bool,
        client: CoreClient,
        events: async_channel::Receiver<(CoreMsg, Vec<u8>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let projects = prefs(cx)
            .projects
            .iter()
            .filter(|p| p.path.is_dir())
            .map(|p| Project { path: p.path.clone(), name: project_name(&p.path), collapsed: p.collapsed })
            .collect();
        let appearance = cx.observe_window_appearance(window, |ws, window, cx| ws.apply_prefs(window, cx));
        let prefs_changed = cx.observe_global_in::<Prefs>(window, |ws, window, cx| ws.apply_prefs(window, cx));
        let bounds = cx.observe_window_bounds(window, |_, window, cx| {
            let (rect, maximized) = match window.window_bounds() {
                gpui::WindowBounds::Windowed(b) => (b, false),
                gpui::WindowBounds::Maximized(b) | gpui::WindowBounds::Fullscreen(b) => (b, true),
            };
            let saved = [f32::from(rect.origin.x), f32::from(rect.origin.y), f32::from(rect.size.width), f32::from(rect.size.height)];
            prefs::update_quiet(cx, |p| {
                p.window = Some(saved);
                p.window_maximized = maximized;
            });
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok((msg, bytes)) = events.recv().await {
                if this.update_in(cx, |ws, window, cx| ws.on_core(msg, bytes, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let env = cx.background_executor().spawn(async { agents::detect() }).await;
            let _ = this.update(cx, |ws, cx| {
                ws.env = env;
                ws.launchers = agents::launchers(&ws.env, prefs(cx));
                cx.notify();
            });
        })
        .detach();
        let handle = window.window_handle();
        cx.on_system_notification_response(move |response, cx| {
            let id = response.tag.to_string();
            let _ = handle.update(cx, |root, window, cx| {
                window.activate_window();
                if let Ok(ws) = root.downcast::<Workspace>() {
                    ws.update(cx, |ws, cx| ws.activate(&id, window, cx));
                }
            });
        });
        let mut ws = Self {
            projects,
            sessions: Vec::new(),
            active: None,
            client: Rc::new(client),
            next_req: 1,
            pending: HashSet::new(),
            synced: false,
            grid: (100, 40),
            env: Environment { shell: agents::login_shell(), ..Default::default() },
            launchers: Vec::new(),
            setting_inputs: HashMap::new(),
            ws_inputs: HashMap::new(),
            editing_workspace: None,
            pending_link: None,
            recording: None,
            whats_new: None,
            greet_step: 0,
            update: Default::default(),
            spots: Default::default(),
            flight: None,
            flight_seq: 0,
            preview_using: None,
            preview_using_task: None,
            shortcut_note: None,
            first_launch,
            menu: None,
            pending_open: None,
            pending_preview: None,
            focus: cx.focus_handle(),
            notes: Vec::new(),
            workspaces: Vec::new(),
            archived: Vec::new(),
            archived_all: HashSet::new(),
            history: Default::default(),
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            tray: None,
            palette_resume: None,
            palette_prompts: None,
            chain: None,
            overlay: Overlay::None,
            settings_open: false,
            settings_page: SettingsPage::Appearance,
            card_clip: "sleep",
            card_step: 0,
            card_playing: false,
            rename: None,
            note_draft: None,
            note_edit: None,
            palette_input: None,
            palette_index: 0,
            shell_input: None,
            font_input: None,
            search_input: None,
            search_miss: false,
            core_pid: None,
            core_lost: false,
            toasts: Vec::new(),
            toast_seq: 1,
            refocus: false,
            drop_zone: None,
            row_drop: None,
            landed: None,
            land_seq: 0,
            land_task: None,
            strip_open: None,
            cluster_open: false,
            cluster_linger: None,
            empty_step: 0,
            empty_task: None,
            bar: Default::default(),
            applied_logo: None,
            applied_keys: None,
            activity_x: 0.,
            host_stats: None,
            app_memory: 0,
            resync: false,
            remote: (false, Vec::new()),
            term_settings: term_settings(prefs(cx)),
            spinner_frame: 0,
            views: load_views(),
            changes: None,
            preview: None,
            topito: crate::topito::Topito::default(),
            discord: crate::discord::start(),
            started_ms: stepbro_proto::now_ms(),
            pending_split: HashMap::new(),
            gutter: None,
            split_bounds: Rc::default(),
            applied: None,
            peek: false,
            peek_task: None,
            resizing_sidebar: false,
            _subscriptions: vec![appearance, prefs_changed, bounds],
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
                let Ok(()) = this.update(cx, |ws, cx| {
                    if ws.sessions.iter().any(|s| s.info.status == Status::Working) {
                        ws.spinner_frame = ws.spinner_frame.wrapping_add(1);
                        cx.notify();
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
        ws.apply_prefs(window, cx);
        ws.settle_bar(window, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
            let _ = this.update(cx, |ws, cx| ws.show_whats_new(false, cx));
            if !(cfg!(feature = "shots") && std::env::var("STEPBRO_SHOT").is_ok()) {
                cx.background_executor().timer(std::time::Duration::from_secs(10)).await;
                let _ = this.update(cx, |ws, cx| ws.check_updates(cx));
            }
        })
        .detach();
        let links = crate::links::receiver();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            while let Ok(url) = links.recv().await {
                let _ = handle.update(cx, |root, window, cx| {
                    if let Ok(ws) = root.downcast::<Workspace>() {
                        ws.update(cx, |ws, cx| ws.open_link(&url, window, cx));
                    }
                });
            }
        })
        .detach();
        ws.refresh_history(cx);
        ws.start_tray(window, cx);
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(open) = this.update(cx, |ws, _| ws.settings_open && ws.settings_page == SettingsPage::Advanced) else { break };
                if open {
                    let memory = cx.background_executor().spawn(async { stepbro_core::stats::memory_of(std::process::id()) }).await;
                    let _ = this.update(cx, |ws, cx| {
                        ws.app_memory = memory;
                        ws.client.send(ClientMsg::Stats);
                        cx.notify();
                    });
                }
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            }
        })
        .detach();
        window.on_window_should_close(cx, |window, cx| {
            if cfg!(target_os = "macos") {
                cx.hide();
                return false;
            }
            if cfg!(target_os = "windows") && prefs(cx).close_to_tray {
                window.minimize_window();
                return false;
            }
            true
        });
        ws
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn start_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(feature = "shots") && std::env::var("STEPBRO_SHOT").is_ok() {
            return;
        }
        let (tx, rx) = async_channel::unbounded();
        self.tray = crate::tray::Tray::new(tx);
        let dark_logo = prefs(cx).logo == "dark";
        if let Some(tray) = self.tray.as_mut() {
            tray.set_logo(dark_logo);
        }
        self.refresh_tray();
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            while let Ok(id) = rx.recv().await {
                let pick = this.update(cx, |ws, _| ws.tray.as_mut().and_then(|t| t.take(&id))).ok().flatten();
                let Some(pick) = pick else { continue };
                let _ = cx.update(|cx| match pick {
                    crate::tray::Pick::Quit => cx.quit(),
                    crate::tray::Pick::Show | crate::tray::Pick::Session(_) => {
                        cx.activate(true);
                        let _ = handle.update(cx, |root, window, cx| {
                            window.activate_window();
                            if let (crate::tray::Pick::Session(id), Ok(ws)) = (&pick, root.downcast::<Workspace>()) {
                                ws.update(cx, |ws, cx| ws.activate(id, window, cx));
                            }
                        });
                    }
                });
            }
        })
        .detach();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    fn start_tray(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn refresh_tray(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if self.tray.is_some() {
            let list: Vec<_> = self.ordered_ids().iter().filter_map(|id| self.sessions.iter().find(|s| &s.info.id == id)).map(|s| (s.info.clone(), session_title(&s.info).to_string())).collect();
            if let Some(tray) = self.tray.as_mut() {
                tray.update(&list);
            }
        }
    }

    /// Brings the core back when it stops: a new one restores the sessions, and every open terminal
    /// gets its screen again.
    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            for attempt in 0..30u64 {
                cx.background_executor().timer(std::time::Duration::from_millis(300 + attempt * 200)).await;
                let attempt = client.reconnector();
                if let Ok(link) = cx.background_executor().spawn(async move { attempt() }).await {
                    client.adopt(link);
                    let _ = this.update(cx, |ws, cx| {
                        ws.core_lost = false;
                        ws.resync = true;
                        let palette = Self::palette(cx);
                        ws.client.send(ClientMsg::Palette { palette: proto_palette(&palette) });
                        ws.client.send(ClientMsg::Topito { on: prefs(cx).topito });
                        for session in &ws.sessions {
                            if session.view.is_some() {
                                ws.client.send(ClientMsg::Attach { id: session.info.id.clone() });
                            }
                        }
                        cx.notify();
                    });
                    return;
                }
            }
        })
        .detach();
    }

    fn palette(cx: &App) -> Palette {
        let t = theme(cx);
        let mut palette = if t.dark { Palette::dark() } else { Palette::light() };
        palette.selection = theme::alpha(t.accent, if t.dark { 0.24 } else { 0.22 });
        palette.selection_inactive = theme::alpha(t.accent, if t.dark { 0.14 } else { 0.12 });
        palette
    }

    /// Recomputes the theme and pushes preferences to every terminal and to the core.
    pub fn apply_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = prefs(cx).clone();
        let mut visual = prefs.clone();
        visual.window = None;
        visual.window_maximized = false;
        visual.projects.clear();
        let appearance = window.appearance();
        if self.applied.as_ref() == Some(&(visual.clone(), appearance)) {
            return;
        }
        self.applied = Some((visual, appearance));
        agents::remember_launchers(&prefs.launchers);
        self.launchers = agents::launchers(&self.env, &prefs);
        crate::i18n::set_spanish(prefs.language == "es");
        self.settle_bar(window, cx);
        if self.applied_keys.as_ref() != Some(&prefs.keybindings) {
            let first = self.applied_keys.is_none();
            self.applied_keys = Some(prefs.keybindings.clone());
            if !first {
                cx.clear_key_bindings();
                crate::bind_keys(cx);
                crate::set_menus(cx);
            }
        }
        let dark_logo = prefs.logo == "dark";
        if self.applied_logo != Some(dark_logo) {
            self.applied_logo = Some(dark_logo);
            crate::topbar::dock_logo(dark_logo);
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            if let Some(tray) = self.tray.as_mut() {
                tray.set_logo(dark_logo);
            }
        }
        let marker = stepbro_proto::core_dir().join("resume-off");
        if prefs.resume_on_launch {
            let _ = std::fs::remove_file(&marker);
        } else {
            let _ = std::fs::write(&marker, b"");
        }
        cx.set_global(Theme::resolve(&prefs, window.appearance()));
        window.set_background_appearance(if Theme::translucent(&prefs) {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        let palette = Self::palette(cx);
        self.client.send(ClientMsg::Palette { palette: proto_palette(&palette) });
        self.client.send(ClientMsg::Topito { on: prefs.topito });
        self.update_presence(cx);
        if prefs.topito {
            self.refresh_topito(cx);
        }
        self.term_settings = term_settings(&prefs);
        let settings = self.term_settings.clone();
        for session in &self.sessions {
            if let Some(view) = &session.view {
                let (palette, settings) = (palette.clone(), settings.clone());
                view.update(cx, |view, cx| {
                    view.palette = palette;
                    view.apply_settings(settings, cx);
                    cx.notify();
                });
            }
        }
        cx.notify();
    }

    fn on_core(&mut self, msg: CoreMsg, _bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) {
        match msg {
            CoreMsg::Hello { pid, .. } => {
                self.core_pid = Some(pid);
                self.core_lost = false;
            }
            CoreMsg::Sessions { sessions } => {
                if std::mem::take(&mut self.resync) {
                    let alive: HashSet<String> = sessions.iter().map(|s| s.id.clone()).collect();
                    let gone: Vec<String> = self.sessions.iter().map(|s| s.info.id.clone()).filter(|id| !alive.contains(id)).collect();
                    for id in gone {
                        self.remove_session(&id, window, cx);
                    }
                }
                for info in sessions {
                    self.upsert(info, window, cx);
                }
                if !self.synced {
                    self.synced = true;
                    let alive: HashSet<String> = self.sessions.iter().map(|s| s.info.id.clone()).collect();
                    let views = std::mem::take(&mut self.views);
                    self.views = views.into_iter().filter_map(|v| v.retain(&|id| alive.contains(id))).collect();
                    let mut seen: HashSet<String> = HashSet::new();
                    self.views.retain(|v| v.leaves().iter().all(|id| seen.insert(id.clone())));
                    for id in self.sessions.iter().map(|s| s.info.id.clone()).collect::<Vec<_>>() {
                        if !self.views.iter().any(|v| v.contains(&id)) {
                            self.views.push(Layout::Leaf(id));
                        }
                    }
                    self.save_views();
                    if let Some(first) = self.ordered_ids().first().cloned() {
                        self.activate(&first, window, cx);
                    } else {
                        let start = if self.first_launch || self.projects.is_empty() {
                            store::home_dir()
                        } else {
                            self.projects[0].path.clone()
                        };
                        self.add_project(start.clone(), cx);
                        self.open_session(&start, SHELL, cx);
                    }
                }
            }
            CoreMsg::Session { session } => self.upsert(session, window, cx),
            CoreMsg::Created { session, req } => {
                let id = session.id.clone();
                self.upsert(session, window, cx);
                if let Some((target, row)) = self.pending_split.remove(&req) {
                    self.views.retain(|v| *v != Layout::Leaf(id.clone()));
                    if let Some(view) = self.views.iter_mut().find(|v| v.contains(&target)) {
                        view.split(&target, &id, row);
                    } else {
                        self.views.push(Layout::Leaf(id.clone()));
                    }
                    self.save_views();
                }
                if self.pending.remove(&req) {
                    self.activate(&id, window, cx);
                }
                if self.chain.as_ref().is_some_and(|(chain_req, ..)| *chain_req == req) {
                    self.continue_chain(&id, cx);
                }
            }
            CoreMsg::Removed { id } => self.remove_session(&id, window, cx),
            CoreMsg::Snapshot { id, .. } => {
                if let Some(view) = self.view_of(&id) {
                    view.update(cx, |view, cx| {
                        view.announce_size();
                        view.redraw(cx);
                        cx.notify();
                    });
                }
            }
            CoreMsg::Output { id } => {
                if let Some(view) = self.view_of(&id) {
                    view.update(cx, |view, cx| view.redraw(cx));
                }
            }
            CoreMsg::Preview { session, url } => match url {
                Some(url) => self.open_preview(&session, &url, window, cx),
                None => {
                    if self.preview.as_ref().is_some_and(|p| p.session == session) {
                        self.close_preview(cx);
                    }
                }
            },
            CoreMsg::Topito { session, message, mood } => self.topito_says(session, message, &mood, cx),
            CoreMsg::Remote { on, urls } => {
                self.remote = (on, urls);
                cx.notify();
            }
            CoreMsg::Browser { req, session, script } => {
                self.preview_used(&session, cx);
                let ran = self.preview.as_ref().filter(|p| p.session == session).is_some_and(|p| p.run(req, &script));
                if !ran {
                    self.client.send(ClientMsg::BrowserResult {
                        req,
                        ok: false,
                        result: "No preview is open beside your session. Call open_preview first.".into(),
                    });
                }
            }
            CoreMsg::Prompts { prompts } => {
                if self.overlay == Overlay::Palette && self.palette_prompts.is_some() {
                    self.palette_prompts = Some(prompts);
                    self.palette_index = 0;
                    cx.notify();
                }
            }
            CoreMsg::Stats { stats } => {
                self.host_stats = Some(stats);
                cx.notify();
            }
            CoreMsg::Archived { sessions } => {
                self.archived = sessions;
                cx.notify();
            }
            CoreMsg::PreviewShot { req, session } => {
                self.preview_used(&session, cx);
                let client = self.client.clone();
                match self.preview.as_ref().filter(|p| p.session == session) {
                    Some(preview) => preview.screenshot(move |result| {
                        use base64::Engine;
                        let (ok, result) = match result {
                            Ok(png) => (true, base64::engine::general_purpose::STANDARD.encode(png)),
                            Err(e) => (false, e),
                        };
                        client.send(ClientMsg::BrowserResult { req, ok, result });
                    }),
                    None => client.send(ClientMsg::BrowserResult {
                        req,
                        ok: false,
                        result: "No preview is open beside your session. Call open_preview first.".into(),
                    }),
                }
            }
            CoreMsg::OpenLink { url } => crate::links::deliver(url),
            CoreMsg::Handoff { from, to, text } => self.fly_handoff(&from, &to, &text, window, cx),
            CoreMsg::Relayed { .. } => {}
            CoreMsg::Workspaces { workspaces } => {
                self.workspaces = workspaces;
                if let Some(url) = self.pending_link.take() {
                    self.open_link(&url, window, cx);
                }
                cx.notify();
            }
            CoreMsg::OpenWorkspace { id } => {
                if let Some(def) = self.workspaces.iter().find(|w| w.id == id).cloned() {
                    window.activate_window();
                    self.open_workspace(&def, cx);
                }
            }
            CoreMsg::Notes { notes, added } => {
                let arrived = added.and_then(|id| notes.iter().find(|n| n.id == id && n.session.is_some()).cloned());
                self.notes = notes;
                if let Some(note) = arrived
                    && self.overlay != Overlay::Notes
                {
                    self.fly_note(&note, window, cx);
                }
                cx.notify();
            }
            CoreMsg::Error { message, .. } => {
                if message == "disconnected" {
                    self.core_lost = true;
                    self.core_pid = None;
                    self.reconnect(cx);
                    cx.notify();
                } else {
                    self.toast(message.into(), Tone::Error, cx);
                }
            }
        }
        #[cfg(feature = "shots")]
        if let Some(text) = std::env::var("STEPBRO_SHOT_TYPE").ok().filter(|_| self.active.is_some())
            && let Some(view) = self.active.as_deref().and_then(|id| self.view_of(id))
        {
            // SAFETY: development screenshots only; read and cleared on the main thread.
            unsafe { std::env::remove_var("STEPBRO_SHOT_TYPE") };
            let text = text.replace("\\n", "\r");
            view.update(cx, |view, cx| view.type_input(text.into_bytes(), cx));
        }
    }

    pub(crate) fn view_of(&self, id: &str) -> Option<Entity<TerminalView>> {
        self.sessions.iter().find(|s| s.info.id == id).and_then(|s| s.view.clone())
    }

    fn upsert(&mut self, info: SessionInfo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.projects.iter().any(|p| p.path == info.project) {
            self.projects.push(Project { name: project_name(&info.project), path: info.project.clone(), collapsed: false });
            self.persist_projects(cx);
        }
        let active = self.active.as_deref() == Some(info.id.as_str());
        let looking = active && window.is_window_active();
        if let Some(session) = self.sessions.iter_mut().find(|s| s.info.id == info.id) {
            let before = session.info.status;
            if session.info.agent != info.agent
                && let Some(view) = &session.view
            {
                view.update(cx, |view, _| view.agent = Agent::from_id(shown_preset(&info)));
            }
            session.info = info.clone();
            if before != info.status && self.changes.as_ref().is_some_and(|p| p.session == info.id) {
                self.refresh_changes(cx);
            }
            if before != info.status && !looking {
                let title = session_title(&info).to_string();
                let message = info.last_message.clone();
                if info.status == Status::NeedsYou {
                    self.alert(&info.id, &title, message.as_deref().unwrap_or(&tr("Needs your input")), cx);
                } else if info.status == Status::Done && before == Status::Working {
                    self.alert(&info.id, &title, message.as_deref().unwrap_or(&tr("Finished")), cx);
                }
            }
        } else {
            if !self.views.iter().any(|v| v.contains(&info.id)) {
                self.views.push(Layout::Leaf(info.id.clone()));
            }
            self.sessions.push(Session { info: info.clone(), view: None, _subscription: None });
        }
        self.topito_saw(&info, cx);
        self.update_presence(cx);
        self.refresh_tray();
        if looking && info.status == Status::Done && info.unread {
            self.client.send(ClientMsg::Viewed { id: info.id.clone() });
        }
        cx.notify();
    }

    /// What the user's Discord profile shows: the agents they code with and how many are working.
    pub(crate) fn update_presence(&self, cx: &App) {
        let testing = cfg!(feature = "shots") && std::env::var("STEPBRO_SHOT").is_ok();
        if !prefs(cx).discord || testing {
            let _ = self.discord.send(None);
            return;
        }
        let mut agents: Vec<&'static str> = Vec::new();
        let mut working = 0;
        for s in &self.sessions {
            if shown_preset(&s.info) != SHELL {
                let name = agents::display_name(shown_preset(&s.info));
                if !agents.contains(&name) {
                    agents.push(name);
                }
                if s.info.status == Status::Working {
                    working += 1;
                }
            }
        }
        let details = match agents.as_slice() {
            [] => tr("In the terminal"),
            [one] => crate::i18n::tf("Coding with {agent}", &[("agent", one)]),
            [one, other] => crate::i18n::tf("Coding with {agent} and {other}", &[("agent", one), ("other", other)]),
            many => crate::i18n::tf("Coding with {n} agents", &[("n", &many.len().to_string())]),
        };
        let open = self.sessions.len();
        let state = match (working, open) {
            (1, _) => Some(tr("1 agent working")),
            (w, _) if w > 1 => Some(crate::i18n::tf("{n} agents working", &[("n", &w.to_string())])),
            (_, 1) => Some(tr("1 session open")),
            (_, n) if n > 1 => Some(crate::i18n::tf("{n} sessions open", &[("n", &n.to_string())])),
            _ => None,
        };
        let mut activity = serde_json::json!({
            "details": details.to_string(),
            "timestamps": { "start": self.started_ms },
            "assets": { "large_image": "dock-light", "large_text": "stepbro terminal" },
            "buttons": [{ "label": tr("Get stepbro terminal").to_string(), "url": "https://github.com/stepbro-lab/stepbro-terminal/releases" }],
        });
        if let Some(state) = state {
            activity["state"] = serde_json::Value::String(state.to_string());
        }
        let _ = self.discord.send(Some(activity));
    }

    fn alert(&self, id: &str, title: &str, body: &str, cx: &mut Context<Self>) {
        let prefs = prefs(cx);
        if prefs.notifications {
            notify::post(cx, id, title, body);
        }
        if prefs.sound {
            notify::play_sound(prefs.sound_volume);
        }
    }

    pub(crate) fn persist_projects(&mut self, cx: &mut Context<Self>) {
        let stored: Vec<StoredProject> =
            self.projects.iter().map(|p| StoredProject { path: p.path.clone(), collapsed: p.collapsed }).collect();
        prefs::update(cx, |p| p.projects = stored);
    }

    pub fn add_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(existing) = self.projects.iter_mut().find(|p| p.path == path) {
            existing.collapsed = false;
        } else {
            self.projects.push(Project { name: project_name(&path), path, collapsed: false });
        }
        self.persist_projects(cx);
        cx.notify();
    }

    pub fn hide_project(&mut self, path: &Path, cx: &mut Context<Self>) {
        for session in self.sessions.iter().filter(|s| s.info.project == path) {
            self.client.send(ClientMsg::Kill { id: session.info.id.clone() });
        }
        self.projects.retain(|p| p.path != path);
        self.persist_projects(cx);
        cx.notify();
    }

    pub(crate) fn restore_archived(&mut self, id: &str, cx: &mut Context<Self>) {
        let req = self.next_req;
        self.next_req += 1;
        self.pending.insert(req);
        self.client.send(ClientMsg::Unarchive { id: id.to_string(), req, cols: self.grid.0, rows: self.grid.1 });
        self.settings_open = false;
        cx.notify();
    }

    /// What a workspace pane runs: one of the launchers here, or the shell.
    fn runnable(&self, run: &str) -> String {
        if self.launchers.iter().any(|l| l.id == run) || agents::preset(run).is_some() { run.to_string() } else { SHELL.to_string() }
    }

    pub fn open_session(&mut self, project: &Path, preset: &str, cx: &mut Context<Self>) {
        self.open_session_with(project, preset, None, cx);
    }

    /// Opens every pane of a saved workspace in a view of its own, one after the other.
    pub(crate) fn open_workspace(&mut self, def: &stepbro_proto::Workspace, cx: &mut Context<Self>) {
        let mut panes: std::collections::VecDeque<_> = def.panes.iter().filter(|p| p.folder.is_dir()).cloned().collect();
        let Some(first) = panes.pop_front() else { return };
        for pane in std::iter::once(&first).chain(panes.iter()) {
            if !self.projects.iter().any(|p| p.path == pane.folder) {
                self.add_project(pane.folder.clone(), cx);
            }
        }
        let preset = self.runnable(&first.run);
        let req = self.open_session_with(&first.folder, &preset, first.start.clone(), cx);
        self.chain = Some((req, panes, !def.stacked));
    }

    fn continue_chain(&mut self, created: &str, cx: &mut Context<Self>) {
        let Some((_, mut panes, row)) = self.chain.take() else { return };
        let Some(next) = panes.pop_front() else { return };
        let preset = self.runnable(&next.run);
        let req = self.next_req;
        self.pending_split.insert(req, (created.to_string(), row));
        self.open_session_with(&next.folder, &preset, next.start.clone(), cx);
        self.chain = Some((req, panes, row));
    }

    pub(crate) fn open_session_with(&mut self, project: &Path, preset: &str, start: Option<String>, cx: &mut Context<Self>) -> u64 {
        self.launch_session(project, preset, start, None, cx)
    }

    /// The Claude conversations in a folder that could be picked up again.
    pub(crate) fn past_conversations(&self, project: &Path) -> Vec<crate::history::Conversation> {
        let open: Vec<String> = self.sessions.iter().filter_map(|s| s.info.agent_session.clone()).collect();
        crate::history::for_project(&self.history, project, &open)
    }

    pub(crate) fn refresh_history(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let history = cx.background_executor().spawn(async { crate::history::all() }).await;
            let _ = this.update(cx, |ws, cx| {
                if !std::sync::Arc::ptr_eq(&ws.history, &history) {
                    ws.history = history;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_resume(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay(Overlay::Palette, window, cx);
        if let Some(input) = &self.palette_input {
            input.update(cx, |input, cx| input.set_placeholder(tr("Search past conversations…"), cx));
        }
        self.palette_resume = Some(project);
        cx.notify();
    }

    pub(crate) fn open_prompts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay(Overlay::Palette, window, cx);
        if let Some(input) = &self.palette_input {
            input.update(cx, |input, cx| input.set_placeholder(tr("Search prompts you sent…"), cx));
        }
        self.palette_prompts = Some(Vec::new());
        self.client.send(ClientMsg::Prompts);
        cx.notify();
    }

    pub(crate) fn resend_prompt(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else { return };
        if let Some(view) = self.view_of(&id) {
            view.update(cx, |view, cx| view.paste_text(text, cx));
        }
        self.focus_active(window, cx);
    }

    pub(crate) fn resume_conversation(&mut self, project: &Path, id: &str, cx: &mut Context<Self>) {
        let preset = if self.launchers.iter().any(|l| l.id == "claude") { "claude" } else { SHELL };
        if preset == "claude" {
            self.launch_session(project, preset, None, Some(id.to_string()), cx);
        }
    }

    fn launch_session(&mut self, project: &Path, preset: &str, start: Option<String>, resume: Option<String>, cx: &mut Context<Self>) -> u64 {
        let prefs = prefs(cx);
        let mut env = self.env.clone();
        if !prefs.shell.trim().is_empty() {
            env.shell = prefs.shell.trim().to_string();
        }
        let launch = agents::launch(&env, preset, prefs);
        let req = self.next_req;
        self.next_req += 1;
        self.pending.insert(req);
        self.client.send(ClientMsg::New {
            opts: NewSessionOpts {
                project: project.to_path_buf(),
                preset: preset.to_string(),
                program: launch.program,
                args: launch.args,
                cwd: project.to_path_buf(),
                env: launch.env,
                cols: self.grid.0,
                rows: self.grid.1,
                start,
                resume,
                resume_args: launch.resume_args,
            },
            req,
        });
        if let Some(p) = self.projects.iter_mut().find(|p| p.path == project) {
            p.collapsed = false;
        }
        cx.notify();
        req
    }

    fn ensure_view(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<TerminalView>> {
        let index = self.sessions.iter().position(|s| s.info.id == id)?;
        if let Some(view) = &self.sessions[index].view {
            return Some(view.clone());
        }
        let client = self.client.clone();
        let session_id = id.to_string();
        let sink: Rc<dyn Fn(Request)> = Rc::new(move |request| match request {
            Request::Input(bytes) => client.send_bytes(ClientMsg::Input { id: session_id.clone() }, bytes),
            Request::Resize { cols, rows, cell_width, cell_height } => {
                client.send(ClientMsg::Resize { id: session_id.clone(), cols, rows, cell_width, cell_height })
            }
        });
        let (cols, rows) = self.grid;
        let palette = Self::palette(cx);
        let settings = self.term_settings.clone();
        let agent = Agent::from_id(shown_preset(&self.sessions[index].info));
        let config = stepbro_term::config(settings.scrollback, settings.cursor, settings.blink);
        let view = cx.new(|cx| {
            let mut view = TerminalView::new(Remote::new(cols, rows, config, sink), agent, cx);
            view.palette = palette;
            view.apply_settings(settings, cx);
            view
        });
        self.client.feeders.write().insert(id.to_string(), view.read(cx).feeder());
        let session_id = id.to_string();
        let subscription = cx.subscribe(&view, move |ws, view, event: &TerminalEvent, cx| match event {
            TerminalEvent::Output => {
                let size = view.read(cx).grid_size();
                if size != ws.grid && size.0 > 2 {
                    ws.grid = size;
                }
            }
            TerminalEvent::Link(url) => {
                if crate::preview::is_local(url) {
                    ws.pending_preview = Some((session_id.clone(), url.clone()));
                    cx.notify();
                } else {
                    cx.open_url(url);
                }
            }
            TerminalEvent::Focused => {
                if ws.active.as_deref() != Some(session_id.as_str()) {
                    ws.active = Some(session_id.clone());
                    ws.client.send(ClientMsg::Viewed { id: session_id.clone() });
                    cx.notify();
                }
            }
            _ => {}
        });
        self.sessions[index].view = Some(view.clone());
        self.sessions[index]._subscription = Some(subscription);
        self.client.send(ClientMsg::Attach { id: id.to_string() });
        Some(view)
    }

    pub fn activate(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ensure_view(id, cx) else { return };
        if self.active.as_deref() != Some(id) && self.search_input.is_some() {
            self.search_input = None;
            if let Some(view) = self.active_view() {
                view.update(cx, |view, cx| view.clear_search(cx));
            }
        }
        self.active = Some(id.to_string());
        if self.changes.as_ref().is_some_and(|p| p.session != id) {
            self.open_changes(id, cx);
        }
        self.settings_open = false;
        self.client.send(ClientMsg::Viewed { id: id.to_string() });
        let handle = view.read(cx).focus_handle(cx);
        handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.active.as_deref().and_then(|id| self.view_of(id)) {
            let handle = view.read(cx).focus_handle(cx);
            handle.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    fn remove_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ordered = self.ordered_ids();
        let Some(index) = self.sessions.iter().position(|s| s.info.id == id) else { return };
        self.sessions.remove(index);
        self.topito_gone(id, cx);
        self.update_presence(cx);
        self.refresh_tray();
        self.client.feeders.write().remove(id);
        let views = std::mem::take(&mut self.views);
        self.views = views.into_iter().filter_map(|v| v.remove(id)).collect();
        self.save_views();
        if self.rename.as_ref().is_some_and(|(r, _)| r == id) {
            self.rename = None;
        }
        if self.active.as_deref() == Some(id) {
            self.active = None;
            let pos = ordered.iter().position(|i| i == id).unwrap_or(0);
            let rest: Vec<&String> = ordered.iter().filter(|i| *i != id).collect();
            let next = rest.get(pos.min(rest.len().saturating_sub(1))).map(|s| s.to_string());
            if let Some(next) = next {
                self.activate(&next, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn active_project(&self) -> Option<PathBuf> {
        self.active
            .as_deref()
            .and_then(|id| self.sessions.iter().find(|s| s.info.id == id))
            .map(|s| s.info.project.clone())
            .or_else(|| self.projects.first().map(|p| p.path.clone()))
    }

    pub(crate) fn project_of(&self, id: &str) -> Option<&Path> {
        self.sessions.iter().find(|s| s.info.id == id).map(|s| s.info.project.as_path())
    }

    /// The views whose first pane belongs to `project`, in order.
    /// A folder's views in sidebar order: those holding a pinned session first.
    pub(crate) fn project_views(&self, project: &Path) -> Vec<(usize, &Layout)> {
        let mut views: Vec<(usize, &Layout)> =
            self.views.iter().enumerate().filter(|(_, v)| v.leaves().first().and_then(|id| self.project_of(id)) == Some(project)).collect();
        let pinned = |v: &Layout| v.leaves().iter().any(|id| self.sessions.iter().any(|s| &s.info.id == id && s.info.pinned));
        views.sort_by_key(|(_, v)| !pinned(v));
        views
    }

    /// Hands the core the workspaces and notes brought over from the Electron app.
    pub(crate) fn send_imported(&mut self, found: crate::import::Found) {
        for workspace in found.workspaces {
            self.client.send(ClientMsg::WorkspaceSave { workspace });
        }
        if !found.notes.is_empty() {
            self.client.send(ClientMsg::NotesImport { notes: found.notes });
        }
    }

    /// Brings the Electron app's settings over again, from Settings.
    pub(crate) fn import_electron(&mut self, cx: &mut Context<Self>) {
        let Some(found) = crate::import::find() else {
            self.toast(crate::i18n::tr("The Electron app has no settings on this computer"), Tone::Error, cx);
            return;
        };
        let (folders, workspaces, notes) = (found.prefs["addedProjects"].as_array().map_or(0, Vec::len), found.workspaces.len(), found.notes.len());
        let theirs = found.prefs.clone();
        prefs::update(cx, move |p| {
            crate::import::apply(p, &theirs);
            p.imported_electron = true;
        });
        for project in prefs(cx).projects.clone() {
            if !self.projects.iter().any(|p| p.path == project.path) {
                self.add_project(project.path, cx);
            }
        }
        self.send_imported(found);
        let summary = crate::i18n::tf(
            "Brought over your settings, {folders} folders, {workspaces} workspaces and {notes} notes",
            &[("folders", &folders.to_string()), ("workspaces", &workspaces.to_string()), ("notes", &notes.to_string())],
        );
        self.toast(summary, Tone::Success, cx);
    }

    /// Follows a session dragged over a sidebar row; `rel` is where the pointer is on it, or None once it left.
    pub(crate) fn row_drag_move(&mut self, source: &str, target: &str, rel: Option<f32>, cx: &mut Context<Self>) {
        let next = match rel {
            Some(rel) => {
                let join = prefs(cx).drop_to_split;
                let row = |id: &str| self.sessions.iter().find(|s| s.info.id == id).map(|s| (s.info.project.as_path(), s.info.pinned));
                crate::row_drop::plan(&self.views, source, target, rel, join, &row).map(|drop| (source.to_string(), target.to_string(), drop))
            }
            None if self.row_drop.as_ref().is_some_and(|(_, row, _)| row == target) => None,
            None => return,
        };
        if self.row_drop != next {
            self.row_drop = next;
            cx.notify();
        }
    }

    /// Drops a dragged session on a sidebar row, as row_drag_move last planned it.
    pub(crate) fn drop_on_row(&mut self, source: &str, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::row_drop::RowDrop;
        let plan = self.row_drop.take().filter(|(from, row, _)| from == source && row == target).map(|(_, _, drop)| drop);
        cx.notify();
        let Some(plan) = plan else { return };
        let position = |views: &[Layout], id: &str| views.iter().position(|v| v.contains(id));
        match plan {
            RowDrop::Join => {
                self.drop_on_pane(source, target, Zone::Right, window, cx);
                self.land(source, cx);
            }
            RowDrop::Leave { after, beside } => {
                let Some(index) = position(&self.views, source) else { return };
                if let Some(rest) = self.views.remove(index).remove(source) {
                    self.views.insert(index, rest);
                }
                let at = match position(&self.views, target) {
                    Some(to) if beside => to + after as usize,
                    _ => index + 1,
                };
                self.views.insert(at.min(self.views.len()), Layout::Leaf(source.to_string()));
                self.save_views();
                self.land(source, cx);
            }
            RowDrop::Move { after } => {
                let Some(from) = position(&self.views, source) else { return };
                let moving = self.views.remove(from);
                let at = position(&self.views, target).map_or(self.views.len(), |to| to + after as usize);
                self.views.insert(at, moving);
                self.save_views();
            }
        }
    }

    /// A session dropped on the sidebar outside any row leaves its view, back on its own in its folder.
    pub(crate) fn drop_on_list(&mut self, source: &str, cx: &mut Context<Self>) {
        self.row_drop = None;
        if self.views.iter().any(|v| v.is_split() && v.contains(source)) {
            self.detach_session(source, cx);
            self.land(source, cx);
        }
        cx.notify();
    }

    /// Marks a session as just moved, so its row slides in, and forgets it once that is over.
    fn land(&mut self, id: &str, cx: &mut Context<Self>) {
        self.land_seq += 1;
        let seq = self.land_seq;
        self.landed = Some((id.to_string(), seq));
        self.land_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
            let _ = this.update(cx, |ws, cx| {
                if ws.landed.as_ref().is_some_and(|(_, s)| *s == seq) {
                    ws.landed = None;
                    cx.notify();
                }
            });
        }));
    }

    /// Drops a session on a pane: beside it on one side, or in its place in the middle.
    pub(crate) fn drop_on_pane(&mut self, source: &str, target: &str, zone: Zone, window: &mut Window, cx: &mut Context<Self>) {
        if source == target || zone == Zone::Center {
            self.activate(source, window, cx);
            return;
        }
        let views = std::mem::take(&mut self.views);
        self.views = views.into_iter().filter_map(|v| v.remove(source)).collect();
        let (row, before) = match zone {
            Zone::Left => (true, true),
            Zone::Right => (true, false),
            Zone::Top => (false, true),
            _ => (false, false),
        };
        match self.views.iter_mut().find(|v| v.contains(target)) {
            Some(view) => {
                view.place(target, source, row, before);
            }
            None => self.views.push(Layout::Leaf(source.to_string())),
        }
        self.save_views();
        self.activate(source, window, cx);
    }

    pub(crate) fn ordered_ids(&self) -> Vec<String> {
        self.projects
            .iter()
            .filter(|p| !p.collapsed)
            .flat_map(|p| self.project_views(&p.path).into_iter().flat_map(|(_, v)| v.leaves()).collect::<Vec<_>>())
            .collect()
    }

    pub(crate) fn active_view_index(&self) -> Option<usize> {
        let id = self.active.as_deref()?;
        self.views.iter().position(|v| v.contains(id))
    }

    pub(crate) fn save_views(&self) {
        if let Ok(json) = serde_json::to_vec(&self.views) {
            let _ = std::fs::create_dir_all(store::data_dir());
            let _ = std::fs::write(views_file(), json);
        }
    }

    pub(crate) fn split_active(&mut self, row: bool, cx: &mut Context<Self>) {
        let Some(target) = self.active.clone() else { return };
        let project = self.active_project().unwrap_or_else(store::home_dir);
        let req = self.next_req;
        self.pending_split.insert(req, (target, row));
        self.open_session(&project, SHELL, cx);
    }

    fn detach_active(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active.clone() {
            self.detach_session(&id, cx);
        }
    }

    /// Moves to the next or previous view, in sidebar order.
    fn cycle_view(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<usize> = self
            .projects
            .iter()
            .filter(|p| !p.collapsed)
            .flat_map(|p| self.project_views(&p.path).into_iter().map(|(i, _)| i).collect::<Vec<_>>())
            .collect();
        if order.is_empty() {
            return;
        }
        let here = self.active_view_index().and_then(|v| order.iter().position(|&i| i == v)).unwrap_or(0) as isize;
        let next = order[(here + step).rem_euclid(order.len() as isize) as usize];
        if let Some(first) = self.views.get(next).and_then(|v| v.leaves().into_iter().next()) {
            self.activate(&first, window, cx);
        }
    }

    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ordered_ids();
        if ids.is_empty() {
            return;
        }
        let current = self.active.as_ref().and_then(|id| ids.iter().position(|i| i == id)).unwrap_or(0) as isize;
        let next = (current + step).rem_euclid(ids.len() as isize) as usize;
        self.activate(&ids[next].clone(), window, cx);
    }

    fn next_attention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ordered_ids();
        let start = self.active.as_ref().and_then(|id| ids.iter().position(|i| i == id)).map_or(0, |i| i + 1);
        let wants = |id: &String| {
            self.sessions.iter().find(|s| &s.info.id == id).is_some_and(|s| s.info.status == Status::NeedsYou || s.info.unread)
        };
        let found = ids.iter().cycle().skip(start).take(ids.len()).find(|id| wants(id)).cloned();
        if let Some(id) = found {
            self.activate(&id, window, cx);
        }
    }

    pub(crate) fn pick_folder(&mut self, open_shell: bool, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let paths = match paths.await {
                Ok(Ok(Some(paths))) => paths,
                // Linux needs the desktop's file chooser portal; say so instead of doing nothing.
                Ok(Err(err)) => {
                    let _ = this.update(cx, |ws, cx| ws.toast(tf("Could not open the folder picker: {error}", &[("error", &err.to_string())]), Tone::Error, cx));
                    return;
                }
                _ => return,
            };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |ws, cx| {
                ws.add_project(path.clone(), cx);
                if open_shell {
                    ws.pending_open = Some((path, SHELL));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn toggle_project(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(p) = self.projects.iter_mut().find(|p| p.path == path) {
            p.collapsed = !p.collapsed;
        }
        self.persist_projects(cx);
        cx.notify();
    }

    pub(crate) fn open_menu(&mut self, items: Vec<MenuItem>, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu_at(items, position, gpui::Anchor::TopLeft, window, cx);
    }

    /// Opens a menu with the given corner at `position`: TopRight hangs it below a button, flush with its right edge.
    pub(crate) fn open_menu_at(&mut self, items: Vec<MenuItem>, position: Point<Pixels>, corner: gpui::Anchor, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.menu = Some(Menu::new(items, position, corner, focus));
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.refocus = true;
            cx.notify();
        }
    }

    pub(crate) fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter().find(|s| s.info.id == id) else { return };
        let current = session_title(&session.info);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Session name"), cx);
            input.set_text(current, cx);
            input
        });
        input.update(cx, |input, cx| input.watch_blur(window, cx));
        let session_id = id.to_string();
        let sub = cx.subscribe_in(&input, window, move |ws, input, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => {
                let name = input.read(cx).text().trim().to_string();
                ws.client.send(ClientMsg::Rename { id: session_id.clone(), name: (!name.is_empty()).then_some(name) });
                ws.rename = None;
                ws.focus_active(window, cx);
                cx.notify();
            }
            InputEvent::Cancel | InputEvent::Blur => {
                if ws.rename.as_ref().is_some_and(|(r, _)| r == &session_id) {
                    ws.rename = None;
                    if matches!(event, InputEvent::Cancel) {
                        ws.focus_active(window, cx);
                    }
                    cx.notify();
                }
            }
            InputEvent::Changed | InputEvent::SubmitAlt => {}
        });
        self._subscriptions.push(sub);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.rename = Some((id.to_string(), input));
        cx.notify();
    }

    pub(crate) fn session_menu(&self, id: &str) -> Vec<MenuItem> {
        let Some(session) = self.sessions.iter().find(|s| s.info.id == id) else { return Vec::new() };
        let info = session.info.clone();
        let grouped = self.views.iter().any(|v| v.contains(id) && v.is_split());
        let beside = self.active.as_deref().is_some_and(|front| front != id && !self.views.iter().any(|v| v.contains(front) && v.contains(id)));
        let resumes = can_resume(&info);
        let own = |f: fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>)| {
            let id = id.to_string();
            move |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| f(ws, &id, window, cx)
        };
        let mut items = vec![
            MenuItem::new(tr("Rename"), own(|ws, id, window, cx| ws.start_rename(id, window, cx))),
            MenuItem::new(tr(if info.pinned { "Unpin" } else { "Pin" }), own(|ws, id, _, _| ws.toggle_pin(id))),
            MenuItem::new(tr("Open to the right of the current pane"), own(|ws, id, window, cx| ws.open_beside(id, true, window, cx))).enabled(beside).divider(),
            MenuItem::new(tr("Open below the current pane"), own(|ws, id, window, cx| ws.open_beside(id, false, window, cx))).enabled(beside),
            MenuItem::new(tr("Move to its own view"), own(|ws, id, _, cx| ws.detach_session(id, cx))).enabled(grouped),
        ];
        if info.paused && !info.alive {
            items.push(MenuItem::new(tr("Resume"), own(|ws, id, _, _| ws.restart_session(id))));
        } else {
            items.push(MenuItem::new(tr("Pause"), own(|ws, id, _, _| ws.pause_session(id))).enabled(can_suspend(&info)));
            items.push(MenuItem::new(tr(if resumes { "Restart and resume conversation" } else { "Restart" }), own(|ws, id, _, _| ws.restart_session(id))));
        }
        items.push(MenuItem::new(tr("Kill process"), own(|ws, id, _, _| ws.kill_process(id))).enabled(info.alive));
        items.push(MenuItem::new(tr("Archive"), own(|ws, id, _, _| ws.client.send(ClientMsg::Archive { id: id.to_string() }))));
        let (folder, path) = (info.project.clone(), info.project.display().to_string());
        items.push(MenuItem::new(tr("Open folder"), move |_, _, cx| cx.open_with_system(&folder)).divider());
        items.push(MenuItem::new(tr("Copy path"), move |ws, _, cx| ws.copy_text(&path, tr("Path copied"), cx)));
        let conversation = info.agent_session.clone().unwrap_or_default();
        items.push(
            MenuItem::new(tr("Copy Claude session id"), move |ws, _, cx| ws.copy_text(&conversation, tr("Session id copied"), cx))
                .enabled(info.agent_session.is_some()),
        );
        items.push(MenuItem::new(tr("Close"), own(|ws, id, _, _| ws.close_session(id))).divider());
        items
    }

    /// The "…" menu of a pane's header.
    pub(crate) fn pane_menu(&self, id: &str) -> Vec<MenuItem> {
        let Some(session) = self.sessions.iter().find(|s| s.info.id == id) else { return Vec::new() };
        let info = session.info.clone();
        let split = self.views.iter().any(|v| v.contains(id) && v.is_split());
        let own = |f: fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>)| {
            let id = id.to_string();
            move |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| f(ws, &id, window, cx)
        };
        let (folder, path) = (info.project.clone(), info.project.display().to_string());
        let conversation = info.agent_session.clone().unwrap_or_default();
        vec![
            MenuItem::new(tr("Rename"), own(|ws, id, window, cx| ws.start_rename(id, window, cx))),
            MenuItem::new(tr(if info.pinned { "Unpin" } else { "Pin" }), own(|ws, id, _, _| ws.toggle_pin(id))),
            MenuItem::new(tr("Changes in this folder"), own(|ws, id, _, cx| ws.toggle_changes(id, cx))),
            MenuItem::new(tr("Split right"), own(|ws, id, _, cx| ws.split_session(id, true, cx))).divider(),
            MenuItem::new(tr("Split down"), own(|ws, id, _, cx| ws.split_session(id, false, cx))),
            MenuItem::new(tr("Move to its own view"), own(|ws, id, _, cx| ws.detach_session(id, cx))).enabled(split),
            MenuItem::new(tr("Keep only this pane"), own(|ws, id, _, cx| ws.keep_only(id, cx))).enabled(split),
            MenuItem::new(tr("Redraw screen"), own(|ws, id, _, cx| ws.redraw(id, cx))).divider(),
            MenuItem::new(tr(if can_resume(&info) { "Restart and resume conversation" } else { "Restart" }), own(|ws, id, _, _| ws.restart_session(id))),
            MenuItem::new(tr("Kill process"), own(|ws, id, _, _| ws.kill_process(id))).enabled(info.alive),
            MenuItem::new(tr("Archive"), own(|ws, id, _, _| ws.client.send(ClientMsg::Archive { id: id.to_string() }))),
            MenuItem::new(tr("Open folder"), move |_, _, cx| cx.open_with_system(&folder)).divider(),
            MenuItem::new(tr("Copy path"), move |ws, _, cx| ws.copy_text(&path, tr("Path copied"), cx)),
            MenuItem::new(tr("Copy Claude session id"), move |ws, _, cx| ws.copy_text(&conversation, tr("Session id copied"), cx))
                .enabled(info.agent_session.is_some()),
            MenuItem::new(tr("Close session"), own(|ws, id, _, _| ws.close_session(id))).divider(),
        ]
    }

    fn agent_items(&self, path: &Path) -> Vec<MenuItem> {
        self.launchers
            .iter()
            .filter(|l| l.id != SHELL)
            .map(|l| {
                let (path, id) = (path.to_path_buf(), l.id.clone());
                MenuItem::new(tr(&l.name), move |ws, _, cx| ws.open_session(&path, &id, cx))
            })
            .collect()
    }

    pub(crate) fn project_menu(&self, path: &Path) -> Vec<MenuItem> {
        let (shell, resume, folder, copy, hide) = (path.to_path_buf(), path.to_path_buf(), path.to_path_buf(), path.display().to_string(), path.to_path_buf());
        vec![
            MenuItem::new(tr("New shell"), move |ws, _, cx| ws.open_session(&shell, SHELL, cx)),
            MenuItem::submenu(tr("New agent session"), self.agent_items(path)),
            MenuItem::new(tr("Resume a Claude Code conversation…"), move |ws, window, cx| ws.open_resume(resume.clone(), window, cx))
                .enabled(!self.past_conversations(path).is_empty()),
            MenuItem::new(tr("Open folder"), move |_, _, cx| cx.open_with_system(&folder)).divider(),
            MenuItem::new(tr("Copy path"), move |ws, _, cx| ws.copy_text(&copy, tr("Path copied"), cx)),
            MenuItem::new(tr("Collapse all projects"), |ws, _, cx| ws.collapse_all(cx)).divider(),
            MenuItem::new(tr("Remove from sidebar"), move |ws, _, cx| ws.hide_project(&hide, cx)),
        ]
    }

    /// The menu of a folder's + button.
    pub(crate) fn new_session_menu(&self, path: &Path) -> Vec<MenuItem> {
        let shell = path.to_path_buf();
        let mut items = vec![MenuItem::new(tr("New shell"), move |ws, _, cx| ws.open_session(&shell, SHELL, cx))];
        let mut agents = self.agent_items(path);
        if let Some(first) = agents.first_mut() {
            first.divider = true;
        }
        items.extend(agents);
        if !self.past_conversations(path).is_empty() {
            let resume = path.to_path_buf();
            items.push(MenuItem::new(tr("Resume a Claude Code conversation…"), move |ws, window, cx| ws.open_resume(resume.clone(), window, cx)).divider());
        }
        if self.active.is_some() {
            items.push(MenuItem::new(tr("Split right with a new shell"), |ws, _, cx| ws.split_active(true, cx)).divider());
            items.push(MenuItem::new(tr("Split down with a new shell"), |ws, _, cx| ws.split_active(false, cx)));
        }
        items
    }

    /// Right-click on the empty part of the sidebar.
    pub(crate) fn sidebar_menu(&self) -> Vec<MenuItem> {
        let Some(folder) = self.active_project().filter(|p| self.projects.iter().any(|x| &x.path == p)).or_else(|| self.projects.first().map(|p| p.path.clone()))
        else {
            return vec![MenuItem::new(tr("Add folder…"), |ws, _, cx| ws.pick_folder(true, cx))];
        };
        let place = if self.projects.len() > 1 { format!(" {}", crate::i18n::tf("in {folder}", &[("folder", &project_name(&folder))])) } else { String::new() };
        let shell = folder.clone();
        vec![
            MenuItem::new(format!("{}{place}", tr("New shell")), move |ws, _, cx| ws.open_session(&shell, SHELL, cx)),
            MenuItem::submenu(format!("{}{place}", tr("New agent session")), self.agent_items(&folder)),
            MenuItem::new(tr("Add folder…"), |ws, _, cx| ws.pick_folder(true, cx)).divider(),
        ]
    }

    pub(crate) fn copy_text(&mut self, text: &str, what: SharedString, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
        self.toast(what, Tone::Success, cx);
    }

    fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let t = theme(cx);
        let rows = self.toasts.iter().map(|(id, text, tone)| {
            let id = *id;
            div()
                .id(("toast", id as usize))
                .max_w(px(360.))
                .py(px(3.875))
                .pl(px(8.75))
                .pr(px(10.375))
                .flex()
                .items_center()
                .gap(px(8.125))
                .rounded_full()
                .bg(t.elevated)
                .border_1()
                .border_color(t.border_strong)
                .shadow(t.pop())
                .text_size(px(12.5))
                .text_color(t.text)
                .cursor_pointer()
                .on_click(cx.listener(move |ws, _, _, cx| {
                    ws.toasts.retain(|x| x.0 != id);
                    cx.notify();
                }))
                .child(div().size(px(7.)).flex_none().rounded_full().bg(if *tone == Tone::Error { t.danger } else { t.success }))
                .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.clone()))
        });
        Some(div().absolute().bottom(px(13.)).right(px(13.)).flex().flex_col().items_end().gap(px(6.5)).children(rows).into_any_element())
    }

    pub(crate) fn toast(&mut self, text: SharedString, tone: Tone, cx: &mut Context<Self>) {
        let id = self.toast_seq;
        self.toast_seq += 1;
        self.toasts.push((id, text, tone));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.toasts.retain(|t| t.0 != id);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_pin(&mut self, id: &str) {
        let pinned = self.sessions.iter().find(|s| s.info.id == id).is_some_and(|s| s.info.pinned);
        self.client.send(ClientMsg::Pin { id: id.to_string(), pinned: !pinned });
    }

    pub(crate) fn open_beside(&mut self, id: &str, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.active.clone() {
            self.drop_on_pane(id, &target, if right { Zone::Right } else { Zone::Bottom }, window, cx);
        }
    }

    pub(crate) fn detach_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.views.iter().position(|v| v.contains(id)) else { return };
        if !self.views[index].is_split() {
            return;
        }
        let view = self.views.remove(index);
        if let Some(rest) = view.remove(id) {
            self.views.insert(index, rest);
        }
        self.views.insert(index + 1, Layout::Leaf(id.to_string()));
        self.save_views();
        cx.notify();
    }

    pub(crate) fn cluster_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.cluster_linger = None;
            if !self.cluster_open {
                self.cluster_open = true;
                cx.notify();
            }
            return;
        }
        self.cluster_linger = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(320)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.cluster_open = false;
                cx.notify();
            });
        }));
    }

    /// Plays Topito's "lost" loop while the pane is empty, and stops when it is not.
    pub(crate) fn tick_empty(&mut self, cx: &mut Context<Self>) {
        let empty = self.synced && self.active_view_index().is_none();
        if !empty {
            self.empty_task = None;
            return;
        }
        if self.empty_task.is_some() {
            return;
        }
        self.empty_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |ws, cx| {
                        let clip = crate::topito::clip("lost");
                        let ms = clip.frames[ws.empty_step % clip.frames.len()].1;
                        ws.empty_step += 1;
                        if ws.empty_step >= clip.frames.len() {
                            ws.empty_step = clip.intro as usize;
                        }
                        cx.notify();
                        ms
                    })
                    .ok();
                let Some(wait) = wait else { return };
                cx.background_executor().timer(std::time::Duration::from_millis(wait as u64)).await;
            }
        }));
    }

    /// Opens what a step:// link names, bringing the window forward.
    pub(crate) fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = crate::links::workspace_key(url) else { return };
        cx.activate(true);
        window.activate_window();
        let wanted = key.to_lowercase();
        let found = self
            .workspaces
            .iter()
            .find(|w| w.id == key || crate::settings::workspace_slug(&w.name) == wanted || w.name.to_lowercase() == wanted)
            .cloned();
        match found {
            Some(def) => self.open_workspace(&def, cx),
            None if self.workspaces.is_empty() => self.pending_link = Some(url.to_string()),
            None => self.toast(crate::i18n::tf("No workspace is called {name}", &[("name", &key)]), Tone::Error, cx),
        }
    }

    /// Shows a folder: its first session, or the folder itself when it has none.
    pub(crate) fn focus_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.projects.iter_mut().find(|p| p.path == path) {
            project.collapsed = false;
        }
        match self.project_views(path).first().and_then(|(_, v)| v.leaves().into_iter().next()) {
            Some(id) => self.activate(&id, window, cx),
            None => cx.notify(),
        }
    }

    /// Marks the preview as driven by its session's agent for a few seconds.
    fn preview_used(&mut self, session: &str, cx: &mut Context<Self>) {
        if self.preview.as_ref().is_none_or(|p| p.session != session) {
            return;
        }
        let preset = self.sessions.iter().find(|s| s.info.id == session).map(|s| shown_preset(&s.info).to_string()).unwrap_or_default();
        self.preview_using = Some(preset);
        cx.notify();
        self.preview_using_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(8)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.preview_using = None;
                cx.notify();
            });
        }));
    }

    /// Breaks a view apart: each of its sessions on its own.
    pub(crate) fn ungroup(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.views.iter().position(|v| v.contains(id)) else { return };
        let leaves = self.views.remove(index).leaves();
        for (n, leaf) in leaves.into_iter().enumerate() {
            self.views.insert(index + n, Layout::Leaf(leaf));
        }
        self.save_views();
        cx.notify();
    }

    /// Leaves this pane alone in its view; the others each get a view of their own.
    pub(crate) fn keep_only(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.views.iter().position(|v| v.contains(id)) else { return };
        let others: Vec<String> = self.views[index].leaves().into_iter().filter(|l| l != id).collect();
        self.views[index] = Layout::Leaf(id.to_string());
        for (n, other) in others.into_iter().enumerate() {
            self.views.insert(index + 1 + n, Layout::Leaf(other));
        }
        self.save_views();
        cx.notify();
    }

    pub(crate) fn split_session(&mut self, id: &str, row: bool, cx: &mut Context<Self>) {
        let project = self.project_of(id).map(Path::to_path_buf).unwrap_or_else(store::home_dir);
        let req = self.next_req;
        self.pending_split.insert(req, (id.to_string(), row));
        self.open_session(&project, SHELL, cx);
    }

    pub(crate) fn redraw(&mut self, id: &str, cx: &mut Context<Self>) {
        self.client.send(ClientMsg::Attach { id: id.to_string() });
        cx.notify();
    }

    pub(crate) fn toggle_changes(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.changes.as_ref().is_some_and(|c| c.session == id) {
            self.changes = None;
            cx.notify();
        } else {
            self.open_changes(id, cx);
        }
    }

    pub(crate) fn collapse_all(&mut self, cx: &mut Context<Self>) {
        for project in &mut self.projects {
            project.collapsed = true;
        }
        self.persist_projects(cx);
        cx.notify();
    }

    pub(crate) fn restart_session(&mut self, id: &str) {
        self.client.send(ClientMsg::Restart { id: id.to_string() });
    }

    pub(crate) fn pause_session(&mut self, id: &str) {
        self.client.send(ClientMsg::Pause { id: id.to_string() });
    }

    pub(crate) fn kill_process(&mut self, id: &str) {
        self.client.send(ClientMsg::Kill { id: id.to_string() });
    }

    pub(crate) fn close_session(&mut self, id: &str) {
        self.client.send(ClientMsg::Close { id: id.to_string() });
    }

    pub(crate) fn open_overlay(&mut self, overlay: Overlay, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.overlay = overlay;
        match overlay {
            Overlay::Palette => {
                let input = cx.new(|cx| TextInput::new(tr("Jump to a session, folder or action…"), cx));
                let sub = cx.subscribe_in(&input, window, |ws, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => {
                        ws.palette_index = 0;
                        cx.notify();
                    }
                    InputEvent::Submit => ws.run_palette(window, cx),
                    InputEvent::Cancel => ws.close_overlay(window, cx),
                    InputEvent::Blur | InputEvent::SubmitAlt => {}
                });
                self._subscriptions.push(sub);
                input.update(cx, |input, cx| input.focus(window, cx));
                self.palette_input = Some(input);
                self.palette_index = 0;
                self.palette_resume = None;
                self.palette_prompts = None;
                self.refresh_history(cx);
            }
            Overlay::Notes => {
                self.focus.focus(window, cx);
            }
            Overlay::None => {}
        }
        cx.notify();
    }

    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = Overlay::None;
        self.palette_resume = None;
        self.palette_prompts = None;
        self.palette_input = None;
        self.note_draft = None;
        self.note_edit = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(crate) fn start_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new(tr("Write it down…"), cx));
        let sub = cx.subscribe_in(&input, window, |ws, input, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => {
                let text = input.read(cx).text().trim().to_string();
                if !text.is_empty() {
                    ws.client.send(ClientMsg::NoteAdd { text });
                }
                ws.note_draft = None;
                ws.focus.focus(window, cx);
                cx.notify();
            }
            InputEvent::Cancel => {
                ws.note_draft = None;
                ws.focus.focus(window, cx);
                cx.notify();
            }
            _ => {}
        });
        self._subscriptions.push(sub);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.note_draft = Some(input);
        cx.notify();
    }

    pub(crate) fn edit_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.notes.iter().find(|n| n.id == id) else { return };
        let text = note.text.clone();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(text, cx);
            input
        });
        input.update(cx, |input, cx| input.watch_blur(window, cx));
        let note_id = id.to_string();
        let sub = cx.subscribe_in(&input, window, move |ws, input, event: &InputEvent, window, cx| match event {
            InputEvent::Submit | InputEvent::Blur => {
                if ws.note_edit.as_ref().is_some_and(|(n, _)| n == &note_id) {
                    let text = input.read(cx).text().trim().to_string();
                    if !text.is_empty() {
                        ws.client.send(ClientMsg::NoteUpdate { id: note_id.clone(), text: Some(text), done: None });
                    }
                    ws.note_edit = None;
                    if matches!(event, InputEvent::Submit) {
                        ws.focus.focus(window, cx);
                    }
                    cx.notify();
                }
            }
            InputEvent::Cancel => {
                ws.note_edit = None;
                ws.focus.focus(window, cx);
                cx.notify();
            }
            InputEvent::Changed | InputEvent::SubmitAlt => {}
        });
        self._subscriptions.push(sub);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.note_edit = Some((id.to_string(), input));
        cx.notify();
    }

    pub(crate) fn keep(&mut self, subscription: Subscription) {
        self._subscriptions.push(subscription);
    }

    pub(crate) fn active_view(&self) -> Option<Entity<TerminalView>> {
        self.active.as_deref().and_then(|id| self.view_of(id))
    }

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.search_input.clone() {
            input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        let input = cx.new(|cx| TextInput::new(tr("Find"), cx));
        let sub = cx.subscribe_in(&input, window, |ws, input, event: &InputEvent, window, cx| {
            let Some(view) = ws.active_view() else { return };
            match event {
                InputEvent::Changed => {
                    let query = input.read(cx).text().to_string();
                    ws.search_miss = !view.update(cx, |view, cx| view.search(&query, cx));
                    cx.notify();
                }
                InputEvent::Submit => {
                    ws.search_miss = !view.update(cx, |view, cx| view.search_step(false, cx));
                    cx.notify();
                }
                InputEvent::SubmitAlt => {
                    ws.search_miss = !view.update(cx, |view, cx| view.search_step(true, cx));
                    cx.notify();
                }
                InputEvent::Cancel => ws.close_search(window, cx),
                InputEvent::Blur => {}
            }
        });
        self._subscriptions.push(sub);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.search_input = Some(input);
        self.search_miss = false;
        cx.notify();
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input = None;
        self.search_miss = false;
        if let Some(view) = self.active_view() {
            view.update(cx, |view, cx| view.clear_search(cx));
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(crate) fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.active_view() {
            self.search_miss = !view.update(cx, |view, cx| view.search_step(forward, cx));
            cx.notify();
        }
    }

    /// Where a test drag starts and ends: "1:0:0.5" goes from the second row to the middle of the first.
    #[cfg(feature = "shots")]
    pub fn drag_points(&self, spec: &str) -> Option<(gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>)> {
        let parts: Vec<&str> = spec.split(':').collect();
        let ids = self.ordered_ids();
        let from = ids.get(parts.first()?.parse::<usize>().ok()?)?;
        let to = ids.get(parts.get(1)?.parse::<usize>().ok()?)?;
        let rel: f32 = parts.get(2).and_then(|r| r.parse().ok()).unwrap_or(0.5);
        let spots = self.spots.borrow();
        let (a, b) = (spots.get(&format!("row:{from}"))?, spots.get(&format!("row:{to}"))?);
        Some((a.center(), gpui::point(b.center().x, b.top() + b.size.height * rel)))
    }

    /// Development screenshots drive the app by name, since a hidden window gets no key events.
    #[cfg(feature = "shots")]
    pub fn run_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match name {
            "settings" => self.settings_open = true,
            _ if name.starts_with("settings-") && crate::settings::SettingsPage::named(&name[9..]).is_some() => {
                self.settings_open = true;
                self.settings_page = crate::settings::SettingsPage::named(&name[9..]).unwrap_or(crate::settings::SettingsPage::Appearance);
            }
            "prompts" => self.open_prompts(window, cx),
            "whats-new" => self.show_whats_new(true, cx),
            "fly-note" => {
                let session = self.active.clone();
                let note = stepbro_proto::Note {
                    id: "test".into(),
                    text: "Revisar el login mañana antes de la demo".into(),
                    done: false,
                    created_ms: 0,
                    preset: Some("claude".into()),
                    title: None,
                    session,
                };
                self.notes.push(note.clone());
                self.fly_note(&note, window, cx);
            }
            "settings-shortcuts" => {
                self.settings_open = true;
                self.settings_page = crate::settings::SettingsPage::Shortcuts;
                self.record_shortcut("palette", cx);
            }
            "strip" => self.strip_open = self.active_project(),
            // The bar starts to tuck away after a peek, and the setting to keep it open lands meanwhile.
            "bar-race" => {
                prefs::update(cx, |p| p.bar_hides = true);
                self.open_bar(window, cx);
                self.bar_pointer(false, window, cx);
                self.close_bar(window, cx);
                prefs::update(cx, |p| p.bar_hides = false);
            }
            "bar" => self.open_bar(window, cx),
            "close" => {
                if let Some(id) = self.active.clone() {
                    self.close_session(&id);
                }
            }
            "cluster" => self.cluster_hover(true, cx),
            "ws-edit" => {
                self.settings_open = true;
                self.settings_page = crate::settings::SettingsPage::Workspaces;
                self.editing_workspace = self.workspaces.first().map(|w| w.id.clone());
            }
            "type-exit" => {
                if let Some(view) = self.active.clone().and_then(|id| self.view_of(&id)) {
                    view.update(cx, |view, cx| view.type_input(b"exit\r".to_vec(), cx));
                }
            }
            "menu-session" | "menu-pane" | "menu-project" => {
                let Some(id) = self.active.clone() else { return };
                match name {
                    "menu-session" => {
                        let items = self.session_menu(&id);
                        self.open_menu(items, gpui::point(px(150.), px(200.)), window, cx);
                    }
                    "menu-pane" => {
                        let items = self.pane_menu(&id);
                        self.open_menu_at(items, gpui::point(px(1180.), px(56.)), gpui::Anchor::TopRight, window, cx);
                    }
                    _ => {
                        let Some(project) = self.active_project() else { return };
                        let items = self.project_menu(&project);
                        self.open_menu(items, gpui::point(px(150.), px(110.)), window, cx);
                        if let Some(menu) = self.menu.as_mut() {
                            menu.cursor = Some(1);
                            menu.open_sub = Some(1);
                        }
                    }
                }
            }
            "newshell" => {
                if let Some(project) = self.active_project() {
                    self.open_session(&project, SHELL, cx);
                }
            }
            "drop-left" | "drop-top" | "reorder" => {
                let ids = self.ordered_ids();
                if let [first, .., last] = ids.as_slice() {
                    let (first, last) = (first.clone(), last.clone());
                    match name {
                        "reorder" => {
                            self.row_drag_move(&last, &first, Some(0.1), cx);
                            self.drop_on_row(&last, &first, window, cx);
                        }
                        "drop-left" => self.drop_on_pane(&last, &first, Zone::Left, window, cx),
                        _ => self.drop_on_pane(&last, &first, Zone::Top, window, cx),
                    }
                }
            }
            "resume" => {
                if let Some(project) = self.active_project() {
                    self.open_resume(project, window, cx);
                }
            }
            "unarchive" => {
                if let Some(id) = self.archived.first().map(|a| a.info.id.clone()) {
                    self.restore_archived(&id, cx);
                }
            }
            "archive" => {
                if let Some(id) = self.active.clone() {
                    self.client.send(ClientMsg::Archive { id });
                }
            }
            "preview" => {
                if let Some(id) = self.active.clone() {
                    let url = std::env::var("STEPBRO_SHOT_URL").unwrap_or_else(|_| ":3000".into());
                    self.open_preview(&id, &url, window, cx);
                }
            }
            "phone" => {
                self.settings_open = true;
                self.settings_page = SettingsPage::Phone;
            }
            "notes" => self.open_overlay(Overlay::Notes, window, cx),
            "palette" => self.open_overlay(Overlay::Palette, window, cx),
            "find" => self.open_search(window, cx),
            "split" => self.split_active(true, cx),
            "splitdown" => self.split_active(false, cx),
            "changes" => {
                if let Some(id) = self.active.clone() {
                    self.open_changes(&id, cx);
                }
            }
            "rename" => {
                if let Some(id) = self.active.clone() {
                    self.start_rename(&id, window, cx);
                }
            }
            "restart" => {
                if let Some(id) = self.active.clone() {
                    self.client.send(ClientMsg::Restart { id });
                }
            }
            // Sidebar drops by position in the sidebar: join:1:0 drops the second session on the middle
            // of the first, move:2:0:after on its bottom edge, leave:1 on the empty list.
            _ if name.starts_with("open:") => {
                let dir = PathBuf::from(&name[5..]);
                self.add_project(dir.clone(), cx);
                self.open_session(&dir, SHELL, cx);
            }
            _ if name.starts_with("join:") || name.starts_with("move:") || name.starts_with("leave:") => {
                let parts: Vec<&str> = name.split(':').collect();
                let ids = self.ordered_ids();
                let at = |i: usize| parts.get(i).and_then(|n| n.parse::<usize>().ok()).and_then(|n| ids.get(n).cloned());
                match (parts[0], at(1), at(2)) {
                    ("join", Some(from), Some(to)) => {
                        self.row_drag_move(&from, &to, Some(0.5), cx);
                        self.drop_on_row(&from, &to, window, cx);
                    }
                    ("move", Some(from), Some(to)) => {
                        self.row_drag_move(&from, &to, Some(if parts.get(3) == Some(&"after") { 0.9 } else { 0.1 }), cx);
                        self.drop_on_row(&from, &to, window, cx);
                    }
                    ("leave", Some(from), _) => self.drop_on_list(&from, cx),
                    _ => {}
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// With the sidebar folded away, the pointer at the left edge brings it out over the terminal.
    fn watch_edge(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let prefs = prefs(cx);
        if prefs.sidebar_open || !prefs.edge_peek || self.settings_open {
            return;
        }
        let width = px(prefs.sidebar_width.clamp(180., 420.) + FRAME);
        let at_edge = position.x <= px(10.) && position.y >= px(44.);
        let over = self.peek && position.x <= width + px(12.);
        if at_edge && !self.peek && self.peek_task.is_none() {
            self.peek_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let _ = this.update(cx, |ws, cx| {
                    ws.peek = true;
                    ws.peek_task = None;
                    cx.notify();
                });
            }));
        } else if !at_edge && !self.peek {
            self.peek_task = None;
        } else if self.peek && over {
            self.peek_task = None;
        } else if self.peek && !over && self.peek_task.is_none() && self.menu.is_none() {
            self.peek_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(320)).await;
                let _ = this.update(cx, |ws, cx| {
                    ws.peek = false;
                    ws.peek_task = None;
                    cx.notify();
                });
            }));
        }
    }

    fn on_new_shell(&mut self, _: &NewShell, _window: &mut Window, cx: &mut Context<Self>) {
        let project = self.active_project().unwrap_or_else(store::home_dir);
        if !self.projects.iter().any(|p| p.path == project) {
            self.add_project(project.clone(), cx);
        }
        self.open_session(&project, SHELL, cx);
    }

    fn on_new_session(&mut self, _: &NewSession, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.active_project().unwrap_or_else(store::home_dir);
        let items = self.new_session_menu(&project);
        let center = window.viewport_size();
        self.open_menu(items, gpui::point(center.width / 2. - px(100.), px(120.)), window, cx);
    }

    fn on_close(&mut self, _: &CloseSession, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(id) = self.active.clone() {
            self.close_session(&id);
        }
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _window: &mut Window, cx: &mut Context<Self>) {
        prefs::update(cx, |p| p.sidebar_open = !p.sidebar_open);
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((path, preset)) = self.pending_open.take() {
            self.open_session(&path, preset, cx);
        }
        if let Some((session, url)) = self.pending_preview.take() {
            self.open_preview(&session, &url, window, cx);
        }
        self.tick_empty(cx);
        if std::mem::take(&mut self.refocus) && self.menu.is_none() && self.overlay == Overlay::None && !self.settings_open && self.rename.is_none() {
            self.focus_active(window, cx);
        }
        let t = theme(cx);
        let sidebar_open = prefs(cx).sidebar_open;
        let peeking = !sidebar_open && self.peek && !self.settings_open;
        let main = if self.settings_open {
            self.render_settings(window, cx).into_any_element()
        } else {
            div()
                .size_full()
                .relative()
                .flex()
                .flex_row()
                .when(sidebar_open, |d| {
                    d.child(self.render_sidebar(cx)).child(
                        div()
                            .id("sidebar-edge")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(prefs(cx).sidebar_width.clamp(180., 420.) - 4.))
                            .w(px(8.))
                            .cursor_col_resize()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|ws, _: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    ws.resizing_sidebar = true;
                                }),
                            ),
                    )
                })
                .child(self.render_card(cx))
                .when(peeking, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .rounded(px(crate::theme::CARD_RADIUS))
                            .bg(t.sidebar_solid())
                            .border_1()
                            .border_color(t.border)
                            .shadow(t.pop())
                            .overflow_hidden()
                            .child(self.render_sidebar(cx)),
                    )
                })
                .into_any_element()
        };
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            // The frame's color, see-through as far as the frame opacity lets the desktop show.
            .bg(t.sidebar)
            .p(px(FRAME))
            .pt(px(FRAME + self.bar_push(window)))
            .font_family(theme::UI_FONT)
            .text_size(px(13.))
            .line_height(gpui::relative(1.45))
            .text_color(t.text)
            .on_action(cx.listener(Self::on_new_shell))
            .on_action(cx.listener(Self::on_new_session))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(|ws, _: &NextSession, window, cx| ws.cycle(1, window, cx)))
            .on_action(cx.listener(|ws, _: &NextView, window, cx| ws.cycle_view(1, window, cx)))
            .on_action(cx.listener(|ws, _: &PrevView, window, cx| ws.cycle_view(-1, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenPromptHistory, window, cx| ws.open_prompts(window, cx)))
            .on_action(cx.listener(|ws, _: &RedrawScreen, _, cx| {
                if let Some(id) = ws.active.clone() {
                    ws.redraw(&id, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &PrevSession, window, cx| ws.cycle(-1, window, cx)))
            .on_action(cx.listener(|ws, _: &NextAttention, window, cx| ws.next_attention(window, cx)))
            .on_action(cx.listener(|ws, _: &OpenFolder, _, cx| ws.pick_folder(true, cx)))
            .on_action(cx.listener(|ws, _: &RenameSession, window, cx| {
                if let Some(id) = ws.active.clone() {
                    ws.start_rename(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &OpenSettings, _, cx| {
                ws.settings_open = !ws.settings_open;
                ws.overlay = Overlay::None;
                cx.notify();
            }))
            .on_action(cx.listener(|ws, _: &OpenNotes, window, cx| {
                if ws.overlay == Overlay::Notes {
                    ws.close_overlay(window, cx);
                } else {
                    ws.open_overlay(Overlay::Notes, window, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &OpenPalette, window, cx| {
                if ws.overlay == Overlay::Palette {
                    ws.close_overlay(window, cx);
                } else {
                    ws.open_overlay(Overlay::Palette, window, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &FindInTerminal, window, cx| ws.open_search(window, cx)))
            .on_action(cx.listener(|ws, _: &SplitRight, _, cx| ws.split_active(true, cx)))
            .on_action(cx.listener(|ws, _: &SplitDown, _, cx| ws.split_active(false, cx)))
            .on_action(cx.listener(|ws, _: &DetachPane, _, cx| ws.detach_active(cx)))
            .on_action(cx.listener(|ws, _: &RestartSession, _, _| {
                if let Some(id) = ws.active.clone() {
                    ws.client.send(ClientMsg::Restart { id });
                }
            }))
            .on_action(cx.listener(|ws, _: &OpenPreview, window, cx| {
                if ws.preview.is_some() {
                    ws.close_preview(cx);
                } else if let Some(id) = ws.active.clone() {
                    ws.open_preview(&id, "localhost:3000", window, cx);
                    if let Some(input) = ws.preview.as_ref().map(|p| p.input.clone()) {
                        input.update(cx, |input, cx| input.focus(window, cx));
                    }
                }
            }))
            .on_action(cx.listener(|ws, _: &ShowChanges, _, cx| {
                if ws.changes.is_some() {
                    ws.changes = None;
                    cx.notify();
                } else if let Some(id) = ws.active.clone() {
                    ws.open_changes(&id, cx);
                }
            }))
            .on_mouse_move(cx.listener(|ws, event: &gpui::MouseMoveEvent, _, cx| {
                if ws.resizing_sidebar {
                    if event.pressed_button == Some(gpui::MouseButton::Left) {
                        let width = (f32::from(event.position.x) - FRAME).clamp(180., 420.).round();
                        prefs::update_quiet(cx, |p| p.sidebar_width = width);
                        cx.notify();
                    } else {
                        ws.resizing_sidebar = false;
                    }
                    return;
                }
                ws.watch_edge(event.position, cx);
                let Some((view, path, row)) = ws.gutter.clone() else { return };
                if event.pressed_button != Some(gpui::MouseButton::Left) {
                    ws.gutter = None;
                    return;
                }
                let Some(bounds) = ws.split_bounds.borrow().get(&(view, path.clone())).copied() else { return };
                let ratio = if row {
                    (event.position.x - bounds.left()) / bounds.size.width
                } else {
                    (event.position.y - bounds.top()) / bounds.size.height
                };
                if let Some(layout) = ws.views.get_mut(view) {
                    layout.set_ratio(&path, ratio);
                    cx.notify();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|ws, _, _, _| {
                ws.resizing_sidebar = false;
                if ws.gutter.take().is_some() {
                    ws.save_views();
                }
            }))
            .on_action(cx.listener(|ws, _: &CloseOverlay, window, cx| {
                if ws.whats_new.is_some() {
                    ws.close_whats_new(cx);
                } else if ws.search_input.is_some() {
                    ws.close_search(window, cx);
                } else if ws.menu.is_some() {
                    ws.close_menu(cx);
                } else if ws.overlay != Overlay::None {
                    ws.close_overlay(window, cx);
                } else if ws.settings_open {
                    ws.settings_open = false;
                    ws.focus_active(window, cx);
                    cx.notify();
                } else {
                    // Nothing to close: Esc belongs to the terminal.
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|ws, action: &GoToSession, window, cx| {
                if let Some(id) = ws.ordered_ids().get(action.0).cloned() {
                    ws.activate(&id, window, cx);
                }
            }))
            .child(main)
            .child(self.render_topbar(window, cx))
            .children(self.render_activity_popover(cx))
            .children(self.render_overlay(window, cx))
            .children(self.render_flight(cx))
            .children(self.render_whats_new(window, cx))
            .children(self.menu.as_ref().map(|m| menu::render(m, cx)))
            .children(self.render_toasts(cx))
            .children(resize_edges(window))
    }
}

/// Edges to resize the window by where the app draws its own frame: GNOME on Wayland gives it none.
fn resize_edges(window: &Window) -> Vec<gpui::AnyElement> {
    use gpui::{CursorStyle, ResizeEdge};
    let gpui::Decorations::Client { tiling } = window.window_decorations() else { return Vec::new() };
    if cfg!(not(target_os = "linux")) || window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    const EDGE: f32 = 5.;
    const CORNER: f32 = 12.;
    let spots = [
        (ResizeEdge::Top, CursorStyle::ResizeUpDown, !tiling.top),
        (ResizeEdge::Bottom, CursorStyle::ResizeUpDown, !tiling.bottom),
        (ResizeEdge::Left, CursorStyle::ResizeLeftRight, !tiling.left),
        (ResizeEdge::Right, CursorStyle::ResizeLeftRight, !tiling.right),
        (ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight, !tiling.top && !tiling.left),
        (ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight, !tiling.bottom && !tiling.right),
        (ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft, !tiling.top && !tiling.right),
        (ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft, !tiling.bottom && !tiling.left),
    ];
    spots
        .into_iter()
        .filter(|(_, _, free)| *free)
        .map(|(edge, cursor, _)| {
            let d = div().absolute().cursor(cursor);
            let d = match edge {
                ResizeEdge::Top => d.top_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)),
                ResizeEdge::Bottom => d.bottom_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)),
                ResizeEdge::Left => d.left_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)),
                ResizeEdge::Right => d.right_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)),
                ResizeEdge::TopLeft => d.top_0().left_0().size(px(CORNER)),
                ResizeEdge::TopRight => d.top_0().right_0().size(px(CORNER)),
                ResizeEdge::BottomLeft => d.bottom_0().left_0().size(px(CORNER)),
                ResizeEdge::BottomRight => d.bottom_0().right_0().size(px(CORNER)),
            };
            d.on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
            .into_any_element()
        })
        .collect()
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}
