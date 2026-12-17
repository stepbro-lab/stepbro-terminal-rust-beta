use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| SharedString::from(*name)).collect())
    }
}

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/HankenGrotesk-Regular.ttf"),
    include_bytes!("../../../assets/fonts/HankenGrotesk-Book.ttf"),
    include_bytes!("../../../assets/fonts/HankenGrotesk-Medium.ttf"),
    include_bytes!("../../../assets/fonts/HankenGrotesk-Demi.ttf"),
    include_bytes!("../../../assets/fonts/HankenGrotesk-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/HankenGrotesk-Bold.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

pub fn agent_icon(preset: &str) -> SharedString {
    match preset {
        "claude" | "codex" | "gemini" | "opencode" | "cursor" | "clyra" | "deepseek" | "kimi" | "deepcode" | "codewhale" => {
            format!("icons/agent-{preset}.svg").into()
        }
        _ => "icons/agent-shell.svg".into(),
    }
}
