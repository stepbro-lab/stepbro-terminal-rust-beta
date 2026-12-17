use std::rc::Rc;

use gpui::{
    AnyElement, Anchor, Context, FocusHandle, KeyDownEvent, Pixels, Point, SharedString, Window, anchored, deferred, div, prelude::*, px,
    relative, svg,
};

use crate::theme::theme;
use crate::workspace::Workspace;

pub type MenuAction = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

pub struct MenuItem {
    pub label: SharedString,
    pub enabled: bool,
    pub danger: bool,
    pub divider: bool,
    pub submenu: Vec<MenuItem>,
    pub action: MenuAction,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>, action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static) -> Self {
        Self { label: label.into(), enabled: true, danger: false, divider: false, submenu: Vec::new(), action: Rc::new(action) }
    }

    pub fn submenu(label: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        let enabled = !items.is_empty();
        Self { enabled, submenu: items, ..Self::new(label, |_, _, _| {}) }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Draws a separator line above this item.
    pub fn divider(mut self) -> Self {
        self.divider = true;
        self
    }
}

pub struct Menu {
    pub items: Vec<MenuItem>,
    pub position: Point<Pixels>,
    pub corner: Anchor,
    pub cursor: Option<usize>,
    pub open_sub: Option<usize>,
    pub sub_cursor: Option<usize>,
    pub focus: FocusHandle,
}

impl Menu {
    pub fn new(items: Vec<MenuItem>, position: Point<Pixels>, corner: Anchor, focus: FocusHandle) -> Self {
        Self { items, position, corner, cursor: None, open_sub: None, sub_cursor: None, focus }
    }

    fn selectable(items: &[MenuItem]) -> Vec<usize> {
        items.iter().enumerate().filter(|(_, it)| it.enabled).map(|(i, _)| i).collect()
    }

    fn step(items: &[MenuItem], cursor: Option<usize>, down: bool) -> Option<usize> {
        let list = Self::selectable(items);
        if list.is_empty() {
            return None;
        }
        let at = cursor.and_then(|c| list.iter().position(|&i| i == c));
        Some(match (at, down) {
            (None, true) => list[0],
            (None, false) => list[list.len() - 1],
            (Some(i), true) => list[(i + 1) % list.len()],
            (Some(i), false) => list[(i + list.len() - 1) % list.len()],
        })
    }
}

impl Workspace {
    fn menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else { return };
        cx.stop_propagation();
        let in_sub = menu.open_sub.filter(|&i| menu.sub_cursor.is_some() && !menu.items[i].submenu.is_empty());
        match event.keystroke.key.as_str() {
            "escape" => {
                if in_sub.is_some() {
                    menu.sub_cursor = None;
                } else {
                    self.close_menu(cx);
                    return;
                }
            }
            "down" | "up" => {
                let down = event.keystroke.key == "down";
                match in_sub {
                    Some(i) => menu.sub_cursor = Menu::step(&menu.items[i].submenu, menu.sub_cursor, down),
                    None => {
                        menu.cursor = Menu::step(&menu.items, menu.cursor, down);
                        menu.open_sub = menu.cursor.filter(|&c| !menu.items[c].submenu.is_empty());
                    }
                }
            }
            "right" => {
                if let Some(c) = menu.cursor.filter(|&c| !menu.items[c].submenu.is_empty()) {
                    menu.open_sub = Some(c);
                    menu.sub_cursor = Menu::step(&menu.items[c].submenu, None, true);
                }
            }
            "left" => menu.sub_cursor = None,
            "enter" => {
                let action = match in_sub {
                    Some(i) => menu.sub_cursor.map(|s| menu.items[i].submenu[s].action.clone()),
                    None => match menu.cursor {
                        Some(c) if !menu.items[c].submenu.is_empty() => {
                            menu.open_sub = Some(c);
                            menu.sub_cursor = Menu::step(&menu.items[c].submenu, None, true);
                            None
                        }
                        Some(c) => Some(menu.items[c].action.clone()),
                        None => None,
                    },
                };
                if let Some(action) = action {
                    self.close_menu(cx);
                    action(self, window, cx);
                    return;
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

fn panel(items: &[MenuItem], cursor: Option<usize>, open_sub: Option<usize>, sub_cursor: Option<usize>, depth: usize, cx: &mut Context<Workspace>) -> gpui::Div {
    let t = theme(cx);
    let rows: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let action = item.action.clone();
            let enabled = item.enabled;
            let has_sub = !item.submenu.is_empty();
            let lit = enabled && (cursor == Some(i) || (depth == 0 && open_sub == Some(i)));
            let color = if !enabled { t.text_faint } else if item.danger { t.danger } else { t.text };
            let sub = (depth == 0 && has_sub && open_sub == Some(i))
                .then(|| div().absolute().top_0().left(relative(1.)).ml(px(-2.)).child(panel(&item.submenu, sub_cursor, None, None, 1, cx)));
            div()
                .when(item.divider && i > 0, |d| d.child(div().mx(px(6.5)).my(px(3.25)).h(px(1.)).bg(t.border)))
                .child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id(("menu-item", depth * 1000 + i))
                                .h(px(22.75))
                                .px(px(8.125))
                                .flex()
                                .items_center()
                                .gap(px(6.5))
                                .rounded(px(6.))
                                .text_size(px(13.))
                                .text_color(color)
                                .when(lit, |d| d.bg(t.bg_active))
                                .when(enabled, |d| d.cursor_pointer())
                                .on_hover(cx.listener(move |ws, hovered: &bool, _, cx| {
                                    if !*hovered {
                                        return;
                                    }
                                    let Some(menu) = ws.menu.as_mut() else { return };
                                    if depth == 0 {
                                        menu.cursor = enabled.then_some(i);
                                        menu.open_sub = has_sub.then_some(i);
                                        menu.sub_cursor = None;
                                    } else {
                                        menu.sub_cursor = enabled.then_some(i);
                                    }
                                    cx.notify();
                                }))
                                .on_click(cx.listener(move |ws, _, window, cx| {
                                    if !enabled || has_sub {
                                        return;
                                    }
                                    ws.close_menu(cx);
                                    action(ws, window, cx);
                                }))
                                .child(div().flex_1().whitespace_nowrap().overflow_hidden().text_ellipsis().child(item.label.clone()))
                                .when(has_sub, |d| d.child(svg().path("icons/chevron-right.svg").size(px(13.)).flex_none().text_color(t.text_muted))),
                        )
                        .children(sub),
                )
                .into_any_element()
        })
        .collect();
    // The border stands in for Electron's inset ring, so the padding is a pixel less.
    div()
        .min_w(px(188.))
        .p(px(2.25))
        .flex()
        .flex_col()
        .rounded(px(14.))
        .bg(t.elevated)
        .border_1()
        .border_color(t.border_strong)
        .shadow(t.pop())
        .children(rows)
}

pub fn render(menu: &Menu, cx: &mut Context<Workspace>) -> AnyElement {
    let body = panel(&menu.items, menu.cursor, menu.open_sub, menu.sub_cursor, 0, cx)
        .id("menu")
        .track_focus(&menu.focus)
        .occlude()
        .on_key_down(cx.listener(|ws, event: &KeyDownEvent, window, cx| ws.menu_key(event, window, cx)))
        .on_mouse_down_out(cx.listener(|ws, _, _, cx| ws.close_menu(cx)));
    deferred(anchored().anchor(menu.corner).position(menu.position).snap_to_window_with_margin(px(8.)).child(body)).with_priority(1).into_any_element()
}
