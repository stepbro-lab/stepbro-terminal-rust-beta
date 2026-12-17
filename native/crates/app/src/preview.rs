use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AnyElement, Bounds, Context, Entity, Pixels, Window, canvas, div, prelude::*, px, relative, svg};

use crate::i18n::tr;
use crate::input::{InputEvent, TextInput};
use crate::theme::{CARD_RADIUS, theme};
use crate::workspace::Workspace;

type Native = wry::WebView;

const CONSOLE: &str = r#"(() => { if (window.__stepLog) return; window.__stepLog = []; const show = (x) => { if (typeof x === 'string') return x; try { return JSON.stringify(x) } catch { return String(x) } }; const push = (k, a) => { try { window.__stepLog.push(k + ': ' + a.map(show).join(' ')); if (window.__stepLog.length > 500) window.__stepLog.shift() } catch {} }; for (const k of ['log', 'info', 'warn', 'error', 'debug']) { const o = console[k]; console[k] = (...a) => { push(k, a); o.apply(console, a) } } addEventListener('error', (e) => push('error', [e.message + (e.filename ? ' (' + e.filename + ':' + e.lineno + ')' : '')])); addEventListener('unhandledrejection', (e) => push('error', ['Unhandled rejection: ' + ((e.reason && e.reason.message) || e.reason)])) })()"#;

pub struct Preview {
    pub session: String,
    pub url: String,
    pub input: Entity<TextInput>,
    view: Rc<RefCell<Option<Native>>>,
    placed: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// Linux has no web view inside a GPUI window: the page gets a GTK window of its own.
    #[cfg(target_os = "linux")]
    window: Option<gtk::Window>,
    #[cfg(target_os = "linux")]
    closed: Rc<std::cell::Cell<bool>>,
}

/// Turns what was typed in the address bar into a URL, the way the Electron preview did.
pub fn normalize(text: &str) -> String {
    let t = text.trim();
    if t.contains("://") {
        return t.to_string();
    }
    if let Some(port) = t.strip_prefix(':') {
        return format!("http://localhost:{port}");
    }
    let local = t.starts_with("localhost") || t.starts_with("127.") || t.starts_with("0.0.0.0") || t.starts_with("[::1]");
    if local { format!("http://{t}") } else { format!("https://{t}") }
}

pub fn is_local(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.starts_with("localhost") || rest.starts_with("127.") || rest.starts_with("0.0.0.0") || rest.starts_with("[::1]")
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn rect(bounds: Bounds<Pixels>) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(f64::from(f32::from(bounds.origin.x)), f64::from(f32::from(bounds.origin.y))).into(),
        size: wry::dpi::LogicalSize::new(f64::from(f32::from(bounds.size.width)), f64::from(f32::from(bounds.size.height))).into(),
    }
}

impl Preview {
    fn navigate(&mut self, url: String) {
        self.url = url.clone();
        if let Some(view) = self.view.borrow().as_ref() {
            let _ = view.load_url(&url);
        }
    }

    fn script(&self, js: &str) {
        if let Some(view) = self.view.borrow().as_ref() {
            let _ = view.evaluate_script(js);
        }
    }

    /// Runs an agent's script and sends its answer back to the core through the page's IPC.
    pub fn run(&self, req: u64, script: &str) -> bool {
        let wrapped = format!(
            "Promise.resolve().then(() => {script}).then((r) => window.ipc.postMessage(JSON.stringify({{ req: {req}, ok: true, result: typeof r === 'string' ? r : JSON.stringify(r) }})), (e) => window.ipc.postMessage(JSON.stringify({{ req: {req}, ok: false, result: String((e && e.message) || e) }})))"
        );
        self.view.borrow().as_ref().is_some_and(|view| view.evaluate_script(&wrapped).is_ok())
    }

