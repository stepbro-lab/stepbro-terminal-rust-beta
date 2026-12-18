use std::path::PathBuf;

use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, FontWeight, Hsla, MouseButton, MouseDownEvent, SharedString, StyleRefinement, canvas, div, prelude::*,
    px, svg,
};
use stepbro_proto::Status;

use crate::agents::{self, SHELL};
use crate::row_drop::RowDrop;
use crate::workspace::{DraggedSession, Zone};
use crate::assets::agent_icon;
use crate::i18n::tr;
use crate::prefs::prefs;
use crate::theme::{CARD_RADIUS, ROW_H, ROW_RADIUS, Theme, alpha, theme};
use crate::layout::Layout;
use crate::workspace::{Overlay, Project, Session, Workspace, project_name, session_title, shown_preset};

/// Braille frames of the working spinner, as dot bits.
const SPINNER: [u8; 10] = [0x0b, 0x19, 0x39, 0x38, 0x3c, 0x34, 0x26, 0x27, 0x07, 0x0f];
const DOTS: [(u8, f32, f32); 6] = [(1, 4.5, 3.), (2, 4.5, 7.), (4, 4.5, 11.), (8, 9.5, 3.), (16, 9.5, 7.), (32, 9.5, 11.)];

pub(crate) fn spinner(frame: usize, color: Hsla) -> AnyElement {
    let bits = SPINNER[frame % SPINNER.len()];
    let r = 1.55;
    div()
        .relative()
        .size(px(14.))
        .children(DOTS.iter().map(|(bit, x, y)| {
            div()
                .absolute()
                .left(px(x - r))
                .top(px(y - r))
                .size(px(r * 2.))
                .rounded_full()
                .bg(color)
                .opacity(if bits & bit != 0 { 1. } else { 0.18 })
        }))
        .into_any_element()
}

fn row_action(id: String, icon: &'static str, tip: SharedString, t: Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .size(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .cursor_pointer()
        .hover(|s| s.bg(t.bg_hover))
        .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
        .child(svg().path(icon).size(px(12.)).text_color(t.text_muted))
}

/// Electron's insertion mark above or below a row or a view's box: an accent line with a dot at its start.
fn insert_marker(after: bool, t: Theme) -> AnyElement {
    let line = div().absolute().left(px(22.)).right(px(4.)).h(px(2.)).rounded(px(1.)).bg(t.accent);
    let dot = div().absolute().left(px(17.)).size(px(7.)).rounded_full().bg(t.accent);
    let (line, dot) = if after { (line.bottom(px(-2.)), dot.bottom(px(-4.5))) } else { (line.top(px(-2.)), dot.top(px(-4.5))) };
    // Painted last, so the next row's background does not cover the half that hangs over it.
    gpui::deferred(div().absolute().inset_0().child(line).child(dot)).with_priority(1).into_any_element()
}

/// From one color to another, alpha included.
fn blend(from: Hsla, to: Hsla, amount: f32) -> Hsla {
    let (a, b) = (gpui::Rgba::from(from), gpui::Rgba::from(to));
    let lerp = |x: f32, y: f32| x + (y - x) * amount;
    gpui::Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }.into()
}

/// Whether status_glyph draws anything for the session.
pub(crate) fn shows_status(session: &Session) -> bool {
    let info = &session.info;
    (info.paused && !info.alive) || matches!(info.status, Status::Working | Status::NeedsYou) || (info.status == Status::Done && info.unread)
}

pub(crate) fn status_glyph(session: &Session, frame: usize, t: Theme) -> AnyElement {
    let color = agents::color(shown_preset(&session.info));
    let dot = |c: Hsla, size: f32| div().size(px(size)).rounded_full().bg(c).into_any_element();
    if session.info.paused && !session.info.alive {
        let bar = || div().w(px(2.)).h(px(8.)).rounded(px(1.)).bg(t.text_muted);
        return div().flex().items_center().gap(px(2.)).child(bar()).child(bar()).into_any_element();
    }
    match session.info.status {
        Status::Working => spinner(frame, color),
        Status::NeedsYou => dot(t.attention, 8.),
        Status::Done if session.info.unread => dot(color, 7.),
        _ => div().into_any_element(),
    }
}

