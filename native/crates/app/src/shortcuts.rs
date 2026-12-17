use std::collections::HashMap;

use gpui::{Action, App, KeyBinding, Keystroke};

use crate::workspace::*;

pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    mac: &'static str,
    other: &'static str,
}

pub const GROUPS: [&str; 4] = ["Sessions", "Panes and views", "Find and navigate", "App"];

const fn same(id: &'static str, label: &'static str, group: &'static str, chord: &'static str) -> Shortcut {
    Shortcut { id, label, group, mac: chord, other: chord }
}

pub const SHORTCUTS: &[Shortcut] = &[
    same("new-shell", "New shell", "Sessions", "Mod+T"),
    same("new-session", "New session", "Sessions", "Mod+N"),
    same("close-session", "Close session", "Sessions", "Mod+W"),
    same("restart-session", "Restart session", "Sessions", "Mod+Shift+R"),
    same("rename-session", "Rename session", "Sessions", "F2"),
    same("jump", "Jump to session 1 to 9", "Sessions", "Mod+Digit"),
    same("next-attention", "Next session that needs you", "Sessions", "Mod+J"),
    same("split-right", "Split right with a new shell", "Panes and views", "Mod+Shift+D"),
    same("split-down", "Split down with a new shell", "Panes and views", "Mod+Shift+E"),
    Shortcut { id: "next-view", label: "Next view", group: "Panes and views", mac: "Ctrl+Tab", other: "Mod+Tab" },
    Shortcut { id: "prev-view", label: "Previous view", group: "Panes and views", mac: "Ctrl+Shift+Tab", other: "Mod+Shift+Tab" },
    same("detach-pane", "Move pane to its own view", "Panes and views", "Mod+Shift+U"),
    same("find", "Find in terminal", "Find and navigate", "Mod+F"),
    same("palette", "Command palette", "Find and navigate", "Mod+K"),
    same("prompt-history", "Prompt history", "Find and navigate", "Mod+Shift+H"),
    same("notes", "Notes", "Find and navigate", "Mod+Shift+N"),
    same("redraw", "Redraw the screen", "App", "Mod+Shift+L"),
    same("toggle-sidebar", "Toggle sidebar", "App", "Mod+B"),
    same("add-project", "Add folder", "App", "Mod+Shift+O"),
    same("settings", "Settings", "App", "Mod+,"),
];

const MAC: bool = cfg!(target_os = "macos");

impl Shortcut {
    pub fn default_chord(&self) -> &'static str {
        if MAC { self.mac } else { self.other }
    }
}

