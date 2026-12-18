use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Window,
    canvas, div, prelude::*, px, svg,
};

use crate::agents::{self, PRESETS};
use crate::assets::agent_icon;
use crate::input::{InputEvent, TextInput};
use crate::notify;
use crate::prefs::{self, CursorPref, Prefs, ThemeMode, prefs};
use crate::theme::{Theme, alpha, theme};
use crate::workspace::Workspace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Appearance,
    Terminal,
    Agents,
    Workspaces,
    Notifications,
    Shortcuts,
    Phone,
    Archived,
    Advanced,
}

impl SettingsPage {
    const ALL: [SettingsPage; 9] = [
        Self::Appearance,
        Self::Terminal,
        Self::Agents,
        Self::Workspaces,
        Self::Notifications,
        Self::Phone,
        Self::Shortcuts,
        Self::Archived,
        Self::Advanced,
    ];

    /// The page whose label starts with `name`, ignoring case; screenshots open pages this way.
    #[cfg(feature = "shots")]
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.label().to_lowercase().starts_with(name))
    }

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Terminal => "Terminal",
            Self::Agents => "Agents",
            Self::Workspaces => "Workspaces",
            Self::Archived => "Archived sessions",
            Self::Notifications => "Notifications",
            Self::Shortcuts => "Shortcuts",
            Self::Phone => "Phone",
            Self::Advanced => "Advanced",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "icons/palette.svg",
            Self::Terminal => "icons/terminal.svg",
            Self::Agents => "icons/cpu.svg",
            Self::Workspaces => "icons/layout-grid.svg",
            Self::Archived => "icons/archive.svg",
            Self::Notifications => "icons/bell.svg",
            Self::Shortcuts => "icons/keyboard.svg",
            Self::Phone => "icons/smartphone.svg",
            Self::Advanced => "icons/wrench.svg",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Self::Appearance => "How stepbro terminal looks. Auto follows your system appearance.",
            Self::Terminal => "The shell stepbro terminal opens and how text is drawn inside it.",
            Self::Agents => "Coding agents found on this machine and your own launchers.",
            Self::Workspaces => "Arrangements of panes that open in one go, each in its own folder, running what you tell it.",
            Self::Archived => "Sessions you put away, from every folder: bring one back where it left off, or delete it for good.",
            Self::Notifications => "When stepbro terminal should get your attention.",
            Self::Shortcuts => "Everything you can do without leaving the keyboard, and the keys you prefer for it.",
            Self::Phone => "See who needs you and answer your agents from your phone's browser.",
            Self::Advanced => "The session host, data on disk and paths.",
        }
    }
}

/// Electron's suggestions for the terminal font.
const FONTS: [&str; 9] = ["JetBrains Mono", "Geist Mono", "SF Mono", "Cascadia Mono", "Menlo", "Consolas", "Fira Code", "Monaspace Neon", "Iosevka"];

/// The terminal fonts to offer: Electron's suggestions this machine has, then its other fixed-width
/// fonts, told apart by name.
pub(crate) fn terminal_fonts(installed: &[String]) -> Vec<String> {
    let fixed = ["Mono", "Code", "Console", "Courier", "Nerd Font", " NF", "Menlo", "Consolas", "Iosevka", "Terminal"];
    let mut out: Vec<String> = FONTS.iter().filter(|f| **f == "JetBrains Mono" || installed.iter().any(|i| i == *f)).map(|f| f.to_string()).collect();
    let mut rest: Vec<String> = installed.iter().filter(|f| !f.starts_with('.') && fixed.iter().any(|k| f.contains(k)) && !out.contains(f)).cloned().collect();
    rest.sort_by_key(|f| f.to_lowercase());
    rest.dedup();
    out.extend(rest);
    out
}

/// Installed fonts with the icons Nerd Font prompts use, the symbols-only ones first.
pub(crate) fn icon_fonts(installed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = installed.iter().filter(|f| f.contains("Nerd Font") || f.ends_with(" NF") || f.contains(" NF ")).cloned().collect();
    out.sort_by_key(|f| (!f.starts_with("Symbols Nerd Font"), !f.contains("Mono"), f.to_lowercase()));
    out.dedup();
    out.truncate(3);
    out
}

fn section(title: &str, description: Option<&str>, rows: Vec<AnyElement>, t: Theme) -> AnyElement {
    section_min(title, description, rows, 40., t)
}

fn section_min(title: &str, description: Option<&str>, rows: Vec<AnyElement>, min: f32, t: Theme) -> AnyElement {
    section_full(title, description, rows, min, None, t)
}

fn section_full(title: &str, description: Option<&str>, rows: Vec<AnyElement>, min: f32, footnote: Option<AnyElement>, t: Theme) -> AnyElement {
    section_with(title, description, None, rows, min, footnote, t)
}

fn section_with(title: &str, description: Option<&str>, action: Option<AnyElement>, rows: Vec<AnyElement>, min: f32, footnote: Option<AnyElement>, t: Theme) -> AnyElement {
    let count = rows.len();
    div()
        .relative()
        .children(crate::flight::probe(format!("section:{title}")))
        .mb(px(26.))
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .children(crate::flight::probe(format!("title:{title}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(9.75))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(crate::i18n::tr(title)))
                .children(action),
        )
        .children(description.map(|d| div().relative().children(crate::flight::probe(format!("desc:{title}"))).mt(px(3.25)).max_w(px(560.)).text_size(px(12.5)).line_height(px(18.75)).text_color(t.text_muted).child(crate::i18n::tr(d))))
        .when(count > 0, |d| d.child(div().relative().children(crate::flight::probe(format!("group:{title}"))).mt(px(9.75)).child(group_min(rows, min, t))))
        .children(footnote.map(|f| div().mt(px(6.5)).px(px(3.25)).text_size(px(11.5)).line_height(gpui::relative(1.625)).text_color(t.text_muted).child(f)))
        .into_any_element()
}

fn danger_button(id: &str, label: SharedString, t: Theme, on_click: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    small_button(id, label, t.danger, t).on_click(move |_, window, cx| on_click(window, cx)).into_any_element()
}

/// The last part of a workspace's step:// link.
pub(crate) fn workspace_slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The buttons under a page: on the right, after a line.
fn footer(child: impl IntoElement, t: Theme) -> AnyElement {
    div().mt(px(6.5)).pt(px(13.)).flex().justify_end().gap(px(6.5)).border_t_1().border_color(t.border).child(child).into_any_element()
}

fn group_min(rows: Vec<AnyElement>, min: f32, t: Theme) -> AnyElement {
    // The border takes the place of Electron's inset ring, so the padding is a pixel less.
    div()
        .px(px(13.))
        .py(px(1.))
        .rounded(px(12.))
        .bg(alpha(t.text, 0.025))
        .border_1()
        .border_color(t.border)
        .child(stack_min(rows, min, t))
        .into_any_element()
}

/// Rows one under another with a line between them. The line counts toward the minimum height, as in CSS.
fn stack_min(rows: Vec<AnyElement>, min: f32, t: Theme) -> gpui::Div {
    div().flex().flex_col().children(
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| div().min_h(px(min)).flex().flex_col().justify_center().when(i > 0, |d| d.border_t_1().border_color(t.border)).child(row)),
    )
}

/// A setting: its label and a one-line hint on the left, cut with an ellipsis, and its control on the right.
fn row(label: impl Into<SharedString>, hint: Option<SharedString>, control: impl IntoElement, t: Theme) -> AnyElement {
    row_with(label.into(), hint, false, control, t)
}

/// A row whose hint wraps onto more lines.
fn row_wrap(label: impl Into<SharedString>, hint: Option<SharedString>, control: impl IntoElement, t: Theme) -> AnyElement {
    row_with(label.into(), hint, true, control, t)
}

fn row_with(label: SharedString, hint: Option<SharedString>, wrap: bool, control: impl IntoElement, t: Theme) -> AnyElement {
    let hint = hint.map(|h| {
        let line = div().text_size(px(11.5)).line_height(px(16.675)).text_color(t.text_muted);
        if wrap {
            line.max_w(px(380.)).child(h).into_any_element()
        } else {
            let tip = h.clone();
            line.id(SharedString::from(format!("hint:{label}")))
                .max_w(px(360.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
                .child(h)
                .into_any_element()
        }
    });
    div()
        .relative()
        .children(crate::flight::probe(format!("row:{label}")))
        .flex_1()
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(px(13.)).text_color(t.text).child(label))
                .children(hint),
        )
        .child(div().flex_none().flex().items_center().gap(px(9.75)).child(control))
        .into_any_element()
}

type Setter<T> = Rc<dyn Fn(&mut Prefs, T)>;

fn segmented<T: Copy + PartialEq + 'static>(id: &str, value: T, options: Vec<(T, SharedString)>, set: Setter<T>, t: Theme) -> AnyElement {
    segmented_with(id, value, options, Rc::new(move |v, cx: &mut App| prefs::update(cx, |p| set(p, v))), t)
}

fn segmented_with<T: Copy + PartialEq + 'static>(id: &str, value: T, options: Vec<(T, SharedString)>, set: Rc<dyn Fn(T, &mut App)>, t: Theme) -> AnyElement {
    div()
        .flex()
        .p(px(1.))
        .rounded(px(10.))
        .bg(t.input)
        .border_1()
        .border_color(t.border)
        .children(options.into_iter().enumerate().map(|(i, (option, label))| {
            let on = option == value;
            let set = set.clone();
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .h(px(22.))
                .min_w(px(52.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(on, |d| d.bg(t.accent).text_color(t.on_accent))
                .when(!on, |d| d.text_color(t.text_secondary).hover(|s| s.text_color(t.text)))
                .on_click(move |_, _, cx| set(option, cx))
                .child(label)
        }))
        .into_any_element()
}

fn toggle(id: &str, value: bool, set: Setter<bool>, t: Theme) -> AnyElement {
    div()
        .id(SharedString::from(id.to_string()))
        .relative()
        .w(px(34.))
        .h(px(20.))
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .bg(if value { t.accent } else { t.border_strong })
        .on_click(move |_, _, cx| prefs::update(cx, |p| set(p, !value)))
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(if value { 16. } else { 2. }))
                .size(px(16.))
                .rounded_full()
                .bg(if value { t.on_accent } else { crate::theme::hex(0xffffff) })
                .shadow_sm(),
        )
        .into_any_element()
}

