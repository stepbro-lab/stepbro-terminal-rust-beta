use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use gpui::{AnyElement, Bounds, ClickEvent, Context, FontWeight, Hsla, SharedString, Task, canvas, div, point, prelude::*, px, size};
use stepbro_proto::{SessionInfo, Status};

use crate::i18n::{tf, tr};
use crate::theme::{Theme, theme};
use crate::topito_data::{CLIPS, COLS, Clip, FRAMES, ROWS};
use crate::workspace::{Workspace, session_title};

fn decoded() -> &'static Vec<Vec<u8>> {
    static CELLS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    CELLS.get_or_init(|| {
        FRAMES
            .iter()
            .map(|code| {
                let mut out = Vec::with_capacity(COLS * ROWS);
                let mut count = String::new();
                for c in code.chars() {
                    if c.is_ascii_digit() {
                        count.push(c);
                        continue;
                    }
                    let n = count.parse::<usize>().unwrap_or(1);
                    count.clear();
                    out.extend(std::iter::repeat_n(c as u8, n));
                }
                out
            })
            .collect()
    })
}

pub fn clip(name: &str) -> &'static Clip {
    CLIPS.iter().find(|c| c.name == name).unwrap_or(&CLIPS[0])
}

fn ink(code: u8, t: Theme) -> Option<Hsla> {
    Some(match code {
        b'W' => t.text,
        b'S' => t.text_muted,
        b'D' => t.text_faint,
        b'K' => t.card_solid,
        b'A' => t.accent,
        _ => return None,
    })
}

/// Paints one frame of Topito as a grid of square cells.
pub fn sprite(frame: usize, cell: f32, rows: usize, t: Theme) -> AnyElement {
    let rows = rows.min(ROWS);
    div()
        .w(px(cell * COLS as f32))
        .h(px(cell * rows as f32))
        .flex_none()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let Some(cells) = decoded().get(frame) else { return };
                    for r in 0..rows {
                        for c in 0..COLS {
                            let Some(color) = cells.get(r * COLS + c).and_then(|code| ink(*code, t)) else { continue };
                            window.paint_quad(gpui::fill(
                                Bounds::new(bounds.origin + point(px(c as f32 * cell), px(r as f32 * cell)), size(px(cell), px(cell))),
                                color,
                            ));
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

const TYPING: &[&str] = &["edit", "write", "multiedit", "notebookedit", "apply_patch", "str_replace", "create_file", "replace"];
const READING: &[&str] = &["read", "grep", "glob", "ls", "notebookread", "view", "search_files", "list_files", "read_screen"];
const SEARCHING: &[&str] = &["websearch", "webfetch", "fetch", "browser", "preview_"];

fn clip_for_tool(tool: Option<&str>, agent: &str) -> &'static str {
    let Some(tool) = tool else { return if agent == "claude" { "think" } else { "dig" } };
    let name = tool.rsplit("__").next().unwrap_or(tool).to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    if name.contains("save_note") || name.contains("update_note") || name.contains("todowrite") {
        "note"
    } else if name.contains("report") || name.contains("send_to_session") {
        "letter"
    } else if name == "wait" {
        "coffee"
    } else if starts(TYPING) {
        "type"
    } else if starts(READING) {
        "read"
    } else if starts(SEARCHING) {
        "search"
    } else if name == "task" || name == "agent" {
        "think"
    } else {
        "dig"
    }
}

pub fn ambient(sessions: &[&SessionInfo]) -> &'static str {
    if sessions.iter().any(|s| s.status == Status::NeedsYou) {
        return "peek";
    }
    match sessions.iter().filter(|s| s.status == Status::Working).max_by_key(|s| s.last_output_ms) {
        Some(s) => clip_for_tool(s.tool.as_deref(), s.agent.as_deref().unwrap_or(&s.preset)),
        None => "sleep",
    }
}

pub fn clip_for_mood(mood: &str) -> &'static str {
    match mood {
        "done" => "done",
        "needs_you" => "peek",
        "happy" => "love",
        "thinking" => "think",
        "oops" => "oops",
        "surprised" => "surprise",
        "coffee" => "coffee",
        _ => "hello",
    }
}

