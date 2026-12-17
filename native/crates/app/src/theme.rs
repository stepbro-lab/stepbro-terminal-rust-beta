use gpui::{App, Global, Hsla, Rgba, WindowAppearance};

use crate::prefs::{Prefs, ThemeMode};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub sidebar: Hsla,
    pub card: Hsla,
    pub card_solid: Hsla,
    pub elevated: Hsla,
    pub input: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub side_hover: Hsla,
    pub side_press: Hsla,
    pub side_active: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub unread: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub attention: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub scrim: Hsla,
    pub overlay: Hsla,
}

impl Global for Theme {}

pub fn hex(value: u32) -> Hsla {
    Rgba {
        r: ((value >> 16) & 0xff) as f32 / 255.,
        g: ((value >> 8) & 0xff) as f32 / 255.,
        b: (value & 0xff) as f32 / 255.,
        a: 1.,
    }
    .into()
}

pub fn alpha(color: Hsla, a: f32) -> Hsla {
    Hsla { a, ..color }
}

impl Theme {
    fn dark(frame: f32, content: f32) -> Self {
        let text = hex(0xe5e2e1);
        let card = hex(0x141313);
        Self {
            dark: true,
            sidebar: alpha(hex(0x1c1b1b), frame),
            card: alpha(card, content),
            card_solid: card,
            elevated: hex(0x2a2a2a),
            input: hex(0x201f1f),
            text,
            text_secondary: hex(0xc4c7c7),
            text_muted: hex(0x8e9192),
            text_faint: hex(0x444748),
            side_hover: alpha(text, 0.07),
            side_press: alpha(text, 0.11),
            side_active: alpha(text, 0.12),
            bg_hover: hex(0x262525),
            bg_active: hex(0x353434),
            unread: hex(0x60a5fa),
            border: alpha(text, 0.08),
            border_strong: hex(0x444748),
            accent: hex(0xdfdfde),
            on_accent: hex(0x2f3131),
            attention: hex(0xf5b640),
            danger: hex(0xffb4ab),
            success: hex(0x4cc38a),
            scrim: alpha(hex(0x000000), 0.5),
            overlay: alpha(hex(0x1c1b1b), 0.94),
        }
    }

    fn light(frame: f32, content: f32) -> Self {
        let text = hex(0x1c1b1b);
        let card = hex(0xffffff);
        Self {
            dark: false,
            sidebar: alpha(hex(0xf3f0ef), frame),
            card: alpha(card, content),
            card_solid: card,
            elevated: hex(0xffffff),
            input: hex(0xffffff),
            text,
            text_secondary: hex(0x444748),
            text_muted: hex(0x6b6f70),
            text_faint: hex(0xb9bcbd),
            side_hover: alpha(text, 0.06),
            side_press: alpha(text, 0.10),
            side_active: alpha(hex(0xffffff), 0.9),
            bg_hover: hex(0xebe7e6),
            bg_active: hex(0xe1dedd),
            unread: hex(0x3b82f6),
            border: alpha(text, 0.1),
            border_strong: hex(0xc4c7c8),
            accent: hex(0x5d5f5f),
            on_accent: hex(0xffffff),
            attention: hex(0xe8a317),
            danger: hex(0xba1a1a),
            success: hex(0x2f8f5b),
            scrim: alpha(hex(0x1c1b1b), 0.22),
            overlay: alpha(hex(0xfcf8f8), 0.94),
        }
    }