fn slider(id: &str, value: f32, min: f32, max: f32, step: f32, label: String, set: Setter<f32>, t: Theme) -> AnyElement {
    const WIDTH: f32 = 140.;
    let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
    let pct = ((value - min) / (max - min)).clamp(0., 1.);
    let pick = {
        let bounds = bounds.clone();
        move |x: Pixels| -> Option<f32> {
            let b = bounds.get()?;
            let f = ((x - b.left()) / b.size.width).clamp(0., 1.);
            let raw = min + f * (max - min);
            Some(((raw / step).round() * step).clamp(min, max))
        }
    };
    let (pick_down, pick_move) = (pick.clone(), pick);
    let (set_down, set_move) = (set.clone(), set);
    div()
        .flex()
        .items_center()
        .gap(px(9.75))
        .child(
            div()
                .id(SharedString::from(id.to_string()))
                .relative()
                .w(px(WIDTH))
                .h(px(14.))
                .cursor_pointer()
                .child(canvas({
                    let bounds = bounds.clone();
                    move |b, _, _| bounds.set(Some(b))
                }, |_, _, _, _| {}).absolute().size_full())
                .child(div().absolute().top(px(5.)).left_0().w_full().h(px(4.)).rounded(px(2.)).bg(t.border_strong))
                .child(div().absolute().top(px(5.)).left_0().w(px(WIDTH * pct)).h(px(4.)).rounded(px(2.)).bg(t.accent))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px((WIDTH - 14.) * pct))
                        .size(px(14.))
                        .rounded_full()
                        .bg(crate::theme::hex(0xffffff))
                        .border_1()
                        .border_color(alpha(crate::theme::hex(0x000000), 0.15))
                        .shadow_sm(),
                )
                .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                    if let Some(v) = pick_down(event.position.x) {
                        prefs::update(cx, |p| set_down(p, v));
                    }
                })
                .on_mouse_move(move |event: &MouseMoveEvent, _, cx: &mut App| {
                    if event.pressed_button == Some(MouseButton::Left)
                        && let Some(v) = pick_move(event.position.x)
                    {
                        prefs::update(cx, |p| set_move(p, v));
                    }
                }),
        )
        .child(div().w(px(45.5)).flex().justify_end().text_size(px(12.5)).text_color(t.text_muted).child(label))
        .into_any_element()
}

fn mono_field(input: Option<Entity<TextInput>>, width: f32, t: Theme) -> AnyElement {
    div().font_family("JetBrains Mono").when(width <= 0., |d| d.w_full()).child(field(input, width, t)).into_any_element()
}