pub fn find(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

/// The chord each shortcut answers to now: the user's own, or the default. None when it has no key.
pub fn current(overrides: &HashMap<String, Option<String>>, id: &str) -> Option<String> {
    let shortcut = find(id)?;
    match overrides.get(id) {
        Some(chord) => chord.clone(),
        None => Some(shortcut.default_chord().to_string()),
    }
}

const MODS: [&str; 4] = ["Mod", "Ctrl", "Alt", "Shift"];

fn split(chord: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = chord.split('+').collect();
    // A chord ending in "+" binds the plus key itself.
    let key = if chord.ends_with("++") {
        parts.truncate(parts.len().saturating_sub(2));
        "+"
    } else {
        parts.pop().unwrap_or_default()
    };
    (MODS.into_iter().filter(|m| parts.contains(m)).collect(), key)
}

/// The same chord in GPUI's keystroke syntax: Mod is ⌘ on macOS and Ctrl elsewhere.
fn keystroke(chord: &str, digit: Option<u8>) -> Option<String> {
    let (mods, key) = split(chord);
    let mut out = String::new();
    for m in mods {
        out.push_str(match m {
            "Mod" if MAC => "cmd-",
            "Mod" | "Ctrl" => "ctrl-",
            "Alt" => "alt-",
            _ => "shift-",
        });
    }
    let key = match key {
        "Digit" => digit?.to_string(),
        "Up" | "Down" | "Left" | "Right" | "Tab" | "Enter" | "Escape" | "Space" | "Backspace" | "Delete" | "Home" | "End" | "PageUp"
        | "PageDown" | "Insert" => match key {
            "PageUp" => "pageup".into(),
            "PageDown" => "pagedown".into(),
            other => other.to_lowercase(),
        },
        other => other.to_lowercase(),
    };
    out.push_str(&key);
    Some(out)
}

fn action(id: &str, digit: usize) -> Option<Box<dyn Action>> {
    Some(match id {
        "new-shell" => Box::new(NewShell),
        "new-session" => Box::new(NewSession),
        "close-session" => Box::new(CloseSession),
        "restart-session" => Box::new(RestartSession),
        "rename-session" => Box::new(RenameSession),
        "jump" => Box::new(GoToSession(digit)),
        "next-attention" => Box::new(NextAttention),
        "split-right" => Box::new(SplitRight),
        "split-down" => Box::new(SplitDown),
        "next-view" => Box::new(NextView),
        "prev-view" => Box::new(PrevView),
        "detach-pane" => Box::new(DetachPane),
        "find" => Box::new(FindInTerminal),
        "palette" => Box::new(OpenPalette),
        "prompt-history" => Box::new(OpenPromptHistory),
        "notes" => Box::new(OpenNotes),
        "redraw" => Box::new(RedrawScreen),
        "toggle-sidebar" => Box::new(ToggleSidebar),
        "add-project" => Box::new(OpenFolder),
        "settings" => Box::new(OpenSettings),
        _ => return None,
    })
}

/// Binds every shortcut to the keys the user chose, or to its default.
pub fn bind(overrides: &HashMap<String, Option<String>>, cx: &mut App) {
    let context = Some(std::rc::Rc::new(gpui::KeyBindingContextPredicate::parse("Workspace").expect("context")));
    let mut bindings = Vec::new();
    for shortcut in SHORTCUTS {
        let Some(chord) = current(overrides, shortcut.id) else { continue };
        if shortcut.id == "jump" {
            for n in 1..=9u8 {
                if let (Some(keys), Some(action)) = (keystroke(&chord, Some(n)), action("jump", n as usize - 1)) {
                    bindings.push(KeyBinding::load(&keys, action, context.clone(), false, None, cx));
                }
            }
            continue;
        }
        if let (Some(keys), Some(action)) = (keystroke(&chord, None), action(shortcut.id, 0)) {
            bindings.push(KeyBinding::load(&keys, action, context.clone(), false, None, cx));
        }
    }
    cx.bind_keys(bindings.into_iter().filter_map(Result::ok));
}

/// The chord a key press makes, in the stored form; None for a lone modifier.
pub fn chord_from(keystroke: &Keystroke) -> Option<String> {
    let m = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let token = match key {
        "" | "shift" | "control" | "alt" | "platform" | "function" | "capslock" => return None,
        "up" | "down" | "left" | "right" | "tab" | "enter" | "escape" | "space" | "backspace" | "delete" | "home" | "end" | "insert" => {
            let mut c = key.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        k if k.len() > 1 && k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit()) => k.to_uppercase(),
        k => k.to_uppercase(),
    };
    let mut mods = Vec::new();
    if MAC && m.platform {
        mods.push("Mod");
    }
    if m.control {
        mods.push(if MAC { "Ctrl" } else { "Mod" });
    }
    if m.alt {
        mods.push("Alt");
    }
    if m.shift {
        mods.push("Shift");
    }
    let ordered: Vec<&str> = MODS.into_iter().filter(|x| mods.contains(x)).collect();
    Some(if ordered.is_empty() { token } else { format!("{}+{}", ordered.join("+"), token) })
}

/// Why a chord cannot be used, if it cannot.
pub fn problem(chord: &str) -> Option<&'static str> {
    let (mods, key) = split(chord);
    let fkey = key.len() > 1 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit());
    if !mods.iter().any(|m| *m != "Shift") && !fkey {
        return Some(if MAC { "Add ⌘, ⌃ or ⌥ to it" } else { "Add Ctrl or Alt to it" });
    }
    let reserved: &[&str] = if MAC { &["Mod+C", "Mod+V", "Mod+Q"] } else { &["Mod+C", "Mod+V", "Mod+Shift+C", "Mod+Shift+V"] };
    reserved.contains(&chord).then_some("Reserved for copy and paste")
}