    pub fn resolve(prefs: &Prefs, appearance: WindowAppearance) -> Self {
        let dark = match prefs.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark),
        };
        let (frame, content) = if Self::translucent(prefs) { (prefs.frame_opacity.clamp(0., 1.), prefs.content_opacity.clamp(0., 1.)) } else { (1., 1.) };
        let mut theme = if dark { Self::dark(frame, content) } else { Self::light(frame, content) };
        let accent = accent(&prefs.accent);
        let color = hex(if dark { accent.dark } else { accent.light });
        theme.accent = color;
        theme.on_accent = hex(if dark { accent.on_dark } else { accent.on_light });
        if Self::translucent(prefs) {
            // Over the blurred desktop the soft greys need more contrast.
            (theme.text_muted, theme.text_faint) = if dark { (hex(0xb4b7b8), hex(0x9fa2a3)) } else { (hex(0x3f4346), hex(0x5d6164)) };
        }
        if accent.id != "graphite" {
            // The app color tints the frame and, half as much, the cards.
            let amount = if dark { 0.05 } else { 0.03 };
            theme.sidebar = mix(theme.sidebar, color, amount);
            theme.card = mix(theme.card, color, amount / 2.);
            theme.card_solid = mix(theme.card_solid, color, amount / 2.);
        }
        theme
    }

    /// The sidebar color without the window's see-through, for the peek panel.
    pub fn sidebar_solid(&self) -> Hsla {
        alpha(self.sidebar, 1.)
    }

    /// Electron's --shadow-pop, under menus and panels that float over the app.
    pub fn pop(&self) -> Vec<gpui::BoxShadow> {
        if self.dark { vec![shadow(24., 70., 0.6), shadow(2., 8., 0.4)] } else { vec![shadow(20., 60., 0.16), shadow(2., 8., 0.06)] }
    }

    /// Electron's --shadow-card: a soft lift in light mode, none in dark.
    pub fn card_shadow(&self) -> Vec<gpui::BoxShadow> {
        if self.dark { Vec::new() } else { vec![shadow(1., 2., 0.05), shadow(10., 30., 0.08)] }
    }

    /// Electron's --shadow-chip, under small floating bars.
    pub fn chip(&self) -> Vec<gpui::BoxShadow> {
        if self.dark { vec![shadow(10., 28., 0.5), shadow(1., 2., 0.35)] } else { vec![shadow(8., 22., 0.16), shadow(1., 2., 0.08)] }
    }

    pub fn translucent(prefs: &Prefs) -> bool {
        blur_behind() && (prefs.frame_opacity < 1. || prefs.content_opacity < 1.)
    }
}

/// Whether the window can blur what is behind it: macOS, and Windows 11 22H2 or later.
pub fn blur_behind() -> bool {
    #[cfg(target_os = "macos")]
    return true;
    #[cfg(target_os = "windows")]
    return windows_build() >= 22621;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return false;
}

#[cfg(target_os = "windows")]
fn windows_build() -> u32 {
    use std::sync::OnceLock;
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut cmd = crate::store::command("cmd");
        let out = cmd.args(["/c", "ver"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        out.rsplit("10.0.").next().and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).unwrap_or(0)
    })
}

pub struct Accent {
    pub id: &'static str,
    pub name: &'static str,
    pub light: u32,
    pub dark: u32,
    pub on_light: u32,
    pub on_dark: u32,
}

pub const ACCENTS: &[Accent] = &[
    Accent { id: "graphite", name: "Graphite", light: 0x5d5f5f, dark: 0xdfdfde, on_light: 0xffffff, on_dark: 0x2f3131 },
    Accent { id: "orange", name: "Orange", light: 0xe8792f, dark: 0xff9f57, on_light: 0xffffff, on_dark: 0x2b1a0e },
    Accent { id: "yellow", name: "Yellow", light: 0xd99a12, dark: 0xf5c542, on_light: 0xffffff, on_dark: 0x2b220a },
    Accent { id: "green", name: "Green", light: 0x2ea54f, dark: 0x4cd964, on_light: 0xffffff, on_dark: 0x0f2a16 },
    Accent { id: "teal", name: "Teal", light: 0x1fa7a3, dark: 0x4fd1c5, on_light: 0xffffff, on_dark: 0x0c2927 },
    Accent { id: "blue", name: "Blue", light: 0x2f6df6, dark: 0x5b8cff, on_light: 0xffffff, on_dark: 0xffffff },
    Accent { id: "purple", name: "Purple", light: 0x7c5cf0, dark: 0xa78bfa, on_light: 0xffffff, on_dark: 0x1f1538 },
    Accent { id: "pink", name: "Pink", light: 0xd94a8c, dark: 0xf472b6, on_light: 0xffffff, on_dark: 0x3a0f26 },
];

pub fn accent(id: &str) -> &'static Accent {
    ACCENTS.iter().find(|a| a.id == id).unwrap_or(&ACCENTS[0])
}

/// Mixes `amount` of `with` into `base` in sRGB, keeping the base's alpha.
fn shadow(y: f32, blur: f32, a: f32) -> gpui::BoxShadow {
    gpui::BoxShadow { color: gpui::hsla(0., 0., 0., a), offset: gpui::point(gpui::px(0.), gpui::px(y)), blur_radius: gpui::px(blur), spread_radius: gpui::px(0.), inset: false }
}

pub fn mix(base: Hsla, with: Hsla, amount: f32) -> Hsla {
    let (a, b) = (Rgba::from(base), Rgba::from(with));
    let lerp = |x: f32, y: f32| x + (y - x) * amount;
    Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: a.a }.into()
}

pub fn theme(cx: &App) -> Theme {
    *cx.global::<Theme>()
}

pub const UI_FONT: &str = "Hanken Grotesk";
pub const ROW_H: f32 = 27.;
pub const ROW_RADIUS: f32 = 9.;
pub const FRAME: f32 = 8.;
pub const CARD_RADIUS: f32 = 22.;
