use std::rc::Rc;

use gpui::{AnyElement, ClickEvent, Context, FontWeight, SharedString, Window, div, prelude::*, px, relative, svg};
use stepbro_proto::{ClientMsg, Note, now_ms};

use crate::agents::{self, SHELL};
use crate::assets::agent_icon;
use crate::i18n::{tf, tr};
use crate::menu::MenuAction;
use crate::theme::theme;
use crate::prefs::{self, ThemeMode, prefs};
use crate::workspace::{OpenFolder, OpenSettings, Overlay, ToggleSidebar, Workspace, project_name, session_title};

pub(crate) fn time_ago(ms: u64) -> SharedString {
    let minutes = now_ms().saturating_sub(ms) / 60_000;
    match minutes {
        0 => tr("just now"),
        1..=59 => format!("{minutes} min").into(),
        60..=1439 => format!("{} h", minutes / 60).into(),
        _ => format!("{} d", minutes / 1440).into(),
    }
}

#[derive(Clone)]
enum PaletteIcon {
    Svg(&'static str),
    Agent(String),
    Session(String),
}

pub struct PaletteItem {
    group: SharedString,
    icon: PaletteIcon,
    label: SharedString,
    hint: Option<SharedString>,
    action: MenuAction,
}

/// Electron's fuzzy score: letters in order, more for runs and word starts, a little less for long text.
fn score(query: &str, text: &str) -> Option<f32> {
    let (q, t): (Vec<char>, Vec<char>) = (query.to_lowercase().chars().collect(), text.to_lowercase().chars().collect());
    if q.is_empty() {
        return Some(0.);
    }
    let (mut qi, mut s, mut streak) = (0, 0., 0.);
    for ti in 0..t.len() {
        if qi >= q.len() {
            break;
        }
        if t[ti] == q[qi] {
            qi += 1;
            streak += 1.;
            s += 1. + streak * 2.;
            if ti == 0 || matches!(t[ti - 1], ' ' | '\t' | '-' | '_' | '/' | '\\' | '.') {
                s += 6.;
            }
        } else {
            streak = 0.;
        }
    }
    if qi < q.len() {
        return None;
    }
    if t.starts_with(&q) {
        s += 20.;
    }
    Some(s - (t.len().saturating_sub(q.len())) as f32 * 0.05)
}

fn dispatch<A: gpui::Action + Clone>(action: A) -> MenuAction {
    Rc::new(move |_, window: &mut Window, cx| window.dispatch_action(Box::new(action.clone()), cx))
}

impl Workspace {
    fn palette_items(&self, cx: &Context<Self>) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        if let Some(prompts) = &self.palette_prompts {
            for record in prompts {
                let text = record.text.clone();
                let one_line: String = record.text.split_whitespace().collect::<Vec<_>>().join(" ");
                items.push(PaletteItem {
                    group: tr("Prompts you sent"),
                    icon: PaletteIcon::Agent(record.preset.clone()),
                    label: one_line.into(),
                    hint: Some(format!("{} · {}", project_name(&record.project), time_ago(record.ts)).into()),
                    action: Rc::new(move |ws, window, cx| ws.resend_prompt(&text, window, cx)),
                });
            }
            return items;
        }
        if let Some(project) = self.palette_resume.clone() {
            for conversation in self.past_conversations(&project) {
                let (path, id) = (project.clone(), conversation.id.clone());
                let prompts = if conversation.prompts == 1 { "{n} prompt" } else { "{n} prompts" };
                items.push(PaletteItem {
                    group: tr("Past conversations"),
                    icon: PaletteIcon::Agent("claude".into()),
                    label: conversation.title.clone().into(),
                    hint: Some(format!("{} · {}", time_ago(conversation.last_ms), tf(prompts, &[("n", &conversation.prompts.to_string())])).into()),
                    action: Rc::new(move |ws, _, cx| ws.resume_conversation(&path, &id, cx)),
                });
            }
            return items;
        }
        for project in &self.projects {
            for (_, view) in self.project_views(&project.path) {
                for id in view.leaves() {
                    let Some(session) = self.sessions.iter().find(|s| s.info.id == id) else { continue };
                    let session_id = id.clone();
                    items.push(PaletteItem {
                        group: tr("Sessions"),
                        icon: PaletteIcon::Session(id.clone()),
                        label: session_title(&session.info),
                        hint: Some(project.name.clone()),
                        action: Rc::new(move |ws, window, cx| ws.activate(&session_id, window, cx)),
                    });
                }
            }
        }
        for workspace in &self.workspaces {
            let def = workspace.clone();
            let panes = tf(if workspace.panes.len() == 1 { "{n} pane" } else { "{n} panes" }, &[("n", &workspace.panes.len().to_string())]);
            let layout = tr(if workspace.stacked { "stacked" } else { "side by side" });
            items.push(PaletteItem {
                group: tr("Workspaces"),
                icon: PaletteIcon::Svg("icons/layout-grid.svg"),
                label: if workspace.name.trim().is_empty() { "Untitled workspace".into() } else { workspace.name.clone().into() },
                hint: Some(format!("{panes} · {layout}").into()),
                action: Rc::new(move |ws, _, cx| ws.open_workspace(&def, cx)),
            });
        }
        let target = self.active_project().filter(|p| self.projects.iter().any(|x| &x.path == p)).or_else(|| self.projects.first().map(|p| p.path.clone()));
        let target_name = target.as_ref().map(|p| project_name(p));
        let shell_target = target.clone();
        items.push(PaletteItem {
            group: tr("Actions"),
            icon: PaletteIcon::Svg("icons/terminal.svg"),
            label: tr("New shell"),
            hint: Some(target_name.clone().unwrap_or_else(|| "Add a folder first".into())),
            action: Rc::new(move |ws, _, cx| match &shell_target {
                Some(path) => ws.open_session(path, SHELL, cx),
                None => ws.pick_folder(true, cx),
            }),
        });
        for launcher in self.launchers.iter().filter(|l| l.id != SHELL) {
            let (target, id) = (target.clone(), launcher.id.clone());
            items.push(PaletteItem {
                group: tr("Actions"),
                icon: PaletteIcon::Agent(launcher.id.clone()),
                label: tf("New {name} session", &[("name", &launcher.name)]),
                hint: target_name.clone(),
                action: Rc::new(move |ws, _, cx| match &target {
                    Some(path) => ws.open_session(path, &id, cx),
                    None => ws.pick_folder(true, cx),
                }),
            });
        }
        if let Some(project) = target.clone().filter(|p| !self.past_conversations(p).is_empty()) {
            items.push(PaletteItem {
                group: tr("Actions"),
                icon: PaletteIcon::Svg("icons/rotate-ccw.svg"),
                label: tr("Resume a Claude Code conversation…"),
                hint: target_name.clone(),
                action: Rc::new(move |_, window, cx| {
                    let project = project.clone();
                    cx.defer_in(window, move |ws, window, cx| ws.open_resume(project, window, cx));
                }),
            });
        }
        for project in &self.projects {
            let path = project.path.clone();
            items.push(PaletteItem {
                group: tr("Folders"),
                icon: PaletteIcon::Svg("icons/folder-outline.svg"),
                label: project.name.clone(),
                hint: Some(project.path.display().to_string().into()),
                action: Rc::new(move |ws, window, cx| ws.focus_project(&path, window, cx)),
            });
        }
        let t = theme(cx);
        let p = prefs(cx);
        let actions: Vec<(&'static str, SharedString, Option<SharedString>, MenuAction)> = vec![
            ("icons/folder-outline.svg", tr("Add folder…"), None, dispatch(OpenFolder)),
            (
                if t.dark { "icons/sun.svg" } else { "icons/moon.svg" },
                tr(if t.dark { "Switch to light theme" } else { "Switch to dark theme" }),
                None,
                Rc::new(move |_, _, cx| {
                    let dark = theme(cx).dark;
                    prefs::update(cx, |p| p.theme = if dark { ThemeMode::Light } else { ThemeMode::Dark });
                }),
            ),
            ("icons/panel-left.svg", tr(if p.sidebar_open { "Hide sidebar" } else { "Show sidebar" }), None, dispatch(ToggleSidebar)),
            ("icons/settings.svg", tr("Settings"), None, dispatch(OpenSettings)),
            ("icons/sparkles.svg", tr("What’s new"), None, Rc::new(|ws, _, cx| ws.show_whats_new(true, cx))),
            (
                "icons/layout-grid.svg",
                tr("Manage workspaces…"),
                None,
                Rc::new(|ws, _, cx| {
                    ws.settings_page = crate::settings::SettingsPage::Workspaces;
                    ws.settings_open = true;
                    cx.notify();
                }),
            ),
        ];
        for (icon, label, hint, action) in actions {
            items.push(PaletteItem { group: tr("Actions"), icon: PaletteIcon::Svg(icon), label, hint, action });
        }
        if let Some(id) = self.active.clone() {
            items.push(PaletteItem {
                group: tr("Actions"),
                icon: PaletteIcon::Svg("icons/rotate-cw.svg"),
                label: tr("Restart current session"),
                hint: None,
                action: Rc::new(move |ws, _, _| ws.restart_session(&id)),
            });
        }
        items.push(PaletteItem {
            group: tr("Actions"),
            icon: PaletteIcon::Svg("icons/message-square.svg"),
            label: tr("Prompt history…"),
            hint: Some(tr("Re-send something you asked an agent before")),
            action: Rc::new(|_, window, cx| cx.defer_in(window, |ws, window, cx| ws.open_prompts(window, cx))),
        });
        items.push(PaletteItem {
            group: tr("Actions"),
            icon: PaletteIcon::Svg("icons/terminal.svg"),
            label: tr("Restart session host"),
            hint: Some(tr("Sessions keep running")),
            action: Rc::new(|ws, _, _| ws.client.send(ClientMsg::Shutdown)),
        });
        items
    }