    /// A PNG of what the page shows, handed to `done` once WebKit has drawn it.
    #[cfg(target_os = "macos")]
    pub fn screenshot(&self, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
        use objc2_foundation::{NSDictionary, NSError, NSNumber};
        use objc2_web_kit::WKSnapshotConfiguration;
        use wry::WebViewExtMacOS;

        let Some(view) = self.view.borrow().as_ref().map(|v| v.webview()) else {
            done(Err("The preview is not open.".into()));
            return;
        };
        let done = std::cell::Cell::new(Some(done));
        let handler = block2::RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            let Some(done) = done.take() else { return };
            // SAFETY: WebKit passes a valid image or null.
            let png = unsafe { image.as_ref() }
                .and_then(|image| image.TIFFRepresentation())
                .and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff))
                .and_then(|rep| unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) })
                .map(|data| data.to_vec());
            done(png.ok_or_else(|| "The preview could not be captured.".to_string()));
        });
        // SAFETY: called on the main thread with a live WKWebView; the block outlives the call.
        unsafe {
            let Some(mtm) = objc2::MainThreadMarker::new() else { return };
            let config = WKSnapshotConfiguration::new(mtm);
            let width = view.frame().size.width.min(1024.);
            config.setSnapshotWidth(Some(&NSNumber::new_f64(width)));
            view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
        }
    }

    /// A PNG of what the page shows, from WebView2's DevTools protocol.
    #[cfg(target_os = "windows")]
    pub fn screenshot(&self, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
        use base64::Engine;
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use wry::WebViewExtWindows;

        let Some(webview) = self.view.borrow().as_ref().map(|v| v.webview()) else {
            done(Err("The preview is not open.".into()));
            return;
        };
        let done = Rc::new(std::cell::Cell::new(Some(done)));
        let answer = done.clone();
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json: String| {
            let png = result.ok().and_then(|()| serde_json::from_str::<serde_json::Value>(&json).ok()).and_then(|value| {
                let data = value["data"].as_str()?.to_string();
                base64::engine::general_purpose::STANDARD.decode(data).ok()
            });
            if let Some(done) = answer.take() {
                done(png.ok_or_else(|| "The preview could not be captured.".to_string()));
            }
            Ok(())
        }));
        // SAFETY: called on the window's thread, where WebView2 lives, with a live web view.
        let sent = unsafe { webview.CallDevToolsProtocolMethod(windows_core::w!("Page.captureScreenshot"), windows_core::w!(r#"{"format":"png"}"#), &handler) };
        if sent.is_err()
            && let Some(done) = done.take()
        {
            done(Err("The preview could not be captured.".into()));
        }
    }

    /// A PNG of what the page shows, from WebKitGTK.
    #[cfg(target_os = "linux")]
    pub fn screenshot(&self, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
        use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};
        use wry::WebViewExtUnix;

        let Some(view) = self.view.borrow().as_ref().map(|v| v.webview()) else {
            done(Err("The preview is not open.".into()));
            return;
        };
        view.snapshot(SnapshotRegion::Visible, SnapshotOptions::NONE, None::<&webkit2gtk::gio::Cancellable>, move |result| {
            let png = result.ok().and_then(|surface| cairo::ImageSurface::try_from(surface).ok()).and_then(|image| {
                let mut out = Vec::new();
                image.write_to_png(&mut out).ok().map(|()| out)
            });
            done(png.ok_or_else(|| "The preview could not be captured.".to_string()));
        });
    }

    pub fn set_visible(&self, visible: bool) {
        // Linux shows the page in a window of its own, which stays put whatever the app shows.
        #[cfg(not(target_os = "linux"))]
        if let Some(view) = self.view.borrow().as_ref() {
            let _ = view.set_visible(visible);
        }
        if !visible {
            *self.placed.borrow_mut() = None;
        }
    }
}