/// A chord as key caps: ⌃ ⌥ ⇧ ⌘ R on macOS, Ctrl Alt ⇧ R elsewhere.
pub fn display_parts(chord: &str) -> Vec<String> {
    let (mods, key) = split(chord);
    let order: [&str; 4] = if MAC { ["Ctrl", "Alt", "Shift", "Mod"] } else { ["Mod", "Ctrl", "Alt", "Shift"] };
    let name = |m: &str| -> &'static str {
        match (m, MAC) {
            ("Ctrl", true) => "⌃",
            ("Alt", true) => "⌥",
            ("Mod", true) => "⌘",
            ("Shift", _) => "⇧",
            ("Alt", false) => "Alt",
            _ => "Ctrl",
        }
    };
    let mut out: Vec<String> = order.into_iter().filter(|m| mods.contains(m)).map(|m| name(m).to_string()).collect();
    out.push(
        match key {
            "Digit" => "1…9",
            "Up" => "↑",
            "Down" => "↓",
            "Left" => "←",
            "Right" => "→",
            "Escape" => "Esc",
            other => other,
        }
        .to_string(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_chords_into_keystrokes() {
        assert_eq!(keystroke("Mod+Shift+R", None).unwrap(), if MAC { "cmd-shift-r" } else { "ctrl-shift-r" });
        assert_eq!(keystroke("F2", None).unwrap(), "f2");
        assert_eq!(keystroke("Ctrl+Shift+Tab", None).unwrap(), "ctrl-shift-tab");
        assert_eq!(keystroke("Mod+Digit", Some(3)).unwrap(), if MAC { "cmd-3" } else { "ctrl-3" });
        assert_eq!(keystroke("Mod+,", None).unwrap(), if MAC { "cmd-," } else { "ctrl-," });
    }

    #[test]
    fn reads_and_checks_chords() {
        let press = Keystroke::parse(if MAC { "cmd-shift-r" } else { "ctrl-shift-r" }).unwrap();
        assert_eq!(chord_from(&press).as_deref(), Some("Mod+Shift+R"));
        assert!(problem("Shift+R").is_some());
        assert!(problem("F5").is_none());
        assert!(problem("Mod+V").is_some());
        let overrides = HashMap::from([("find".to_string(), None)]);
        assert_eq!(current(&overrides, "find"), None);
        assert_eq!(current(&overrides, "palette").as_deref(), Some("Mod+K"));
    }
}

/// The chord bound to a shortcut now, if any.
pub fn chord_of(id: &str, cx: &gpui::App) -> Option<String> {
    current(&crate::prefs::prefs(cx).keybindings, id)
}

/// Electron's <Keys>: one small key cap per part of a chord.
pub fn keycaps(chord: &str, t: crate::theme::Theme) -> gpui::AnyElement {
    use gpui::{FontWeight, IntoElement, ParentElement, Styled, div, px};
    // The border stands in for kbd's inset ring, so the side padding is a pixel less.
    div()
        .flex()
        .items_center()
        .gap(px(3.25))
        .children(display_parts(chord).into_iter().map(|part| {
            div()
                .px(px(5.))
                .rounded(px(5.))
                .bg(t.elevated)
                .border_1()
                .border_color(t.border)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_muted)
                .child(part)
        }))
        .into_any_element()
}
