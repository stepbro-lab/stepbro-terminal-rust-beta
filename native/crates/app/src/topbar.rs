use std::time::Duration;

use gpui::{AnyElement, Context, Decorations, FontWeight, MouseButton, MouseDownEvent, SharedString, Window, WindowControlArea, div, prelude::*, px, svg};
use stepbro_proto::Status;

use crate::assets::agent_icon;
use crate::i18n::{tf, tr};
use crate::prefs::{self, prefs};
use crate::theme::{FRAME, alpha, theme};
use crate::workspace::{Overlay, Workspace, session_title};

/// Height of the bar the top edge grows into, frame included.
pub const BAR_H: f32 = 36.;
const LIGHTS_AT: f32 = 0.55;
const LINGER: Duration = Duration::from_millis(220);

/// Hides or shows the window's close, minimize and zoom buttons; GPUI keeps them that way through resizes.
pub fn traffic_lights(window: &Window, visible: bool) {
    #[cfg(target_os = "macos")]
    window.set_native_titlebar_visibility(visible);
    #[cfg(not(target_os = "macos"))]
    let _ = (window, visible);
}

/// Puts the chosen logo on the Dock icon while the app runs.
#[cfg(target_os = "macos")]
pub fn dock_logo(dark: bool) {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let bytes: &[u8] = if dark { include_bytes!("../../../assets/images/dock-dark.png") } else { include_bytes!("../../../assets/images/dock-light.png") };
    let data = NSData::with_bytes(bytes);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: called on the main thread with a valid image.
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dock_logo(_: bool) {}

#[derive(Default)]
pub struct Bar {
    pub value: f32,
    velocity: f32,
    pub open: bool,
    inside: bool,
    /// Whether the window buttons are showing; unknown until first set, since the window starts with them.
    lights: Option<bool>,
    pub activity: bool,
    linger: Option<gpui::Task<()>>,
    spring: Option<gpui::Task<()>>,
}

impl Workspace {
    fn bar_hides(cx: &Context<Self>) -> bool {
        prefs(cx).bar_hides
    }

    /// How far the content moves down for the bar, in whole device pixels.
    pub(crate) fn bar_push(&self, window: &Window) -> f32 {
        let scale = window.scale_factor();
        ((self.bar.value.max(0.) * (BAR_H - FRAME)) * scale).round() / scale
    }

    pub(crate) fn open_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bar.linger = None;
        self.bar.inside = true;
        if self.bar.open {
            return;
        }
        self.bar.open = true;
        self.animate_bar(1., window, cx);
    }

    pub(crate) fn close_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.bar.open || !Self::bar_hides(cx) || self.bar.activity {
            return;
        }
        self.bar.open = false;
        self.set_lights(false, window);
        self.animate_bar(0., window, cx);
    }

    fn set_lights(&mut self, visible: bool, window: &Window) {
        if self.bar.lights != Some(visible) {
            self.bar.lights = Some(visible);
            traffic_lights(window, visible);
        }
    }

    /// Settles the bar with a spring, the way the Electron app does: stiff and quick to open, a touch softer to close.
    fn animate_bar(&mut self, target: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (stiffness, damping) = if target > 0.5 { (520., 44.) } else { (420., 42.) };
        self.hold_terminals(true, cx);
        let handle = window.window_handle();
        self.bar.spring = Some(cx.spawn(async move |this, cx| {
            let dt = 1. / 120.;
            loop {
                cx.background_executor().timer(Duration::from_millis(8)).await;
                let done = this
                    .update(cx, |ws, cx| {
                        let bar = &mut ws.bar;
                        let force = stiffness * (target - bar.value) - damping * bar.velocity;
                        bar.velocity += force * dt;
                        bar.value += bar.velocity * dt;
                        let settled = (target - bar.value).abs() < 0.001 && bar.velocity.abs() < 0.01;
                        if settled {
                            bar.value = target;
                            bar.velocity = 0.;
                        }
                        let lights = bar.open && bar.value >= LIGHTS_AT;
                        cx.notify();
                        (settled, lights)
                    })
                    .ok();
                let Some((settled, lights)) = done else { return };
                let _ = handle.update(cx, |root, window, cx| {
                    if let Ok(ws) = root.downcast::<Workspace>() {
                        ws.update(cx, |ws, cx| {
                            if lights {
                                ws.set_lights(true, window);
                            }
                            if settled {
                                ws.hold_terminals(false, cx);
                            }
                        });
                    }
                });
                if settled {
                    return;
                }
            }
        }));
    }

    fn hold_terminals(&self, hold: bool, cx: &mut Context<Self>) {
        for session in &self.sessions {
            if let Some(view) = &session.view {
                view.update(cx, |view, cx| view.hold_size(hold, cx));
            }
        }
    }

    pub(crate) fn bar_pointer(&mut self, inside: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.bar.inside = inside;
        if inside {
            self.bar.linger = None;
            return;
        }
        if !self.bar.open {
            return;
        }
        let handle = window.window_handle();
        self.bar.linger = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            let _ = handle.update(cx, |root, window, cx| {
                if let Ok(ws) = root.downcast::<Workspace>() {
                    ws.update(cx, |ws, cx| {
                        if !ws.bar.inside {
                            ws.close_bar(window, cx);
                        }
                    });
                }
            });
            let _ = this;
        }));
    }

    /// Opens the bar for good when it should not hide, and tucks the window buttons away when it should.
    pub(crate) fn settle_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Self::bar_hides(cx) {
            if !self.bar.open {
                self.set_lights(false, window);
            } else if !self.bar.inside {
                self.close_bar(window, cx);
            }
        } else if !self.bar.open || self.bar.value < 1. {
            // A spring still closing the bar after a peek would pull it shut again.
            if self.bar.spring.take().is_some() {
                self.hold_terminals(false, cx);
            }
            self.bar.linger = None;
            self.bar.open = true;
            self.bar.value = 1.;
            self.bar.velocity = 0.;
            self.set_lights(true, window);
            cx.notify();
        }
    }

    fn icon_btn(id: &'static str, t: crate::theme::Theme) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .h(px(26.))
            .min_w(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover))
            .active(|s| s.bg(t.bg_active))
    }

    fn render_activity_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let needs = self.sessions.iter().filter(|s| s.info.alive && s.info.status == Status::NeedsYou).count();
        let working = self.sessions.iter().filter(|s| s.info.alive && s.info.status == Status::Working).count();
        let done = self.sessions.iter().filter(|s| s.info.status == Status::Done && s.info.unread).count();
        let title = if needs > 0 {
            tf(if needs == 1 { "{n} needs you" } else { "{n} need you" }, &[("n", &needs.to_string())])
        } else if working > 0 {
            tf("{n} working", &[("n", &working.to_string())])
        } else if done > 0 {
            tf("Finished, not seen yet: {n}", &[("n", &done.to_string())])
        } else {
            tr("All quiet")
        };
        let glyph: AnyElement = if working > 0 {
            crate::sidebar::spinner(self.spinner_frame, if needs > 0 { t.attention } else { t.accent })
        } else {
            svg().path("icons/bell.svg").size(px(15.)).text_color(if needs > 0 { t.attention } else { t.text_muted }).into_any_element()
        };
        Self::icon_btn("activity", t)
            .relative()
            .tooltip(move |_, cx| crate::workspace::tooltip(title.clone(), cx))
            .on_click(cx.listener(|ws, _, _, cx| {
                let any = ws.sessions.iter().any(|s| {
                    (s.info.alive && matches!(s.info.status, Status::NeedsYou | Status::Working)) || (s.info.status == Status::Done && s.info.unread)
                });
                ws.bar.activity = !ws.bar.activity && any;
                cx.notify();
            }))
            .child(glyph)
            .when(needs > 0 || done > 0, |d| {
                d.child(div().absolute().top(px(5.)).right(px(5.)).size(px(6.)).rounded_full().bg(if needs > 0 { t.attention } else { t.unread }))
            })
            .into_any_element()
    }

    pub(crate) fn render_activity_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.bar.activity {
            return None;
        }
        let t = theme(cx);
        let mut needs: Vec<_> = self.sessions.iter().filter(|s| s.info.alive && s.info.status == Status::NeedsYou).collect();
        let mut working: Vec<_> = self.sessions.iter().filter(|s| s.info.alive && s.info.status == Status::Working).collect();
        let mut done: Vec<_> = self.sessions.iter().filter(|s| s.info.status == Status::Done && s.info.unread).collect();
        for list in [&mut needs, &mut working, &mut done] {
            list.sort_by(|a, b| b.info.last_output_ms.cmp(&a.info.last_output_ms));
        }
        let row = |s: &crate::workspace::Session, word: SharedString, cx: &mut Context<Self>| {
            let id = s.info.id.clone();
            div()
                .id(SharedString::from(format!("activity-{id}")))
                .h(px(26.))
                .px(px(6.5))
                .flex()
                .items_center()
                .gap(px(6.5))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|d| d.bg(t.bg_hover))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.bar.activity = false;
                    ws.activate(&id, window, cx);
                }))
                .child(div().size(px(14.)).flex_none().flex().items_center().justify_center().child(crate::sidebar::status_glyph(s, self.spinner_frame, t)))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).child(session_title(&s.info)))
                .child(div().text_size(px(11.5)).text_color(t.text_muted).child(word))
                .child(svg().path(agent_icon(crate::workspace::shown_preset(&s.info))).size(px(12.)).text_color(t.text_faint))
                .into_any_element()
        };
        let group = |label: SharedString, rows: Vec<AnyElement>| {
            div()
                .pb(px(1.625))
                .child(div().px(px(8.125)).pt(px(4.875)).pb(px(3.25)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(label))
                .children(rows)
                .into_any_element()
        };
        let mut groups = Vec::new();
        if !needs.is_empty() {
            let rows = needs.iter().map(|s| row(s, tr("waiting"), cx)).collect();
            groups.push(group(tr("Needs you"), rows));
        }
        if !working.is_empty() {
            let rows = working.iter().map(|s| row(s, tr("working"), cx)).collect();
            groups.push(group(tr("Working"), rows));
        }
        if !done.is_empty() {
            let rows = done.iter().map(|s| row(s, tr("done"), cx)).collect();
            groups.push(group(tr("Finished"), rows));
        }
        if groups.is_empty() {
            return None;
        }
        Some(
            gpui::deferred(
                gpui::anchored().position(gpui::point(px(self.activity_x), px(BAR_H + 4.))).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("activity-pop")
                        .occlude()
                        .w(px(320.))
                        .p(px(2.25))
                        .rounded(px(14.))
                        .bg(t.elevated)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow(t.pop())
                        .on_mouse_down_out(cx.listener(|ws, _, window, cx| {
                            ws.bar.activity = false;
                            if !ws.bar.inside {
                                ws.bar_pointer(false, window, cx);
                            }
                            cx.notify();
                        }))
                        .children(groups),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn render_notes_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.overlay == Overlay::Notes;
        if self.notes.is_empty() && !open {
            return None;
        }
        let t = theme(cx);
        let count = self.notes.iter().filter(|n| !n.done).count();
        Some(
            Self::icon_btn("notes-button", t)
                .pl(px(6.))
                .pr(px(if count > 0 { 8. } else { 6. }))
                .gap(px(4.875))
                .tooltip(|_, cx| crate::workspace::tooltip(tr("Notes"), cx))
                .on_click(cx.listener(|ws, _, window, cx| {
                    if ws.overlay == Overlay::Notes {
                        ws.close_overlay(window, cx);
                    } else {
                        ws.open_overlay(Overlay::Notes, window, cx);
                    }
                }))
                .relative()
                .child(crate::flight::spot("notes".into(), &self.spots))
                .child(svg().path("icons/notebook-pen.svg").size(px(15.)).text_color(if open { t.text } else { t.text_muted }))
                .when(count > 0, |d| d.child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_muted).child(count.to_string())))
                .into_any_element(),
        )
    }

    /// The bar along the top: sidebar toggle on the left, activity and notes on the right.
    pub(crate) fn render_topbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let hides = Self::bar_hides(cx);
        let value = self.bar.value.clamp(0., 1.);
        let shown = ((value - 0.45) / 0.55).clamp(0., 1.);
        let lift = (1. - value) * -5.;
        let folded = !prefs(cx).sidebar_open;
        let fullscreen = window.is_fullscreen();
        let mac = cfg!(target_os = "macos");
        let toggle = Self::icon_btn("sidebar-toggle", t)
            .tooltip(|_, cx| crate::workspace::tooltip(tr("Toggle sidebar"), cx))
            .on_click(cx.listener(|_, _, _, cx| prefs::update(cx, |p| p.sidebar_open = !p.sidebar_open)))
            .child(svg().path("icons/panel-left.svg").size(px(15.)).text_color(if folded { t.text_muted } else { t.text }));
        let settings = folded.then(|| {
            Self::icon_btn("bar-settings", t)
                .on_click(cx.listener(|ws, _, _, cx| {
                    ws.settings_open = !ws.settings_open;
                    cx.notify();
                }))
                .child(svg().path("icons/settings.svg").size(px(15.)).text_color(if self.settings_open { t.text } else { t.text_muted }))
        });
        let chrome = div()
            .flex()
            .items_center()
            .gap(px(1.625))
            .child(div().on_mouse_down(MouseButton::Left, cx.listener(|ws, event: &MouseDownEvent, _, _| ws.activity_x = f32::from(event.position.x) - 16.)).child(self.render_activity_button(cx)))
            .children(self.render_update_pill(cx))
            .children(self.render_notes_button(cx))
            .children(settings);
        let buttons = |d: gpui::Div| d.flex().items_center().h_full().opacity(shown).mt(px(lift));
        let live = self.bar.open || value > 0.001;
        let bar = div()
            .id("topbar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(BAR_H))
            .flex()
            .items_center()
            .when(self.bar.open, |d| {
                d.on_hover(cx.listener(|ws, hovered: &bool, window, cx| ws.bar_pointer(*hovered, window, cx))).on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
            })
            .when(live, |d| {
                if mac {
                    return d
                        .child(buttons(div()).pl(px(if fullscreen { 12. } else { 84. })).child(toggle))
                        .child(buttons(div()).ml_auto().pr(px(10.)).child(chrome));
                }
                // Windows moves the window and runs these buttons itself, from the areas marked here.
                let caption = |id: &'static str, icon: &'static str, area: WindowControlArea| {
                    div()
                        .id(id)
                        .w(px(46.))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(t.bg_hover))
                        .window_control_area(area)
                        .child(svg().path(icon).size(px(14.)).text_color(t.text_secondary))
                };
                let own_buttons = cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. });
                d.child(buttons(div()).pl(px(12.)).gap(px(1.625)).child(toggle).child(chrome))
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .when(own_buttons, |d| {
                        d.child(
                            buttons(div())
                                .child(caption("caption-min", "icons/minus.svg", WindowControlArea::Min).on_click(|_, window, _| window.minimize_window()))
                                .child(caption("caption-max", "icons/square.svg", WindowControlArea::Max).on_click(|_, window, _| window.zoom_window()))
                                .child(
                                    caption("caption-close", "icons/x.svg", WindowControlArea::Close)
                                        .hover(move |s| s.bg(alpha(gpui::red(), 0.85)))
                                        .on_click(|_, window, _| window.remove_window()),
                                ),
                        )
                    })
            });
        div()
            .absolute()
            .inset_0()
            .when(hides && !self.bar.open, |d| {
                d.child(
                    div()
                        .id("bar-edge")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(FRAME + 4.))
                        .on_hover(cx.listener(|ws, hovered: &bool, window, cx| {
                            if *hovered && window.mouse_position().y >= px(0.) {
                                ws.open_bar(window, cx);
                            }
                        })),
                )
            })
            .child(bar)
            .into_any_element()
    }
}