pub struct Bubble {
    pub lines: Vec<(SharedString, Option<String>)>,
}

pub struct Corner {
    pub session: String,
    pub message: SharedString,
    pub clip: &'static str,
}

#[derive(Default)]
pub struct Topito {
    pub ambient: &'static str,
    pub moment: Option<&'static str>,
    pub step: usize,
    pub bubble: Option<Bubble>,
    pub corner: Option<Corner>,
    pub corner_step: usize,
    pub statuses: HashMap<String, Status>,
    pub ticker: Option<Task<()>>,
    pub hide: Option<Task<()>>,
}

impl Topito {
    pub fn playing(&self) -> &'static str {
        self.moment.unwrap_or(if self.ambient.is_empty() { "sleep" } else { self.ambient })
    }
}

impl Workspace {
    fn topito_on(&self, cx: &Context<Self>) -> bool {
        crate::prefs::prefs(cx).topito
    }

    /// Reacts to sessions changing: a new agent says hello, a finished one celebrates.
    pub(crate) fn topito_saw(&mut self, info: &SessionInfo, cx: &mut Context<Self>) {
        if !self.topito_on(cx) {
            return;
        }
        let before = self.topito.statuses.insert(info.id.clone(), info.status);
        let moment = match before {
            None if self.synced => Some("hello"),
            Some(Status::Working) if info.status == Status::Done => Some("done"),
            _ => None,
        };
        if let Some(moment) = moment {
            self.play_topito(moment, cx);
        }
        self.refresh_topito(cx);
    }

    pub(crate) fn topito_gone(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.topito.statuses.remove(id).is_some() && self.topito_on(cx) {
            self.play_topito("bye", cx);
        }
    }

    pub(crate) fn refresh_topito(&mut self, cx: &mut Context<Self>) {
        let infos: Vec<&SessionInfo> = self.sessions.iter().map(|s| &s.info).collect();
        let next = ambient(&infos);
        if self.topito.ambient != next {
            self.topito.ambient = next;
            if self.topito.moment.is_none() {
                self.topito.step = 0;
            }
        }
        self.run_topito(cx);
    }

    pub(crate) fn play_topito(&mut self, name: &'static str, cx: &mut Context<Self>) {
        self.topito.moment = Some(name);
        self.topito.step = 0;
        self.run_topito(cx);
        cx.notify();
    }