impl Workspace {
    fn render_session_row(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let info = &session.info;
        let active = self.active.as_deref() == Some(info.id.as_str());
        let busy = matches!(info.status, Status::Working | Status::NeedsYou) || (info.status == Status::Done && info.unread);
        let title_color = if active {
            t.text
        } else if busy {
            t.text_secondary
        } else if !info.alive {
            t.text_faint
        } else {
            t.text_muted
        };
        let logo_color = if active { t.text } else if busy { t.text_secondary } else { t.text_faint };
        let strong = active || info.status == Status::NeedsYou;
        let group: SharedString = format!("row-{}", info.id).into();
        let (id, menu_id, kill_id, aux_id) = (info.id.clone(), info.id.clone(), info.id.clone(), info.id.clone());
        let dragged = crate::workspace::DraggedSession { id: info.id.clone(), title: session_title(info), icon: agent_icon(shown_preset(info)) };
        let (drop_target, move_target) = (info.id.clone(), info.id.clone());
        let in_box = self.views.iter().any(|v| v.is_split() && v.contains(&info.id));
        let drop = self.row_drop.as_ref().filter(|(_, row, _)| cx.has_active_drag() && row == &info.id).map(|(_, _, drop)| *drop);
        let joining = drop == Some(RowDrop::Join);
        // Moving next to a session in a view marks the view's box instead of the row.
        let marker = match drop {
            Some(RowDrop::Move { after }) if !in_box => Some(after),
            Some(RowDrop::Leave { after, beside: true }) => Some(after),
            _ => None,
        };
        let landing = self.landed.as_ref().filter(|(id, _)| id == &info.id).map(|(_, seq)| *seq);
        let renaming = self.rename.as_ref().filter(|(r, _)| r == &info.id).map(|(_, input)| input.clone());
        let title: AnyElement = match renaming {
            Some(input) => div()
                .flex_1()
                .min_w_0()
                .h(px(21.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .bg(t.input)
                .border_1()
                .border_color(t.accent)
                .child(input)
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(session_title(info))
                .into_any_element(),
        };
        div()
            .id(SharedString::from(format!("session:{}", info.id)))
            .group(group.clone())
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(px(6.5))
            .px(px(8.))
            .rounded(px(ROW_RADIUS))
            .cursor_pointer()
            .text_color(title_color)
            .font_weight(if strong { FontWeight(550.) } else { FontWeight(450.) })
            .when(active, |d| d.bg(t.side_active))
            .when(!active, |d| d.hover(|s| s.bg(t.side_hover).text_color(t.text_secondary)))
            .relative()
            .child(crate::flight::spot(format!("row:{}", info.id), &self.spots))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            // The ring is a border here, so the padding gives back its pixel.
            .when(joining, |d| d.px(px(7.)).bg(alpha(t.accent, 0.16)).border_1().border_color(alpha(t.accent, 0.55)))
            .children(marker.map(|after| insert_marker(after, t)))
            .on_drag_move::<DraggedSession>(cx.listener(move |ws, event: &gpui::DragMoveEvent<DraggedSession>, _, cx| {
                let (bounds, at) = (event.bounds, event.event.position);
                let rel = bounds.contains(&at).then(|| (at.y - bounds.top()) / bounds.size.height);
                let source = event.drag(cx).id.clone();
                ws.row_drag_move(&source, &move_target, rel, cx);
            }))
            .on_drop(cx.listener(move |ws, dragged: &DraggedSession, window, cx| ws.drop_on_row(&dragged.id, &drop_target, window, cx)))
            .on_click(cx.listener(move |ws, event: &ClickEvent, window, cx| {
                ws.close_menu(cx);
                if event.click_count() >= 2 {
                    ws.start_rename(&id, window, cx);
                } else {
                    ws.activate(&id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                    let items = ws.session_menu(&menu_id);
                    ws.open_menu(items, event.position, window, cx);
                }),
            )
            .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _: &MouseDownEvent, _, _| ws.close_session(&aux_id)))
            .child(div().size(px(16.)).flex().flex_none().items_center().justify_center().child(status_glyph(session, self.spinner_frame, t)))
            .child(title)
            .when(info.pinned, |d| d.child(svg().path("icons/pin.svg").size(px(11.)).flex_none().text_color(t.text_muted)))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(svg().path(agent_icon(shown_preset(info))).size(px(13.)).text_color(logo_color))
                    .child(
                        div()
                            .absolute()
                            .top(px(-5.))
                            .right(px(16.))
                            .pl(px(9.75))
                            .pr(px(3.25))
                            .flex()
                            .items_center()
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(row_action(format!("archive:{}", info.id), "icons/archive.svg", tr("Archive"), t).on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                ws.client.send(stepbro_proto::ClientMsg::Archive { id: kill_id.clone() });
                            }))),
                    ),
            )
            .with_animation(
                SharedString::from(format!("land:{}:{}", info.id, landing.unwrap_or(0))),
                // Electron's row-join: 340ms after a 60ms pause, sliding 14px in from the left.
                Animation::new(std::time::Duration::from_millis(if landing.is_some() { 400 } else { 1 })),
                move |row, delta| {
                    if landing.is_none() {
                        return row;
                    }
                    let eased = gpui::ease_out_quint()(((delta * 400. - 60.) / 340.).clamp(0., 1.));
                    row.left(px(-14. * (1. - eased))).opacity(eased)
                },
            )
            .into_any_element()
    }

    /// The box around a view of several sessions. When they come from different folders, each folder's
    /// sessions are grouped under its name.
    fn render_view_box(&self, ids: Vec<String>, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let folder_of = |id: &String| self.project_of(id).map(PathBuf::from);
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in ids.iter().filter_map(folder_of) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        let wide = folders.len() > 1;
        let mut rows: Vec<AnyElement> = Vec::new();
        for folder in &folders {
            if wide {
                let name = self.projects.iter().find(|p| &p.path == folder).map(|p| p.name.clone()).unwrap_or_else(|| project_name(folder).into());
                rows.push(
                    div()
                        .pt(px(2.))
                        .px(px(6.))
                        .text_size(px(10.5))
                        .line_height(px(15.))
                        .text_color(t.text_faint)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name)
                        .into_any_element(),
                );
            }
            for session in ids.iter().filter(|id| folder_of(id).as_ref() == Some(folder)).filter_map(|id| self.sessions.iter().find(|s| &s.info.id == id)) {
                rows.push(self.render_session_row(session, cx));
            }
        }
        let on = self.active.as_ref().is_some_and(|a| ids.contains(a));
        let box_group: SharedString = format!("view-box-{}", ids[0]).into();
        let first = ids[0].clone();
        // A loose session moving to the edge of this view is marked on the box.
        let marker = self
            .row_drop
            .as_ref()
            .filter(|(from, row, _)| cx.has_active_drag() && ids.contains(row) && !ids.contains(from))
            .and_then(|(_, _, drop)| match drop {
                RowDrop::Move { after } => Some(*after),
                _ => None,
            });
        let landing = self.landed.as_ref().filter(|(id, _)| ids.contains(id)).map(|(_, seq)| *seq);
        let (border, fill) = (alpha(t.text, if on { 0.16 } else { 0.08 }), alpha(t.text, 0.03));
        let members = ids.clone();
        div()
            .group(box_group.clone())
            .relative()
            .my(px(2.))
            .mx(px(-3.))
            .p(px(2.))
            .rounded(px(ROW_RADIUS + 3.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .flex()
            .flex_col()
            .children(rows)
            .children(marker.map(|after| insert_marker(after, t)))
            // Dropped inside its own box a session stays put; from elsewhere it leaves its view.
            .on_drop(cx.listener(move |ws, dragged: &DraggedSession, _, cx| {
                if members.contains(&dragged.id) {
                    ws.row_drop = None;
                    cx.notify();
                } else {
                    ws.drop_on_list(&dragged.id, cx);
                }
            }))
                            .child(
                                div()
                                    .id(SharedString::from(format!("ungroup-{first}")))
                                    .absolute()
                                    .top(px(3.))
                                    .right(px(5.))
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .invisible()
                                    .group_hover(box_group, |s| s.visible())
                                    .hover(|s| s.bg(t.bg_hover))
                                    .cursor_pointer()
                                    .tooltip(|_, cx| crate::workspace::tooltip(tr("Ungroup: each session on its own"), cx))
                                    .on_click(cx.listener(move |ws, _, _, cx| {
                                        cx.stop_propagation();
                                        ws.ungroup(&first, cx);
                                    }))
                                    .child(svg().path("icons/ungroup.svg").size(px(12.)).text_color(t.text_muted)),
                            )
            .with_animation(
                SharedString::from(format!("box:{}:{}", ids[0], landing.unwrap_or(0))),
                // Electron's box-in: the box lights up in the app color as the session joins it, then settles.
                Animation::new(std::time::Duration::from_millis(if landing.is_some() { 380 } else { 1 })),
                move |el, delta| {
                    if landing.is_none() {
                        return el;
                    }
                    let eased = gpui::ease_out_quint()(delta);
                    el.opacity(0.5 + 0.5 * eased).bg(blend(alpha(t.accent, 0.18), fill, eased)).border_color(blend(alpha(t.accent, 0.6), border, eased))
                },
            )
            .into_any_element()
    }

    fn render_project(&self, project: &Project, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let (path, menu_path, add_path): (PathBuf, PathBuf, PathBuf) = (project.path.clone(), project.path.clone(), project.path.clone());
        let is_active_project = self.active_project().as_deref() == Some(project.path.as_path());
        let open = !project.collapsed;
        let sessions: Vec<AnyElement> = if open {
            let views: Vec<Vec<String>> = self.project_views(&project.path).into_iter().map(|(_, v)| v.leaves()).collect();
            views
                .into_iter()
                .map(|ids| {
                    if ids.len() > 1 {
                        return self.render_view_box(ids, cx);
                    }
                    let rows: Vec<AnyElement> = ids
                        .iter()
                        .filter_map(|id| self.sessions.iter().find(|s| &s.info.id == id))
                        .map(|s| self.render_session_row(s, cx))
                        .collect();
                    div().flex().flex_col().children(rows).into_any_element()
                })
                .collect()
        } else {
            Vec::new()
        };
        let group_name: SharedString = format!("project-{}", project.path.display()).into();
        div()
            .mb(px(3.25))
            .flex()
            .flex_col()
            .child(
                div()
                    .id(SharedString::from(format!("project:{}", project.path.display())))
                    .group(group_name.clone())
                    .h(px(ROW_H))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .px(px(8.))
                    .rounded(px(ROW_RADIUS))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.side_hover))
                    .on_click(cx.listener(move |ws, _: &ClickEvent, _window, cx| {
                        ws.close_menu(cx);
                        ws.toggle_project(&path, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                            let items = ws.project_menu(&menu_path);
                            ws.open_menu(items, event.position, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(if open { "icons/folder-open.svg" } else { "icons/folder.svg" })
                                    .size(px(15.))
                                    .text_color(t.text_muted)
                                    .group_hover(group_name.clone(), |s| s.invisible()),
                            )
                            .child(
                                div().absolute().invisible().group_hover(group_name.clone(), |s| s.visible()).child(
                                    svg()
                                        .path("icons/chevron-right.svg")
                                        .size(px(13.))
                                        .text_color(t.text_muted)
                                        .when(open, |s| s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2)))),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_active_project { t.text } else { t.text_secondary })
                            .when(self.strip_open.as_deref() == Some(project.path.as_path()), |d| d.opacity(0.))
                            .child(project.name.clone()),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(22.75))
                            .h(px(19.5))
                            .flex_none()
                            .invisible()
                            .group_hover(group_name, |s| s.visible())
                            .when(self.strip_open.as_deref() == Some(project.path.as_path()), |d| d.visible())
                            .child(self.render_quick_strip(&add_path, cx)),
                    ),
            )
            .children(sessions)
            .when(open, |d| d.children(self.render_archived_rows(&project.path, cx)))
            .into_any_element()
    }

    /// The folder's archived sessions, newest first, as many as the preference shows.
    fn render_archived_rows(&self, project: &std::path::Path, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let mut list: Vec<&stepbro_proto::ArchivedSession> = self.archived.iter().filter(|a| a.info.project == project).collect();
        if list.is_empty() {
            return Vec::new();
        }
        list.sort_by(|a, b| b.archived_ms.cmp(&a.archived_ms));
        let limit = prefs(cx).archived_shown;
        let all = self.archived_all.contains(project);
        let shown = if all { list.len() } else { list.len().min(limit) };
        let mut rows: Vec<AnyElement> = list[..shown]
            .iter()
            .map(|a| {
                let info = &a.info;
                let group: SharedString = format!("arow-{}", info.id).into();
                let (restore, delete) = (info.id.clone(), info.id.clone());
                let resumes = crate::workspace::can_resume(info);
                div()
                    .id(SharedString::from(format!("archived:{}", info.id)))
                    .group(group.clone())
                    .h(px(ROW_H))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .px(px(8.))
                    .rounded(px(ROW_RADIUS))
                    .text_color(t.text_faint)
                    .hover(|s| s.bg(t.side_hover))
                    .child(div().size(px(16.)).flex_none())
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(session_title(info)))
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg().path(agent_icon(shown_preset(info))).size(px(13.)).text_color(t.text_faint))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-5.))
                                    .right(px(16.))
                                    .pl(px(9.75))
                                    .pr(px(3.25))
                                    .flex()
                                    .items_center()
                                    .gap(px(1.625))
                                    .invisible()
                                    .group_hover(group, |s| s.visible())
                                    .child(
                                        row_action(format!("restore:{restore}"), "icons/rotate-ccw.svg", tr(if resumes { "Restore and resume conversation" } else { "Restore" }), t)
                                            .on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                                                cx.stop_propagation();
                                                ws.restore_archived(&restore, cx);
                                            })),
                                    )
                                    .child(row_action(format!("delete:{delete}"), "icons/x.svg", tr("Delete"), t).on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        ws.client.send(stepbro_proto::ClientMsg::DeleteArchived { id: delete.clone() });
                                    }))),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        let hidden = list.len() - shown;
        if hidden > 0 || (all && list.len() > limit) {
            let folder = project.to_path_buf();
            let label = match hidden {
                0 => tr("Show fewer"),
                1 => tr("1 more archived"),
                n => crate::i18n::tf("{n} more archived", &[("n", &n.to_string())]),
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("archived-more:{}", project.display())))
                    .h(px(ROW_H))
                    .pl(px(30.5))
                    .flex()
                    .items_center()
                    .rounded(px(ROW_RADIUS))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(t.text_faint)
                    .hover(|s| s.bg(t.side_hover))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        if !ws.archived_all.remove(&folder) {
                            ws.archived_all.insert(folder.clone());
                        }
                        cx.notify();
                    }))
                    .child(label)
                    .into_any_element(),
            );
        }
        rows
    }

    /// The chips that open a session in a folder with one click: +, each agent, and the shell.
    fn render_quick_strip(&self, path: &std::path::Path, cx: &mut Context<Self>) -> AnyElement {
        const CHIP: f32 = 22.;
        let t = theme(cx);
        let width = prefs(cx).sidebar_width.clamp(180., 420.);
        let fit = (((width - 58. - 6. + 1.) / (CHIP + 1.)).floor() as usize).max(2);
        let agents: Vec<agents::Launcher> = self.launchers.iter().filter(|l| l.id != SHELL).take(fit.saturating_sub(2)).cloned().collect();
        let chips = agents.len() + 2;
        let full = chips as f32 * CHIP + (chips - 1) as f32 * 1. + 6.;
        let open = self.strip_open.as_deref() == Some(path);
        let chip = |key: String, tip: SharedString| {
            div()
                .id(SharedString::from(key))
                .size(px(CHIP))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.bg(t.side_press).text_color(t.text))
                .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
        };
        let plus_path = path.to_path_buf();
        let mut children: Vec<AnyElement> = vec![
            chip(format!("quick-plus-{}", path.display()), tr("New session"))
                .bg(t.side_hover)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let items = ws.new_session_menu(&plus_path);
                        ws.open_menu(items, ev.position, window, cx);
                    }),
                )
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(svg().path("icons/plus.svg").size(px(14.)).text_color(t.text_muted))
                .into_any_element(),
        ];
        for launcher in agents.iter().rev() {
            let (open_path, id) = (path.to_path_buf(), launcher.id.clone());
            let mark: AnyElement = if launcher.id.starts_with("custom-") {
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight(650.))
                    .child(launcher.name.trim().chars().next().unwrap_or('?').to_uppercase().to_string())
                    .into_any_element()
            } else {
                svg().path(agent_icon(&launcher.id)).size(px(13.)).text_color(t.text_muted).into_any_element()
            };
            children.push(
                chip(format!("quick-{}-{}", launcher.id, path.display()), crate::i18n::tf("New {name} session", &[("name", &launcher.name)]))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.open_session(&open_path, &id, cx);
                    }))
                    .child(mark)
                    .into_any_element(),
            );
        }
        let shell_path = path.to_path_buf();
        children.push(
            chip(format!("quick-shell-{}", path.display()), tr("New shell"))
                .on_click(cx.listener(move |ws, _, _, cx| {
                    cx.stop_propagation();
                    ws.open_session(&shell_path, SHELL, cx);
                }))
                .child(svg().path(agent_icon(SHELL)).size(px(13.)).text_color(t.text_muted))
                .into_any_element(),
        );
        let hover_path = path.to_path_buf();
        let (from, to) = if open { (28., full) } else { (full, 28.) };
        div()
            .id(SharedString::from(format!("quick-strip-{}", path.display())))
            .absolute()
            .top(px(-2.25))
            .right_0()
            .h(px(24.))
            .px(px(3.))
            .flex()
            .flex_row_reverse()
            .items_center()
            .gap(px(1.))
            .rounded(px(9.))
            .overflow_hidden()
            .when(open, |d| d.bg(t.side_hover))
            .on_hover(cx.listener(move |ws, hovered: &bool, _, cx| {
                let next = hovered.then(|| hover_path.clone());
                if ws.strip_open != next && (*hovered || ws.strip_open.as_deref() == Some(hover_path.as_path())) {
                    ws.strip_open = next;
                    cx.notify();
                }
            }))
            .children(children)
            .with_animation(
                SharedString::from(format!("quick-strip-{}-{open}", path.display())),
                Animation::new(std::time::Duration::from_millis(280)).with_easing(gpui::ease_out_quint()),
                move |el, delta| el.w(px(from + (to - from) * delta)),
            )
            .into_any_element()
    }

    pub(crate) fn fab(&self, id: &'static str, icon: &'static str, tooltip: SharedString, t: Theme) -> gpui::Stateful<gpui::Div> {
        let _ = tooltip;
        div()
            .id(id)
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(alpha(t.text, 0.07))
            .border_1()
            .border_color(alpha(t.text, 0.07))
            .hover(|s| s.bg(alpha(t.text, 0.12)))
            .child(svg().path(icon).size(px(16.)).text_color(t.text_secondary))
    }

    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let width = prefs(cx).sidebar_width.clamp(180., 420.);
        let projects: Vec<AnyElement> = self.projects.iter().map(|p| self.render_project(p, cx)).collect();
        div()
            .relative()
            .child(crate::flight::spot("sidebar".into(), &self.spots))
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .on_drop(cx.listener(|ws, paths: &gpui::ExternalPaths, _, cx| {
                for path in paths.paths() {
                    if path.is_dir() {
                        ws.add_project(path.clone(), cx);
                    }
                }
            }))
            .child(
                div()
                    .id("projects")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .on_drop(cx.listener(|ws, dragged: &DraggedSession, _, cx| ws.drop_on_list(&dragged.id, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|ws, event: &MouseDownEvent, window, cx| {
                            let items = ws.sidebar_menu();
                            ws.open_menu(items, event.position, window, cx);
                        }),
                    )
                    .pt(px(3.25))
                    .pl(px(3.25))
                    .pr(px(6.5))
                    .children(projects),
            )
            .child(
                div()
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(4.25))
                    .pr(px(6.5))
                    .pb(px(4.5))
                    .pt(px(6.))
                    .child(self.fab("add-project", "icons/plus.svg", tr("Add folder"), t).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            ws.pick_folder(true, cx);
                        }),
                    ))
                    .child(div().flex_1())
                    .child(self.fab("settings", "icons/settings.svg", tr("Settings"), t).on_click(cx.listener(|ws, _, _, cx| {
                        ws.settings_open = true;
                        ws.overlay = Overlay::None;
                        cx.notify();
                    })))
                    .children(self.render_topito_dock(cx)),
            )
    }

    fn icon_button(&self, id: SharedString, icon: &'static str, size: f32, t: Theme) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .size(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover))
            .active(|s| s.bg(t.bg_active))
            .child(svg().path(icon).size(px(size)).text_color(t.text_muted))
    }

    fn header_pill(&self, id: SharedString, icon: &'static str, label: SharedString, on: bool, t: Theme) -> gpui::Stateful<gpui::Div> {
        let (bg, fg) = if on { (t.accent, t.on_accent) } else { (alpha(t.accent, if t.dark { 0.16 } else { 0.14 }), t.accent) };
        div()
            .id(id)
            .h(px(19.5))
            .pl(px(6.5))
            .pr(px(8.125))
            .flex()
            .items_center()
            .gap(px(4.875))
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .child(svg().path(icon).size(px(12.)).text_color(fg))
            .child(label)
    }

    /// Find in the terminal: the query with how many it found, previous, next and close.
    fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let input = self.search_input.clone()?;
        let t = theme(cx);
        let typed = !input.read(cx).text().is_empty();
        let hits = self.active_view().and_then(|v| v.read(cx).search_hits());
        let label: Option<SharedString> = match (typed, hits) {
            (false, _) | (true, None) => None,
            (true, Some((_, 0))) => Some(tr("No results")),
            (true, Some((i, n))) => Some(format!("{}/{n}", i + 1).into()),
        };
        let small = |id: &'static str, icon: &'static str, tip: &'static str| {
            div()
                .id(id)
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(t.bg_hover))
                .tooltip(move |_, cx| crate::workspace::tooltip(tr(tip), cx))
                .child(svg().path(icon).size(px(14.)).text_color(t.text_muted))
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    div()
                        .relative()
                        .w(px(220.))
                        .h(px(24.))
                        .pl(px(10.))
                        .pr(px(45.5))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(t.input)
                        .border_1()
                        .border_color(if self.search_miss { t.danger } else { t.border_strong })
                        .text_size(px(12.5))
                        .child(input)
                        .children(label.map(|l| div().absolute().top_0().bottom_0().right(px(8.)).flex().items_center().text_size(px(11.5)).text_color(t.text_muted).child(l))),
                )
                .child(small("find-prev", "icons/arrow-up.svg", "Previous (Shift+Enter)").on_click(cx.listener(|ws, _, _, cx| ws.search_step(false, cx))))
                .child(small("find-next", "icons/arrow-down.svg", "Next (Enter)").on_click(cx.listener(|ws, _, _, cx| ws.search_step(true, cx))))
                .child(small("find-close", "icons/x.svg", "Close (Esc)").on_click(cx.listener(|ws, _, window, cx| ws.close_search(window, cx))))
                .into_any_element(),
        )
    }

    /// The bar above a pane when a view shows more than one: what it is, and what can be done to it.
    fn render_pane_header(&self, session: &Session, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let info = &session.info;
        let id = info.id.clone();
        let renaming = self.rename.as_ref().filter(|(r, _)| r == &info.id).map(|(_, input)| input.clone());
        let title: AnyElement = match renaming {
            Some(input) => div()
                .flex_1()
                .min_w_0()
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .bg(t.input)
                .border_1()
                .border_color(t.accent)
                .child(input)
                .into_any_element(),
            None => {
                let rename_id = id.clone();
                div()
                    .id(SharedString::from(format!("pane-title-{id}")))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .on_click(cx.listener(move |ws, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            ws.start_rename(&rename_id, window, cx);
                        }
                    }))
                    .child(session_title(info))
                    .into_any_element()
            }
        };
        let changes_open = self.changes.as_ref().is_some_and(|c| c.session == id);
        let preview_open = self.preview.as_ref().is_some_and(|p| p.session == id);
        let changed = info.changed_files.len();
        let mut pills: Vec<AnyElement> = Vec::new();
        if let Some(url) = info.preview_url.clone() {
            let (pid, target) = (id.clone(), url.clone());
            let label: SharedString = url.trim_start_matches("http://").trim_start_matches("https://").to_string().into();
            pills.push(
                self.header_pill(format!("pill-preview-{id}").into(), "icons/globe.svg", label, preview_open, t)
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        if ws.preview.as_ref().is_some_and(|p| p.session == pid) {
                            ws.close_preview(cx);
                        } else {
                            ws.open_preview(&pid, &target, window, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        if changed > 0 {
            let cid = id.clone();
            let label = crate::i18n::tf(if changed == 1 { "{n} file" } else { "{n} files" }, &[("n", &changed.to_string())]);
            pills.push(
                self.header_pill(format!("pill-changes-{id}").into(), "icons/file-diff.svg", label, changes_open, t)
                    .on_click(cx.listener(move |ws, _, _, cx| ws.toggle_changes(&cid, cx)))
                    .into_any_element(),
            );
        }
        let mut buttons: Vec<AnyElement> = Vec::new();
        if changed == 0 {
            let cid = id.clone();
            buttons.push(
                self.icon_button(format!("pane-changes-{id}").into(), "icons/file-diff.svg", 14., t)
                    .on_click(cx.listener(move |ws, _, _, cx| ws.toggle_changes(&cid, cx)))
                    .into_any_element(),
            );
        }
        let fid = id.clone();
        if focused && let Some(bar) = self.render_find_bar(cx) {
            buttons.push(bar);
        } else {
            buttons.push(
            self.icon_button(format!("pane-find-{id}").into(), "icons/search.svg", 14., t)
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.activate(&fid, window, cx);
                    window.dispatch_action(Box::new(crate::workspace::FindInTerminal), cx);
                }))
                .into_any_element(),
            );
        }
        if info.paused && !info.alive {
            let rid = id.clone();
            buttons.push(
                self.icon_button(format!("pane-resume-{id}").into(), "icons/play.svg", 14., t)
                    .on_click(cx.listener(move |ws, _, _, _| ws.restart_session(&rid)))
                    .into_any_element(),
            );
        } else if crate::workspace::can_suspend(info) {
            let pid = id.clone();
            buttons.push(
                self.icon_button(format!("pane-pause-{id}").into(), "icons/pause.svg", 14., t)
                    .on_click(cx.listener(move |ws, _, _, _| ws.pause_session(&pid)))
                    .into_any_element(),
            );
        }
        let did = id.clone();
        buttons.push(
            self.icon_button(format!("pane-detach-{id}").into(), "icons/ungroup.svg", 14., t)
                .on_click(cx.listener(move |ws, _, _, cx| ws.detach_session(&did, cx)))
                .into_any_element(),
        );
        let mid = id.clone();
        buttons.push(
            self.icon_button(format!("pane-more-{id}").into(), "icons/ellipsis.svg", 15., t)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let items = ws.pane_menu(&mid);
                        let at = gpui::point(event.position.x + px(13.), event.position.y + px(17.));
                        ws.open_menu_at(items, at, gpui::Anchor::TopRight, window, cx);
                    }),
                )
                .into_any_element(),
        );
        let xid = id.clone();
        buttons.push(
            self.icon_button(format!("pane-close-{id}").into(), "icons/x.svg", 15., t)
                .on_click(cx.listener(move |ws, _, _, _| ws.close_session(&xid)))
                .into_any_element(),
        );
        let dragged = DraggedSession { id: id.clone(), title: session_title(info), icon: agent_icon(shown_preset(info)) };
        div()
            .id(SharedString::from(format!("pane-header-{id}")))
            .h(px(29.25))
            .flex_none()
            .pl(px(9.75))
            .pr(px(4.875))
            .flex()
            .items_center()
            .gap(px(6.5))
            .border_b_1()
            .border_color(t.border)
            .opacity(if focused { 1. } else { 0.75 })
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .child(div().size(px(14.)).flex_none().flex().items_center().justify_center().child(status_glyph(session, self.spinner_frame, t)))
            .child(title)
            .when(info.pinned, |d| d.child(svg().path("icons/pin.svg").size(px(12.)).flex_none().text_color(t.text_muted)))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(8.125))
                    .when(!pills.is_empty(), |d| d.child(div().flex().items_center().gap(px(3.25)).children(pills)))
                    .child(div().flex().items_center().gap(px(1.625)).children(buttons)),
            )
            .into_any_element()
    }

    /// The strip at the bottom of a pane whose program ended or was paused.
    fn render_ended_bar(&self, session: &Session, cx: &mut Context<Self>) -> Option<AnyElement> {
        let info = &session.info;
        if info.alive {
            return None;
        }
        let t = theme(cx);
        let id = info.id.clone();
        let button = |key: String, label: SharedString, primary: bool| {
            div()
                .id(SharedString::from(key))
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded_full()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.accent).text_color(t.on_accent))
                .when(!primary, |d| d.bg(t.elevated).text_color(t.text).border_1().border_color(t.border_strong).hover(|s| s.bg(t.bg_hover)))
                .child(label)
        };
        let (text, actions): (SharedString, Vec<AnyElement>) = if info.paused {
            let rid = id.clone();
            (
                tr("Paused. It isn’t using memory until you resume it."),
                vec![button(format!("bar-resume-{id}"), tr("Resume"), true).on_click(cx.listener(move |ws, _, _, _| ws.restart_session(&rid))).into_any_element()],
            )
        } else {
            let (rid, cid) = (id.clone(), id.clone());
            let text = match info.exit_code {
                Some(code) => crate::i18n::tf("Process exited with code {code}.", &[("code", &code.to_string())]),
                None => tr("Process exited."),
            };
            let restart = tr(if crate::workspace::can_resume(info) { "Restart and resume conversation" } else { "Restart" });
            (
                text,
                vec![
                    button(format!("bar-restart-{id}"), restart, false).on_click(cx.listener(move |ws, _, _, _| ws.restart_session(&rid))).into_any_element(),
                    button(format!("bar-close-{id}"), tr("Close"), false).on_click(cx.listener(move |ws, _, _, _| ws.close_session(&cid))).into_any_element(),
                ],
            )
        };
        Some(
            div()
                .absolute()
                .left(px(6.5))
                .right(px(6.5))
                .bottom(px(6.5))
                .px(px(8.75))
                .py(px(5.5))
                .flex()
                .items_center()
                .gap(px(9.75))
                .rounded(px(9.75))
                .bg(t.overlay)
                .border_1()
                .border_color(t.border)
                .shadow(t.card_shadow())
                .text_size(px(12.5))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.text_muted).child(text))
                .children(actions)
                .into_any_element(),
        )
    }

    fn render_pane(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let multi = self.views.iter().any(|v| v.contains(id) && v.is_split());
        let focused = self.active.as_deref() == Some(id);
        let session = self.sessions.iter().find(|s| s.info.id == id);
        let header = session.filter(|_| multi).map(|s| self.render_pane_header(s, focused, cx));
        if let Some(view) = self.view_of(id) {
            let (top, side, bottom) = if multi { (6.5, 9.75, 8.125) } else { (stepbro_term::PADDING, stepbro_term::PADDING, stepbro_term::PADDING) };
            view.update(cx, |view, cx| view.set_padding(top, side, bottom, cx));
        }
        let find = (!multi && focused).then(|| self.render_find_bar(cx)).flatten().map(|bar| {
            // The field and buttons sit 4px inside the pill, with radii that follow its curve.
            div()
                .absolute()
                .left(px(9.75))
                .top(px(6.5))
                .h(px(32.))
                .px(px(4.))
                .flex()
                .items_center()
                .rounded_full()
                .bg(t.elevated)
                .shadow(t.chip())
                .child(bar)
        });
        let ended = session.and_then(|s| self.render_ended_bar(s, cx));
        let (move_id, drop_id) = (id.to_string(), id.to_string());
        let zone = self.drop_zone.as_ref().filter(|(pane, _)| pane == id && cx.has_active_drag()).map(|(_, zone)| *zone);
        let highlight = zone.map(|zone| {
            let base = div().absolute().rounded(px(CARD_RADIUS)).bg(alpha(t.text, 0.08)).border_2().border_color(alpha(t.text, 0.22));
            match zone {
                Zone::Left => base.top_0().bottom_0().left_0().w(gpui::relative(0.5)),
                Zone::Right => base.top_0().bottom_0().right_0().w(gpui::relative(0.5)),
                Zone::Top => base.left_0().right_0().top_0().h(gpui::relative(0.5)),
                Zone::Bottom => base.left_0().right_0().bottom_0().h(gpui::relative(0.5)),
                Zone::Center => base.inset_0(),
            }
        });
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(CARD_RADIUS))
            .bg(t.card)
            .overflow_hidden()
            .children(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .children(self.view_of(id).map(|view| view.cached(StyleRefinement::default().size_full())))
                    .children(ended)
                    .children(find)
                    .child(crate::flight::spot(format!("pane:{id}"), &self.spots)),
            )
            .when(multi && focused, |d| {
                d.child(div().absolute().inset_0().rounded(px(CARD_RADIUS)).border_1().border_color(alpha(t.accent, if t.dark { 0.16 } else { 0.14 })))
            })
            .children(highlight)
            .on_drag_move::<DraggedSession>(cx.listener(move |ws, event: &gpui::DragMoveEvent<DraggedSession>, _, cx| {
                let bounds = event.bounds;
                let position = event.event.position;
                let next = if bounds.contains(&position) {
                    let x = (position.x - bounds.origin.x) / bounds.size.width;
                    let y = (position.y - bounds.origin.y) / bounds.size.height;
                    Some((move_id.clone(), Zone::at(x, y)))
                } else if ws.drop_zone.as_ref().is_some_and(|(pane, _)| pane == &move_id) {
                    None
                } else {
                    return;
                };
                if ws.drop_zone != next {
                    ws.drop_zone = next;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |ws, dragged: &DraggedSession, window, cx| {
                let zone = ws.drop_zone.take().filter(|(pane, _)| pane == &drop_id).map(|(_, zone)| zone).unwrap_or(Zone::Center);
                ws.drop_on_pane(&dragged.id, &drop_id, zone, window, cx);
            }))
            .into_any_element()
    }

    fn render_layout(&self, view: usize, layout: &Layout, path: Vec<bool>, cx: &mut Context<Self>) -> AnyElement {
        let Layout::Split { row, ratio, a, b } = layout else {
            let Layout::Leaf(id) = layout else { unreachable!() };
            return self.render_pane(id, cx);
        };
        let (row, ratio) = (*row, *ratio);
        let t = theme(cx);
        let store = self.split_bounds.clone();
        let key = (view, path.clone());
        let part = |grow: f32| {
            let mut d = div().flex().min_w_0().min_h_0().flex_basis(px(0.));
            d.style().flex_grow = Some(grow);
            d.style().flex_shrink = Some(1.);
            d
        };
        let (mut path_a, mut path_b) = (path.clone(), path.clone());
        path_a.push(false);
        path_b.push(true);
        let first = self.render_layout(view, a, path_a, cx);
        let second = self.render_layout(view, b, path_b, cx);
        let group: SharedString = format!("gutter-{view}-{path:?}").into();
        let drag_path = path.clone();
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .flex()
            .when(row, |d| d.flex_row())
            .when(!row, |d| d.flex_col())
            .child(canvas(move |bounds, _, _| { store.borrow_mut().insert(key, bounds); }, |_, _, _, _| {}).absolute().size_full())
            .child(part(ratio).child(first))
            .child(
                div()
                    .id(SharedString::from(format!("gutter:{view}:{path:?}")))
                    .group(group.clone())
                    .relative()
                    .flex_none()
                    .when(row, |d| d.w(px(8.)).h_full().cursor_col_resize())
                    .when(!row, |d| d.h(px(8.)).w_full().cursor_row_resize())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ws, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            ws.gutter = Some((view, drag_path.clone(), row));
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .rounded_full()
                            .bg(t.border_strong)
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .when(row, |d| d.left(px(3.)).right(px(3.)).top(px(24.)).bottom(px(24.)))
                            .when(!row, |d| d.top(px(3.)).bottom(px(3.)).left(px(24.)).right(px(24.))),
                    ),
            )
            .child(part(1. - ratio).child(second))
            .into_any_element()
    }

    pub(crate) fn render_card(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let view = self.active_view_index();
        let body = match view.and_then(|i| self.views.get(i).map(|l| (i, l.clone()))) {
            Some((index, layout)) => self.render_layout(index, &layout, Vec::new(), cx),
            None if !self.synced => div().size_full().rounded(px(CARD_RADIUS)).bg(t.card).into_any_element(),
            None => div().size_full().rounded(px(CARD_RADIUS)).bg(t.card).child(self.render_empty(cx)).into_any_element(),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .child(crate::flight::spot("card".into(), &self.spots))
            .child(div().flex_1().min_w_0().h_full().flex().child(body))
            .children(self.render_changes(cx))
            .children(self.render_preview(cx))
            .children(self.render_topito_corner(cx))
            .when(self.core_lost, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(CARD_RADIUS))
                        .bg(t.overlay)
                        .occlude()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.5))
                        .text_color(t.text_muted)
                        .child(
                            svg().path("icons/rotate-cw.svg").size(px(14.)).text_color(t.text_muted).with_animation(
                                "host-spin",
                                gpui::Animation::new(std::time::Duration::from_secs(1)).repeat(),
                                |icon, delta| icon.with_transformation(gpui::Transformation::rotate(gpui::radians(delta * std::f32::consts::TAU))),
                            ),
                        )
                        .child(tr("Connecting to the session host…")),
                )
            })
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let project = self.active_project().filter(|p| self.projects.iter().any(|x| &x.path == p)).or_else(|| self.projects.first().map(|p| p.path.clone()));
        let pill_button = |id: &'static str, label: SharedString, primary: bool| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .when(primary, |d| d.bg(t.accent).text_color(t.on_accent))
                .when(!primary, |d| d.bg(t.elevated).text_color(t.text).border_1().border_color(t.border_strong).hover(|s| s.bg(t.bg_hover)))
                .child(label)
        };
        let Some(project) = project else {
            let logo = if prefs(cx).logo == "dark" { "images/logo-dark.png" } else { "images/logo-light.png" };
            return div()
                .size_full()
                .p(px(26.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(13.))
                .child(gpui::img(logo).size(px(72.)))
                .child(div().text_size(px(14.)).text_color(t.text_secondary).child(tr("Pick a folder, or drag one in, and stepbro terminal opens a shell in it.")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.5))
                        .child(pill_button("choose-folder", tr("Choose folder"), true).on_click(cx.listener(|ws, _, _, cx| ws.pick_folder(true, cx))))
                        .child(pill_button("home-folder", tr("Use my home folder"), false).on_click(cx.listener(|ws, _, _, cx| {
                            let home = crate::store::home_dir();
                            ws.add_project(home.clone(), cx);
                            ws.open_session(&home, SHELL, cx);
                        }))),
                )
                .into_any_element();
        };
        let browsing = self.cluster_open;
        let lost = crate::topito::clip("lost");
        let frame = lost.frames[self.empty_step % lost.frames.len()].0 as usize;
        let keys = |chord: &str| crate::shortcuts::keycaps(chord, t);
        div()
            .size_full()
            .relative()
            .p(px(26.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.25))
            .child(div().opacity(if browsing { 0. } else { 1. }).child(crate::topito::sprite(frame, 5., 15, t)))
            .child(
                div()
                    .opacity(if browsing { 0. } else { 1. })
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(project_name(&project)),
            )
            .child(self.render_cluster(&project, cx))
            .child(
                div()
                    .mt(px(3.25))
                    .flex()
                    .items_center()
                    .gap(px(13.))
                    .text_size(px(12.5))
                    .text_color(t.text_muted)
                    .children(crate::shortcuts::chord_of("new-shell", cx).map(|c| div().flex().items_center().gap(px(3.6)).child(keys(&c)).child("shell")))
                    .children(crate::shortcuts::chord_of("palette", cx).map(|c| div().flex().items_center().gap(px(3.6)).child(keys(&c)).child("palette"))),
            )
            .child(div().absolute().bottom(px(13.)).text_size(px(11.5)).text_color(t.text_faint).child(format!("v{}", env!("CARGO_PKG_VERSION"))))
            .into_any_element()
    }

    /// "New shell", with the agents fanning out above it while the pointer is on it.
    fn render_cluster(&self, project: &std::path::Path, cx: &mut Context<Self>) -> AnyElement {
        const PILL: (f32, f32) = (168., 40.);
        const DROP: f32 = 44.;
        const REACH: f32 = 118.;
        const FAN: f32 = 116.;
        let t = theme(cx);
        let open = self.cluster_open;
        let agents: Vec<agents::Launcher> = self.launchers.iter().filter(|l| l.id != SHELL).take(5).cloned().collect();
        let n = agents.len();
        let hover = cx.listener(|ws, hovered: &bool, _, cx| ws.cluster_hover(*hovered, cx));
        let shell = project.to_path_buf();
        let pill = div()
            .id("cluster-shell")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded_full()
            .bg(t.elevated)
            .text_color(t.text)
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .on_hover(hover)
            .on_click(cx.listener(move |ws, _, _, cx| ws.open_session(&shell, SHELL, cx)))
            .child(svg().path("icons/terminal.svg").size(px(14.)).text_color(t.text))
            .child(tr("New shell"));
        let drops: Vec<AnyElement> = agents
            .into_iter()
            .enumerate()
            .map(|(i, launcher)| {
                let step = if n > 1 { FAN / (n - 1) as f32 } else { 0. };
                let deg = -90. - if n > 1 { FAN / 2. } else { 0. } + step * i as f32;
                let (x, y) = (deg.to_radians().cos() * REACH, deg.to_radians().sin() * REACH);
                let delay = (i as f32 - (n as f32 - 1.) / 2.).abs() * if open { 34. } else { 20. };
                let path = project.to_path_buf();
                let id = launcher.id.clone();
                let tip = crate::i18n::tf("New {name} session", &[("name", &launcher.name)]);
                let mark: AnyElement = if launcher.id.starts_with("custom-") {
                    div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(launcher.name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element()
                } else {
                    svg().path(agent_icon(&launcher.id)).size(px(20.)).text_color(agents::color(&launcher.id)).into_any_element()
                };
                let total = 260. + delay;
                div()
                    .id(SharedString::from(format!("cluster-{id}")))
                    .absolute()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(t.elevated)
                    .cursor_pointer()
                    .when(open, |d| d.on_hover(cx.listener(|ws, hovered: &bool, _, cx| ws.cluster_hover(*hovered, cx))))
                    .when(open, |d| d.tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx)))
                    .when(open, |d| d.on_click(cx.listener(move |ws, _, _, cx| ws.open_session(&path, &id, cx))))
                    .child(mark)
                    .with_animation(
                        SharedString::from(format!("cluster-{}-{open}", launcher.id)),
                        Animation::new(std::time::Duration::from_millis(total as u64)).with_easing(gpui::ease_out_quint()),
                        move |el, delta| {
                            let k = ((delta * total - delay) / 260.).clamp(0., 1.);
                            let k = if open { k } else { 1. - k };
                            let scale = 0.3 + 0.7 * k;
                            let size = DROP * scale;
                            el.size(px(size))
                                .left(px(PILL.0 / 2. + x * k - size / 2.))
                                .top(px(PILL.1 / 2. + y * k - size / 2.))
                                .opacity(k)
                        },
                    )
                    .into_any_element()
            })
            .collect();
        div().relative().w(px(PILL.0)).h(px(PILL.1)).children(drops).child(pill).into_any_element()
    }

}
