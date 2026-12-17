/// The ghost flag that skips each agent's permission prompts.
pub const FLAG_HINTS: &[(&str, &str)] = &[
    ("claude", "--dangerously-skip-permissions"),
    ("codex", "--dangerously-bypass-approvals-and-sandbox"),
    ("gemini", "--yolo"),
    ("opencode", "--auto"),
    ("clyra", "--auto"),
    ("codewhale", "--yolo"),
];

/// What has been typed on the current prompt line, as long as it can be known from the keys alone.
#[derive(Default)]
pub struct InputLine {
    pub text: String,
    unknown: bool,
}

impl InputLine {
    pub fn known(&self) -> bool {
        !self.unknown
    }

    pub fn feed(&mut self, data: &str) {
        if is_terminal_reply(data) {
            return;
        }
        let data = data.strip_prefix("\x1b[200~").and_then(|d| d.strip_suffix("\x1b[201~")).unwrap_or(data);
        for ch in data.chars() {
            match ch {
                '\r' | '\n' | '\x03' => self.reset(),
                '\x7f' | '\x08' => {
                    self.text.pop();
                }
                '\x1b' => {
                    self.unknown = true;
                    return;
                }
                c if c < ' ' => self.unknown = true,
                c => self.text.push(c),
            }
        }
    }

    pub fn reset(&mut self) {
        self.text.clear();
        self.unknown = false;
    }
}

fn is_terminal_reply(data: &str) -> bool {
    let Some(rest) = data.strip_prefix('\x1b') else { return false };
    if let Some(csi) = rest.strip_prefix('[') {
        let body = csi.trim_start_matches(['?', '>']);
        let Some(last) = body.chars().last() else { return false };
        return matches!(last, 'c' | 'R' | 'n' | 'I' | 'O')
            && body[..body.len() - 1].chars().all(|c| c.is_ascii_digit() || c == ';')
            && (last != 'I' && last != 'O' || body.len() == 1);
    }
    rest.starts_with(']') && (rest.ends_with('\x07') || rest.ends_with("\x1b\\")) || rest.starts_with('P') && rest.ends_with("\x1b\\")
}

/// The rest of the flag to show after what was typed, if the line is one of the agents.
pub fn hint_for(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let name_len = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let (name, rest) = trimmed.split_at(name_len);
    if !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !name.chars().all(|c| c.is_alphanumeric() || "_.-".contains(c)) {
        return None;
    }
    let flag = FLAG_HINTS.iter().find(|(agent, _)| *agent == name)?.1;
    if rest.is_empty() {
        return Some(format!(" {flag}"));
    }
    let partial = rest.trim_start();
    if partial.contains(char::is_whitespace) {
        return None;
    }
    if partial.is_empty() {
        return Some(flag.to_string());
    }
    (flag.starts_with(partial) && partial != flag).then(|| flag[partial.len()..].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_typed_text() {
        let mut line = InputLine::default();
        line.feed("cla");
        line.feed("ude");
        assert_eq!(line.text, "claude");
        line.feed("\x7f");
        assert_eq!(line.text, "claud");
        line.feed("\r");
        assert_eq!(line.text, "");
        assert!(line.known());
    }

    #[test]
    fn gives_up_when_the_shell_may_have_edited_it() {
        for key in ["\t", "\x1b[A", "\x17", "\x01", "\x15"] {
            let mut line = InputLine::default();
            line.feed("cla");
            line.feed(key);
            assert!(!line.known(), "{key:?}");
            line.feed("\r");
            assert!(line.known());
        }
    }

    #[test]
    fn ignores_terminal_replies() {
        let mut line = InputLine::default();
        line.feed("claude");
        line.feed("\x1b[I");
        line.feed("\x1b[12;4R");
        line.feed("\x1b]11;rgb:0000/0000/0000\x07");
        assert!(line.known());
        assert_eq!(line.text, "claude");
    }

    #[test]
    fn treats_a_paste_as_typing() {
        let mut line = InputLine::default();
        line.feed("\x1b[200~claude\x1b[201~");
        assert_eq!(line.text, "claude");
        assert!(line.known());
    }

    #[test]
    fn hints() {
        assert_eq!(hint_for("claude").as_deref(), Some(" --dangerously-skip-permissions"));
        assert_eq!(hint_for("claude ").as_deref(), Some("--dangerously-skip-permissions"));
        assert_eq!(hint_for("claude --dang").as_deref(), Some("erously-skip-permissions"));
        assert_eq!(hint_for("claude --dangerously-skip-permissions"), None);
        assert_eq!(hint_for("claude --resume"), None);
        assert_eq!(hint_for("claude foo bar"), None);
        assert_eq!(hint_for("  gemini").as_deref(), Some(" --yolo"));
        assert_eq!(hint_for("claudes"), None);
        assert_eq!(hint_for("ls"), None);
    }
}