    fn run_topito(&mut self, cx: &mut Context<Self>) {
        if self.topito.ticker.is_some() || !self.topito_on(cx) {
            return;
        }
        self.topito.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |ws, _| {
                        let playing = clip(ws.topito.playing());
                        let mut ms = playing.frames[ws.topito.step % playing.frames.len()].1 as u64;
                        if let Some(corner) = &ws.topito.corner {
                            let c = clip(corner.clip);
                            ms = ms.min(c.frames[ws.topito.corner_step % c.frames.len()].1 as u64);
                        }
                        ms
                    })
                    .ok();
                let Some(ms) = wait else { break };
                cx.background_executor().timer(Duration::from_millis(ms.max(40))).await;
                let alive = this
                    .update(cx, |ws, cx| {
                        if !ws.topito_on(cx) {
                            ws.topito.ticker = None;
                            return false;
                        }
                        let playing = clip(ws.topito.playing());
                        ws.topito.step += 1;
                        if ws.topito.step >= playing.frames.len() {
                            if ws.topito.moment.take().is_some() {
                                ws.topito.step = 0;
                            } else {
                                ws.topito.step = playing.intro.min(playing.frames.len().saturating_sub(1));
                            }
                        }
                        if let Some(corner) = &ws.topito.corner {
                            let c = clip(corner.clip);
                            ws.topito.corner_step = (ws.topito.corner_step + 1).min(c.frames.len().saturating_sub(1));
                        }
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

    pub(crate) fn ask_topito(&mut self, cx: &mut Context<Self>) {
        let needs: Vec<&SessionInfo> = self.sessions.iter().map(|s| &s.info).filter(|s| s.status == Status::NeedsYou).collect();
        let working = self.sessions.iter().filter(|s| s.info.status == Status::Working).count();
        let done = self.sessions.iter().filter(|s| s.info.status == Status::Done && s.info.unread).count();
        let mut lines: Vec<(SharedString, Option<String>)> = needs
            .iter()
            .take(3)
            .map(|s| (tf("{title} needs you", &[("title", &session_title(s))]), Some(s.id.clone())))
            .collect();
        if needs.len() > 3 {
            lines.push((tf("and {n} more", &[("n", &(needs.len() - 3).to_string())]), None));
        }
        if working > 0 {
            lines.push((if working == 1 { tr("1 agent working") } else { tf("{n} agents working", &[("n", &working.to_string())]) }, None));
        }
        if done > 0 {
            lines.push((if done == 1 { tr("1 finished") } else { tf("{n} finished", &[("n", &done.to_string())]) }, None));
        }
        if lines.is_empty() {
            lines.push((tr("All quiet down here"), None));
        }
        let peek = !needs.is_empty();
        self.topito.bubble = Some(Bubble { lines });
        self.play_topito(if peek { "peek" } else { "hello" }, cx);
        self.topito.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(6500)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.topito.bubble = None;
                cx.notify();
            });
        }));
    }

    pub(crate) fn topito_says(&mut self, session: String, message: String, mood: &str, cx: &mut Context<Self>) {
        if !self.topito_on(cx) {
            return;
        }
        self.topito.corner = Some(Corner { session, message: message.into(), clip: clip_for_mood(mood) });
        self.topito.corner_step = 0;
        self.run_topito(cx);
        self.topito.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(9)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.topito.corner = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn render_topito_dock(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.topito_on(cx) {
            return None;
        }
        let t = theme(cx);
        let playing = clip(if self.topito.corner.is_some() { "away" } else { self.topito.playing() });
        let frame = playing.frames[self.topito.step % playing.frames.len()].0 as usize;
        let bubble = self.topito.bubble.as_ref().map(|bubble| {
            div()
                .absolute()
                .bottom(px(52.))
                .left(px(10.))
                .right(px(10.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(14.))
                .bg(t.elevated)
                .shadow(t.chip())
                .text_size(px(12.))
                .line_height(gpui::relative(1.4))
                .children(bubble.lines.iter().enumerate().map(|(i, (text, session))| {
                    let session = session.clone();
                    div()
                        .id(("topito-line", i))
                        .when(session.is_some(), |d| d.cursor_pointer().font_weight(FontWeight::MEDIUM).hover(|s| s.text_color(t.text)))
                        .text_color(if session.is_some() { t.text_secondary } else { t.text_muted })
                        .on_click(cx.listener(move |ws, _: &ClickEvent, window, cx| {
                            if let Some(id) = &session {
                                ws.activate(id, window, cx);
                                ws.topito.bubble = None;
                            }
                        }))
                        .child(text.clone())
                }))
        });
        Some(
            div()
                .absolute()
                .bottom(px(3.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .children(bubble)
                .child(
                    div()
                        .id("topito-dock")
                        .rounded(px(10.))
                        .cursor_pointer()
                        .on_click(cx.listener(|ws, _, _, cx| ws.ask_topito(cx)))
                        .child(sprite(frame, 3., 15, t)),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_topito_corner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let corner = self.topito.corner.as_ref()?;
        let t = theme(cx);
        let c = clip(corner.clip);
        let frame = c.frames[self.topito.corner_step.min(c.frames.len() - 1)].0 as usize;
        let session = corner.session.clone();
        Some(
            div()
                .id("topito-corner")
                .absolute()
                .right(px(18.))
                .bottom(px(12.))
                .flex()
                .items_end()
                .gap(px(4.))
                .cursor_pointer()
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.topito.corner = None;
                    ws.activate(&session, window, cx);
                }))
                .child(
                    div()
                        .max_w(px(280.))
                        .mb(px(26.))
                        .px(px(11.))
                        .py(px(8.))
                        .rounded(px(14.))
                        .rounded_br(px(4.))
                        .bg(t.elevated)
                        .shadow(t.chip())
                        .text_size(px(12.5))
                        .line_height(gpui::relative(1.4))
                        .child(corner.message.clone()),
                )
                .child(sprite(frame, 4., 20, t))
                .into_any_element(),
        )
    }
}
