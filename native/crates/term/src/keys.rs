use gpui::Keystroke;

pub const WIN32_SHIFT_ENTER: &str = "\x1b[13;28;13;1;16;1_";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Gemini,
    OpenCode,
    Other,
}

impl Agent {
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "claude" | "deepseek" => Agent::Claude,
            "codex" => Agent::Codex,
            "gemini" => Agent::Gemini,
            "opencode" => Agent::OpenCode,
            "" | "shell" => return None,
            _ => Agent::Other,
        })
    }
}

pub struct KeyContext {
    pub app_cursor: bool,
    pub agent: Option<Agent>,
}

fn csi_modifier(ks: &Keystroke) -> u8 {
    let m = &ks.modifiers;
    1 + m.shift as u8 + (m.alt as u8) * 2 + (m.control as u8) * 4
}

fn newline_for(agent: Option<Agent>) -> Option<&'static str> {
    match agent {
        Some(Agent::Claude) | Some(Agent::Gemini) => Some("\\\r"),
        Some(Agent::Codex) => Some(if cfg!(windows) { WIN32_SHIFT_ENTER } else { "\n" }),
        _ => None,
    }
}

fn ctrl_byte(key: &str) -> Option<u8> {
    let mut chars = key.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match c.to_ascii_lowercase() {
        'a'..='z' => (c.to_ascii_lowercase() as u8) & 0x1f,
        '@' | '2' | ' ' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

fn cursor_key(letter: char, ks: &Keystroke, cx: &KeyContext) -> String {
    let m = csi_modifier(ks);
    if m > 1 {
        format!("\x1b[1;{m}{letter}")
    } else if cx.app_cursor {
        format!("\x1bO{letter}")
    } else {
        format!("\x1b[{letter}")
    }
}

fn tilde_key(code: u8, ks: &Keystroke) -> String {
    let m = csi_modifier(ks);
    if m > 1 { format!("\x1b[{code};{m}~") } else { format!("\x1b[{code}~") }
}

/// Bytes a key sends to the program, or None when the key is typed text that the
/// platform input handler should insert (so dead keys and IMEs keep working).
pub fn encode(ks: &Keystroke, cx: &KeyContext) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    let mac = cfg!(target_os = "macos");
    if m.platform {
        return (mac && ks.key == "backspace" && !m.control && !m.alt && !m.shift).then(|| vec![0x15]);
    }
    // Alt+F4 closes the window on Windows; the system only sees it if the terminal leaves it alone.
    if cfg!(windows) && ks.key == "f4" && m.alt && !m.control && !m.shift {
        return None;
    }
    let text = |s: &str| Some(s.as_bytes().to_vec());
    match ks.key.as_str() {
        "enter" => {
            if m.shift && !m.control && !m.alt {
                return text(newline_for(cx.agent).unwrap_or("\r"));
            }
            text(if m.alt { "\x1b\r" } else { "\r" })
        }
        "tab" => text(if m.shift { "\x1b[Z" } else { "\t" }),
        "escape" => text("\x1b"),
        "backspace" => text(if m.control {
            "\x08"
        } else if m.alt {
            "\x1b\x7f"
        } else {
            "\x7f"
        }),
        "up" | "down" if m.alt && !m.control && !m.shift && !mac && cx.agent == Some(Agent::Codex) => {
            text(if ks.key == "up" { "\x1b[1;3A" } else { "\x1b[1;3B" })
        }
        "left" | "right" if mac && m.alt && !m.control && !m.shift => text(if ks.key == "left" { "\x1bb" } else { "\x1bf" }),
        "up" => Some(cursor_key('A', ks, cx).into_bytes()),
        "down" => Some(cursor_key('B', ks, cx).into_bytes()),
        "right" => Some(cursor_key('C', ks, cx).into_bytes()),
        "left" => Some(cursor_key('D', ks, cx).into_bytes()),
        "home" => Some(cursor_key('H', ks, cx).into_bytes()),
        "end" => Some(cursor_key('F', ks, cx).into_bytes()),
        "pageup" => Some(tilde_key(5, ks).into_bytes()),
        "pagedown" => Some(tilde_key(6, ks).into_bytes()),
        "delete" => Some(tilde_key(3, ks).into_bytes()),
        "insert" => Some(tilde_key(2, ks).into_bytes()),
        "f1" | "f2" | "f3" | "f4" => {
            let letter = (b'P' + ks.key[1..].parse::<u8>().unwrap_or(1) - 1) as char;
            let mo = csi_modifier(ks);
            Some(if mo > 1 { format!("\x1b[1;{mo}{letter}") } else { format!("\x1bO{letter}") }.into_bytes())
        }
        key if key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok() => {
            let n: u8 = key[1..].parse().unwrap_or(0);
            let code = match n {
                5 => 15,
                6 => 17,
                7 => 18,
                8 => 19,
                9 => 20,
                10 => 21,
                11 => 23,
                12 => 24,
                _ => return None,
            };
            Some(tilde_key(code, ks).into_bytes())
        }
        key => {
            let composed = ks.key_char.as_deref().filter(|c| !c.is_empty());
            let is_letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
            // Windows reports AltGr as Ctrl+Alt: what it types (€, @, [) goes in as text.
            if m.control && m.alt && composed.is_some() && (cfg!(windows) || !is_letter) {
                return None;
            }
            if m.control {
                let byte = ctrl_byte(if key == "space" { " " } else { key })?;
                return Some(if m.alt { vec![0x1b, byte] } else { vec![byte] });
            }
            if m.alt {
                if key == "space" {
                    return text("\x1b ");
                }
                if is_letter {
                    let c = if m.shift { key.to_ascii_uppercase() } else { key.to_string() };
                    return Some([b"\x1b".as_slice(), c.as_bytes()].concat());
                }
            }
            None
        }
    }
}
