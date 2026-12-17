use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use gpui::{Hsla, Rgba};

#[derive(Clone, Debug)]
pub struct Palette {
    pub foreground: Hsla,
    pub background: Hsla,
    pub cursor: Hsla,
    pub cursor_accent: Hsla,
    pub selection: Hsla,
    pub selection_inactive: Hsla,
    pub ansi: [Hsla; 16],
}

fn hex(value: u32) -> Hsla {
    Rgba {
        r: ((value >> 16) & 0xff) as f32 / 255.,
        g: ((value >> 8) & 0xff) as f32 / 255.,
        b: (value & 0xff) as f32 / 255.,
        a: 1.,
    }
    .into()
}

fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..color }
}

fn from_rgb(rgb: Rgb) -> Hsla {
    hex(((rgb.r as u32) << 16) | ((rgb.g as u32) << 8) | rgb.b as u32)
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            foreground: hex(0xe5e2e1),
            background: hex(0x141313),
            cursor: hex(0xdfdfde),
            cursor_accent: hex(0x141313),
            selection: with_alpha(hex(0xdfdfde), 0.24),
            selection_inactive: with_alpha(hex(0xdfdfde), 0.14),
            ansi: [
                0x1c1b1b, 0xff6b6b, 0x4ade80, 0xfbbf24, 0x60a5fa, 0xc084fc, 0x22d3ee, 0xe5e2e1, 0x6b6b73, 0xff8787, 0x86efac,
                0xfcd34d, 0x93c5fd, 0xd8b4fe, 0x67e8f9, 0xffffff,
            ]
            .map(hex),
        }
    }

    pub fn light() -> Self {
        Self {
            foreground: hex(0x1c1b1b),
            background: hex(0xffffff),
            cursor: hex(0x5d5f5f),
            cursor_accent: hex(0xffffff),
            selection: with_alpha(hex(0x5d5f5f), 0.22),
            selection_inactive: with_alpha(hex(0x5d5f5f), 0.12),
            ansi: [
                0x1c1b1b, 0xc0392b, 0x1f8a4c, 0xb7791f, 0x2563eb, 0x8e44ad, 0x0e7c86, 0xd1d1d6, 0x8e8e93, 0xe0483c, 0x22a05a,
                0xd69a2a, 0x3b82f6, 0xa855f7, 0x0891b2, 0xf4f4f5,
            ]
            .map(hex),
        }
    }

    pub fn indexed(&self, index: u8, overrides: &Colors) -> Hsla {
        if let Some(rgb) = overrides[index as usize] {
            return from_rgb(rgb);
        }
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let i = index - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v as u32 * 40 };
                hex((level(i / 36) << 16) | (level((i / 6) % 6) << 8) | level(i % 6))
            }
            _ => {
                let v = 8 + (index as u32 - 232) * 10;
                hex((v << 16) | (v << 8) | v)
            }
        }
    }

    pub fn resolve(&self, color: Color, overrides: &Colors) -> Hsla {
        match color {
            Color::Spec(rgb) => from_rgb(rgb),
            Color::Indexed(index) => self.indexed(index, overrides),
            Color::Named(named) => self.named(named, overrides),
        }
    }

    pub fn named(&self, named: NamedColor, overrides: &Colors) -> Hsla {
        if let Some(rgb) = overrides[named] {
            return from_rgb(rgb);
        }
        let index = named as usize;
        match named {
            NamedColor::Foreground | NamedColor::BrightForeground => self.foreground,
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.cursor,
            NamedColor::DimForeground => with_alpha(self.foreground, 0.66),
            _ if index < 16 => self.ansi[index],
            _ => {
                let base = index - NamedColor::DimBlack as usize;
                with_alpha(self.ansi[base.min(7)], 0.66)
            }
        }
    }
}

pub fn brighten(color: Color) -> Color {
    match color {
        Color::Named(named) if (named as usize) < 8 => Color::Indexed(named as u8 + 8),
        Color::Indexed(index) if index < 8 => Color::Indexed(index + 8),
        other => other,
    }
}

/// A color written as 0xRRGGBBAA.
pub fn rgba(value: u32) -> Hsla {
    gpui::Rgba { r: ((value >> 24) & 0xff) as f32 / 255., g: ((value >> 16) & 0xff) as f32 / 255., b: ((value >> 8) & 0xff) as f32 / 255., a: (value & 0xff) as f32 / 255. }.into()
}
