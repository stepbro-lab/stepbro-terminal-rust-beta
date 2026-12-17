use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::SharedString;

static SPANISH: AtomicBool = AtomicBool::new(false);
static ES: OnceLock<HashMap<String, String>> = OnceLock::new();

fn table() -> &'static HashMap<String, String> {
    ES.get_or_init(|| serde_json::from_str(include_str!("../../../assets/i18n/es.json")).unwrap_or_default())
}

pub fn set_spanish(on: bool) {
    SPANISH.store(on, Ordering::Relaxed);
}

pub fn is_spanish() -> bool {
    SPANISH.load(Ordering::Relaxed)
}

/// The text in the app's language; English strings are the keys.
pub fn tr(key: &str) -> SharedString {
    if is_spanish()
        && let Some(es) = table().get(key)
    {
        return es.clone().into();
    }
    SharedString::from(key.to_string())
}

/// Like `t`, filling `{name}` placeholders.
pub fn tf(key: &str, values: &[(&str, &str)]) -> SharedString {
    let mut text = tr(key).to_string();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text.into()
}

pub fn system_prefers_spanish() -> bool {
    sys_locale::get_locales().next().is_some_and(|l| l.to_lowercase().starts_with("es"))
}