    fn filtered_palette(&self, cx: &Context<Self>) -> Vec<PaletteItem> {
        let query = self.palette_input.as_ref().map(|i| i.read(cx).text().trim().to_string()).unwrap_or_default();
        let mut items = self.palette_items(cx);
        if query.is_empty() {
            // One heading per group: an action listed after the folders joins the other actions.
            let mut order: Vec<SharedString> = Vec::new();
            for item in &items {
                if !order.contains(&item.group) {
                    order.push(item.group.clone());
                }
            }
            items.sort_by_key(|item| order.iter().position(|g| g == &item.group));
            return items;
        }
        let mut scored: Vec<(f32, usize, PaletteItem)> = items
            .into_iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let hay = format!("{} {}", item.label, item.hint.clone().unwrap_or_default());
                score(&query, &hay).map(|s| (s, i, item))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    pub(crate) fn run_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.filtered_palette(cx);
        let Some(item) = items.into_iter().nth(self.palette_index) else { return };
        self.close_overlay(window, cx);
        (item.action)(self, window, cx);
    }

    pub(crate) fn move_palette(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.filtered_palette(cx).len();
        if count == 0 {
            return;
        }
        self.palette_index = (self.palette_index as isize + step).clamp(0, count as isize - 1) as usize;
        cx.notify();
    }

