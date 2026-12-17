use std::sync::OnceLock;

/// step:// links handed to the app by the system, waiting for the window to open them.
static INBOX: OnceLock<(async_channel::Sender<String>, async_channel::Receiver<String>)> = OnceLock::new();

fn inbox() -> &'static (async_channel::Sender<String>, async_channel::Receiver<String>) {
    INBOX.get_or_init(async_channel::unbounded)
}

pub fn deliver(url: String) {
    let _ = inbox().0.send_blocking(url);
}

pub fn receiver() -> async_channel::Receiver<String> {
    inbox().1.clone()
}

/// The workspace a step://workspace/<key> link names.
pub fn workspace_key(url: &str) -> Option<String> {
    const PREFIX: &str = "step://workspace/";
    let url = url.trim();
    if !url.get(..PREFIX.len())?.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let key = url[PREFIX.len()..].split(['?', '#']).next().unwrap_or_default();
    let key = percent_decode(key).trim_end_matches('/').trim().to_string();
    (!key.is_empty()).then_some(key)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::workspace_key;

    #[test]
    fn reads_workspace_links() {
        assert_eq!(workspace_key("step://workspace/demo-stack").as_deref(), Some("demo-stack"));
        assert_eq!(workspace_key("STEP://workspace/My%20App/?x=1").as_deref(), Some("My App"));
        assert_eq!(workspace_key("step://other/x"), None);
        assert_eq!(workspace_key("step://workspace/"), None);
    }
}