fn field(input: Option<Entity<TextInput>>, width: f32, t: Theme) -> AnyElement {
    let base = div();
    let base = if width > 0. { base.w(px(width)).flex_none() } else { base.w_full() };
    base.h(px(30.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(10.))
        .bg(t.input)
        .border_1()
        .border_color(t.border_strong)
        .text_size(px(12.5))
        .children(input)
        .into_any_element()
}

/// Electron's SmallButton: a 30 px pill on the raised surface, ringed in the strong border.
fn small_button(id: &str, label: SharedString, color: gpui::Hsla, t: Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .h(px(30.))
        .px(px(14.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .bg(t.elevated)
        .border_1()
        .border_color(t.border_strong)
        .hover(|s| s.bg(t.bg_hover))
        .cursor_pointer()
        .child(label)
}

/// Electron's .icon-btn: 26 px square, muted until hovered.
fn icon_button(id: &str, t: Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .cursor_pointer()
        .hover(|s| s.bg(t.bg_hover))
}

fn button(id: &str, label: SharedString, t: Theme, on_click: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    small_button(id, label, t.text, t).on_click(move |_, window, cx| on_click(window, cx)).into_any_element()
}


impl Workspace {
    /// The font field, with Electron's suggestions in a menu: those this machine has.
    fn font_field(&self, input: Entity<TextInput>, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let pick = div()
            .id("font-pick")
            .absolute()
            .top(px(5.))
            .right(px(5.))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover))
            .tooltip(|_, cx| crate::workspace::tooltip(crate::i18n::tr("Installed fonts"), cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let items = terminal_fonts(&cx.text_system().all_font_names())
                        .into_iter()
                        .map(|name| {
                            crate::menu::MenuItem::new(name.clone(), move |ws, _, cx| {
                                if let Some(input) = ws.font_input.clone() {
                                    input.update(cx, |input, cx| input.set_text(name.clone(), cx));
                                }
                                let name = name.clone();
                                prefs::update(cx, move |p| p.font_family = name);
                            })
                        })
                        .collect();
                    ws.open_menu(items, event.position, window, cx);
                }),
            )
            .child(svg().path("icons/chevron-right.svg").size(px(12.)).text_color(t.text_muted).with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))));
        // Like field(), with room on the right for the menu button.
        let field = div()
            .w(px(200.))
            .h(px(30.))
            .pl(px(10.))
            .pr(px(30.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .bg(t.input)
            .border_1()
            .border_color(t.border_strong)
            .text_size(px(12.5))
            .child(input);
        div().relative().flex_none().child(field).child(pick).into_any_element()
    }

    fn text_setting(
        &mut self,
        slot: fn(&mut Workspace) -> &mut Option<Entity<TextInput>>,
        value: String,
        placeholder: SharedString,
        set: fn(&mut Prefs, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        if let Some(input) = slot(self).clone() {
            return input;
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            input.set_text(value, cx);
            input
        });
        let sub = cx.subscribe_in(&input, window, move |_, input, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                let text = input.read(cx).text().to_string();
                prefs::update(cx, |p| set(p, text));
            }
            InputEvent::Submit | InputEvent::Cancel => window.blur(cx),
            InputEvent::Blur | InputEvent::SubmitAlt => {}
        });
        sub.detach();
        *slot(self) = Some(input.clone());
        input
    }

    pub(crate) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let page = self.settings_page;
        let nav: Vec<AnyElement> = SettingsPage::ALL
            .iter()
            .map(|&p| {
                let on = p == page;
                div()
                    .id(SharedString::from(format!("settings-nav-{}", p.label())))
                    .relative()
                    .child(crate::flight::spot(format!("nav:{}", p.label()), &self.spots))
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(9.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .text_color(if on { t.text } else { t.text_secondary })
                    .when(on, |d| d.bg(t.side_active))
                    .when(!on, |d| d.hover(|s| s.bg(t.side_hover).text_color(t.text)))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.settings_page = p;
                        cx.notify();
                    }))
                    .child(svg().path(p.icon()).size(px(14.)).text_color(if on { t.text } else { t.text_muted }))
                    .child(crate::i18n::tr(p.label()))
                    .into_any_element()
            })
            .collect();
        let body = match page {
            SettingsPage::Appearance => self.appearance_page(window, cx),
            SettingsPage::Terminal => self.terminal_page(window, cx),
            SettingsPage::Agents => self.agents_page(window, cx),
            SettingsPage::Workspaces => self.workspaces_page(window, cx),
            SettingsPage::Archived => self.archived_page(window, cx),
            SettingsPage::Notifications => self.notifications_page(cx),
            SettingsPage::Shortcuts => self.shortcuts_page(cx),
            SettingsPage::Phone => self.phone_page(cx),
            SettingsPage::Advanced => self.advanced_page(cx),
        };
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .pr(px(6.5))
                    .pt(px(3.25))
                    .child(
                        div()
                            .id("settings-back")
                            .relative()
                            .child(crate::flight::spot("nav:back".into(), &self.spots))
                            .mb(px(6.5))
                            .h(px(28.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(9.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_muted)
                            .hover(|s| s.bg(t.side_hover).text_color(t.text))
                            .cursor_pointer()
                            .on_click(cx.listener(|ws, _, window, cx| {
                                ws.settings_open = false;
                                ws.focus_active(window, cx);
                                cx.notify();
                            }))
                            .child(svg().path("icons/chevron-left.svg").size(px(14.)).text_color(t.text_muted))
                            .child(crate::i18n::tr("Back")),
                    )
                    .children(nav)
                    .child(div().flex_1())
                    .child(div().pb(px(9.75)).pl(px(6.5)).text_size(px(11.5)).text_color(t.text_muted).child(format!("stepbro terminal {}", env!("CARGO_PKG_VERSION")))),
            )
            .child(
                div()
                    .id("settings-card")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(crate::theme::CARD_RADIUS))
                    .bg(t.card)
                    .overflow_y_scroll()
                    .child(
                        div()
                            .mx_auto()
                            .max_w(px(680.))
                            .px(px(26.))
                            .pt(px(19.5))
                            .pb(px(32.5))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.))
                                    .text_size(px(12.5))
                                    .text_color(t.text_muted)
                                    .child(crate::i18n::tr("Settings"))
                                    .child(div().text_color(t.text_faint).child("/"))
                                    .child(div().text_color(t.text_secondary).child(crate::i18n::tr(page.label()))),
                            )
                            .child(div().mt(px(6.5)).text_size(px(22.)).line_height(px(31.9)).font_weight(FontWeight::BOLD).child(crate::i18n::tr(page.label())))
                            .child(div().mt(px(3.25)).mb(px(26.)).text_size(px(12.5)).line_height(px(18.125)).text_color(t.text_muted).child(crate::i18n::tr(page.blurb())))
                            .children(body),
                    ),
            )
    }

    fn appearance_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let p = prefs(cx).clone();
        let on = p.topito;
        let frame = self.card_topito(if on { "hello" } else { "sleep" }, cx);
        // Borders here stand in for Electron's inset rings, so the padding is one pixel smaller.
        let card = div()
            .mb(px(26.))
            .pt(px(13.))
            .pb(px(13.))
            .pl(px(13.))
            .pr(px(19.))
            .flex()
            .items_center()
            .gap(px(18.))
            .rounded(px(14.))
            .bg(alpha(t.accent, 0.07))
            .border_1()
            .border_color(crate::theme::mix(t.border, t.accent, 0.2))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(112.))
                    .h(px(76.))
                    .rounded(px(11.))
                    .overflow_hidden()
                    .bg(t.input)
                    .child(div().absolute().inset_0().rounded(px(11.)).border_1().border_color(t.border))
                    .child(div().absolute().left(px(8.)).bottom_0().child(crate::topito::sprite(frame, 4., 15, t))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(15.)).line_height(px(21.75)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child("Topito"))
                    .child(div().mt(px(3.25)).max_w(px(440.)).text_size(px(12.5)).line_height(px(18.75)).text_color(t.text_muted).child(crate::i18n::tr(
                        "Your sidekick at the foot of the sidebar: he does whatever your agents are doing, pops out at the corner of the terminal when one needs you, and answers when you click him.",
                    )))
                    .child(div().mt(px(4.875)).text_size(px(12.)).line_height(px(17.4)).text_color(t.text_secondary).child(if on {
                        crate::i18n::tr("Out at the foot of the sidebar. Click him there to ask what is going on.")
                    } else {
                        crate::i18n::tr("Asleep. Turn him on and he moves in at the foot of the sidebar.")
                    })),
            )
            .child(toggle("topito", on, Rc::new(|p, v| p.topito = v), t))
            .into_any_element();
        let swatches: Vec<AnyElement> = crate::theme::ACCENTS
            .iter()
            .map(|a| {
                let chosen = p.accent == a.id;
                let color = crate::theme::hex(if t.dark { a.dark } else { a.light });
                let id = a.id;
                let name = crate::i18n::tr(a.name);
                // The ring sits 2px out from the 18px dot and, like Electron's box-shadow, takes no room.
                div()
                    .id(SharedString::from(format!("swatch-{id}")))
                    .size(px(25.))
                    .m(px(-3.5))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .when(chosen, |d| d.border(px(1.5)).border_color(t.text))
                    .child(div().size(px(18.)).flex_none().rounded_full().bg(color).border_1().border_color(if chosen { color } else { alpha(gpui::black(), 0.12) }))
                    .tooltip(move |_, cx| crate::workspace::tooltip(name.clone(), cx))
                    .on_click(move |_, _, cx| prefs::update(cx, |p| p.accent = id.to_string()))
                    .into_any_element()
            })
            .collect();
        let logos: Vec<AnyElement> = [("light", "Light"), ("dark", "Dark")]
            .into_iter()
            .map(|(id, name)| {
                let chosen = p.logo == id;
                div()
                    .id(SharedString::from(format!("logo-{id}")))
                    .relative()
                    .pt(px(8.))
                    .pb(px(6.))
                    .px(px(10.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(if chosen { t.text } else { t.text_muted })
                    .hover(|s| s.bg(t.bg_hover))
                    .when(chosen, |d| d.child(div().absolute().inset_0().rounded(px(12.)).border(px(1.5)).border_color(t.text)))
                    .on_click(move |_, _, cx| prefs::update(cx, |p| p.logo = id.to_string()))
                    .child(gpui::img(format!("images/logo-{id}.png")).size(px(44.)).rounded(px(10.)))
                    .child(crate::i18n::tr(name))
                    .into_any_element()
            })
            .collect();
        let font = self.text_setting(|ws| &mut ws.font_input, p.font_family.clone(), "JetBrains Mono".into(), |p, v| p.font_family = v, window, cx);
        vec![
            card,
            section(
                "Theme",
                None,
                vec![
                    row_wrap(
                        crate::i18n::tr("Mode"),
                        Some(crate::i18n::tr("Window, sidebar and terminal. Agents draw their own interface with their own theme.")),
                        segmented(
                            "theme",
                            p.theme,
                            vec![(ThemeMode::System, crate::i18n::tr("Auto")), (ThemeMode::Light, crate::i18n::tr("Light")), (ThemeMode::Dark, crate::i18n::tr("Dark"))],
                            Rc::new(|p, v| p.theme = v),
                            t,
                        ),
                        t,
                    ),
                    row_wrap(
                        crate::i18n::tr("App color"),
                        Some(crate::i18n::tr("Selections, buttons and activity marks.")),
                        div().flex().items_center().gap(px(8.125)).children(swatches),
                        t,
                    ),
                    row_wrap(
                        crate::i18n::tr("Language"),
                        Some(crate::i18n::tr("Shells and agents keep their own.")),
                        segmented(
                            "language",
                            if p.language == "es" { 1 } else { 0 },
                            vec![(0, "English".into()), (1, "Español".into())],
                            Rc::new(|p, v: i32| p.language = if v == 1 { "es".into() } else { "en".into() }),
                            t,
                        ),
                        t,
                    ),
                ],
                t,
            ),
            // Only where the window can blur what is behind it, as in the Electron app.
            if crate::theme::blur_behind() {
                section(
                    "Opacity",
                    Some("How much of the desktop shows through, blurred, behind the frame and behind the terminal. At 100% both are solid."),
                    vec![
                        row(
                            crate::i18n::tr("Frame"),
                            None,
                            slider("frame-opacity", p.frame_opacity, 0., 1., 0.05, format!("{:.0}%", p.frame_opacity * 100.), Rc::new(|p, v| p.frame_opacity = v), t),
                            t,
                        ),
                        row(
                            crate::i18n::tr("Terminal"),
                            None,
                            slider("content-opacity", p.content_opacity, 0., 1., 0.05, format!("{:.0}%", p.content_opacity * 100.), Rc::new(|p, v| p.content_opacity = v), t),
                            t,
                        ),
                    ],
                    t,
                )
            } else {
                div().into_any_element()
            },
            section(
                "Logo",
                Some("The mark the app shows in the tray and on an empty pane. On macOS the Dock takes it too while the app runs."),
                vec![div().py(px(10.)).flex().items_center().gap(px(9.75)).children(logos).into_any_element()],
                t,
            ),
            section(
                "Top bar",
                Some("The bar the top edge grows into, with the window buttons in it."),
                vec![row(
                    crate::i18n::tr("Tuck it away"),
                    Some(crate::i18n::tr("Off, the bar stays open and the terminal sits below it.")),
                    toggle("bar-hides", p.bar_hides, Rc::new(|p, v| p.bar_hides = v), t),
                    t,
                )],
                t,
            ),
            section(
                "Terminal text",
                Some("The bundled JetBrains Mono renders crisply everywhere. Any font installed on this machine works too."),
                vec![
                    row(crate::i18n::tr("Font"), None, self.font_field(font, t, cx), t),
                    row(
                        crate::i18n::tr("Size"),
                        None,
                        slider("font-size", p.font_size, 11., 20., 1., format!("{} px", p.font_size), Rc::new(|p, v| p.font_size = v), t),
                        t,
                    ),
                    row(
                        crate::i18n::tr("Line height"),
                        None,
                        slider("line-height", p.line_height, 1., 1.6, 0.05, format!("{:.2}", p.line_height), Rc::new(|p, v| p.line_height = v), t),
                        t,
                    ),
                ],
                t,
            ),
            section(
                "Sidebar",
                None,
                vec![
                    row(
                        crate::i18n::tr("Width"),
                        None,
                        slider("sidebar-width", p.sidebar_width, 200., 360., 10., format!("{:.0} px", p.sidebar_width), Rc::new(|p, v| p.sidebar_width = v), t),
                        t,
                    ),
                    row(
                        crate::i18n::tr("Show it from the left edge"),
                        Some(crate::i18n::tr("Folded away, it opens when the pointer reaches the edge.")),
                        toggle("edge-peek", p.edge_peek, Rc::new(|p, v| p.edge_peek = v), t),
                        t,
                    ),
                ],
                t,
            ),
            section(
                "Discord",
                Some("While stepbro terminal is open, your Discord profile says you are using it and with which agents. Your folders, sessions and what you write never show."),
                vec![row(
                    crate::i18n::tr("Show on my Discord profile"),
                    None,
                    toggle("discord", p.discord, Rc::new(|p, v| p.discord = v), t),
                    t,
                )],
                t,
            ),
            footer(
                button("revert-appearance", crate::i18n::tr("Revert to default"), t, |_, cx| {
                    let defaults = Prefs::default();
                    prefs::update(cx, |p| {
                        p.theme = ThemeMode::System;
                        p.accent = defaults.accent;
                        p.logo = defaults.logo;
                        p.font_family = defaults.font_family;
                        p.font_size = defaults.font_size;
                        p.line_height = defaults.line_height;
                        p.sidebar_width = defaults.sidebar_width;
                        p.frame_opacity = defaults.frame_opacity;
                        p.content_opacity = defaults.content_opacity;
                        p.bar_hides = true;
                        p.edge_peek = true;
                        p.discord = true;
                    });
                }), t),
        ]
    }

    fn terminal_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let p = prefs(cx).clone();
        let shell = self.text_setting(|ws| &mut ws.shell_input, p.shell.clone(), "auto".into(), |p, v| p.shell = v, window, cx);
        let now = (!self.env.shell.is_empty()).then(|| crate::i18n::tf("Now {path}", &[("path", &self.env.shell)]));
        vec![
            section(
                "Shell",
                Some("Every new session runs this program inside the selected folder. Leave it empty to use the system default."),
                vec![row(crate::i18n::tr("Program"), now, mono_field(Some(shell), 300., t), t)],
                t,
            ),
            section(
                "Cursor",
                None,
                vec![
                    row(
                        crate::i18n::tr("Shape"),
                        None,
                        segmented(
                            "cursor",
                            p.cursor_style,
                            vec![(CursorPref::Bar, crate::i18n::tr("Bar")), (CursorPref::Block, crate::i18n::tr("Block")), (CursorPref::Underline, crate::i18n::tr("Underline"))],
                            Rc::new(|p, v| p.cursor_style = v),
                            t,
                        ),
                        t,
                    ),
                    row(crate::i18n::tr("Blink"), None, toggle("cursor-blink", p.cursor_blink, Rc::new(|p, v| p.cursor_blink = v), t), t),
                ],
                t,
            ),
            section(
                "Selection",
                None,
                vec![row(
                    crate::i18n::tr("Copy on select"),
                    Some(crate::i18n::tr("Text you select goes straight to the clipboard.")),
                    toggle("copy-on-select", p.copy_on_select, Rc::new(|p, v| p.copy_on_select = v), t),
                    t,
                )],
                t,
            ),
            section(
                "History",
                Some("Lines kept above the visible screen, per session. The host keeps the same amount while the window is closed."),
                vec![row(
                    crate::i18n::tr("Scrollback"),
                    None,
                    slider(
                        "scrollback",
                        p.scrollback as f32,
                        1000.,
                        50000.,
                        1000.,
                        format!("{}k", p.scrollback / 1000),
                        Rc::new(|p, v| p.scrollback = v as usize),
                        t,
                    ),
                    t,
                )],
                t,
            ),
            section(
                "Sessions",
                Some("Sessions run in a background host that outlives the window. When it ends — an update, a restart — stepbro terminal can bring them back on launch, resuming any agent where it stopped."),
                vec![
                    row(
                        crate::i18n::tr("Resume sessions on launch"),
                        None,
                        toggle("resume-on-launch", p.resume_on_launch, Rc::new(|p, v| p.resume_on_launch = v), t),
                        t,
                    ),
                    row(
                        crate::i18n::tr("Drop a session on another to view them side by side"),
                        Some(crate::i18n::tr("Drag a session onto the middle of another in the sidebar and they share one view. The edges still reorder.")),
                        toggle("drop-to-split", p.drop_to_split, Rc::new(|p, v| p.drop_to_split = v), t),
                        t,
                    ),
                    row(
                        crate::i18n::tr("Archived sessions shown per folder"),
                        Some(crate::i18n::tr("The rest wait behind a \"more\" row.")),
                        slider(
                            "archived-shown",
                            p.archived_shown as f32,
                            0.,
                            20.,
                            1.,
                            p.archived_shown.to_string(),
                            Rc::new(|p, v| p.archived_shown = v as usize),
                            t,
                        ),
                        t,
                    ),
                ],
                t,
            ),
            footer(
                button("revert-terminal", crate::i18n::tr("Revert to default"), t, |_, cx| {
                    let defaults = Prefs::default();
                    prefs::update(cx, |p| {
                        p.shell = String::new();
                        p.cursor_style = defaults.cursor_style;
                        p.cursor_blink = true;
                        p.copy_on_select = true;
                        p.scrollback = defaults.scrollback;
                        p.resume_on_launch = true;
                        p.drop_to_split = true;
                    });
                }), t),
        ]
    }

    /// A text field bound to one preference, made once and kept while settings are open.
    fn text_pref(
        &mut self,
        key: &'static str,
        value: String,
        placeholder: &str,
        secret: bool,
        set: fn(&mut Prefs, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        if let Some(input) = self.setting_inputs.get(key) {
            return input.clone();
        }
        let placeholder = SharedString::from(placeholder.to_string());
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            input.secret = secret;
            input.set_text(value, cx);
            input
        });
        cx.subscribe_in(&input, window, move |_, input, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                let text = input.read(cx).text().trim().to_string();
                prefs::update(cx, |p| set(p, text));
            }
            InputEvent::Submit | InputEvent::Cancel => window.blur(cx),
            InputEvent::Blur | InputEvent::SubmitAlt => {}
        })
        .detach();
        self.setting_inputs.insert(key, input.clone());
        input
    }

    fn draft_input(&mut self, key: &'static str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some(input) = self.setting_inputs.get(key) {
            return input.clone();
        }
        let placeholder = SharedString::from(placeholder.to_string());
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        cx.subscribe_in(&input, window, move |ws, _, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => ws.add_launcher(cx),
            InputEvent::Cancel => window.blur(cx),
            _ => {}
        })
        .detach();
        self.setting_inputs.insert(key, input.clone());
        input
    }

    fn add_launcher(&mut self, cx: &mut Context<Self>) {
        let (Some(name), Some(command)) = (self.setting_inputs.get("launcher-name").cloned(), self.setting_inputs.get("launcher-command").cloned()) else {
            return;
        };
        let (n, c) = (name.read(cx).text().trim().to_string(), command.read(cx).text().trim().to_string());
        if n.is_empty() || c.is_empty() {
            return;
        }
        let slug: String = n.to_lowercase().chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect();
        let id = format!("custom-{}", slug.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-"));
        prefs::update(cx, |p| {
            p.launchers.retain(|l| l.id != id);
            p.launchers.push(crate::prefs::CustomLauncher { id, name: n, command: c });
        });
        name.update(cx, |input, cx| input.set_text(String::new(), cx));
        command.update(cx, |input, cx| input.set_text(String::new(), cx));
    }

    fn agents_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let p = prefs(cx).clone();
        let claude_path_pref = p.claude_path.trim().to_string();
        let claude_at = if claude_path_pref.is_empty() { self.env.path_of("claude").map(|p| p.display().to_string()) } else { Some(claude_path_pref) };
        let mut shown: Vec<(&'static str, &'static str, Option<String>, bool)> = Vec::new();
        for preset in PRESETS {
            let at = if preset.id == "claude" { claude_at.clone() } else { self.env.path_of(preset.id).map(|p| p.display().to_string()) };
            shown.push((preset.id, preset.name, at.clone(), at.is_some()));
            if preset.id == "claude" {
                shown.push(("deepseek", "DeepSeek", claude_at.clone(), claude_at.is_some() && !p.deepseek_key.is_empty()));
            }
        }
        let detected: Vec<AnyElement> = shown
            .into_iter()
            .map(|(id, name, at, installed)| {
                // A path in the code font; words in the interface font.
                let (note, path) = match (&at, installed) {
                    (Some(path), true) => (path.clone(), true),
                    (Some(_), false) if id == "deepseek" => (crate::i18n::tr("Needs an API key").to_string(), false),
                    _ => (crate::i18n::tr("Not installed").to_string(), false),
                };
                div()
                    .py(px(6.))
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .w(px(19.5))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .child(svg().path(agent_icon(id)).size(px(14.)).text_color(if installed { agents::color(id) } else { t.text_faint })),
                    )
                    .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(if installed { t.text } else { t.text_muted }).child(name))
                    .child(div().max_w(px(320.)).truncate().when(path, |d| d.font_family("JetBrains Mono")).text_size(px(11.5)).text_color(t.text_muted).child(note))
                    .into_any_element()
            })
            .collect();
        let claude_placeholder = if self.env.installed.contains(&"claude") { "claude" } else { "/path/to/claude" };
        let claude_path = self.text_pref("claude-path", p.claude_path.clone(), claude_placeholder, false, |p, v| p.claude_path = v, window, cx);
        let deepseek_key = self.text_pref("deepseek-key", p.deepseek_key.clone(), "sk-…", true, |p, v| p.deepseek_key = v, window, cx);
        let model: &'static str = match p.deepseek_model.as_str() {
            "flash" => "flash",
            "custom" => "custom",
            _ => "pro",
        };
        let mut deepseek = vec![
            row_wrap(
                crate::i18n::tr("API key"),
                Some(crate::i18n::tr("Kept on this machine, in the app preferences.")),
                div().flex().items_center().gap(px(8.)).child(mono_field(Some(deepseek_key), 300., t)).child(button("deepseek-key", crate::i18n::tr("Get a key"), t, |_, cx| {
                    cx.open_url("https://platform.deepseek.com/api_keys")
                })),
                t,
            ),
            row_wrap(
                crate::i18n::tr("Model"),
                Some(crate::i18n::tr("Pro thinks harder; Flash is faster and cheaper. Sub-agents always use Flash.")),
                segmented(
                    "deepseek-model",
                    model,
                    vec![("pro", "V4 Pro".into()), ("flash", "V4 Flash".into()), ("custom", crate::i18n::tr("Other"))],
                    Rc::new(|p, v: &'static str| p.deepseek_model = v.to_string()),
                    t,
                ),
                t,
            ),
        ];
        if model == "custom" {
            let id = self.text_pref("deepseek-model-id", p.deepseek_model_id.clone(), "deepseek-…", false, |p, v| p.deepseek_model_id = v, window, cx);
            deepseek.push(row_wrap(
                crate::i18n::tr("Model id"),
                Some(crate::i18n::tr("The id as DeepSeek lists it. Empty, sessions use V4 Pro. New sessions and restarts pick it up.")),
                mono_field(Some(id), 300., t),
                t,
            ));
        }
        let mut launchers: Vec<AnyElement> = p
            .launchers
            .iter()
            .map(|l| {
                let id = l.id.clone();
                div()
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().w(px(140.)).flex_none().truncate().text_size(px(13.)).text_color(t.text).child(l.name.clone()))
                    .child(div().flex_1().min_w_0().truncate().font_family("JetBrains Mono").text_size(px(11.5)).text_color(t.text_muted).child(l.command.clone()))
                    .child(
                        icon_button(&format!("remove-{}", l.id), t)
                            .tooltip(|_, cx| crate::workspace::tooltip(crate::i18n::tr("Remove"), cx))
                            .child(svg().path("icons/trash-2.svg").size(px(13.)).text_color(t.text_muted))
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                prefs::update(cx, move |p| p.launchers.retain(|l| l.id != id));
                            }),
                    )
                    .into_any_element()
            })
            .collect();
        let name = self.draft_input("launcher-name", &crate::i18n::tr("Name"), window, cx);
        let command = self.draft_input("launcher-command", "command --flags", window, cx);
        let entity = cx.entity();
        launchers.push(
            div()
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(16.))
                .child(field(Some(name), 140., t))
                .child(div().flex_1().min_w_0().child(mono_field(Some(command), 0., t)))
                .child(
                    icon_button("add-launcher", t)
                        .tooltip(|_, cx| crate::workspace::tooltip(crate::i18n::tr("Add"), cx))
                        .on_click(move |_, _, cx| entity.update(cx, |ws, cx| ws.add_launcher(cx)))
                        .child(svg().path("icons/plus.svg").size(px(14.)).text_color(t.text_muted)),
                )
                .into_any_element(),
        );
        vec![
            section("Detected", Some("Type any of these in a shell and stepbro terminal recognizes it. Right-click a folder to start one directly with live status."), detected, t),
            section(
                "Permissions",
                Some("New Claude Code, Codex, Gemini and OpenCode sessions start without asking before each command or edit. You can still change the mode inside the agent, with Shift+Tab in Claude Code."),
                vec![row(
                    crate::i18n::tr("Start agents with full permissions"),
                    None,
                    toggle("full-access", p.full_access, Rc::new(|p, v| p.full_access = v), t),
                    t,
                )],
                t,
            ),
            section(
                "As you type",
                Some("Type claude, codex, gemini or opencode at a prompt and the flag that skips its permission prompts shows up in grey. Tab or → accepts it, Esc hides it."),
                vec![row(
                    crate::i18n::tr("Suggest skip-permissions flags"),
                    None,
                    toggle("flag-hints", p.flag_hints, Rc::new(|p, v| p.flag_hints = v), t),
                    t,
                )],
                t,
            ),
            section(
                "Claude Code",
                Some("stepbro terminal passes hooks to Claude per session so it can show working, waiting and done. Only set a path if the binary is not on PATH."),
                vec![row(crate::i18n::tr("Binary"), None, mono_field(Some(claude_path), 300., t), t)],
                t,
            ),
            section(
                "DeepSeek",
                Some("Claude Code on DeepSeek models, through the Anthropic-shaped API DeepSeek serves: same hooks, notes and status. With a key, DeepSeek shows up next to the other agents."),
                deepseek,
                t,
            ),
            section("Your launchers", Some("Any command becomes an entry in the folder menu and the palette."), launchers, t),
        ]
    }

    fn archived_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        if self.archived.is_empty() {
            return vec![
                div()
                    .py(px(32.5))
                    .flex()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(t.text_muted)
                    .child(crate::i18n::tr("Nothing archived. A session you archive waits here, to be restored or deleted."))
                    .into_any_element(),
            ];
        }
        let search = match self.setting_inputs.get("archived-search") {
            Some(input) => input.clone(),
            None => {
                let input = cx.new(|cx| TextInput::new(crate::i18n::tr("Search the archived…"), cx));
                cx.subscribe_in(&input, window, |_, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => cx.notify(),
                    InputEvent::Cancel | InputEvent::Submit => window.blur(cx),
                    _ => {}
                })
                .detach();
                self.setting_inputs.insert("archived-search", input.clone());
                input
            }
        };
        let words = search.read(cx).text().trim().to_lowercase();
        let describe = |info: &stepbro_proto::SessionInfo| {
            let folder = info.project.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            (crate::workspace::session_title(info).to_string(), folder, crate::i18n::tr(agents::display_name(crate::workspace::shown_preset(info))).to_string())
        };
        let ids: Vec<String> = self.archived.iter().map(|a| a.info.id.clone()).collect();
        let cards: Vec<AnyElement> = self
            .archived
            .iter()
            .filter(|a| {
                let (title, folder, agent) = describe(&a.info);
                words.is_empty() || format!("{title} {folder} {agent}").to_lowercase().contains(&words)
            })
            .map(|a| {
                let (title, folder, agent) = describe(&a.info);
                let ago = crate::overlays::time_ago(a.archived_ms);
                let when = if ago == crate::i18n::tr("just now") {
                    crate::i18n::tr("archived just now")
                } else {
                    crate::i18n::tf("archived {ago} ago", &[("ago", &ago)])
                };
                let (restore, delete) = (a.info.id.clone(), a.info.id.clone());
                let entity = cx.entity();
                let client = self.client.clone();
                // The border stands in for Electron's inset ring, so the padding is a pixel less.
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.75))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.border)
                    .px(px(12.))
                    .py(px(8.75))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(title))
                            .child(div().mt(px(1.625)).truncate().text_size(px(12.)).text_color(t.text_muted).child(format!("{folder} · {agent} · {when}"))),
                    )
                    .child(
                        small_button(&format!("restore-{restore}"), crate::i18n::tr("Restore"), t.text, t)
                            .child(svg().path("icons/archive-restore.svg").size(px(13.)).text_color(t.text))
                            .flex_row_reverse()
                            .on_click(move |_, _, cx| {
                                let id = restore.clone();
                                entity.update(cx, |ws, cx| ws.restore_archived(&id, cx));
                            }),
                    )
                    .child(
                        icon_button(&format!("delete-{delete}"), t)
                            .tooltip(|_, cx| crate::workspace::tooltip(crate::i18n::tr("Delete"), cx))
                            .child(svg().path("icons/trash-2.svg").size(px(14.)).text_color(t.danger))
                            .on_click(move |_, _, _| client.send(stepbro_proto::ClientMsg::DeleteArchived { id: delete.clone() })),
                    )
                    .into_any_element()
            })
            .collect();
        let count = ids.len();
        let delete_all = small_button("delete-archived", crate::i18n::tr("Delete all"), t.text, t)
            .child(svg().path("icons/trash-2.svg").size(px(13.)).text_color(t.text))
            .flex_row_reverse()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                    let label = if count == 1 {
                        crate::i18n::tr("Delete the archived session")
                    } else {
                        crate::i18n::tf("Delete all {n} archived sessions", &[("n", &count.to_string())])
                    };
                    let ids = ids.clone();
                    let items = vec![
                        crate::menu::MenuItem::new(label, move |ws, _, _| {
                            for id in &ids {
                                ws.client.send(stepbro_proto::ClientMsg::DeleteArchived { id: id.clone() });
                            }
                        })
                        .danger(),
                        crate::menu::MenuItem::new(crate::i18n::tr("Cancel"), |_, _, _| {}),
                    ];
                    ws.open_menu(items, event.position, window, cx);
                }),
            );
        let found = !cards.is_empty();
        let bar = div()
            .flex()
            .items_center()
            .gap(px(6.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .rounded(px(10.))
                    .bg(t.input)
                    .border_1()
                    .border_color(t.border_strong)
                    .text_size(px(13.))
                    .child(svg().path("icons/search.svg").size(px(14.)).flex_none().text_color(t.text_muted))
                    .child(div().flex_1().min_w_0().child(search)),
            )
            .child(delete_all);
        vec![
            div()
                .flex()
                .flex_col()
                .gap(px(9.75))
                .child(bar)
                .when(!found, |d| {
                    d.child(div().py(px(19.5)).flex().justify_center().text_size(px(12.5)).text_color(t.text_muted).child(crate::i18n::tr("No archived session matches.")))
                })
                .children(cards)
                .into_any_element(),
        ]
    }
    fn workspace_input(
        &mut self,
        key: String,
        value: &str,
        placeholder: &str,
        set: impl Fn(&mut stepbro_proto::Workspace, String) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        if let Some(input) = self.ws_inputs.get(&key) {
            return input.clone();
        }
        let placeholder = SharedString::from(placeholder.to_string());
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            input.set_text(value.to_string(), cx);
            input
        });
        let id = key.split(':').nth(1).unwrap_or_default().to_string();
        cx.subscribe_in(&input, window, move |ws, input, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                let text = input.read(cx).text().to_string();
                if let Some(workspace) = ws.workspaces.iter_mut().find(|w| w.id == id) {
                    set(workspace, text);
                    let saved = workspace.clone();
                    ws.client.send(stepbro_proto::ClientMsg::WorkspaceSave { workspace: saved });
                }
            }
            InputEvent::Submit | InputEvent::Cancel => window.blur(cx),
            _ => {}
        })
        .detach();
        self.ws_inputs.insert(key, input.clone());
        input
    }

    fn save_workspace(&mut self, id: &str, change: impl FnOnce(&mut stepbro_proto::Workspace), cx: &mut Context<Self>) {
        if let Some(workspace) = self.workspaces.iter_mut().find(|w| w.id == id) {
            change(workspace);
            let saved = workspace.clone();
            self.client.send(stepbro_proto::ClientMsg::WorkspaceSave { workspace: saved });
        }
        cx.notify();
    }

    fn workspaces_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let link = |w: &stepbro_proto::Workspace| format!("step://workspace/{}", workspace_slug(&w.name));
        let list = self.workspaces.clone();
        let rows: Vec<AnyElement> = list
            .iter()
            .map(|w| {
                let panes = crate::i18n::tf(if w.panes.len() == 1 { "{n} pane" } else { "{n} panes" }, &[("n", &w.panes.len().to_string())]);
                let layout = crate::i18n::tr(if w.stacked { "stacked" } else { "side by side" });
                let summary: SharedString = format!("{panes} · {layout} · {}", link(w)).into();
                let label: SharedString = if w.name.trim().is_empty() { crate::i18n::tr("Untitled") } else { w.name.clone().into() };
                let editing = self.editing_workspace.as_deref() == Some(w.id.as_str());
                let (open, copy, edit, delete) = (w.clone(), link(w), w.id.clone(), w.id.clone());
                let (entity, entity2, entity3) = (cx.entity(), cx.entity(), cx.entity());
                let client = self.client.clone();
                row(
                    label,
                    Some(summary),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.875))
                        .child(button(&format!("ws-open-{}", w.id), crate::i18n::tr("Open"), t, move |_, cx| {
                            let def = open.clone();
                            entity.update(cx, |ws, cx| {
                                ws.settings_open = false;
                                ws.open_workspace(&def, cx);
                            });
                        }))
                        .child(button(&format!("ws-link-{}", w.id), crate::i18n::tr("Copy link"), t, move |_, cx| {
                            let link = copy.clone();
                            entity2.update(cx, |ws, cx| ws.copy_text(&link, crate::i18n::tr("Link copied"), cx));
                        }))
                        .child(button(&format!("ws-edit-{}", w.id), crate::i18n::tr(if editing { "Close" } else { "Edit" }), t, move |_, cx| {
                            let id = edit.clone();
                            entity3.update(cx, |ws, cx| {
                                ws.editing_workspace = if ws.editing_workspace.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                                cx.notify();
                            });
                        }))
                        .child(danger_button(&format!("ws-delete-{}", w.id), crate::i18n::tr("Delete"), t, move |_, _| {
                            client.send(stepbro_proto::ClientMsg::WorkspaceDelete { id: delete.clone() })
                        })),
                    t,
                )
            })
            .collect();
        let example = list.first().map(link).unwrap_or_else(|| "step://workspace/my-project".into());
        let footnote = {
            let mut text = String::new();
            let mut runs = Vec::new();
            let ui = gpui::font(crate::theme::UI_FONT);
            let mono = gpui::font("JetBrains Mono");
            let mut push = |piece: &str, code: bool| {
                text.push_str(piece);
                runs.push(gpui::TextRun {
                    len: piece.len(),
                    font: if code { mono.clone() } else { ui.clone() },
                    color: if code { t.text_secondary } else { t.text_muted },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            };
            push(&format!("{} Windows: ", crate::i18n::tr("Every workspace has a link that opens it from a shortcut or a script, starting the app if it is closed.")), false);
            // No-break spaces keep each command on one line, like Electron's nowrap.
            let nb = |cmd: String| cmd.replace(' ', "\u{a0}");
            push(&nb(format!("start \"\" \"{example}\"")), true);
            push(" · macOS: ", false);
            push(&nb(format!("open \"{example}\"")), true);
            push(" · Linux: ", false);
            push(&nb(format!("xdg-open \"{example}\"")), true);
            gpui::StyledText::new(text).with_runs(runs).into_any_element()
        };
        let empty = rows.is_empty();
        let rows = if empty { vec![div().py(px(10.)).text_size(px(12.5)).text_color(t.text_muted).child(crate::i18n::tr("No workspaces yet.")).into_any_element()] } else { rows };
        let mut out = vec![section_full(
            "Your workspaces",
            Some("Each one opens its panes at once, every pane in its own folder, and types a start command as soon as the prompt is ready. Open them from here or from the palette."),
            rows,
            if empty { 0. } else { 40. },
            Some(footnote),
            t,
        )];
        let entity = cx.entity();
        let base = self.projects.first().map(|p| p.path.clone()).unwrap_or_else(crate::store::home_dir);
        out.push(footer(
            div()
                .flex()
                .gap(px(6.5))
                .child(button("ws-new", crate::i18n::tr("New workspace"), t, move |_, cx| {
                    let base = base.clone();
                    entity.update(cx, |ws, cx| {
                        let id = format!("w{:x}", stepbro_proto::now_ms());
                        let workspace = stepbro_proto::Workspace {
                            id: id.clone(),
                            name: String::new(),
                            stacked: false,
                            panes: vec![stepbro_proto::WorkspacePane { folder: base, run: "shell".into(), start: None }],
                        };
                        ws.workspaces.push(workspace.clone());
                        ws.client.send(stepbro_proto::ClientMsg::WorkspaceSave { workspace });
                        ws.editing_workspace = Some(id);
                        cx.notify();
                    });
                }))
                .into_any_element(), t));
        let Some(current) = self.editing_workspace.clone().and_then(|id| self.workspaces.iter().find(|w| w.id == id).cloned()) else { return out };
        let id = current.id.clone();
        let name = self.workspace_input(format!("name:{id}"), &current.name, "Frontend + backend", |w, v| w.name = v, window, cx);
        let layout_id = id.clone();
        let entity = cx.entity();
        let layout = segmented_with(
            "ws-layout",
            current.stacked,
            vec![(false, crate::i18n::tr("Side by side")), (true, crate::i18n::tr("Stacked"))],
            Rc::new(move |stacked, cx: &mut App| {
                let id = layout_id.clone();
                entity.update(cx, |ws, cx| ws.save_workspace(&id, |w| w.stacked = stacked, cx));
            }),
            t,
        );
        let mut editor = vec![
            group_min(vec![row(crate::i18n::tr("Name"), None, field(Some(name), 260., t), t), row(crate::i18n::tr("Layout"), None, layout, t)], 40., t),
        ];
        for (i, pane) in current.panes.iter().enumerate() {
            let folder = self.workspace_input(
                format!("folder:{id}:{i}"),
                &pane.folder.display().to_string(),
                &crate::i18n::tr("Choose a folder"),
                move |w, v| {
                    if let Some(p) = w.panes.get_mut(i) {
                        p.folder = v.into();
                    }
                },
                window,
                cx,
            );
            let start = self.workspace_input(
                format!("start:{id}:{i}"),
                pane.start.as_deref().unwrap_or_default(),
                "npm run dev",
                move |w, v| {
                    if let Some(p) = w.panes.get_mut(i) {
                        p.start = (!v.trim().is_empty()).then_some(v);
                    }
                },
                window,
                cx,
            );
            let runs = self.launchers.iter().find(|l| l.id == pane.run).map(|l| l.name.clone()).unwrap_or_else(|| "Shell".into());
            let (remove_id, pick_id, run_id) = (id.clone(), id.clone(), id.clone());
            let (e1, e2) = (cx.entity(), cx.entity());
            let removable = current.panes.len() > 1;
            editor.push(
                div()
                    .mt(px(19.5))
                    .child(
                        div()
                            .h(px(26.))
                            .mb(px(6.5))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(crate::i18n::tf("Pane {n}", &[("n", &(i + 1).to_string())])))
                            .when(removable, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("ws-remove-{i}")))
                                        .size(px(26.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(9.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.bg_hover))
                                        .tooltip(|_, cx| crate::workspace::tooltip(crate::i18n::tr("Remove pane"), cx))
                                        .on_click(move |_, _, cx| {
                                            let id = remove_id.clone();
                                            e1.update(cx, |ws, cx| {
                                                ws.ws_inputs.retain(|k, _| !k.contains(&format!(":{id}:")));
                                                ws.save_workspace(&id, |w| {
                                                    w.panes.remove(i);
                                                }, cx);
                                            });
                                        })
                                        .child(svg().path("icons/trash-2.svg").size(px(13.)).text_color(t.text_muted)),
                                )
                            }),
                    )
                    .child(group_min(vec![row(
                        crate::i18n::tr("Folder"),
                        None,
                        div().flex().items_center().gap(px(4.875)).child(field(Some(folder), 240., t)).child(button(&format!("ws-pick-{i}"), crate::i18n::tr("Choose…"), t, move |_, cx| {
                            let id = pick_id.clone();
                            e2.update(cx, |ws, cx| ws.pick_workspace_folder(&id, i, cx));
                        })),
                        t,
                    ), row(
                        crate::i18n::tr("Runs"),
                        None,
                        div()
                            .id(SharedString::from(format!("ws-runs-{i}")))
                            .w(px(200.))
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .rounded(px(10.))
                            .bg(t.input)
                            .border_1()
                            .border_color(t.border_strong)
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |ws, event: &gpui::MouseDownEvent, window, cx| {
                                    let items = ws
                                        .launchers
                                        .iter()
                                        .map(|l| {
                                            let (id, run) = (run_id.clone(), l.id.clone());
                                            crate::menu::MenuItem::new(crate::i18n::tr(&l.name), move |ws, _, cx| {
                                                let run = run.clone();
                                                ws.save_workspace(&id, move |w| {
                                                    if let Some(p) = w.panes.get_mut(i) {
                                                        p.run = run;
                                                    }
                                                }, cx)
                                            })
                                        })
                                        .collect();
                                    ws.open_menu(items, event.position, window, cx);
                                }),
                            )
                            .child(crate::i18n::tr(&runs))
                            .child(
                                svg()
                                    .path("icons/chevron-right.svg")
                                    .size(px(12.))
                                    .text_color(t.text_muted)
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))),
                            ),
                        t,
                    ),
                    div()
                        .py(px(9.75))
                        .child(div().text_size(px(13.)).text_color(t.text).child(crate::i18n::tr("Type when ready")))
                        .child(
                            div()
                                .mb(px(6.5))
                                .text_size(px(11.5))
                                .line_height(px(16.675))
                                .text_color(t.text_muted)
                                .child(crate::i18n::tr("Entered line by line once the pane settles at its prompt. For an agent, this is its first message.")),
                        )
                        .child(field(Some(start), 0., t))
                        .into_any_element()], 40., t))
                    .into_any_element(),
            );
        }
        let (add_id, open_def) = (id.clone(), current.clone());
        let (e1, e2) = (cx.entity(), cx.entity());
        let last = current.panes.last().map(|p| p.folder.clone()).unwrap_or_default();
        editor.push(footer(
            div()
                .flex()
                .gap(px(6.5))
                .child(button("ws-add-pane", crate::i18n::tr("Add pane"), t, move |_, cx| {
                    let (id, folder) = (add_id.clone(), last.clone());
                    e1.update(cx, |ws, cx| ws.save_workspace(&id, |w| w.panes.push(stepbro_proto::WorkspacePane { folder, run: "shell".into(), start: None }), cx));
                }))
                .child(button("ws-open-now", crate::i18n::tr("Open now"), t, move |_, cx| {
                    let def = open_def.clone();
                    e2.update(cx, |ws, cx| {
                        ws.settings_open = false;
                        ws.open_workspace(&def, cx);
                    });
                })),
            t,
        ));
        let title = if current.name.trim().is_empty() { crate::i18n::tr("Untitled").to_string() } else { current.name.clone() };
        out.push(
            // Apart from the list above, so the editor does not read as part of it.
            div()
                .mt(px(32.))
                .mb(px(26.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(crate::i18n::tf("Editing {name}", &[("name", &title)])))
                .child(div().mt(px(3.25)).text_size(px(12.5)).line_height(px(18.75)).text_color(t.text_muted).child(crate::i18n::tr("Changes save as you type.")))
                .child(div().mt(px(9.75)).children(editor))
                .into_any_element(),
        );
        out
    }

    fn pick_workspace_folder(&mut self, id: &str, index: usize, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |ws, cx| {
                if let Some(input) = ws.ws_inputs.get(&format!("folder:{id}:{index}")).cloned() {
                    input.update(cx, |input, cx| input.set_text(path.display().to_string(), cx));
                }
                ws.save_workspace(&id, |w| {
                    if let Some(p) = w.panes.get_mut(index) {
                        p.folder = path;
                    }
                }, cx);
            });
        })
        .detach();
    }

    fn notifications_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let p = prefs(cx).clone();
        let volume = p.sound_volume;
        vec![section(
            "Attention",
            Some("Only for sessions you are not looking at. Clicking the notification jumps to the session."),
            vec![
                row(
                    crate::i18n::tr("Notify when a session needs input or finishes"),
                    None,
                    toggle("notifications", p.notifications, Rc::new(|p, v| p.notifications = v), t),
                    t,
                ),
                row(crate::i18n::tr("Play a sound"), None, toggle("sound", p.sound, Rc::new(|p, v| p.sound = v), t), t),
                row(
                    crate::i18n::tr("Volume"),
                    None,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.75))
                        .child(slider("volume", p.sound_volume as f32, 0., 100., 5., format!("{}%", p.sound_volume), Rc::new(|p, v| p.sound_volume = v as u8), t))
                        .child(button("try-sound", crate::i18n::tr("Try it"), t, move |_, _| notify::play_sound(volume))),
                    t,
                ),
            ],
            t,
        )]
    }

    pub(crate) fn record_shortcut(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if self.recording.as_ref().map(|(r, _)| *r) == Some(id) {
            self.recording = None;
            cx.notify();
            return;
        }
        let entity = cx.entity().downgrade();
        let sub = cx.intercept_keystrokes(move |event, _, cx| {
            let Some(entity) = entity.upgrade() else { return };
            if event.keystroke.is_modifier_key() {
                return;
            }
            cx.stop_propagation();
            let keystroke = event.keystroke.clone();
            entity.update(cx, |ws, cx| ws.recorded(&keystroke, cx));
        });
        self.recording = Some((id, sub));
        cx.notify();
    }

    fn recorded(&mut self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) {
        let Some(id) = self.recording.as_ref().map(|(id, _)| *id) else { return };
        let m = keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.platform && !m.shift;
        let mut overrides = prefs(cx).keybindings.clone();
        if plain && keystroke.key == "escape" {
            self.recording = None;
            cx.notify();
            return;
        }
        if plain && matches!(keystroke.key.as_str(), "backspace" | "delete") {
            overrides.insert(id.to_string(), None);
            prefs::update(cx, |p| p.keybindings = overrides);
            self.recording = None;
            return;
        }
        let Some(mut chord) = crate::shortcuts::chord_from(keystroke) else { return };
        if id == "jump" {
            let (head, key) = chord.rsplit_once('+').unwrap_or(("", chord.as_str()));
            if !matches!(key, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") {
                self.shortcut_note(id, crate::i18n::tr("Press the modifier with any digit, 1 to 9"), true, cx);
                return;
            }
            chord = if head.is_empty() { "Digit".into() } else { format!("{head}+Digit") };
        }
        if let Some(problem) = crate::shortcuts::problem(&chord) {
            self.shortcut_note(id, crate::i18n::tr(problem), true, cx);
            return;
        }
        let taken = crate::shortcuts::SHORTCUTS
            .iter()
            .find(|s| s.id != id && crate::shortcuts::current(&overrides, s.id).as_deref() == Some(chord.as_str()));
        let default = crate::shortcuts::find(id).map(|s| s.default_chord()).unwrap_or_default();
        if chord == default {
            overrides.remove(id);
        } else {
            overrides.insert(id.to_string(), Some(chord));
        }
        if let Some(taken) = taken {
            overrides.insert(taken.id.to_string(), None);
        }
        prefs::update(cx, |p| p.keybindings = overrides);
        self.recording = None;
        if let Some(taken) = taken {
            let label = crate::i18n::tr(taken.label);
            self.shortcut_note(id, crate::i18n::tf("Taken from “{label}”, which has no key now", &[("label", &label)]), false, cx);
        }
        cx.notify();
    }

    fn shortcut_note(&mut self, id: &'static str, text: SharedString, error: bool, cx: &mut Context<Self>) {
        self.shortcut_note = Some((id, text, error));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            let _ = this.update(cx, |ws, cx| {
                if ws.shortcut_note.as_ref().is_some_and(|n| n.0 == id) {
                    ws.shortcut_note = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn shortcuts_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let overrides = prefs(cx).keybindings.clone();
        let caps = |chord: &str| -> AnyElement { crate::shortcuts::keycaps(chord, t) };
        let changed = !overrides.is_empty();
        let mut out = vec![
            div()
                .mb(px(19.5))
                .flex()
                .items_start()
                .gap(px(13.))
                .child(
                    div()
                        .max_w(px(560.))
                        .text_size(px(12.5))
                        .line_height(px(18.75))
                        .text_color(t.text_muted)
                        .child(crate::i18n::tr("Click a shortcut to change it, then press the new keys. Esc keeps the old one, Backspace removes it. A combination that is already in use moves to the shortcut you are editing.")),
                )
                .when(changed, |d| {
                    d.child(div().ml_auto().flex_none().child(button("reset-keys", crate::i18n::tr("Reset all"), t, |_, cx| {
                        prefs::update(cx, |p| p.keybindings.clear())
                    })))
                })
                .into_any_element(),
        ];
        for group in crate::shortcuts::GROUPS {
            let rows: Vec<AnyElement> = crate::shortcuts::SHORTCUTS
                .iter()
                .filter(|s| s.group == group)
                .map(|s| {
                    let id = s.id;
                    let chord = crate::shortcuts::current(&overrides, id);
                    let custom = overrides.contains_key(id);
                    let active = self.recording.as_ref().map(|(r, _)| *r) == Some(id);
                    let note = self.shortcut_note.as_ref().filter(|n| n.0 == id).map(|n| (n.1.clone(), n.2));
                    let entity = cx.entity();
                    let reset_entity = cx.entity();
                    let default_label = crate::shortcuts::display_parts(s.default_chord()).join(" ");
                    div()
                        .relative()
                        .children(crate::flight::probe(format!("row:{}", s.label)))
                        .flex_1()
                        .py(px(3.25))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_size(px(13.)).text_color(t.text).child(crate::i18n::tr(s.label)))
                                .children(note.map(|(text, error)| div().text_size(px(11.5)).text_color(if error { t.danger } else { t.text_muted }).child(text))),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(3.25))
                                .when(custom && !active, |d| {
                                    let tip = crate::i18n::tf("Back to {chord}", &[("chord", &default_label)]);
                                    d.child(
                                        icon_button(&format!("key-reset-{id}"), t)
                                            .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
                                            .on_click(move |_, _, cx| {
                                                reset_entity.update(cx, |_, cx| prefs::update(cx, |p| {
                                                    p.keybindings.remove(id);
                                                }))
                                            })
                                            .child(svg().path("icons/rotate-ccw.svg").size(px(12.)).text_color(t.text_muted)),
                                    )
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!("key-{id}")))
                                        .relative()
                                        .min_h(px(24.))
                                        .px(px(4.))
                                        .py(px(2.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .when(!active, |d| d.hover(|s| s.bg(t.bg_hover)))
                                        .when(active, |d| d.bg(t.elevated).child(div().absolute().inset_0().rounded(px(6.)).border_1().border_color(t.accent)))
                                        .tooltip(move |_, cx| crate::workspace::tooltip(crate::i18n::tr(if active { "Press the new keys" } else { "Click to change" }), cx))
                                        .on_click(move |_, _, cx| entity.update(cx, |ws, cx| ws.record_shortcut(id, cx)))
                                        .child(match (active, chord) {
                                            (true, _) => div().px(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.accent).child(crate::i18n::tr("Press keys…")).into_any_element(),
                                            (false, Some(chord)) => caps(&chord),
                                            (false, None) => div().px(px(4.)).text_size(px(11.5)).text_color(t.text_muted).child(crate::i18n::tr("No key")).into_any_element(),
                                        }),
                                ),
                        )
                        .into_any_element()
                })
                .collect();
            out.push(section_min(group, None, rows, 36., t));
        }
        let copy = if cfg!(target_os = "macos") { "Mod+C" } else { "Mod+Shift+C" };
        let muted = |text: SharedString| div().text_size(px(12.5)).text_color(t.text_muted).child(text).into_any_element();
        out.push(section(
            "Mouse and clipboard",
            Some("These come with the terminal and cannot be changed."),
            vec![
                row(
                    crate::i18n::tr("Copy selection"),
                    None,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(caps(copy))
                        .when(!cfg!(target_os = "macos"), |d| {
                            d.child(muted(crate::i18n::tr("or"))).child(caps("Mod+C")).child(muted(crate::i18n::tr("with a selection")))
                        }),
                    t,
                ),
                row(crate::i18n::tr("Paste text, or hand an image to the agent"), None, caps("Mod+V"), t),
                row(
                    crate::i18n::tr("Arrange panes"),
                    None,
                    div().max_w(px(340.)).text_size(px(12.5)).text_color(t.text_muted).child(crate::i18n::tr("Drag a session from the sidebar, or a card title, onto an edge of a pane.")),
                    t,
                ),
                row(crate::i18n::tr("Drop files onto the terminal"), None, muted(crate::i18n::tr("Inserts their paths.")), t),
            ],
            t,
        ));
        out
    }

    fn phone_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let (on, urls) = self.remote.clone();
        let client = self.client.clone();
        let switch = div()
            .id("phone-access")
            .relative()
            .w(px(34.))
            .h(px(20.))
            .flex_none()
            .rounded_full()
            .cursor_pointer()
            .bg(if on { t.accent } else { t.border_strong })
            .on_click(move |_, _, _| client.send(stepbro_proto::ClientMsg::Remote { on: !on }))
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(if on { 16. } else { 2. }))
                    .size(px(16.))
                    .rounded_full()
                    .bg(if on { t.on_accent } else { crate::theme::hex(0xffffff) })
                    .shadow_sm(),
            );
        let mut rows = vec![row(
            crate::i18n::tr("Open stepbro terminal on my phone"),
            Some(crate::i18n::tr("Your phone and this computer have to be on the same network, or both on Tailscale.")),
            switch,
            t,
        )];
        let mut sections = Vec::new();
        if on && let Some(url) = urls.first().cloned() {
            let copy = url.clone();
            rows.push(row(
                crate::i18n::tr("Link"),
                Some(crate::i18n::tr("Anyone with this link can use your terminals. Keep it to yourself.")),
                button("copy-link", crate::i18n::tr("Copy link"), t, move |_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()))),
                t,
            ));
            sections.push(section("Phone access", None, rows, t));
            sections.push(
                div()
                    .mb(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(qr(&url, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(crate::i18n::tr("Scan it with your phone's camera")))
                            .child(div().text_size(px(12.5)).text_color(t.text_muted).child(crate::i18n::tr("You will see every session, which ones need you, their real terminal and a box to answer. Add it to your home screen to open it like an app."))),
                    )
                    .into_any_element(),
            );
        } else {
            sections.push(section("Phone access", None, rows, t));
        }
        sections
    }

    fn resource_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let value = |text: String| div().text_size(px(12.5)).text_color(t.text_muted).child(text).into_any_element();
        let host = self.host_stats.clone();
        let waiting = || "…".to_string();
        let memory = vec![
            row(
                crate::i18n::tr("App"),
                Some(crate::i18n::tr("Window, main process and helpers")),
                value(if self.app_memory > 0 { format_bytes(self.app_memory) } else { waiting() }),
                t,
            ),
            row(
                crate::i18n::tr("Session host"),
                Some(host.as_ref().map(|h| format!("pid {}", h.pid).into()).unwrap_or_else(|| crate::i18n::tr("Waiting for the host…"))),
                value(host.as_ref().map(|h| format_bytes(h.memory)).unwrap_or_else(waiting)),
                t,
            ),
            row(
                crate::i18n::tr("Scrollback on disk"),
                host.as_ref().map(|h| crate::i18n::tf(
                    if h.sessions_on_disk == 1 { "{n} session kept, with what it printed" } else { "{n} sessions kept, with what they printed" },
                    &[("n", &h.sessions_on_disk.to_string())],
                )),
                value(host.as_ref().map(|h| format_bytes(h.scrollback_bytes)).unwrap_or_else(waiting)),
                t,
            ),
        ];
        let mut running: Vec<stepbro_proto::SessionStats> =
            host.map(|h| h.sessions).unwrap_or_default().into_iter().filter(|r| self.sessions.iter().any(|s| s.info.id == r.id)).collect();
        running.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
        let (cpu, mem) = running.iter().fold((0f32, 0u64), |(c, m), r| (c + r.cpu, m + r.memory));
        let summary = if running.is_empty() {
            crate::i18n::tr("Nothing running right now.").to_string()
        } else {
            crate::i18n::tf(
                "{n} running · {cpu} CPU · {mem} memory. Sorted by CPU use.",
                &[("n", &running.len().to_string()), ("cpu", &format_cpu(cpu)), ("mem", &format_bytes(mem))],
            )
            .to_string()
        };
        let rows: Vec<AnyElement> = running
            .iter()
            .filter_map(|r| {
                let session = self.sessions.iter().find(|s| s.info.id == r.id)?;
                let info = &session.info;
                let processes = if r.processes == 1 {
                    crate::i18n::tr("1 process").to_string()
                } else {
                    crate::i18n::tf("{n} processes", &[("n", &r.processes.to_string())]).to_string()
                };
                let hint = format!("{} · pid {} · {processes}", crate::i18n::tr(agents::display_name(crate::workspace::shown_preset(info))), r.pid);
                let (open, stop) = (info.id.clone(), info.id.clone());
                let entity = cx.entity();
                let client = self.client.clone();
                let metric = |value: String, label: SharedString| {
                    div()
                        .w(px(52.))
                        .flex()
                        .flex_col()
                        .items_end()
                        .child(div().text_size(px(12.5)).text_color(t.text).child(value))
                        .child(div().text_size(px(11.5)).text_color(t.text_muted).child(label))
                };
                Some(
                    div()
                        .flex_1()
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(9.75))
                                .child(
                                    div()
                                        .size(px(22.75))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(t.border)
                                        .child(svg().path(agent_icon(crate::workspace::shown_preset(info))).size(px(14.)).text_color(agents::color(crate::workspace::shown_preset(info)))),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().truncate().text_size(px(13.)).text_color(t.text).child(crate::workspace::session_title(info)))
                                        .child(div().truncate().text_size(px(11.5)).text_color(t.text_muted).child(hint)),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(16.25))
                                .child(metric(format_cpu(r.cpu), "CPU".into()))
                                .child(metric(format_bytes(r.memory), crate::i18n::tr("Memory")))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.875))
                                        .child(button(&format!("res-open-{open}"), crate::i18n::tr("Open"), t, move |window, cx| {
                                            let id = open.clone();
                                            entity.update(cx, |ws, cx| {
                                                ws.settings_open = false;
                                                ws.activate(&id, window, cx);
                                            });
                                        }))
                                        .child(danger_button(&format!("res-stop-{stop}"), crate::i18n::tr("Stop"), t, move |_, _| {
                                            client.send(stepbro_proto::ClientMsg::Kill { id: stop.clone() })
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            })
            .collect();
        let reveal = if cfg!(target_os = "macos") {
            crate::i18n::tr("Show in Finder")
        } else if cfg!(windows) {
            crate::i18n::tr("Show in Explorer")
        } else {
            crate::i18n::tr("Show in file manager")
        };
        let core = stepbro_proto::core_dir();
        let log = core.join("core.log");
        let (core_open, log_open) = (core.clone(), log.clone());
        let refresh_client = self.client.clone();
        let refresh = button("res-refresh", crate::i18n::tr("Refresh"), t, move |_, _| refresh_client.send(stepbro_proto::ClientMsg::Stats));
        vec![
            section("Memory", Some("What the app and its session host are using right now."), memory, t),
            section_with("Running terminals", Some(&summary), Some(refresh), rows, 40., None, t),
            section(
                "Diagnostics",
                Some("Where stepbro terminal keeps session data, and the host log with hook and MCP traffic."),
                vec![
                    row(
                        crate::i18n::tr("Session data"),
                        Some(core.display().to_string().into()),
                        button("open-core", reveal.clone(), t, move |_, cx| cx.open_with_system(&core_open)),
                        t,
                    ),
                    row(crate::i18n::tr("Host log"), Some(log.display().to_string().into()), button("open-log", reveal, t, move |_, cx| cx.reveal_path(&log_open)), t),
                ],
                t,
            ),
        ]
    }

    fn advanced_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let status: SharedString = match (self.core_lost, self.core_pid) {
            (true, _) => crate::i18n::tr("Not running"),
            (false, Some(_)) => crate::i18n::tf("Connected to host {version}", &[("version", stepbro_proto::VERSION)]),
            (false, None) => crate::i18n::tr("Connecting…"),
        };
        let client = self.client.clone();
        let p = prefs(cx).clone();
        let mut out = Vec::new();
        let entity = cx.entity();
        let action = match &self.update {
            crate::updates::Update::Available(_) => Some(button("update-open", crate::i18n::tr("Open download page"), t, |_, cx| cx.open_url(crate::updates::RELEASES_URL))),
            crate::updates::Update::Checking => None,
            _ => Some(button("update-check", crate::i18n::tr("Check now"), t, move |_, cx| entity.update(cx, |ws, cx| ws.check_updates(cx)))),
        };
        let news = cx.entity();
        out.push(section(
            "Updates",
            Some("New versions are announced here and in the title bar. The download page has the installer for your system."),
            vec![
                row(crate::i18n::tr("Version"), Some(self.update_hint().into()), div().children(action), t),
                row(
                    crate::i18n::tr("What’s new"),
                    Some(crate::i18n::tr("What changed in each release")),
                    button("whats-new-show", crate::i18n::tr("Show"), t, move |_, cx| news.update(cx, |ws, cx| ws.show_whats_new(true, cx))),
                    t,
                ),
            ],
            t,
        ));
        let importer = cx.entity();
        out.push(section(
            "From the Electron app",
            Some("The first time it opens, the beta brings over the Electron app's settings, folders, launchers, workspaces and notes. Open sessions stay in the Electron app."),
            vec![row(
                crate::i18n::tr("Bring them over again"),
                Some(crate::i18n::tr("Replaces these settings; folders and notes are added.")),
                button("import-electron", crate::i18n::tr("Import"), t, move |_, cx| importer.update(cx, |ws, cx| ws.import_electron(cx))),
                t,
            )],
            t,
        ));
        if cfg!(target_os = "windows") {
            out.push(section(
                "Closing the window",
                Some("Your sessions keep running either way. In the tray, the app also keeps telling you when one finishes or needs you."),
                vec![row(
                    crate::i18n::tr("Keep running in the tray"),
                    Some(crate::i18n::tr("Off, closing the window quits the app.")),
                    toggle("close-to-tray", p.close_to_tray, Rc::new(|p, v| p.close_to_tray = v), t),
                    t,
                )],
                t,
            ));
        }
        out.extend([
            section(
                "Session host",
                Some("A small background process owns every shell so they survive the window. Restarting it ends the shells that are open right now."),
                vec![row(
                    crate::i18n::tr("Status"),
                    Some(status),
                    button("restart-host", crate::i18n::tr("Restart host"), t, move |_, _| client.send(stepbro_proto::ClientMsg::Shutdown)),
                    t,
                )],
                t,
            ),
        ]);
        out.extend(self.resource_sections(cx));
        out
    }
}