    pub(crate) fn render_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = match self.overlay {
            Overlay::None => return None,
            Overlay::Palette => self.render_palette(window, cx),
            Overlay::Notes => self.render_notes(window, cx),
        };
        let t = theme(cx);
        let top = window.viewport_size().height * if self.overlay == Overlay::Palette { 0.12 } else { 0.09 };
        Some(
            div()
                .id("scrim")
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .pt(top)
                .bg(t.scrim)
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|ws, _, window, cx| ws.close_overlay(window, cx)))
                .child(panel)
                .into_any_element(),
        )
    }

    fn palette_icon(&self, icon: &PaletteIcon, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        match icon {
            PaletteIcon::Svg(path) => svg().path(*path).size(px(13.)).text_color(t.text_muted).into_any_element(),
            PaletteIcon::Agent(id) => svg().path(agent_icon(id)).size(px(13.)).text_color(agents::color(id)).into_any_element(),
            PaletteIcon::Session(id) => {
                let Some(session) = self.sessions.iter().find(|s| &s.info.id == id) else { return div().into_any_element() };
                // Without a status the logo sits where the other rows have their icon.
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.875))
                    .when(crate::sidebar::shows_status(session), |d| {
                        d.child(div().size(px(12.)).flex().items_center().justify_center().child(crate::sidebar::status_glyph(session, self.spinner_frame, t)))
                    })
                    .child(svg().path(agent_icon(crate::workspace::shown_preset(&session.info))).size(px(12.)).text_color(t.text_muted))
                    .into_any_element()
            }
        }
    }

    fn render_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let items = self.filtered_palette(cx);
        self.palette_index = self.palette_index.min(items.len().saturating_sub(1));
        let selected = self.palette_index;
        let searching = self.palette_input.as_ref().is_some_and(|i| !i.read(cx).text().trim().is_empty());
        let mut last_group: Option<SharedString> = None;
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, item) in items.into_iter().enumerate() {
            if !searching && last_group.as_ref() != Some(&item.group) {
                rows.push(
                    div()
                        .px(px(13.))
                        .pt(px(6.5))
                        .pb(px(3.25))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_muted)
                        .child(item.group.to_uppercase())
                        .into_any_element(),
                );
            }
            last_group = Some(item.group.clone());
            let action = item.action.clone();
            let icon = self.palette_icon(&item.icon, cx);
            rows.push(
                div()
                    .id(("palette", i))
                    .px(px(13.))
                    .py(px(4.875))
                    .flex()
                    .items_center()
                    .gap(px(8.125))
                    .cursor_pointer()
                    .when(i == selected, |d| d.bg(t.bg_active))
                    .on_hover(cx.listener(move |ws, hovered: &bool, _, cx| {
                        if *hovered && ws.palette_index != i {
                            ws.palette_index = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |ws, _: &ClickEvent, window, cx| {
                        ws.close_overlay(window, cx);
                        action(ws, window, cx);
                    }))
                    .child(div().w(px(26.)).flex_none().flex().items_center().justify_center().child(icon))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.text).child(item.label.clone()))
                    .children(item.hint.clone().map(|h| {
                        div()
                            .flex_shrink(1.)
                            .max_w(relative(0.45))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(11.5))
                            .text_color(t.text_muted)
                            .child(h)
                    }))
                    .into_any_element(),
            );
        }
        let empty = rows.is_empty();
        let height = window.viewport_size().height;
        div()
            .id("palette")
            .key_context("Palette")
            .w(px(560.))
            .max_w(window.viewport_size().width * 0.92)
            .flex()
            .flex_col()
            .rounded(px(18.))
            .bg(t.card_solid)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|ws, _: &crate::workspace::PaletteUp, _, cx| ws.move_palette(-1, cx)))
            .on_action(cx.listener(|ws, _: &crate::workspace::PaletteDown, _, cx| ws.move_palette(1, cx)))
            .child(
                div()
                    .h(px(36.75))
                    .px(px(9.75))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .text_size(px(14.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(svg().path("icons/search.svg").size(px(15.)).text_color(t.text_muted))
                    .children(self.palette_input.clone()),
            )
            .child(
                div()
                    .id("palette-list")
                    .max_h(height * 0.52)
                    .overflow_y_scroll()
                    .py(px(3.25))
                    .children(rows)
                    .when(empty, |d| d.child(div().px(px(13.)).py(px(19.5)).flex().justify_center().text_color(t.text_muted).child(tr("Nothing matches")))),
            )
            .into_any_element()
    }

    fn render_note(&self, note: &Note, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let (toggle_id, delete_id, edit_id) = (note.id.clone(), note.id.clone(), note.id.clone());
        let done = note.done;
        let editing = self.note_edit.as_ref().filter(|(id, _)| id == &note.id).map(|(_, input)| input.clone());
        let who: SharedString = note.preset.as_deref().map(|p| tr(agents::display_name(p))).unwrap_or_else(|| tr("You"));
        let group: SharedString = format!("note-{}", note.id).into();
        div()
            .id(SharedString::from(format!("note:{}", note.id)))
            .group(group.clone())
            .flex()
            .items_start()
            .gap(px(9.75))
            .px(px(9.75))
            .py(px(8.125))
            .rounded(px(12.))
            .hover(|s| s.bg(t.bg_hover))
            .when(done, |d| d.opacity(0.55))
            .child(
                div()
                    .id(SharedString::from(format!("note-check:{}", note.id)))
                    .mt(px(3.))
                    .size(px(13.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border(px(1.5))
                    .border_color(if done { t.accent } else { t.border_strong })
                    .when(done, |d| d.bg(t.accent))
                    .cursor_pointer()
                    .on_click(cx.listener(move |ws, _, _, _| {
                        ws.client.send(ClientMsg::NoteUpdate { id: toggle_id.clone(), text: None, done: Some(!done) });
                    }))
                    .when(done, |d| d.child(svg().path("icons/check.svg").size(px(11.)).text_color(t.on_accent))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.25))
                    .child(match editing {
                        Some(input) => div().h(px(19.)).flex().child(input).into_any_element(),
                        None => div()
                            .id(SharedString::from(format!("note-text:{}", note.id)))
                            .cursor_text()
                            .when(done, |d| d.line_through())
                            .on_click(cx.listener(move |ws, _, window, cx| ws.edit_note(&edit_id, window, cx)))
                            .child(note.text.clone())
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.875))
                            .text_size(px(11.5))
                            .text_color(t.text_faint)
                            .children(note.preset.as_deref().map(|p| svg().path(agent_icon(p)).size(px(11.)).text_color(agents::color(p))))
                            .child(who.clone())
                            .child("·")
                            .child(time_ago(note.created_ms))
                            // A title that only repeats the agent's name adds nothing.
                            .children(note.title.clone().filter(|title| title.as_str() != who.as_ref()).map(|title| div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("· {title}")))),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("note-delete:{}", note.id)))
                    .size(px(26.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(9.))
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .hover(|s| s.bg(t.bg_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |ws, _, _, _| ws.client.send(ClientMsg::NoteDelete { id: delete_id.clone() })))
                    .child(svg().path("icons/trash-2.svg").size(px(13.)).text_color(t.text_muted)),
            )
            .into_any_element()
    }

    fn render_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let mut notes = self.notes.clone();
        notes.sort_by(|a, b| a.done.cmp(&b.done).then(b.created_ms.cmp(&a.created_ms)));
        let open = notes.iter().filter(|n| !n.done).count();
        let done = notes.len() - open;
        let rows: Vec<AnyElement> = notes.iter().map(|n| self.render_note(n, cx)).collect();
        let empty = rows.is_empty() && self.note_draft.is_none();
        let count = |n: usize, one: &str, many: &str| if n == 1 { tr(one).to_string() } else { tf(many, &[("n", &n.to_string())]).to_string() };
        let open_count = count(open, "1 open", "{n} open");
        let counts = if done > 0 { format!("{open_count} · {}", count(done, "1 done", "{n} done")) } else { open_count };
        div()
            .id("notes")
            .w(px(580.))
            .max_w(window.viewport_size().width * 0.92)
            .max_h(window.viewport_size().height * 0.74)
            .flex()
            .flex_col()
            .rounded(px(18.))
            .bg(t.card_solid)
            .border_1()
            .border_color(t.border)
            .shadow(t.pop())
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .px(px(13.))
                    .pt(px(11.375))
                    .pb(px(6.5))
                    .child(svg().path("icons/notebook-pen.svg").size(px(15.)).text_color(t.text_muted))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(tr("Notes")))
                    .child(div().text_size(px(12.5)).text_color(t.text_muted).child(counts))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("new-note")
                            .h(px(28.))
                            .pl(px(9.))
                            .pr(px(11.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded_full()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .bg(t.elevated)
                            .border_1()
                            .border_color(t.border_strong)
                            .hover(|s| s.bg(t.bg_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(|ws, _, window, cx| ws.start_note(window, cx)))
                            .child(svg().path("icons/plus.svg").size(px(14.)).text_color(t.text))
                            .child(tr("New note")),
                    )
                    .child(
                        div()
                            .ml(px(3.25))
                            .id("close-notes")
                            .size(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .hover(|s| s.bg(t.bg_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(|ws, _, window, cx| ws.close_overlay(window, cx)))
                            .child(svg().path("icons/x.svg").size(px(15.)).text_color(t.text_muted)),
                    ),
            )
            .children(self.note_draft.clone().map(|input| {
                div()
                    .px(px(13.))
                    .pb(px(6.5))
                    .child(div().px(px(9.75)).py(px(6.5)).flex().items_center().rounded(px(12.)).bg(t.bg_hover).child(div().flex_1().h(px(18.85)).flex().child(input)))
                    .child(div().mt(px(3.25)).px(px(3.25)).text_size(px(11.5)).text_color(t.text_faint).child(tr("Enter saves · Esc cancels")))
            }))
            .child(
                div()
                    .id("notes-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(6.5))
                    .pb(px(6.5))
                    .children(rows)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .px(px(9.75))
                                .py(px(32.5))
                                .flex()
                                .justify_center()
                                .text_color(t.text_muted)
                                .child(tr("Nothing noted yet. Tell an agent “note that…” or write one yourself.")),
                        )
                    }),
            )
            .child(
                div()
                    .px(px(13.))
                    .py(px(6.5))
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(px(11.5))
                    .text_color(t.text_faint)
                    .child(tr("Claude Code and Codex save here with their save_note tool, and can read, change or remove notes too.")),
            )
            .into_any_element()
    }
}
