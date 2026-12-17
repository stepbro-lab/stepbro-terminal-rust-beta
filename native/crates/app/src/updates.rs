use std::cmp::Ordering;

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::i18n::{tf, tr};
use crate::theme::theme;
use crate::workspace::Workspace;

pub const RELEASES_URL: &str = "https://github.com/stepbro-lab/stepbro-terminal-rust-beta/releases";
const RELEASES_API: &str = "https://api.github.com/repos/stepbro-lab/stepbro-terminal-rust-beta/releases?per_page=1";

#[derive(Clone, Default, PartialEq)]
pub enum Update {
    #[default]
    Idle,
    Checking,
    Available(String),
    Failed(String),
}

/// The newest release's version, asked of GitHub with the system's curl.
fn latest() -> Result<String, String> {
    let out = crate::store::command(if cfg!(windows) { "curl.exe" } else { "curl" })
        .args(["-fsSL", "--max-time", "15", "-H", "Accept: application/vnd.github+json", RELEASES_API])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    json[0]["tag_name"].as_str().map(|t| t.trim_start_matches('v').to_string()).ok_or_else(|| "no release found".into())
}

impl Workspace {
    pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.update == Update::Checking {
            return;
        }
        self.update = Update::Checking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async { latest() }).await;
            let _ = this.update(cx, |ws, cx| {
                ws.update = match result {
                    Ok(version) if crate::whats_new::compare(&version, env!("CARGO_PKG_VERSION")) == Ordering::Greater => Update::Available(version),
                    Ok(_) => Update::Idle,
                    Err(e) => Update::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn update_hint(&self) -> String {
        let version = env!("CARGO_PKG_VERSION");
        match &self.update {
            Update::Idle => version.to_string(),
            Update::Checking => format!("{version} · checking…"),
            Update::Available(v) => format!("{version} · {v} is out"),
            Update::Failed(e) => format!("{version} · could not check: {e}"),
        }
    }

    /// The pill in the top bar while a new version is out.
    pub(crate) fn render_update_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Update::Available(version) = &self.update else { return None };
        let t = theme(cx);
        let tip = tf("{version} · opens the download page", &[("version", version)]);
        Some(
            div()
                .id("update-pill")
                .h(px(26.))
                .pl(px(7.))
                .pr(px(9.))
                .flex()
                .items_center()
                .gap(px(4.875))
                .rounded(px(9.))
                .cursor_pointer()
                .hover(|s| s.bg(t.bg_hover))
                .tooltip(move |_, cx| crate::workspace::tooltip(tip.clone(), cx))
                .on_click(|_, _, cx| cx.open_url(RELEASES_URL))
                .child(div().size(px(7.)).rounded_full().bg(t.accent))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(tr("Update available")))
                .into_any_element(),
        )
    }
}
