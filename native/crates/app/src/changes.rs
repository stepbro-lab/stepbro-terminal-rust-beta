use gpui::{AnyElement, ClickEvent, Context, FontWeight, Hsla, SharedString, div, prelude::*, px, relative, svg};

use crate::git::{self, ChangedFile, Changes, FileDiff, FileStatus};
use crate::i18n::{tf, tr};
use crate::menu::MenuItem;
use crate::theme::{CARD_RADIUS, Theme, alpha, theme};
use crate::workspace::{Workspace, session_title};

pub struct ChangesPanel {
    pub session: String,
    pub data: Option<Changes>,
    pub selected: Option<String>,
    pub diff: Option<FileDiff>,
    pub busy: bool,
}

fn status_color(status: FileStatus, t: Theme) -> Hsla {
    match status {
        FileStatus::Added => t.success,
        FileStatus::Deleted => t.danger,
        FileStatus::Modified => t.attention,
        FileStatus::Renamed => t.accent,
    }
}

fn status_word(status: FileStatus) -> SharedString {
    tr(match status {
        FileStatus::Added => "Added",
        FileStatus::Deleted => "Deleted",
        FileStatus::Renamed => "Renamed",
        FileStatus::Modified => "Modified",
    })
}

fn split(rel: &str) -> (String, String) {
    match rel.rfind('/') {
        Some(i) => (rel[i + 1..].to_string(), rel[..=i].to_string()),
        None => (rel.to_string(), String::new()),
    }
}

/// Lines added and removed, as Electron shows them: only the sides that changed, "0" when neither did.
fn counts(added: usize, removed: usize, binary: bool, t: Theme) -> AnyElement {
    let mono = |text: String, color| div().font_family("JetBrains Mono").text_size(px(11.)).text_color(color).child(text);
    if binary {
        return div().flex_none().text_size(px(11.)).text_color(t.text_muted).child(tr("binary")).into_any_element();
    }
    div()
        .flex_none()
        .flex()
        .gap(px(4.875))
        .when(added > 0, |d| d.child(mono(format!("+{added}"), t.success)))
        .when(removed > 0, |d| d.child(mono(format!("−{removed}"), t.danger)))
        .when(added == 0 && removed == 0, |d| d.child(mono("0".into(), t.text_muted)))
        .into_any_element()
}

impl Workspace {
    pub(crate) fn open_changes(&mut self, id: &str, cx: &mut Context<Self>) {
        self.changes = Some(ChangesPanel { session: id.to_string(), data: None, selected: None, diff: None, busy: false });
        self.refresh_changes(cx);
    }

