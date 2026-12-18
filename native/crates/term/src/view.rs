use std::ops::Range;

use alacritty_terminal::event::Event;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    Font, FontStyle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollEvent, ShapedLine, SharedString, StrikethroughStyle, Task, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, canvas, div, fill, font, point, prelude::*, px, size,
};

use crate::colors::{Palette, brighten};
use crate::keys::{self, Agent, KeyContext};
use crate::remote::Remote;

/// Space around the grid of a pane on its own.

/// Fonts to take a glyph from when the terminal font lacks it: the icons of Nerd Font prompts.
static ICON_FONTS: std::sync::OnceLock<Option<gpui::FontFallbacks>> = std::sync::OnceLock::new();

/// Sets, once, the installed fonts the terminal falls back to for icons.
pub fn set_icon_fonts(families: Vec<String>) {
    let _ = ICON_FONTS.set((!families.is_empty()).then(|| gpui::FontFallbacks::from_fonts(families)));
}

pub const PADDING: f32 = 11.375;

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub font_family: SharedString,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor: CursorShape,
    pub blink: bool,
    pub copy_on_select: bool,
    pub scrollback: usize,
    pub flag_hints: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_family: "JetBrains Mono".into(),
            font_size: 13.,
            line_height: 1.,
            cursor: CursorShape::Beam,
            blink: true,
            copy_on_select: true,
            scrollback: 5000,
            flag_hints: true,
        }
    }
}

struct Search {
    regex: RegexSearch,
    current: Option<Match>,
    hits: Option<(usize, usize)>,
}

fn escape_regex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub enum TerminalEvent {
    Focused,
    Link(String),
    Title,
    Bell,
    Output,
    Exited,
}

pub struct TerminalView {
    pty: Remote,
    focus: FocusHandle,
    pub palette: Palette,
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub line_height: f32,
    pub agent: Option<Agent>,
    title: Option<String>,
    exit_code: Option<i32>,
    exited: bool,
    marked: Option<String>,
    cell: Option<(Pixels, Pixels)>,
    origin: Point<Pixels>,
    cursor_bounds: Option<Bounds<Pixels>>,
    scroll_rest: f32,
    dragging: bool,
    settings: Settings,
    blink_on: bool,
    blink_epoch: usize,
    was_focused: bool,
    search: Option<Search>,
    hold: bool,
    /// Top, sides and bottom around the grid.
    padding: (f32, f32, f32),
    line: crate::hints::InputLine,
    hint_muted: bool,
    _blink: Option<Task<()>>,
    _reader: Task<()>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

struct Span {
    row: usize,
    col: usize,
    text: String,
    fg: Hsla,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

struct Frame {
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<(Bounds<Pixels>, CursorShape, Option<ShapedLine>)>,
    line_height: Pixels,
}

impl TerminalView {
    pub fn new(pty: Remote, agent: Option<Agent>, cx: &mut Context<Self>) -> Self {
        let events = pty.events.clone();
        let reader = cx.spawn(async move |this, cx| {
            while let Ok(first) = events.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = events.try_recv() {
                    batch.push(more);
                }
                if this.update(cx, |view, cx| view.on_events(batch, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            pty,
            focus: cx.focus_handle(),
            palette: Palette::dark(),
            font_family: "JetBrains Mono".into(),
            font_size: px(13.),
            line_height: 1.0,
            agent,
            title: None,
            exit_code: None,
            exited: false,
            marked: None,
            cell: None,
            origin: Point::default(),
            cursor_bounds: None,
            scroll_rest: 0.,
            dragging: false,
            settings: Settings::default(),
            blink_on: true,
            blink_epoch: 0,
            was_focused: false,
            search: None,
            hold: false,
            padding: (PADDING, PADDING, PADDING),
            line: Default::default(),
            hint_muted: false,
            _blink: None,
            _reader: reader,
        }
    }

    pub fn feeder(&self) -> std::sync::Arc<crate::remote::Feeder> {
        self.pty.feeder.clone()
    }

    /// Called when the core's reader thread has parsed new output for this terminal.
    pub fn redraw(&mut self, cx: &mut Context<Self>) {
        if self.pty.feeder.take_dirty() {
            self.blink_on = true;
            cx.emit(TerminalEvent::Output);
            cx.notify();
        }
    }

    /// Highlights `query` and jumps to its latest match. False when nothing matches.
    pub fn search(&mut self, query: &str, cx: &mut Context<Self>) -> bool {
        if query.is_empty() {
            self.clear_search(cx);
            return true;
        }
        let Ok(regex) = RegexSearch::new(&escape_regex(query)) else { return false };
        self.search = Some(Search { regex, current: None, hits: None });
        self.search_step(false, cx)
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        if self.search.take().is_some() {
            self.pty.term().lock().scroll_display(Scroll::Bottom);
            cx.notify();
        }
    }

    /// Moves to the next match: older (up) unless `forward`.
    pub fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let Some(search) = self.search.as_mut() else { return false };
        let term = self.pty.term().clone();
        let mut term = term.lock();
        let (direction, side) = if forward { (Direction::Right, Side::Right) } else { (Direction::Left, Side::Left) };
        let origin = match &search.current {
            Some(m) if forward => m.end().add(&*term, Boundary::None, 1),
            Some(m) => m.start().sub(&*term, Boundary::None, 1),
            None => GridPoint::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1)),
        };
        let found = term.search_next(&mut search.regex, origin, direction, side, None);
        if let Some(m) = &found {
            term.scroll_to_point(*m.start());
        }
        let ok = found.is_some();
        if ok {
            search.current = found;
        }
        // Which match this is among all of them, top to bottom, for the "2/5" in the find bar.
        let start = GridPoint::new(Line(-(term.history_size() as i32)), Column(0));
        let end = GridPoint::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
        let mut count = 0;
        let mut index = 0;
        for hit in RegexIter::new(start, end, Direction::Right, &term, &mut search.regex).take(10_000) {
            if search.current.as_ref().is_some_and(|m| m.start() == hit.start()) {
                index = count;
            }
            count += 1;
        }
        search.hits = Some((index, count));
        drop(term);
        cx.notify();
        ok
    }

