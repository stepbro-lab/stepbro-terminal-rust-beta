use std::time::Duration;

use gpui::{AnyWindowHandle, App};

/// Development aid: STEPBRO_SHOT=out.png renders the window to a file after it settles,
/// STEPBRO_SHOT_TYPE types into the first terminal before that, STEPBRO_SHOT_QUIT=1 quits afterwards.
pub fn schedule(window: AnyWindowHandle, cx: &mut App) {
    let Ok(out) = std::env::var("STEPBRO_SHOT") else { return };
    let delay = std::env::var("STEPBRO_SHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(delay / 2)).await;
        if let Ok(actions) = std::env::var("STEPBRO_SHOT_ACTION") {
            for (i, action) in actions.split(',').enumerate() {
                if i > 0 {
                    cx.background_executor().timer(Duration::from_millis(1200)).await;
                }
                let _ = window.update(cx, |root, window, cx| {
                    if let Some(spec) = action.strip_prefix("drag:") {
                        // A mouse drag from one sidebar row to a point on another, left held so the shot shows it.
                        let Ok(ws) = root.downcast::<crate::workspace::Workspace>() else { return };
                        // A hidden window paints only when asked, and the drag needs the rows' places.
                        window.refresh();
                        let _ = window.draw(cx);
                        let Some((start, end)) = ws.read(cx).drag_points(spec) else {
                            let ws = ws.read(cx);
                            eprintln!("shot drag: no rows for {spec}; {} sessions, {} spots", ws.ordered_ids().len(), ws.spots.borrow().len());
                            return;
                        };
                        let left = gpui::MouseButton::Left;
                        let down = gpui::MouseDownEvent { button: left, position: start, modifiers: Default::default(), click_count: 1, first_mouse: false };
                        window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
                        for step in 1..=8 {
                            let position = start + (end - start) * (step as f32 / 8.);
                            let event = gpui::MouseMoveEvent { position, pressed_button: Some(left), modifiers: Default::default() };
                            window.dispatch_event(gpui::PlatformInput::MouseMove(event), cx);
                        }
                    } else if let Some(chord) = action.strip_prefix("key:") {
                        let chord: &'static str = Box::leak(chord.to_string().into_boxed_str());
                        if let Ok(keystroke) = gpui::Keystroke::parse(chord) {
                            window.dispatch_keystroke(keystroke, cx);
                        }
                    } else if let Ok(ws) = root.downcast::<crate::workspace::Workspace>() {
                        ws.update(cx, |ws, cx| ws.run_named(action, window, cx));
                    }
                });
            }
            if let Ok(query) = std::env::var("STEPBRO_SHOT_SEARCH") {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let _ = window.update(cx, |root, window, cx| {
                    if let Ok(ws) = root.downcast::<crate::workspace::Workspace>() {
                        ws.update(cx, |ws, cx| {
                            if let Some(input) = ws.search_input.clone() {
                                input.update(cx, |input, cx| input.type_text(&query, window, cx));
                            }
                        });
                    }
                });
            }
        }
        cx.background_executor().timer(Duration::from_millis(delay / 2)).await;
        let _ = window.update(cx, |root, _, cx| {
            if let Ok(ws) = root.downcast::<crate::workspace::Workspace>() {
                ws.read(cx).probe_preview();
            }
        });
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let _ = window.update(cx, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let _ = window.update(cx, |_, window, cx| {
            let _ = window.draw(cx);
        });
        if std::env::var("STEPBRO_SHOT_BOUNDS").is_ok() {
            let _ = window.update(cx, |root, _, cx| {
                if let Ok(ws) = root.downcast::<crate::workspace::Workspace>() {
                    let mut spots = ws.read(cx).spots.borrow().clone();
                    crate::flight::PROBES.with(|p| spots.extend(p.borrow().iter().map(|(k, v)| (k.clone(), *v))));
                    let mut keys: Vec<_> = spots.keys().cloned().collect();
                    keys.sort();
                    for key in keys {
                        let b = spots[&key];
                        eprintln!("bounds {key} {:.1},{:.1},{:.1},{:.1}", f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                    }
                }
            });
        }
        let _ = window.update(cx, |_, window, _| match window.render_to_image() {
            Ok(image) => match image.save(&out) {
                Ok(()) => eprintln!("shot saved {out}"),
                Err(err) => eprintln!("shot save failed: {err}"),
            },
            Err(err) => eprintln!("shot failed: {err:#}"),
        });
        if std::env::var("STEPBRO_SHOT_QUIT").is_ok() {
            let _ = cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