    pub(crate) fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.changes.as_mut() else { return };
        let Some(session) = self.sessions.iter().find(|s| s.info.id == panel.session) else { return };
        let (project, since, touched) = (session.info.project.clone(), session.info.created_ms, session.info.changed_files.clone());
        panel.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let data = cx.background_executor().spawn(async move { git::changes(&project, since, &touched) }).await;
            let _ = this.update(cx, |ws, cx| {
                let Some(panel) = ws.changes.as_mut() else { return };
                panel.busy = false;
                let keep = panel.selected.clone().filter(|rel| data.files.iter().any(|f| &f.rel == rel));
                panel.selected = keep.or_else(|| data.files.iter().find(|f| f.by_session).or(data.files.first()).map(|f| f.rel.clone()));
                panel.data = Some(data);
                ws.load_diff(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn load_diff(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.changes.as_ref() else { return };
        let (Some(root), Some(rel)) = (panel.data.as_ref().and_then(|d| d.root.clone()), panel.selected.clone()) else { return };
        let untracked = panel.data.as_ref().and_then(|d| d.files.iter().find(|f| f.rel == rel)).is_some_and(|f| f.untracked);
        cx.spawn(async move |this, cx| {
            let diff = cx.background_executor().spawn({
                let rel = rel.clone();
                async move { git::diff(&root, &rel, untracked) }
            });
            let diff = diff.await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(panel) = ws.changes.as_mut()
                    && panel.selected.as_deref() == Some(rel.as_str())
                {
                    panel.diff = Some(diff);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_file(&mut self, rel: &str, cx: &mut Context<Self>) {
        if let Some(panel) = self.changes.as_mut() {
            panel.selected = Some(rel.to_string());
            panel.diff = None;
        }
        self.load_diff(cx);
        cx.notify();
    }

    fn ask_revert(&mut self, file: &ChangedFile, position: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(root) = self.changes.as_ref().and_then(|p| p.data.as_ref()).and_then(|d| d.root.clone()) else { return };
        let (rel, untracked) = (file.rel.clone(), file.untracked);
        let label = if untracked { tf("Delete {file}", &[("file", &rel)]) } else { tf("Discard changes to {file}", &[("file", &rel)]) };
        let items = vec![
            MenuItem::new(label, move |ws, _, cx| {
                let _ = git::revert(&root, &rel, untracked);
                ws.refresh_changes(cx);
            })
            .danger(),
            MenuItem::new(tr("Keep it"), |_, _, _| {}),
        ];
        self.open_menu(items, position, window, cx);
    }

    fn render_file_row(&self, file: &ChangedFile, selected: bool, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let (name, dir) = split(&file.rel);
        let rel = file.rel.clone();
        let tip: SharedString = format!("{} · {}", status_word(file.status), file.rel).into();
        div()
            .id(SharedString::from(format!("change:{}", file.rel)))
            .h(px(22.75))
            .px(px(9.75))
            .flex()
            .items_center()
            .gap(px(6.5))
            .text_size(px(12.5))
            .when(selected, |d| d.bg(t.bg_active))
            .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
            .on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| ws.select_file(&rel, cx)))
            .child(div().size(px(7.)).flex_none().rounded_full().bg(status_color(file.status, t)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(gpui::StyledText::new(format!("{name}{}", if dir.is_empty() { String::new() } else { format!(" {dir}") })).with_highlights([(
                        name.len()..name.len() + if dir.is_empty() { 0 } else { dir.len() + 1 },
                        gpui::HighlightStyle { color: Some(t.text_muted), ..Default::default() },
                    )]))
                    .text_color(if selected { t.text } else { t.text_secondary }),
            )
            .child(counts(file.added, file.removed, file.binary, t))
            .into_any_element()
    }

    fn render_diff(&self, diff: Option<&FileDiff>, t: Theme) -> AnyElement {
        let hint = |text: SharedString| div().p(px(13.)).text_size(px(12.5)).text_color(t.text_muted).child(text).into_any_element();
        let Some(diff) = diff else { return div().into_any_element() };
        let text = match diff {
            FileDiff::Text(text) => text,
            FileDiff::Binary => return hint(tr("A binary file: there is no text to compare.")),
            FileDiff::Large => return hint(tr("Too large to show here.")),
            FileDiff::Empty => return hint(tr("No differences.")),
        };
        let rows = parse_diff(text);
        if rows.is_empty() {
            return hint(tr("No differences."));
        }
        let last = rows.iter().filter_map(|r| match r {
            Row::Line { old, new, .. } => Some(old.unwrap_or(0).max(new.unwrap_or(0))),
            _ => None,
        }).max().unwrap_or(0);
        // One "ch" of JetBrains Mono at 12 px.
        let ch = 7.2;
        let gutter = (last.to_string().len() + 1) as f32 * ch;
        let shown: Vec<AnyElement> = rows
            .iter()
            .take(MAX_ROWS)
            .map(|row| match row {
                Row::Hunk { line, text } => div()
                    .my(px(4.875))
                    .px(px(9.75))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child(div().w(px(13.)).h(px(1.)).flex_none().bg(t.border_strong))
                    .child(div().flex_none().max_w(relative(0.8)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!(
                        "{}{}",
                        tf("Line {n}", &[("n", &line.to_string())]),
                        if text.is_empty() { String::new() } else { format!(" · {text}") }
                    )))
                    .child(div().flex_1().h(px(1.)).bg(t.border_strong))
                    .into_any_element(),
                Row::Note => div()
                    .pl(px(gutter * 2. + ch * 2. + 12.))
                    .pr(px(9.75))
                    .text_size(px(11.))
                    .italic()
                    .text_color(t.text_muted)
                    .child(tr("No newline at end of file"))
                    .into_any_element(),
                Row::Line { kind, old, new, text } => {
                    let tint = match kind {
                        Kind::Add => Some(t.success),
                        Kind::Del => Some(t.danger),
                        Kind::Ctx => None,
                    };
                    let number = |n: &Option<usize>| n.map(|n| n.to_string()).unwrap_or_default();
                    div()
                        .flex()
                        .when_some(tint, |d, tint| d.bg(alpha(tint, 0.11)))
                        .text_color(if tint.is_some() { t.text } else { t.text_secondary })
                        .child(div().w(px(gutter)).flex_none().pl(px(8.)).flex().justify_end().text_color(alpha(t.text_muted, 0.7)).child(number(old)))
                        .child(div().w(px(gutter)).flex_none().pr(px(3.25)).flex().justify_end().text_color(alpha(t.text_muted, 0.7)).child(number(new)))
                        .child(
                            div()
                                .w(px(ch * 2.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tint.unwrap_or(gpui::transparent_black()))
                                .child(match kind {
                                    Kind::Add => "+",
                                    Kind::Del => "−",
                                    Kind::Ctx => "",
                                }),
                        )
                        .child(div().flex_1().min_w_0().pr(px(9.75)).child(if text.is_empty() { " ".to_string() } else { text.replace('\t', "    ") }))
                        .into_any_element()
                }
            })
            .collect();
        div()
            .py(px(3.25))
            .font_family("JetBrains Mono")
            .text_size(px(12.))
            .line_height(relative(1.55))
            .children(shown)
            .when(rows.len() > MAX_ROWS, |d| d.child(hint(tf("Showing the first {n} lines.", &[("n", &MAX_ROWS.to_string())]))))
            .into_any_element()
    }

    pub(crate) fn render_changes(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.changes.as_ref()?;
        let t = theme(cx);
        let session = self.sessions.iter().find(|s| s.info.id == panel.session)?;
        let title = session_title(&session.info);
        let empty = |text: SharedString| {
            div().flex_1().flex().items_center().justify_center().p(px(19.5)).text_size(px(13.)).text_color(t.text_muted).child(text).into_any_element()
        };
        let body: AnyElement = match &panel.data {
            None => div().flex_1().into_any_element(),
            Some(data) if data.root.is_none() => empty(tr("This folder is not a git repository.")),
            Some(data) if data.files.is_empty() => empty(tr("No changes in this folder.")),
            Some(data) => {
                let (added, removed) = data.files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
                let mine: Vec<&ChangedFile> = data.files.iter().filter(|f| f.by_session).collect();
                let others: Vec<&ChangedFile> = data.files.iter().filter(|f| !f.by_session).collect();
                let group = |title: SharedString, rows: Vec<AnyElement>| {
                    div()
                        .mb(px(3.25))
                        .child(div().px(px(9.75)).pt(px(6.5)).pb(px(1.625)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(title))
                        .children(rows)
                        .into_any_element()
                };
                let mut list: Vec<AnyElement> = vec![div()
                    .px(px(9.75))
                    .pt(px(6.5))
                    .pb(px(3.25))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .text_size(px(11.5))
                    .text_color(t.text_muted)
                    .child(tf(if data.files.len() == 1 { "{n} file changed" } else { "{n} files changed" }, &[("n", &data.files.len().to_string())]))
                    .child(counts(added, removed, false, t))
                    .into_any_element()];
                let selected_rel = panel.selected.as_deref();
                if !mine.is_empty() {
                    let rows = mine.iter().map(|f| self.render_file_row(f, selected_rel == Some(f.rel.as_str()), t, cx)).collect();
                    list.push(group(tr("By this session"), rows));
                }
                if !others.is_empty() {
                    let rows = others.iter().map(|f| self.render_file_row(f, selected_rel == Some(f.rel.as_str()), t, cx)).collect();
                    list.push(group(tr(if mine.is_empty() { "In this folder" } else { "Elsewhere in this folder" }), rows));
                }
                let selected = panel.selected.as_ref().and_then(|rel| data.files.iter().find(|f| &f.rel == rel)).cloned();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(div().id("changes-files").max_h(relative(0.42)).flex_none().overflow_y_scroll().pb(px(3.25)).border_b_1().border_color(t.border).children(list))
                    .children(selected.as_ref().map(|file| {
                        let revert_file = file.clone();
                        let (name, dir) = split(&file.rel);
                        div()
                            .h(px(29.25))
                            .flex_none()
                            .pl(px(9.75))
                            .pr(px(6.5))
                            .flex()
                            .items_center()
                            .gap(px(8.125))
                            .border_b_1()
                            .border_color(t.border)
                            .child(div().size(px(7.)).flex_none().rounded_full().bg(status_color(file.status, t)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .child(gpui::StyledText::new(format!("{name}{}", if dir.is_empty() { String::new() } else { format!(" {dir}") })).with_highlights([
                                        (0..name.len(), gpui::HighlightStyle { font_weight: Some(FontWeight::MEDIUM), color: Some(t.text), ..Default::default() }),
                                        (name.len()..name.len() + if dir.is_empty() { 0 } else { dir.len() + 1 }, gpui::HighlightStyle { color: Some(t.text_muted), ..Default::default() }),
                                    ])),
                            )
                            .child(div().flex_none().text_size(px(11.5)).text_color(t.text_muted).child(status_word(file.status)))
                            .child(counts(file.added, file.removed, file.binary, t))
                            .child(
                                div()
                                    .id("revert")
                                    .ml(px(3.25))
                                    .h(px(30.))
                                    .px(px(14.))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .rounded_full()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .bg(t.elevated)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.bg_hover))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |ws, event: &gpui::MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            ws.ask_revert(&revert_file, event.position, window, cx);
                                        }),
                                    )
                                    .child(tr(if file.untracked { "Delete file" } else { "Discard changes" })),
                            )
                    }))
                    .child(div().id("changes-diff").flex_1().min_h_0().overflow_y_scroll().child(if selected.is_some() {
                        self.render_diff(panel.diff.as_ref(), t)
                    } else {
                        div().p(px(13.)).text_size(px(12.5)).text_color(t.text_muted).child(tr("Pick a file to see what changed.")).into_any_element()
                    }))
                    .into_any_element()
            }
        };
        let icon_button = |id: &'static str, icon: &'static str, size: f32| {
            div()
                .id(id)
                .size(px(26.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .cursor_pointer()
                .hover(|s| s.bg(t.bg_hover))
                .child(svg().path(icon).size(px(size)).text_color(t.text_muted))
        };
        Some(
            div()
                .w(relative(0.44))
                .flex_none()
                .ml(px(6.5))
                .h_full()
                .flex()
                .flex_col()
                .rounded(px(CARD_RADIUS))
                .bg(t.card)
                .overflow_hidden()
                .child(
                    div()
                        .h(px(29.25))
                        .flex_none()
                        .pl(px(9.75))
                        .pr(px(4.875))
                        .flex()
                        .items_center()
                        .gap(px(6.5))
                        .border_b_1()
                        .border_color(t.border)
                        .child(svg().path("icons/file-diff.svg").size(px(14.)).flex_none().text_color(t.text_muted))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(format!("{} · {}", tr("Changes"), title)))
                        .child(icon_button("changes-refresh", "icons/rotate-cw.svg", 13.).on_click(cx.listener(|ws, _, _, cx| ws.refresh_changes(cx))))
                        .child(icon_button("changes-close", "icons/x.svg", 15.).on_click(cx.listener(|ws, _, _, cx| {
                            ws.changes = None;
                            cx.notify();
                        }))),
                )
                .child(body)
                .into_any_element(),
        )
    }
}

const MAX_ROWS: usize = 2500;

enum Kind {
    Ctx,
    Add,
    Del,
}

enum Row {
    Hunk { line: usize, text: String },
    Note,
    Line { kind: Kind, old: Option<usize>, new: Option<usize>, text: String },
}

/// Unified diff text into rows with old and new line numbers, as Electron's DiffView reads it.
fn parse_diff(text: &str) -> Vec<Row> {
    const HEADERS: [&str; 11] =
        ["diff --git", "index ", "--- ", "+++ ", "new file mode", "deleted file mode", "old mode", "new mode", "similarity index", "rename from", "rename to"];
    let mut rows = Vec::new();
    let (mut old, mut new, mut in_hunk) = (0usize, 0usize, false);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("@@ -") {
            let mut parts = rest.splitn(2, " +");
            let o = parts.next().unwrap_or("").split(',').next().and_then(|n| n.parse().ok());
            let tail = parts.next().unwrap_or("");
            let (n, label) = match tail.split_once(" @@") {
                Some((nums, label)) => (nums.split(',').next().and_then(|n| n.parse().ok()), label.trim_start().to_string()),
                None => (None, String::new()),
            };
            if let (Some(o), Some(n)) = (o, n) {
                old = o;
                new = n;
                rows.push(Row::Hunk { line: n, text: label });
                in_hunk = true;
                continue;
            }
        }
        if !in_hunk {
            if HEADERS.iter().any(|h| line.starts_with(h)) {
                continue;
            }
            in_hunk = true;
            old = 1;
            new = 1;
        }
        if line.starts_with('\\') {
            rows.push(Row::Note);
        } else if let Some(text) = line.strip_prefix('+') {
            rows.push(Row::Line { kind: Kind::Add, old: None, new: Some(new), text: text.to_string() });
            new += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            rows.push(Row::Line { kind: Kind::Del, old: Some(old), new: None, text: text.to_string() });
            old += 1;
        } else {
            rows.push(Row::Line { kind: Kind::Ctx, old: Some(old), new: Some(new), text: line.get(1..).unwrap_or("").to_string() });
            old += 1;
            new += 1;
        }
    }
    rows
}
