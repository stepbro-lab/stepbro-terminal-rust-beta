use std::cmp::Ordering;

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px, svg};
use serde::Deserialize;

use crate::i18n::{tf, tr};
use crate::prefs::{self, prefs};
use crate::theme::theme;
use crate::workspace::Workspace;

#[derive(Clone, Deserialize)]
pub struct Change {
    kind: String,
    text: String,
}

#[derive(Clone, Deserialize)]
pub struct Entry {
    version: String,
    date: String,
    headline: String,
    changes: Vec<Change>,
    #[serde(default)]
    topito: bool,
}

fn changelog() -> Vec<Entry> {
    serde_json::from_str(include_str!("../../../assets/changelog.json")).unwrap_or_default()
}

/// Semver order, where 0.1.0-beta.9 comes before 0.1.0-beta.10 and both before 0.1.0.
pub fn compare(a: &str, b: &str) -> Ordering {
    let split = |v: &str| {
        let (core, pre) = v.split_once('-').map(|(c, p)| (c.to_string(), Some(p.to_string()))).unwrap_or((v.to_string(), None));
        let nums: Vec<u64> = core.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        (nums, pre)
    };
    let ((an, ap), (bn, bp)) = (split(a), split(b));
    for i in 0..an.len().max(bn.len()) {
        match an.get(i).unwrap_or(&0).cmp(bn.get(i).unwrap_or(&0)) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let (pa, pb): (Vec<&str>, Vec<&str>) = (a.split('.').collect(), b.split('.').collect());
            for i in 0..pa.len().max(pb.len()) {
                let (x, y) = (pa.get(i), pb.get(i));
                let order = match (x, y) {
                    (None, _) => Ordering::Less,
                    (_, None) => Ordering::Greater,
                    (Some(x), Some(y)) => match (x.parse::<u64>(), y.parse::<u64>()) {
                        (Ok(x), Ok(y)) => x.cmp(&y),
                        _ => x.cmp(y),
                    },
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            Ordering::Equal
        }
    }
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What changed since the version last seen; on a first launch, only this version's entry.
fn unseen(seen: Option<&str>) -> Vec<Entry> {
    let upto: Vec<Entry> = changelog().into_iter().filter(|e| compare(&e.version, VERSION) != Ordering::Greater).collect();
    match seen {
        None => upto.into_iter().filter(|e| compare(&e.version, VERSION) == Ordering::Equal).collect(),
        Some(seen) => upto.into_iter().filter(|e| compare(&e.version, seen) == Ordering::Greater).collect(),
    }
}

impl Workspace {
    /// Shows the release notes: every release, or only those not seen yet.
    pub(crate) fn show_whats_new(&mut self, all: bool, cx: &mut Context<Self>) {
        let entries = if all { changelog() } else { unseen(prefs(cx).seen_version.as_deref()) };
        if entries.is_empty() {
            return;
        }
        let greets = entries.iter().any(|e| e.topito);
        self.whats_new = Some(entries);
        self.greet_step = 0;
        cx.notify();
        if !greets {
            return;
        }
        // Topito waves while the notes are open.
        cx.spawn(async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |ws, cx| {
                        ws.whats_new.as_ref()?;
                        let clip = crate::topito::clip("greet");
                        let ms = clip.frames[ws.greet_step % clip.frames.len()].1;
                        ws.greet_step += 1;
                        if ws.greet_step >= clip.frames.len() {
                            ws.greet_step = clip.intro;
                        }
                        cx.notify();
                        Some(ms)
                    })
                    .ok()
                    .flatten();
                let Some(wait) = wait else { return };
                cx.background_executor().timer(std::time::Duration::from_millis(wait as u64)).await;
            }
        })
        .detach();
    }

    pub(crate) fn close_whats_new(&mut self, cx: &mut Context<Self>) {
        self.whats_new = None;
        let newer = prefs(cx).seen_version.as_deref().is_none_or(|seen| compare(VERSION, seen) == Ordering::Greater);
        if newer {
            prefs::update(cx, |p| p.seen_version = Some(VERSION.to_string()));
        }
        cx.notify();
    }

    pub(crate) fn render_whats_new(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entries = self.whats_new.as_ref()?;
        let t = theme(cx);
        let spanish = crate::i18n::is_spanish();
        let date = |iso: &str| -> String {
            let parts: Vec<u32> = iso.split('-').filter_map(|p| p.parse().ok()).collect();
            let [y, m, d] = parts[..] else { return iso.to_string() };
            const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
            const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
            let month = if spanish { ES } else { EN }[(m as usize).clamp(1, 12) - 1];
            if spanish { format!("{d} de {month} de {y}") } else { format!("{month} {d}, {y}") }
        };
        let topito = entries.iter().any(|e| e.topito);
        let topito_on = prefs(cx).topito;
        let sections: Vec<AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let groups = [("new", "New"), ("improved", "Improved"), ("fixed", "Fixed")].into_iter().filter_map(|(kind, title)| {
                    let changes: Vec<&Change> = entry.changes.iter().filter(|c| c.kind == kind).collect();
                    (!changes.is_empty()).then(|| {
                        div()
                            .mt(px(13.))
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(tr(title)))
                            .child(div().mt(px(4.875)).flex().flex_col().gap(px(4.875)).children(changes.into_iter().map(|c| {
                                div()
                                    .flex()
                                    .gap(px(8.125))
                                    .text_size(px(13.))
                                    .line_height(px(19.5))
                                    .child(div().mt(px(7.)).size(px(6.)).flex_none().rounded_full().bg(if kind == "new" { t.accent } else { t.text_faint }))
                                    .child(div().flex_1().min_w_0().child(tr(&c.text)))
                            })))
                    })
                });
                div()
                    .when(i > 0, |d| d.mt(px(16.25)))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap(px(9.75))
                            // The first date would sit under the close button.
                            .when(i == 0, |d| d.pr(px(22.75)))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(tf("What’s new in {version}", &[("version", &entry.version)])))
                            .child(div().flex_none().text_size(px(12.)).text_color(t.text_muted).child(date(&entry.date))),
                    )
                    .child(div().mt(px(3.25)).text_size(px(13.)).line_height(px(19.5)).text_color(t.text_secondary).child(tr(&entry.headline)))
                    .children(groups)
                    .into_any_element()
            })
            .collect();
        let pill = |id: &'static str, label: SharedString, primary: bool| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.accent).text_color(t.on_accent))
                .when(!primary, |d| d.bg(t.elevated).text_color(t.text).border_1().border_color(t.border_strong).hover(|s| s.bg(t.bg_hover)))
                .child(label)
        };
        let left: AnyElement = match (topito, topito_on) {
            (false, _) => div().into_any_element(),
            (true, true) => div()
                .flex()
                .items_center()
                .gap(px(4.875))
                .text_size(px(12.5))
                .text_color(t.text_muted)
                .child(svg().path("icons/check.svg").size(px(14.)).text_color(t.text_muted))
                .child(tr("Topito is on"))
                .into_any_element(),
            (true, false) => pill("whats-new-topito", tr("Turn on Topito"), false).on_click(|_, _, cx| prefs::update(cx, |p| p.topito = true)).into_any_element(),
        };
        let height = window.viewport_size().height;
        Some(
            div()
                .id("whats-new-scrim")
                .absolute()
                .inset_0()
                .p(px(19.5))
                .flex()
                .items_center()
                .justify_center()
                .bg(t.scrim)
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|ws, _, _, cx| ws.close_whats_new(cx)))
                .child(
                    div()
                        .id("whats-new")
                        .relative()
                        .w(px(540.))
                        .max_h(height * 0.84)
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
                                .id("whats-new-close")
                                .absolute()
                                .top(px(9.75))
                                .right(px(9.75))
                                .size(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(9.))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.bg_hover))
                                .on_click(cx.listener(|ws, _, _, cx| ws.close_whats_new(cx)))
                                .child(svg().path("icons/x.svg").size(px(15.)).text_color(t.text_muted)),
                        )
                        .child(
                            div()
                                .id("whats-new-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px(px(19.5))
                                .pt(px(19.5))
                                .pb(px(22.75))
                                .when(topito, |d| {
                                    d.child(
                                        div()
                                            .mb(px(19.5))
                                            .pr(px(26.))
                                            .flex()
                                            .items_end()
                                            .gap(px(9.75))
                                            .child({
                                                let greet = crate::topito::clip("greet");
                                                let frame = greet.frames[self.greet_step % greet.frames.len()].0 as usize;
                                                crate::topito::sprite(frame, 4., 15, t)
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .mb(px(19.5))
                                                    .px(px(12.))
                                                    .py(px(9.))
                                                    .rounded(px(14.))
                                                    .rounded_bl(px(4.))
                                                    .bg(t.elevated)
                                                    .shadow(t.chip())
                                                    .text_size(px(13.))
                                                    .child(tr("Hi! I’m Topito, the new mascot of stepbro terminal. I’ll be your trusty sidekick!")),
                                            ),
                                    )
                                })
                                .children(sections),
                        )
                        .child(
                            div()
                                .px(px(19.5))
                                .py(px(11.375))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(9.75))
                                .border_t_1()
                                .border_color(t.border)
                                .child(left)
                                .child(pill("whats-new-ok", tr("Got it"), true).on_click(cx.listener(|ws, _, _, cx| ws.close_whats_new(cx)))),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_versions() {
        assert_eq!(compare("0.1.0-beta.9", "0.1.0-beta.10"), Ordering::Less);
        assert_eq!(compare("0.1.0-beta.32", "0.1.0"), Ordering::Less);
        assert_eq!(compare("0.2.0", "0.1.0-beta.32"), Ordering::Greater);
        assert!(!changelog().is_empty());
    }
}
