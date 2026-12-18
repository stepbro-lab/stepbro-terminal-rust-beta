#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod agents;
mod assets;
mod changes;
mod client;
mod discord;
mod flight;
mod git;
mod i18n;
mod import;
mod history;
mod links;
mod input;
mod layout;
mod menu;
mod notify;
mod overlays;
mod prefs;
mod row_drop;
mod preview;
#[cfg(feature = "shots")]
mod shots;
mod settings;
mod shortcuts;
mod sidebar;
mod store;
mod theme;
mod topbar;
mod topito;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod tray;
mod topito_data;
mod updates;
mod whats_new;
mod workspace;

use std::borrow::Cow;

use gpui::{App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions, point, prelude::*, px, size};

use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::workspace::*;

macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

/// Binds the keys: the shortcuts as the user set them, plus the ones that cannot change.
pub(crate) fn bind_keys(cx: &mut App) {
    let ws = Some("Workspace");
    // Windows apps quit with Alt+F4; Ctrl+Q stays with the terminal, as in the Electron app.
    if !cfg!(target_os = "windows") {
        cx.bind_keys([KeyBinding::new(primary!("q"), Quit, None)]);
    }
    cx.bind_keys([
        KeyBinding::new("escape", CloseOverlay, ws),
        KeyBinding::new("up", PaletteUp, Some("Palette")),
        KeyBinding::new("down", PaletteDown, Some("Palette")),
        KeyBinding::new("ctrl-p", PaletteUp, Some("Palette")),
        KeyBinding::new("ctrl-n", PaletteDown, Some("Palette")),
    ]);
    let overrides = cx.global::<Prefs>().keybindings.clone();
    shortcuts::bind(&overrides, cx);
    input::bind_keys(cx);
}

/// The app menu, rebuilt when shortcuts change so it shows their keys.
pub(crate) fn set_menus(cx: &mut App) {
    cx.set_menus(vec![
        Menu::new("stepbro terminal").items([
            MenuItem::action(i18n::tr("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(i18n::tr("Quit stepbro terminal"), Quit),
        ]),
        Menu::new(i18n::tr("Shell")).items([
            MenuItem::action(i18n::tr("New shell"), NewShell),
            MenuItem::action(i18n::tr("New session"), NewSession),
            MenuItem::action(i18n::tr("Add folder"), OpenFolder),
            MenuItem::separator(),
            MenuItem::action(i18n::tr("Rename session"), RenameSession),
            MenuItem::action(i18n::tr("Close session"), CloseSession),
        ]),
        Menu::new(i18n::tr("View")).items([
            MenuItem::action(i18n::tr("Command palette"), OpenPalette),
            MenuItem::action(i18n::tr("Notes"), OpenNotes),
            MenuItem::action(i18n::tr("Toggle sidebar"), ToggleSidebar),
        ]),
    ]);
}

/// Draws text without macOS font smoothing, like Electron's -webkit-font-smoothing: antialiased.
/// GPUI reads this preference once, before it renders the first glyph.
#[cfg(target_os = "macos")]
fn thin_text() {
    use core_foundation::base::TCFType;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    let (key, off) = (CFString::new("AppleFontSmoothing"), CFNumber::from(0i32));
    // SAFETY: both values are valid Core Foundation objects for the duration of the call.
    unsafe {
        core_foundation_sys::preferences::CFPreferencesSetAppValue(
            key.as_concrete_TypeRef(),
            off.as_CFTypeRef(),
            core_foundation_sys::preferences::kCFPreferencesCurrentApplication,
        );
    }
}

fn main() {
    if std::env::args().any(|a| a == "--core") {
        if let Err(err) = stepbro_core::run() {
            eprintln!("stepbro core: {err:#}");
            std::process::exit(1);
        }
        return;
    }
    let (client, events) = match client::connect() {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("could not reach stepbro core: {err:#}");
            std::process::exit(1);
        }
    };
    // Opened with a step:// link: a window that is already open takes it, and this launch ends.
    if let Some(url) = std::env::args().skip(1).find(|a| a.to_ascii_lowercase().starts_with("step://")) {
        if client::relay(&client, &events, &url) {
            return;
        }
        links::deliver(url);
    }
    #[cfg(target_os = "macos")]
    thin_text();
    let app = gpui_platform::application().with_assets(assets::Assets);
    app.on_open_urls(|urls| {
        for url in urls {
            links::deliver(url);
        }
    });
    app.on_reopen(|cx| {
        cx.activate(true);
        if let Some(window) = cx.windows().first() {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
    });
    app.run(|cx: &mut App| {
        let fonts = assets::FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
        if let Err(err) = cx.text_system().add_fonts(fonts) {
            eprintln!("fonts: {err:#}");
        }
        stepbro_term::set_icon_fonts(settings::icon_fonts(&cx.text_system().all_font_names()));
        let (mut prefs, mut first_launch) = prefs::load();
        // The Electron app's settings, folders, workspaces and notes come over by themselves once.
        let imported = (!prefs.imported_electron).then(import::find).flatten().map(|found| {
            import::apply(&mut prefs, &found.prefs);
            prefs.imported_electron = true;
            prefs::save(&prefs);
            found
        });
        if imported.is_some() && !prefs.projects.is_empty() {
            first_launch = false;
        }
        i18n::set_spanish(prefs.language == "es");
        let translucent = Theme::translucent(&prefs);
        let saved_window = prefs.window.filter(|w| w[2] >= 720. && w[3] >= 480.);
        let maximized = prefs.window_maximized;
        cx.set_global::<Prefs>(prefs);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        bind_keys(cx);
        set_menus(cx);

        let bounds = match saved_window {
            Some([x, y, w, h]) => Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
            None => Bounds::centered(None, size(px(1200.), px(760.)), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(if maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
            titlebar: Some(TitlebarOptions {
                title: Some("stepbro terminal".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(11.), px(11.))),
            }),
            window_background: if translucent { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque },
            window_min_size: Some(size(px(720.), px(480.))),
            app_id: Some("com.stepbro.terminal.native".into()),
            show: !cfg!(feature = "shots") || std::env::var("STEPBRO_SHOT").is_err(),
            focus: !cfg!(feature = "shots") || std::env::var("STEPBRO_SHOT").is_err(),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            cx.set_global(Theme::resolve(cx.global::<Prefs>(), window.appearance()));
            cx.new(|cx| {
                let mut ws = Workspace::new(first_launch, client, events, window, cx);
                if let Some(found) = imported {
                    ws.send_imported(found);
                }
                ws
            })
        });
        #[cfg(feature = "shots")]
        cx.spawn(async move |cx| {
            if let Ok(handle) = opened.await {
                cx.update(|cx| shots::schedule(handle.into(), cx));
            }
        })
        .detach();
        #[cfg(not(feature = "shots"))]
        opened.detach_and_log_err(cx);
        if !cfg!(feature = "shots") || std::env::var("STEPBRO_SHOT").is_err() {
            cx.activate(true);
        }
    });
}