impl Workspace {
    pub(crate) fn open_preview(&mut self, session: &str, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = normalize(url);
        if let Some(preview) = self.preview.as_mut()
            && preview.session == session
        {
            preview.navigate(url.clone());
            preview.input.update(cx, |input, cx| input.set_text(url, cx));
            cx.notify();
            return;
        }
        self.close_preview(cx);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Type an address"), cx);
            input.set_text(url.clone(), cx);
            input
        });
        let sub = cx.subscribe_in(&input, window, |ws, input, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => {
                let url = normalize(input.read(cx).text());
                if let Some(preview) = ws.preview.as_mut() {
                    preview.navigate(url.clone());
                }
                input.update(cx, |input, cx| input.set_text(url, cx));
                ws.focus_active(window, cx);
            }
            InputEvent::Cancel => {
                if let Some(url) = ws.preview.as_ref().map(|p| p.url.clone()) {
                    input.update(cx, |input, cx| input.set_text(url, cx));
                }
                ws.focus_active(window, cx);
            }
            _ => {}
        });
        self.keep(sub);
        let client = self.client.clone();
        let builder = wry::WebViewBuilder::new()
            .with_initialization_script(CONSOLE)
            .with_ipc_handler(move |request| {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(request.body()) else { return };
                let (Some(req), Some(ok)) = (value["req"].as_u64(), value["ok"].as_bool()) else { return };
                let result = value["result"].as_str().unwrap_or_default().to_string();
                client.send(stepbro_proto::ClientMsg::BrowserResult { req, ok, result });
            })
            .with_url(&url);
        #[cfg(not(target_os = "linux"))]
        let native = builder
            .with_bounds(rect(Bounds::new(gpui::point(px(-10_000.), px(0.)), gpui::size(px(10.), px(10.)))))
            .build_as_child(window)
            .map_err(|err| eprintln!("preview: {err}"))
            .ok();
        #[cfg(target_os = "linux")]
        let closed = Rc::new(std::cell::Cell::new(false));
        #[cfg(target_os = "linux")]
        let (native, gtk_window) = match linux::open(builder, closed.clone()) {
            Some((view, gtk_window)) => (Some(view), Some(gtk_window)),
            None => (None, None),
        };
        // No web view here (WebView2 or WebKitGTK missing): the system browser shows the page.
        if native.is_none() {
            cx.open_url(&url);
            return;
        }
        self.preview = Some(Preview {
            session: session.to_string(),
            url,
            input,
            view: Rc::new(RefCell::new(native)),
            placed: Rc::default(),
            #[cfg(target_os = "linux")]
            window: gtk_window,
            #[cfg(target_os = "linux")]
            closed,
        });
        #[cfg(target_os = "linux")]
        linux::pump(cx);
        cx.notify();
    }

    #[cfg(feature = "shots")]
    pub fn probe_preview(&self) {
        if let Some(view) = self.preview.as_ref().and_then(|p| p.view.borrow().as_ref().map(|v| v.evaluate_script_with_callback("document.title + ' | ' + location.href", |r| eprintln!("preview says: {r}")).is_ok())) {
            let _ = view;
        }
    }

    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = self.preview.take() {
            preview.set_visible(false);
            preview.view.borrow_mut().take();
            #[cfg(target_os = "linux")]
            if let Some(window) = preview.window {
                use gtk::prelude::*;
                // SAFETY: the window is ours and nothing else holds its web view any more.
                unsafe { window.destroy() };
            }
            cx.notify();
        }
    }

    /// Native web views sit above everything GPUI draws, so the preview hides while a menu,
    /// overlay or the settings are up, and when its session is not on screen.
    pub(crate) fn preview_shown(&self) -> bool {
        if cfg!(target_os = "linux") {
            return false;
        }
        let Some(preview) = &self.preview else { return false };
        let on_screen = self.active_view_index().is_some_and(|i| self.views[i].contains(&preview.session));
        on_screen && !self.settings_open && self.menu.is_none() && self.overlay == crate::workspace::Overlay::None
    }

    pub(crate) fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let using = self.preview_using.clone().map(|preset| {
            let color = crate::agents::color(&preset);
            (preset, color)
        });
        let preview = self.preview.as_ref()?;
        let shown = self.preview_shown();
        if !shown {
            preview.set_visible(false);
            return None;
        }
        let t = theme(cx);
        let view = preview.view.clone();
        let placed = preview.placed.clone();
        let button = |id: &'static str, icon: &'static str, size: f32| {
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
        let url = preview.url.clone();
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
                        .px(px(4.875))
                        .flex()
                        .items_center()
                        .gap(px(3.25))
                        .border_b_1()
                        .border_color(t.border)
                        .child(button("preview-back", "icons/arrow-left.svg", 14.).on_click(cx.listener(|ws, _, _, _| {
                            if let Some(p) = &ws.preview {
                                p.script("history.back()");
                            }
                        })))
                        .child(button("preview-reload", "icons/rotate-cw.svg", 13.).on_click(cx.listener(|ws, _, _, _| {
                            if let Some(p) = &ws.preview {
                                p.script("location.reload()");
                            }
                        })))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(23.175))
                                .mx(px(3.25))
                                .px(px(6.5))
                                .flex()
                                .items_center()
                                .rounded(px(4.875))
                                .bg(t.bg_hover)
                                .font_family("JetBrains Mono")
                                .text_size(px(11.5))
                                .text_color(t.text_secondary)
                                .child(preview.input.clone()),
                        )
                        .child(button("preview-open", "icons/external-link.svg", 13.).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))))
                        .child(button("preview-close", "icons/x.svg", 15.).on_click(cx.listener(|ws, _, _, cx| ws.close_preview(cx)))),
                )
                .children(using.map(|(preset, color)| {
                    let name = crate::agents::display_name(&preset);
                    div()
                        .h(px(22.75))
                        .flex_none()
                        .px(px(9.75))
                        .flex()
                        .items_center()
                        .gap(px(6.5))
                        .bg(crate::theme::alpha(color, 0.14))
                        .text_color(color)
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(svg().path(crate::assets::agent_icon(&preset)).size(px(13.)).text_color(color))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::i18n::tf("{agent} is using this page", &[("agent", name)])))
                        .child(div().size(px(7.)).rounded_full().bg(color))
                }))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, _, _| {
                            let mut last = placed.borrow_mut();
                            if last.as_ref() == Some(&bounds) {
                                return;
                            }
                            *last = Some(bounds);
                            #[cfg(any(target_os = "macos", target_os = "windows"))]
                            if let Some(view) = view.borrow().as_ref() {
                                let _ = view.set_bounds(rect(bounds));
                                let _ = view.set_visible(true);
                            }
                            let _ = &view;
                        },
                    )
                    .flex_1()
                    .w_full(),
                )
                .into_any_element(),
        )
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use gpui::Context;
    use gtk::prelude::*;
    use wry::WebViewBuilderExtUnix;

    use crate::workspace::Workspace;

    static PUMPING: AtomicBool = AtomicBool::new(false);

    /// The page in a GTK window of its own; `closed` turns true when the user closes it.
    pub fn open(builder: wry::WebViewBuilder, closed: Rc<Cell<bool>>) -> Option<(wry::WebView, gtk::Window)> {
        if gtk::init().is_err() {
            return None;
        }
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(&crate::i18n::tr("Preview"));
        window.set_default_size(1100, 800);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.add(&body);
        let view = builder.build_gtk(&body).map_err(|err| eprintln!("preview: {err}")).ok()?;
        window.connect_delete_event(move |_, _| {
            closed.set(true);
            gtk::glib::Propagation::Stop
        });
        window.show_all();
        Some((view, window))
    }

    /// Runs GTK's events alongside GPUI's while a preview window is open.
    pub fn pump(cx: &mut Context<Workspace>) {
        if PUMPING.swap(true, Ordering::Relaxed) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                let open = this
                    .update(cx, |ws, cx| {
                        if ws.preview.as_ref().is_some_and(|p| p.closed.get()) {
                            ws.close_preview(cx);
                        }
                        ws.preview.is_some()
                    })
                    .unwrap_or(false);
                if !open {
                    while gtk::events_pending() {
                        gtk::main_iteration_do(false);
                    }
                    break;
                }
            }
            PUMPING.store(false, Ordering::Relaxed);
        })
        .detach();
    }
}