    /// The current match and how many there are, once a search has run.
    pub fn search_hits(&self) -> Option<(usize, usize)> {
        self.search.as_ref().and_then(|s| s.hits)
    }

    pub fn announce_size(&self) {
        self.pty.announce_size();
    }

    pub fn apply_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        if settings == self.settings {
            return;
        }
        let metrics = settings.font_family != self.settings.font_family
            || settings.font_size != self.settings.font_size
            || settings.line_height != self.settings.line_height;
        self.font_family = settings.font_family.clone();
        self.font_size = px(settings.font_size);
        self.line_height = settings.line_height;
        if metrics {
            self.cell = None;
        }
        self.pty.set_config(crate::remote::config(settings.scrollback, settings.cursor, settings.blink));
        self.settings = settings;
        cx.notify();
    }

    fn restart_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blink_on = true;
        self.blink_epoch += 1;
        if !self.settings.blink || !self.focus.is_focused(window) {
            self._blink = None;
            return;
        }
        let epoch = self.blink_epoch;
        self._blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(530)).await;
                let alive = this
                    .update(cx, |view, cx| {
                        if view.blink_epoch != epoch {
                            return false;
                        }
                        view.blink_on = !view.blink_on;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    pub fn grid_size(&self) -> (u16, u16) {
        let size = self.pty.size();
        (size.num_cols, size.num_lines)
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn exited(&self) -> Option<Option<i32>> {
        self.exited.then_some(self.exit_code)
    }

    /// Keeps the grid as it is while the pane's size is animating; it fits again on release.
    /// Sets the space around the grid; a pane under a header sits tighter.
    pub fn set_padding(&mut self, top: f32, side: f32, bottom: f32, cx: &mut Context<Self>) {
        if self.padding != (top, side, bottom) {
            self.padding = (top, side, bottom);
            cx.notify();
        }
    }

    pub fn hold_size(&mut self, hold: bool, cx: &mut Context<Self>) {
        if self.hold != hold {
            self.hold = hold;
            cx.notify();
        }
    }

    pub fn write(&mut self, bytes: impl Into<Vec<u8>>) {
        self.pty.write(bytes.into());
    }

    /// Sends bytes as if they had been typed.
    pub fn type_input(&mut self, bytes: impl Into<Vec<u8>>, cx: &mut Context<Self>) {
        self.input(bytes.into(), cx);
    }


    /// The last `count` lines of the screen as plain text.
    pub fn screen_lines(&self, count: usize) -> Vec<String> {
        let term = self.pty.term().lock();
        let grid = term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let start = rows.saturating_sub(count);
        (start..rows)
            .map(|row| {
                let line = &grid[Line(row as i32)];
                let mut text: String = (0..cols).map(|c| line[Column(c)].c).collect();
                text.truncate(text.trim_end().len());
                text
            })
            .collect()
    }

    fn on_events(&mut self, events: Vec<Event>, cx: &mut Context<Self>) {
        let mut dirty = false;
        for event in events {
            match event {
                Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => dirty = true,
                Event::Title(title) => {
                    self.title = Some(title);
                    cx.emit(TerminalEvent::Title);
                }
                Event::ResetTitle => {
                    self.title = None;
                    cx.emit(TerminalEvent::Title);
                }
                Event::Bell => cx.emit(TerminalEvent::Bell),
                Event::ClipboardStore(_, text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                Event::PtyWrite(_)
                | Event::ClipboardLoad(..)
                | Event::ColorRequest(..)
                | Event::TextAreaSizeRequest(_)
                | Event::ChildExit(_)
                | Event::Exit => {}
            }
        }
        if dirty {
            cx.emit(TerminalEvent::Output);
            cx.notify();
        }
    }

    fn mode(&self) -> TermMode {
        *self.pty.term().lock().mode()
    }

    fn input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.line.feed(&String::from_utf8_lossy(&bytes));
        if self.line.text.is_empty() {
            self.hint_muted = false;
        }
        {
            let mut term = self.pty.term().lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.pty.write(bytes);
        self.blink_on = true;
        self.blink_epoch += 1;
        cx.notify();
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let text = self.pty.term().lock().selection_to_string();
        match text {
            Some(text) if !text.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            _ => false,
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let image = item.entries().iter().find_map(|entry| match entry {
            gpui::ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        });
        let paths = item.entries().iter().find_map(|entry| match entry {
            gpui::ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
            _ => None,
        });
        if let Some(paths) = paths.filter(|p| !p.is_empty()) {
            self.paste_paths(&paths, cx);
            return;
        }
        if let Some(image) = image {
            if self.agent == Some(Agent::Claude) {
                // Claude Code reads the clipboard itself on its paste key.
                let key = if cfg!(windows) { vec![0x1b, b'v'] } else { vec![0x16] };
                self.input(key, cx);
                return;
            }
            if let Some(file) = save_pasted_image(&image) {
                self.paste_paths(&[file], cx);
            }
            return;
        }
        let Some(text) = item.text() else { return };
        self.paste_text(&text, cx);
    }

    /// Types file paths as the shell or agent expects them, quoted where needed.
    pub fn paste_paths(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let gemini = self.agent == Some(Agent::Gemini);
        let text: String = paths
            .iter()
            .map(|p| {
                let raw = p.display().to_string();
                let quoted = if !raw.contains(char::is_whitespace) && !raw.contains(['\'', '"', '(', ')', '&', ';']) {
                    raw
                } else if cfg!(windows) {
                    format!("\"{raw}\"")
                } else {
                    format!("'{}'", raw.replace('\'', "'\\''"))
                };
                format!("{}{} ", if gemini { "@" } else { "" }, quoted)
            })
            .collect();
        self.paste_text(&text, cx);
    }

    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = if self.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r")
        };
        self.input(bytes.into_bytes(), cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform && !m.control && !m.alt } else { m.control && m.shift };
        if command {
            match ks.key.as_str() {
                "c" => {
                    if self.copy(cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                "v" => {
                    self.paste(cx);
                    cx.stop_propagation();
                    return;
                }
                "k" if cfg!(target_os = "macos") => {
                    self.pty.write(b"\x0c".to_vec());
                    self.pty.term().lock().grid_mut().clear_history();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        if !cfg!(target_os = "macos") && m.control && !m.alt && ks.key == "v" {
            self.paste(cx);
            cx.stop_propagation();
            return;
        }
        if !cfg!(target_os = "macos") && m.control && !m.shift && ks.key == "c" && self.copy(cx) {
            self.pty.term().lock().selection = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        let plain = !m.platform && !m.control && !m.alt && !m.shift && !m.function;
        if plain && matches!(ks.key.as_str(), "tab" | "right" | "escape")
            && let Some(hint) = self.hint()
        {
            if ks.key == "escape" {
                self.hint_muted = true;
                cx.notify();
            } else {
                self.input(hint.into_bytes(), cx);
            }
            cx.stop_propagation();
            return;
        }
        let context = KeyContext { app_cursor: self.mode().contains(TermMode::APP_CURSOR), agent: self.agent };
        if let Some(bytes) = keys::encode(ks, &context) {
            self.marked = None;
            self.input(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn grid_point(&self, position: Point<Pixels>) -> (GridPoint, Side) {
        let Some((cw, ch)) = self.cell else { return (GridPoint::new(Line(0), Column(0)), Side::Left) };
        let term = self.pty.term().lock();
        let x = (position.x - self.origin.x).max(px(0.)) / cw;
        let y = (position.y - self.origin.y).max(px(0.)) / ch;
        let col = (x.floor() as usize).min(term.columns().saturating_sub(1));
        let row = (y.floor() as usize).min(term.screen_lines().saturating_sub(1));
        let offset = term.grid().display_offset() as i32;
        let side = if x.fract() > 0.5 { Side::Right } else { Side::Left };
        (GridPoint::new(Line(row as i32 - offset), Column(col)), side)
    }

    fn mouse_report(&mut self, button: u8, point: GridPoint, pressed: bool, modifiers: gpui::Modifiers) {
        let mode = self.mode();
        let offset = self.pty.term().lock().grid().display_offset() as i32;
        let row = (point.line.0 + offset).max(0) as usize + 1;
        let col = point.column.0 + 1;
        let mods = (modifiers.shift as u8) * 4 + (modifiers.alt as u8) * 8 + (modifiers.control as u8) * 16;
        let code = button + mods;
        let bytes = if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{code};{col};{row}{}", if pressed { 'M' } else { 'm' }).into_bytes()
        } else {
            let code = if pressed { code } else { 3 + mods };
            if col > 222 || row > 222 {
                return;
            }
            vec![0x1b, b'[', b'M', 32 + code, 32 + col as u8, 32 + row as u8]
        };
        self.pty.write(bytes);
    }

    fn wants_mouse(&self, modifiers: gpui::Modifiers) -> bool {
        !modifiers.shift && self.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// The web address under a grid point, if there is one.
    fn link_at(&self, point: GridPoint) -> Option<String> {
        let term = self.pty.term().lock();
        let grid = term.grid();
        let row = &grid[point.line];
        let cols = grid.columns();
        let text: Vec<char> = (0..cols).map(|c| row[Column(c)].c).collect();
        let col = point.column.0.min(cols.saturating_sub(1));
        let is_url_char = |c: char| !c.is_whitespace() && !"\"'<>`|{}^".contains(c);
        let mut start = col;
        while start > 0 && is_url_char(text[start - 1]) {
            start -= 1;
        }
        let mut end = col;
        while end < text.len() && is_url_char(text[end]) {
            end += 1;
        }
        let word: String = text[start..end].iter().collect();
        let begin = word.find("https://").or_else(|| word.find("http://"))?;
        let url = word[begin..].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
        (url.len() > 8).then(|| url.to_string())
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let (point, side) = self.grid_point(event.position);
        let link_modifier = if cfg!(target_os = "macos") { event.modifiers.platform } else { event.modifiers.control };
        if link_modifier && let Some(url) = self.link_at(point) {
            cx.emit(TerminalEvent::Link(url));
            return;
        }
        if self.wants_mouse(event.modifiers) {
            self.mouse_report(0, point, true, event.modifiers);
            self.dragging = true;
            return;
        }
        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        {
            let mut term = self.pty.term().lock();
            term.selection = Some(Selection::new(kind, point, side));
        }
        self.dragging = true;
        if event.click_count >= 2 && self.settings.copy_on_select {
            self.copy(cx);
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.dragging || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (point, side) = self.grid_point(event.position);
        if self.wants_mouse(event.modifiers) {
            if self.mode().intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                self.mouse_report(32, point, true, event.modifiers);
            }
            return;
        }
        if let Some(selection) = self.pty.term().lock().selection.as_mut() {
            selection.update(point, side);
        }
        cx.notify();
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        let (point, _) = self.grid_point(event.position);
        if self.wants_mouse(event.modifiers) {
            self.mouse_report(0, point, false, event.modifiers);
            return;
        }
        let empty = self.pty.term().lock().selection.as_ref().is_none_or(|s| s.is_empty());
        if empty {
            self.pty.term().lock().selection = None;
        } else if self.settings.copy_on_select {
            self.copy(cx);
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, ch)) = self.cell else { return };
        let delta = event.delta.pixel_delta(ch);
        self.scroll_rest += delta.y / ch;
        let lines = self.scroll_rest.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_rest -= lines as f32;
        let mode = self.mode();
        if self.wants_mouse(event.modifiers) {
            let (point, _) = self.grid_point(event.position);
            let button = if lines > 0 { 64 } else { 65 };
            for _ in 0..lines.unsigned_abs().min(10) {
                self.mouse_report(button, point, true, event.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let app = mode.contains(TermMode::APP_CURSOR);
            let seq: &[u8] = match (lines > 0, app) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            self.pty.write(seq.repeat(lines.unsigned_abs() as usize));
        } else {
            self.pty.term().lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn font(&self, bold: bool, italic: bool) -> Font {
        let mut f = font(self.font_family.clone());
        f.fallbacks = ICON_FONTS.get().cloned().flatten();
        if bold {
            f.weight = FontWeight::BOLD;
        }
        if italic {
            f.style = FontStyle::Italic;
        }
        f
    }

    fn measure(&mut self, window: &mut Window) -> (Pixels, Pixels) {
        if let Some(cell) = self.cell {
            return cell;
        }
        let text = window.text_system();
        let id = text.resolve_font(&self.font(false, false));
        let width = text.advance(id, self.font_size, 'm').map(|s| s.width).unwrap_or(self.font_size * 0.6);
        let height = ((text.ascent(id, self.font_size) + text.descent(id, self.font_size).abs()) * self.line_height).ceil();
        let cell = (width, height.max(self.font_size));
        self.cell = Some(cell);
        cell
    }

    /// The skip-permissions flag to suggest in grey after the cursor, if any.
    fn hint(&self) -> Option<String> {
        if !self.settings.flag_hints || self.hint_muted || !self.line.known() || self.line.text.is_empty() {
            return None;
        }
        let mode = self.mode();
        if mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE) {
            return None;
        }
        crate::hints::hint_for(&self.line.text)
    }

    pub fn reset_metrics(&mut self) {
        self.cell = None;
    }

    fn layout(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Frame {
        let (cw, ch) = self.measure(window);
        let (top, side, bottom) = (px(self.padding.0), px(self.padding.1), px(self.padding.2));
        let origin = point(bounds.origin.x + side, bounds.origin.y + top);
        self.origin = origin;
        let cols = ((bounds.size.width - side * 2.) / cw).floor().max(2.) as u16;
        let rows = ((bounds.size.height - top - bottom) / ch).floor().max(1.) as u16;
        if !self.hold {
            self.pty.resize(cols, rows, f32::from(cw) as u16, f32::from(ch) as u16);
        }

        let focused = self.focus.is_focused(window);
        let palette = self.palette.clone();
        let term = self.pty.term().lock();
        let content = term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let selection = content.selection;
        let cursor_point = content.cursor.point;
        let cursor_shape = content.cursor.shape;
        let default_bg = palette.background;
        let sel_color = if focused { palette.selection } else { palette.selection_inactive };

        let mut highlights: Vec<(Match, bool)> = Vec::new();
        if let Some(search) = self.search.as_mut() {
            let top = GridPoint::new(Line(-offset), Column(0));
            let bottom = GridPoint::new(Line(rows as i32 - 1 - offset), Column(term.columns().saturating_sub(1)));
            let current = search.current.clone();
            for m in RegexIter::new(top, bottom, Direction::Right, &term, &mut search.regex).take(500) {
                let is_current = current.as_ref().is_some_and(|c| c.start() == m.start());
                highlights.push((m, is_current));
            }
        }
        let mut backgrounds: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
        let mut spans: Vec<Span> = Vec::new();
        let cell_bounds = |row: usize, col: usize, width: usize| {
            Bounds::new(point(origin.x + cw * col as f32, origin.y + ch * row as f32), size(cw * width as f32, ch))
        };
        let mut push_bg = |row: usize, col: usize, width: usize, color: Hsla| {
            if let Some((last, last_color)) = backgrounds.last_mut() {
                let b = cell_bounds(row, col, width);
                if *last_color == color && last.origin.y == b.origin.y && (last.origin.x + last.size.width - b.origin.x).abs() < px(0.5) {
                    last.size.width += b.size.width;
                    return;
                }
            }
            backgrounds.push((cell_bounds(row, col, width), color));
        };

        for indexed in content.display_iter {
            let cell = indexed.cell;
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let row = (indexed.point.line.0 + offset) as usize;
            let col = indexed.point.column.0;
            let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let bold = cell.flags.contains(Flags::BOLD);
            let mut fg_color = cell.fg;
            if bold {
                fg_color = brighten(fg_color);
            }
            let mut fg = palette.resolve(fg_color, colors);
            let mut bg = match cell.bg {
                Color::Named(NamedColor::Background) => None,
                other => Some(palette.resolve(other, colors)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let new_bg = fg;
                fg = bg.unwrap_or(default_bg);
                bg = Some(new_bg);
            }
            if cell.flags.contains(Flags::DIM) {
                fg.a *= 0.66;
            }
            if selection.is_some_and(|s| s.contains(indexed.point)) {
                bg = Some(sel_color);
            }
            if let Some((_, current)) = highlights.iter().find(|(m, _)| m.contains(&indexed.point)) {
                bg = Some(if *current { crate::colors::rgba(0xf59e0bcc) } else { crate::colors::rgba(0xf5c54266) });
            }
            if let Some(bg) = bg {
                push_bg(row, col, width, bg);
            }
            let hidden = cell.flags.contains(Flags::HIDDEN);
            let c = if hidden { ' ' } else { cell.c };
            let italic = cell.flags.contains(Flags::ITALIC);
            let underline = cell.flags.intersects(Flags::ALL_UNDERLINES);
            let strike = cell.flags.contains(Flags::STRIKEOUT);
            let mut text = String::new();
            text.push(c);
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra.iter());
            }
            let continues = width == 1
                && spans.last().is_some_and(|s| {
                    s.row == row
                        && s.col + s.text.chars().filter(|ch| !is_zero_width(*ch)).count() == col
                        && s.fg == fg
                        && s.bold == bold
                        && s.italic == italic
                        && s.underline == underline
                        && s.strike == strike
                        && !s.text.chars().any(is_wide)
                });
            if continues {
                spans.last_mut().unwrap().text.push_str(&text);
            } else {
                spans.push(Span { row, col, text, fg, bold, italic, underline, strike });
            }
        }

        let mut cursor = None;
        let cursor_row = cursor_point.line.0 + offset;
        let show_cursor = cursor_shape != CursorShape::Hidden && cursor_row >= 0 && (cursor_row as usize) < rows as usize;
        let cursor_char = if show_cursor {
            let cell = &term.grid()[cursor_point];
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            Some((cell.c, wide, cell.flags.contains(Flags::BOLD)))
        } else {
            None
        };
        drop(term);

        let text_system = window.text_system().clone();
        let mut lines = Vec::with_capacity(spans.len());
        for span in spans {
            let trimmed = if span.underline || span.strike { span.text.as_str() } else { span.text.trim_end() };
            if trimmed.is_empty() {
                continue;
            }
            let run = TextRun {
                len: trimmed.len(),
                font: self.font(span.bold, span.italic),
                color: span.fg,
                background_color: None,
                underline: span.underline.then(|| UnderlineStyle { thickness: px(1.), color: Some(span.fg), wavy: false }),
                strikethrough: span.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(span.fg) }),
            };
            let force = (!trimmed.chars().any(is_wide)).then_some(cw);
            let shaped = text_system.shape_line(SharedString::from(trimmed.to_string()), self.font_size, &[run], force);
            lines.push((point(origin.x + cw * span.col as f32, origin.y + ch * span.row as f32), shaped));
        }

        if let Some((c, wide, bold)) = cursor_char {
            let bounds = cell_bounds(cursor_row as usize, cursor_point.column.0, if wide { 2 } else { 1 });
            self.cursor_bounds = Some(bounds);
            let shape = if focused { cursor_shape } else { CursorShape::HollowBlock };
            let glyph = (shape == CursorShape::Block && c != ' ').then(|| {
                let text: SharedString = c.to_string().into();
                let run = TextRun {
                    len: text.len(),
                    font: self.font(bold, false),
                    color: palette.cursor_accent,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                text_system.shape_line(text, self.font_size, &[run], None)
            });
            let blinked_out = focused && self.settings.blink && !self.blink_on;
            if !blinked_out {
                cursor = Some((bounds, shape, glyph));
            }
        } else {
            self.cursor_bounds = None;
        }

        if let (Some(hint), Some(bounds), true) = (self.hint(), self.cursor_bounds, offset == 0 && self.marked.is_none()) {
            let room = (cols as usize).saturating_sub(cursor_point.column.0);
            let hint: String = hint.chars().take(room).collect();
            if hint.chars().count() >= 2 {
                let mut color = palette.foreground;
                color.a *= 0.38;
                let run = TextRun { len: hint.len(), font: self.font(false, false), color, background_color: None, underline: None, strikethrough: None };
                let shaped = text_system.shape_line(hint.into(), self.font_size, &[run], Some(cw));
                lines.push((bounds.origin, shaped));
            }
        }

        if let (Some(marked), Some(bounds)) = (self.marked.clone(), self.cursor_bounds) {
            let run = TextRun {
                len: marked.len(),
                font: self.font(false, false),
                color: palette.foreground,
                background_color: Some(palette.background),
                underline: Some(UnderlineStyle { thickness: px(1.), color: Some(palette.foreground), wavy: false }),
                strikethrough: None,
            };
            let shaped = text_system.shape_line(marked.into(), self.font_size, &[run], None);
            lines.push((bounds.origin, shaped));
        }

        Frame { backgrounds, lines, cursor, line_height: ch }
    }
}

fn save_pasted_image(image: &gpui::Image) -> Option<std::path::PathBuf> {
    let ext = match image.format {
        gpui::ImageFormat::Jpeg => "jpg",
        gpui::ImageFormat::Webp => "webp",
        gpui::ImageFormat::Gif => "gif",
        _ => "png",
    };
    let dir = std::env::temp_dir().join("stepbro-pastes");
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let file = dir.join(format!("pasted-{stamp}.{ext}"));
    std::fs::write(&file, &image.bytes).ok()?;
    Some(file)
}

fn is_wide(c: char) -> bool {
    (c as u32) >= 0x1100 && unicode_wide(c)
}

fn unicode_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 |
        0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD)
}

fn is_zero_width(c: char) -> bool {
    matches!(c as u32, 0x200B..=0x200F | 0x0300..=0x036F | 0xFE00..=0xFE0F | 0x20D0..=0x20FF)
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        if focused != self.was_focused {
            self.was_focused = focused;
            if self.mode().contains(TermMode::FOCUS_IN_OUT) {
                self.pty.write(if focused { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
            }
            self.restart_blink(window, cx);
            if focused {
                cx.emit(TerminalEvent::Focused);
            }
        }
        let entity = cx.entity();
        let focus = self.focus.clone();
        let cursor_color = self.palette.cursor;
        div()
            .id("terminal")
            .size_full()
            .track_focus(&self.focus)
            .key_context("Terminal")
            .cursor_text()
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .on_drop(cx.listener(|view, paths: &gpui::ExternalPaths, window, cx| {
                view.focus.focus(window, cx);
                view.paste_paths(paths.paths(), cx);
            }))
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, window, cx| entity.update(cx, |view, _| view.layout(bounds, window))
                    },
                    move |bounds, frame: Frame, window, cx| {
                        for (rect, color) in &frame.backgrounds {
                            window.paint_quad(fill(*rect, *color));
                        }
                        if let Some((rect, shape, _)) = &frame.cursor {
                            match shape {
                                CursorShape::Block => window.paint_quad(fill(*rect, cursor_color)),
                                CursorShape::Beam => window.paint_quad(fill(
                                    Bounds::new(rect.origin, size(px(2.), rect.size.height)),
                                    cursor_color,
                                )),
                                CursorShape::Underline => window.paint_quad(fill(
                                    Bounds::new(point(rect.origin.x, rect.bottom() - px(2.)), size(rect.size.width, px(2.))),
                                    cursor_color,
                                )),
                                _ => window.paint_quad(gpui::outline(*rect, cursor_color, gpui::BorderStyle::Solid)),
                            }
                        }
                        for (origin, line) in &frame.lines {
                            let _ = line.paint(*origin, frame.line_height, TextAlign::Left, None, window, cx);
                        }
                        if let Some((rect, _, Some(glyph))) = &frame.cursor {
                            let _ = glyph.paint(rect.origin, frame.line_height, TextAlign::Left, None, window, cx);
                        }
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _ignore: bool, _window: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _range: Option<Range<usize>>, text: &str, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if !text.is_empty() {
            self.input(text.as_bytes().to_vec(), cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_string());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(&mut self, _point: Point<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}