fn format_bytes(n: u64) -> String {
    const MB: f64 = 1024. * 1024.;
    let n = n as f64;
    if n >= 1024. * MB {
        format!("{:.1} GB", n / (1024. * MB))
    } else if n >= MB {
        format!("{} MB", (n / MB).round())
    } else {
        format!("{} KB", (n / 1024.).round())
    }
}

fn format_cpu(n: f32) -> String {
    if n < 10. { format!("{n:.1}%") } else { format!("{}%", n.round()) }
}

fn qr(text: &str, t: Theme) -> AnyElement {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else { return div().into_any_element() };
    let width = code.width();
    let dark: Vec<bool> = code.to_colors().iter().map(|c| *c == qrcode::Color::Dark).collect();
    const MODULE: f32 = 4.;
    let side = MODULE * (width as f32 + 8.);
    let _ = t;
    div()
        .size(px(side))
        .flex_none()
        .rounded(px(12.))
        .bg(crate::theme::hex(0xffffff))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let origin = bounds.origin + gpui::point(px(MODULE * 4.), px(MODULE * 4.));
                    for (i, on) in dark.iter().enumerate() {
                        if *on {
                            let (x, y) = ((i % width) as f32, (i / width) as f32);
                            window.paint_quad(gpui::fill(
                                Bounds::new(origin + gpui::point(px(x * MODULE), px(y * MODULE)), gpui::size(px(MODULE), px(MODULE))),
                                crate::theme::hex(0x000000),
                            ));
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

impl Workspace {
    /// The frame Topito shows on the Appearance card; plays the clip while the page is open.
    fn card_topito(&mut self, name: &'static str, cx: &mut Context<Self>) -> usize {
        if self.card_clip != name {
            self.card_clip = name;
            self.card_step = 0;
        }
        if !self.card_playing {
            self.card_playing = true;
            cx.spawn(async move |this, cx| {
                loop {
                    let wait = this
                        .update(cx, |ws, cx| {
                            if !(ws.settings_open && ws.settings_page == SettingsPage::Appearance) {
                                ws.card_playing = false;
                                return None;
                            }
                            let clip = crate::topito::clip(ws.card_clip);
                            let ms = clip.frames[ws.card_step % clip.frames.len()].1;
                            ws.card_step += 1;
                            if ws.card_step >= clip.frames.len() {
                                ws.card_step = clip.intro;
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
        let clip = crate::topito::clip(self.card_clip);
        clip.frames[self.card_step % clip.frames.len()].0 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_fixed_width_fonts_and_icon_fonts() {
        let installed: Vec<String> = ["Arial", "Menlo", "Cascadia Code", "CaskaydiaCove Nerd Font", "Symbols Nerd Font Mono", ".SF NS Mono", "MesloLGS NF"].map(String::from).to_vec();
        assert_eq!(terminal_fonts(&installed), ["JetBrains Mono", "Menlo", "Cascadia Code", "CaskaydiaCove Nerd Font", "MesloLGS NF", "Symbols Nerd Font Mono"]);
        assert_eq!(icon_fonts(&installed), ["Symbols Nerd Font Mono", "CaskaydiaCove Nerd Font", "MesloLGS NF"]);
    }
}
