use std::path::PathBuf;
use std::process::{Command, Stdio};

use gpui::{App, SystemNotification};

const SOUND: &[u8] = include_bytes!("../../../assets/sounds/notify.wav");

fn sound_file() -> Option<PathBuf> {
    let file = crate::store::data_dir().join("notify.wav");
    if std::fs::metadata(&file).map(|m| m.len() as usize != SOUND.len()).unwrap_or(true) {
        std::fs::create_dir_all(file.parent()?).ok()?;
        std::fs::write(&file, SOUND).ok()?;
    }
    Some(file)
}

/// Plays stepbro's chime without waiting for it.
pub fn play_sound(volume: u8) {
    std::thread::spawn(move || {
        let Some(file) = sound_file() else { return };
        let volume = (volume.min(100) as f32 / 100.).to_string();
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("afplay");
            c.arg("-v").arg(&volume).arg(&file);
            c
        } else if cfg!(windows) {
            let mut c = crate::store::command("powershell");
            c.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command"])
                .arg(format!("(New-Object Media.SoundPlayer '{}').PlaySync()", file.display()));
            c
        } else {
            let mut c = Command::new("paplay");
            c.arg(&file);
            c
        };
        let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

pub fn post(cx: &App, tag: &str, title: &str, body: &str) {
    cx.show_system_notification(SystemNotification {
        tag: tag.to_string().into(),
        title: title.to_string().into(),
        body: body.to_string().into(),
        actions: Vec::new(),
    });
}
