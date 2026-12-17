use std::collections::HashMap;

use stepbro_proto::{SessionInfo, Status};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::i18n::{tf, tr};

#[derive(Clone, Copy, PartialEq)]
enum Mood {
    Idle,
    Working,
    Attention,
}

pub enum Pick {
    Show,
    Quit,
    Session(String),
}

pub struct Tray {
    icon: TrayIcon,
    mood: Mood,
    dark: bool,
    shown: String,
    picks: HashMap<MenuId, Pick>,
}

fn icon(mood: Mood, dark: bool) -> Option<Icon> {
    let mac = cfg!(target_os = "macos");
    let bytes: &[u8] = match (mood, mac, dark) {
        (Mood::Idle, true, false) => include_bytes!("../../../assets/images/tray/idle-mac.png"),
        (Mood::Working, true, false) => include_bytes!("../../../assets/images/tray/working-mac.png"),
        (Mood::Attention, true, false) => include_bytes!("../../../assets/images/tray/attention-mac.png"),
        (Mood::Idle, true, true) => include_bytes!("../../../assets/images/tray/idle-mac-dark.png"),
        (Mood::Working, true, true) => include_bytes!("../../../assets/images/tray/working-mac-dark.png"),
        (Mood::Attention, true, true) => include_bytes!("../../../assets/images/tray/attention-mac-dark.png"),
        (Mood::Idle, false, false) => include_bytes!("../../../assets/images/tray/idle.png"),
        (Mood::Working, false, false) => include_bytes!("../../../assets/images/tray/working.png"),
        (Mood::Attention, false, false) => include_bytes!("../../../assets/images/tray/attention.png"),
        (Mood::Idle, false, true) => include_bytes!("../../../assets/images/tray/idle-dark.png"),
        (Mood::Working, false, true) => include_bytes!("../../../assets/images/tray/working-dark.png"),
        (Mood::Attention, false, true) => include_bytes!("../../../assets/images/tray/attention-dark.png"),
    };
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.into_rgba8();
    let (w, h) = image.dimensions();
    Icon::from_rgba(image.into_raw(), w, h).ok()
}

fn glyph(info: &SessionInfo) -> &'static str {
    match info.status {
        Status::Working => "◌",
        Status::NeedsYou | Status::Done => "●",
        Status::Idle => "○",
    }
}

impl Tray {
    /// Puts the icon in the menu bar or notification area; picks from its menu come out of `picks`.
    pub fn new(picks: async_channel::Sender<MenuId>) -> Option<Self> {
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = picks.send_blocking(event.id);
        }));
        let icon = TrayIconBuilder::new().with_icon(icon(Mood::Idle, false)?).with_tooltip("stepbro terminal").build().ok()?;
        Some(Self { icon, mood: Mood::Idle, dark: false, shown: String::new(), picks: HashMap::new() })
    }

    pub fn take(&mut self, id: &MenuId) -> Option<Pick> {
        match self.picks.get(id)? {
            Pick::Show => Some(Pick::Show),
            Pick::Quit => Some(Pick::Quit),
            Pick::Session(s) => Some(Pick::Session(s.clone())),
        }
    }

    /// Shows how the sessions are doing: the icon's dot, the tooltip, and a menu of every session by folder.
    /// Switches between the light and dark logo.
    pub fn set_logo(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            let _ = self.icon.set_icon(icon(self.mood, dark));
        }
    }

    pub fn update(&mut self, sessions: &[(SessionInfo, String)]) {
        let working = sessions.iter().filter(|(s, _)| s.status == Status::Working).count();
        let attention = sessions.iter().filter(|(s, _)| s.status == Status::NeedsYou).count();
        let mood = if attention > 0 { Mood::Attention } else if working > 0 { Mood::Working } else { Mood::Idle };
        let shown = sessions.iter().map(|(s, title)| format!("{}{}{}", s.id, glyph(s), title)).collect::<Vec<_>>().join("|")
            + &format!("{working}/{attention}/{}", crate::i18n::is_spanish());
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if mood != self.mood {
            self.mood = mood;
            let _ = self.icon.set_icon(icon(mood, self.dark));
        }
        let mut tip = vec!["stepbro terminal".to_string()];
        if working > 0 {
            tip.push(tf("{n} working", &[("n", &working.to_string())]).to_string());
        }
        if attention > 0 {
            tip.push(tf(if attention == 1 { "{n} needs you" } else { "{n} need you" }, &[("n", &attention.to_string())]).to_string());
        }
        let _ = self.icon.set_tooltip(Some(tip.join(" · ")));

        let menu = Menu::new();
        self.picks.clear();
        let mut folders: Vec<(std::path::PathBuf, Vec<&(SessionInfo, String)>)> = Vec::new();
        for entry in sessions {
            match folders.iter_mut().find(|(p, _)| *p == entry.0.project) {
                Some((_, list)) => list.push(entry),
                None => folders.push((entry.0.project.clone(), vec![entry])),
            }
        }
        for (folder, list) in &folders {
            let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| folder.display().to_string());
            let _ = menu.append(&MenuItem::new(name, false, None));
            for (info, title) in list {
                let item = MenuItem::new(format!("   {}  {}", glyph(info), title), true, None);
                self.picks.insert(item.id().clone(), Pick::Session(info.id.clone()));
                let _ = menu.append(&item);
            }
        }
        if !folders.is_empty() {
            let _ = menu.append(&PredefinedMenuItem::separator());
        }
        let show = MenuItem::new(tr("Show stepbro terminal"), true, None);
        self.picks.insert(show.id().clone(), Pick::Show);
        let quit = MenuItem::new(tr("Quit stepbro terminal"), true, None);
        self.picks.insert(quit.id().clone(), Pick::Quit);
        let _ = menu.append_items(&[&show, &quit]);
        self.icon.set_menu(Some(Box::new(menu)));
    }
}
