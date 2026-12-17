use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, Bounds, Context, FontWeight, Pixels, Point, SharedString, canvas, div, point, prelude::*, px, svg};

use crate::theme::{alpha, theme};
use crate::workspace::Workspace;

/// Where things were last drawn: panes, sidebar rows and the notes button, by name.
pub type Spots = Rc<RefCell<HashMap<String, Bounds<Pixels>>>>;

/// An invisible layer that records its parent's bounds under `key` each frame.
pub fn spot(key: String, spots: &Spots) -> AnyElement {
    let spots = spots.clone();
    canvas(move |bounds, _, _| {
        spots.borrow_mut().insert(key.clone(), bounds);
    }, |_, _, _, _| {})
    .absolute()
    .inset_0()
    .into_any_element()
}

#[cfg(feature = "shots")]
thread_local! {
    pub static PROBES: RefCell<HashMap<String, Bounds<Pixels>>> = RefCell::default();
}

/// Records its parent's bounds for layout checks in screenshot builds; nothing otherwise.
pub fn probe(key: impl Into<String>) -> Option<AnyElement> {
    #[cfg(feature = "shots")]
    {
        let key = key.into();
        if std::env::var_os("STEPBRO_SHOT_BOUNDS").is_some() {
            return Some(
                canvas(move |bounds, _, _| PROBES.with(|p| p.borrow_mut().insert(key.clone(), bounds)).map_or((), |_| ()), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .into_any_element(),
            );
        }
        None
    }
    #[cfg(not(feature = "shots"))]
    {
        let _ = key;
        None
    }
}

pub struct Flight {
    key: u64,
    from: Point<Pixels>,
    to: String,
    fallback: Point<Pixels>,
    icon: SharedString,
    tinted: bool,
    label: Option<SharedString>,
    text: SharedString,
}

const APPEAR: f32 = 0.24;
const SETTLE: f32 = 0.5;
const GHOSTS: [(f32, f32); 2] = [(0.055, 0.3), (0.11, 0.14)];

/// The text of a flying chip: one line, cut at `max` characters.
pub fn flight_text(text: &str, max: usize) -> SharedString {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > max { format!("{}…", one.chars().take(max - 1).collect::<String>().trim_end()).into() } else { one.into() }
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 2. * t * t } else { 1. - (-2. * t + 2.).powi(2) / 2. }
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// A point along a bowed path from `a` to `b`, bending up as it travels.
fn along(a: Point<Pixels>, b: Point<Pixels>, t: f32) -> Point<Pixels> {
    let (ax, ay, bx, by) = (f32::from(a.x), f32::from(a.y), f32::from(b.x), f32::from(b.y));
    let distance = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
    let lift = (distance * 0.22).min(140.);
    let (c1x, c1y) = (ax + (bx - ax) * 0.25, ay.min(by) - lift);
    let (c2x, c2y) = (ax + (bx - ax) * 0.75, ay.min(by) - lift * 0.6);
    let u = 1. - t;
    let x = u * u * u * ax + 3. * u * u * t * c1x + 3. * u * t * t * c2x + t * t * t * bx;
    let y = u * u * u * ay + 3. * u * u * t * c1y + 3. * u * t * t * c2y + t * t * t * by;
    point(px(x), px(y))
}

impl Workspace {
    fn spot_center(&self, key: &str) -> Option<Point<Pixels>> {
        self.spots.borrow().get(key).map(|b| b.center())
    }

    /// Where something comes from or lands for a session: inside its pane, or on its sidebar row.
    fn session_point(&self, id: &str, landing: bool) -> Option<Point<Pixels>> {
        let spots = self.spots.borrow();
        if let Some(b) = spots.get(&format!("pane:{id}")) {
            let x = b.origin.x + (b.size.width * if landing { 0.5 } else { 0.45 }).min(px(if landing { 320. } else { 360. }));
            let y = if landing { b.bottom() - px(72.) } else { b.origin.y + (b.size.height * 0.7).min(px(300.)) };
            return Some(point(x, y));
        }
        spots.get(&format!("row:{id}")).map(|b| if landing { point(b.origin.x + b.size.width * 0.62, b.center().y) } else { point(b.right() - px(20.), b.center().y) })
    }

    fn launch(&mut self, flight: Flight, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let distance = {
            let to = self.spot_center(&flight.to).unwrap_or(flight.fallback);
            ((f32::from(to.x) - f32::from(flight.from.x)).powi(2) + (f32::from(to.y) - f32::from(flight.from.y)).powi(2)).sqrt()
        };
        let fly = (0.45 + distance / 1400.).clamp(0.55, 0.95);
        let key = flight.key;
        self.flight = Some((flight, fly));
        cx.notify();
        let total = APPEAR + fly + SETTLE;
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_secs_f32(total)).await;
            let _ = handle.update(cx, |root, window, cx| {
                if let Ok(ws) = root.downcast::<Workspace>() {
                    ws.update(cx, |ws, cx| {
                        if ws.flight.as_ref().is_some_and(|(f, _)| f.key == key) {
                            ws.flight = None;
                            if !ws.bar.activity {
                                ws.bar_pointer(false, window, cx);
                            }
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// A note an agent saved flies from its pane to the notes button, with the bar open to catch it.
    pub(crate) fn fly_note(&mut self, note: &stepbro_proto::Note, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let from = note
            .session
            .as_deref()
            .and_then(|id| {
                let spots = self.spots.borrow();
                spots.get(&format!("pane:{id}")).map(|b| point(b.origin.x + (b.size.width * 0.4).min(px(320.)), b.origin.y + (b.size.height * 0.55).min(px(240.))))
            })
            .unwrap_or(point(size.width / 2., size.height * 0.6));
        self.open_bar(window, cx);
        self.flight_seq += 1;
        let flight = Flight {
            key: self.flight_seq,
            from,
            to: "notes".into(),
            fallback: point(size.width - px(60.), px(18.)),
            icon: "icons/notebook-pen.svg".into(),
            tinted: true,
            label: None,
            text: flight_text(&note.text, 46),
        };
        self.launch(flight, window, cx);
    }

    /// A message one agent sends another flies from the sender to the receiver.
    pub(crate) fn fly_handoff(&mut self, from: &str, to: &str, text: &str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let Some(target) = self.sessions.iter().find(|s| s.info.id == to) else { return };
        let Some(end) = self.session_point(to, true) else { return };
        let start = self.session_point(from, false).unwrap_or(point(size.width / 2., size.height / 2.));
        let name = crate::workspace::session_title(&target.info);
        let preset = crate::workspace::shown_preset(&target.info).to_string();
        self.flight_seq += 1;
        let flight = Flight {
            key: self.flight_seq,
            from: start,
            to: format!("landing:{to}"),
            fallback: end,
            icon: if preset == crate::agents::SHELL { "icons/arrow-right.svg".into() } else { crate::assets::agent_icon(&preset) },
            tinted: preset == crate::agents::SHELL,
            label: Some(format!("→ {name}").into()),
            text: flight_text(text, 42),
        };
        self.launch(flight, window, cx);
    }

    pub(crate) fn render_flight(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (flight, fly) = self.flight.as_ref()?;
        let fly = *fly;
        let t = theme(cx);
        let total = APPEAR + fly + SETTLE;
        let to = self.spot_center(&flight.to).unwrap_or(flight.fallback);
        let from = flight.from;
        let width = (40. + flight.text.chars().count() as f32 * 6.6).clamp(80., 320.);
        let chip = |ghost: bool| {
            div()
                .absolute()
                .w(px(width))
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(6.))
                .pl(px(8.))
                .pr(px(12.))
                .rounded_full()
                .bg(t.elevated)
                .border_1()
                .border_color(t.border_strong)
                .when(!ghost, |d| d.shadow(t.chip()))
                .child(
                    div()
                        .size(px(20.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(alpha(t.accent, 0.16))
                        .child(svg().path(flight.icon.clone()).size(px(11.)).text_color(if flight.tinted { t.accent } else { crate::agents::color(&flight.icon.replace("icons/agent-", "").replace(".svg", "")) })),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .children(flight.label.clone().map(|l| div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_muted).overflow_hidden().whitespace_nowrap().text_ellipsis().child(l)))
                        .child(div().text_size(px(12.)).text_color(t.text).overflow_hidden().whitespace_nowrap().text_ellipsis().child(flight.text.clone())),
                )
        };
        let place = move |delta: f32, lag: f32| -> (Point<Pixels>, f32) {
            let now = delta * total;
            if now < APPEAR {
                let k = ease_out(now / APPEAR);
                return (point(from.x, from.y + px(10. * (1. - k))), k);
            }
            let k = ((now - APPEAR + 0.06 - lag) / fly).clamp(0., 1.);
            let at = along(from, to, ease_in_out(k));
            let fade = if now > APPEAR + fly - 0.16 { (1. - (now - (APPEAR + fly - 0.16)) / 0.2).clamp(0., 1.) } else { 1. };
            (at, fade)
        };
        let key = flight.key;
        let main = chip(false).with_animation(
            ("flight", key as usize),
            Animation::new(Duration::from_secs_f32(total)),
            move |el, delta| {
                let (at, opacity) = place(delta, 0.);
                el.left(at.x - px(width / 2.)).top(at.y - px(16.)).opacity(opacity)
            },
        );
        let ghosts = GHOSTS.iter().enumerate().map(|(i, (lag, strength))| {
            let (lag, strength) = (*lag, *strength);
            chip(true).with_animation(
                ("flight-ghost", key as usize * 4 + i),
                Animation::new(Duration::from_secs_f32(total)),
                move |el, delta| {
                    let now = delta * total;
                    let (at, _) = place(delta, lag);
                    let visible = now > APPEAR + lag && now < APPEAR + lag + fly * 0.9;
                    el.left(at.x - px(width / 2.)).top(at.y - px(16.)).opacity(if visible { strength } else { 0. })
                },
            )
        });
        let ripple = div().absolute().rounded_full().border_2().border_color(t.accent).with_animation(
            ("flight-ripple", key as usize),
            Animation::new(Duration::from_secs_f32(total)),
            move |el, delta| {
                let now = delta * total;
                let start = APPEAR + fly - 0.06;
                let k = ((now - start) / 0.6).clamp(0., 1.);
                let size = 14. * (0.35 + 2.25 * ease_out(k));
                el.size(px(size)).left(to.x - px(size / 2.)).top(to.y - px(size / 2.)).opacity(if now < start { 0. } else { 0.9 * (1. - k) })
            },
        );
        Some(div().absolute().inset_0().children(ghosts).child(main).child(ripple).into_any_element())
    }
}
