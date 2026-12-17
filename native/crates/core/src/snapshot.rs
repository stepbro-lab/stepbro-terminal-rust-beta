use std::fmt::Write as _;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};

#[derive(PartialEq, Clone)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
}

const STYLE_FLAGS: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::INVERSE)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

impl Pen {
    fn plain() -> Self {
        Pen { fg: Color::Named(NamedColor::Foreground), bg: Color::Named(NamedColor::Background), flags: Flags::empty() }
    }

    fn of(cell: &Cell) -> Self {
        Pen { fg: cell.fg, bg: cell.bg, flags: cell.flags & STYLE_FLAGS }
    }

    fn sgr(&self, out: &mut String) {
        out.push_str("\x1b[0");
        let f = self.flags;
        for (flag, code) in [
            (Flags::BOLD, "1"),
            (Flags::DIM, "2"),
            (Flags::ITALIC, "3"),
            (Flags::INVERSE, "7"),
            (Flags::HIDDEN, "8"),
            (Flags::STRIKEOUT, "9"),
        ] {
            if f.contains(flag) {
                out.push(';');
                out.push_str(code);
            }
        }
        if f.contains(Flags::DOUBLE_UNDERLINE) {
            out.push_str(";4:2");
        } else if f.contains(Flags::UNDERCURL) {
            out.push_str(";4:3");
        } else if f.intersects(Flags::ALL_UNDERLINES) {
            out.push_str(";4");
        }
        color(out, self.fg, true);
        color(out, self.bg, false);
        out.push('m');
    }
}

fn color(out: &mut String, color: Color, fg: bool) {
    let base = if fg { 30 } else { 40 };
    match color {
        Color::Named(NamedColor::Foreground) | Color::Named(NamedColor::Background) => {}
        Color::Named(named) => {
            let n = named as usize;
            if n < 8 {
                let _ = write!(out, ";{}", base + n);
            } else if n < 16 {
                let _ = write!(out, ";{}", base + 60 + n - 8);
            } else if n >= NamedColor::DimBlack as usize && n <= NamedColor::DimWhite as usize {
                let _ = write!(out, ";{}", base + n - NamedColor::DimBlack as usize);
            }
        }
        Color::Indexed(i) => {
            let _ = write!(out, ";{};5;{}", if fg { 38 } else { 48 }, i);
        }
        Color::Spec(rgb) => {
            let _ = write!(out, ";{};2;{};{};{}", if fg { 38 } else { 48 }, rgb.r, rgb.g, rgb.b);
        }
    }
}

fn blank(cell: &Cell) -> bool {
    cell.c == ' ' && cell.bg == Color::Named(NamedColor::Background) && !cell.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES)
}

/// Escape sequences that redraw `term` on a fresh terminal of the same size: scrollback,
/// screen, cursor and the modes programs turn on, so a window that reattaches sees what was there.
pub fn snapshot<T: EventListener>(term: &Term<T>, max_history: usize) -> Vec<u8> {
    let mode = *term.mode();
    let grid = term.grid();
    let cols = grid.columns();
    let rows = grid.screen_lines() as i32;
    let alt = mode.contains(TermMode::ALT_SCREEN);
    let history = if alt { 0 } else { grid.history_size().min(max_history) as i32 };

    let mut out = String::with_capacity(((history + rows) as usize) * cols / 2);
    out.push_str("\x1b[0m");
    if alt {
        out.push_str("\x1b[?1049h\x1b[H\x1b[2J");
    }
    let mut pen = Pen::plain();
    for line in -history..rows {
        let row = &grid[Line(line)];
        let wraps = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let end = if wraps { cols } else { (0..cols).rev().find(|&c| !blank(&row[Column(c)])).map_or(0, |c| c + 1) };
        let mut col = 0;
        while col < end {
            let cell = &row[Column(col)];
            col += 1;
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let next = Pen::of(cell);
            if next != pen {
                next.sgr(&mut out);
                pen = next;
            }
            out.push(cell.c);
            if let Some(extra) = cell.zerowidth() {
                out.extend(extra.iter());
            }
        }
        if line + 1 < rows && !wraps {
            if pen.bg != Color::Named(NamedColor::Background) {
                pen = Pen::plain();
                pen.sgr(&mut out);
            }
            out.push_str("\r\n");
        }
    }

    let cursor = grid.cursor.point;
    let _ = write!(out, "\x1b[0m\x1b[{};{}H", cursor.line.0 + 1, cursor.column.0 + 1);
    let template = Pen::of(&grid.cursor.template);
    if template != Pen::plain() {
        template.sgr(&mut out);
    }
    for (flag, seq) in [
        (TermMode::APP_CURSOR, "\x1b[?1h"),
        (TermMode::APP_KEYPAD, "\x1b="),
        (TermMode::BRACKETED_PASTE, "\x1b[?2004h"),
        (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h"),
        (TermMode::MOUSE_DRAG, "\x1b[?1002h"),
        (TermMode::MOUSE_MOTION, "\x1b[?1003h"),
        (TermMode::SGR_MOUSE, "\x1b[?1006h"),
        (TermMode::UTF8_MOUSE, "\x1b[?1005h"),
        (TermMode::FOCUS_IN_OUT, "\x1b[?1004h"),
    ] {
        if mode.contains(flag) {
            out.push_str(seq);
        }
    }
    if !mode.contains(TermMode::ALTERNATE_SCROLL) {
        out.push_str("\x1b[?1007l");
    }
    if !mode.contains(TermMode::LINE_WRAP) {
        out.push_str("\x1b[?7l");
    }
    if !mode.contains(TermMode::SHOW_CURSOR) {
        out.push_str("\x1b[?25l");
    }
    let style = term.cursor_style();
    let shape = match style.shape {
        CursorShape::Underline => 4,
        CursorShape::Beam => 6,
        _ => 2,
    } - style.blinking as u8;
    if shape != 2 {
        let _ = write!(out, "\x1b[{shape} q");
    }
    out.into_bytes()
}

/// The screen as plain text, one string per row, trailing spaces removed.
pub fn screen_text<T: EventListener>(term: &Term<T>) -> Vec<String> {
    let grid = term.grid();
    let cols = grid.columns();
    (0..grid.screen_lines() as i32)
        .map(|line| {
            let row = &grid[Line(line)];
            let mut text: String = (0..cols)
                .filter(|&c| !row[Column(c)].flags.contains(Flags::WIDE_CHAR_SPACER))
                .map(|c| row[Column(c)].c)
                .collect();
            text.truncate(text.trim_end().len());
            text
        })
        .collect()
}
