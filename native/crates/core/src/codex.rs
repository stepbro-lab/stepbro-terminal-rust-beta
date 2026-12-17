//! Codex keeps each conversation in ~/.codex/sessions/YYYY/MM/DD/rollout-….jsonl. These find
//! the one a session is having, so a restart can run `codex resume <id>`.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;

pub struct Thread {
    pub id: String,
    pub cwd: PathBuf,
    pub written_ms: u64,
}

pub fn home(env: &[(String, String)]) -> Option<PathBuf> {
    let set = env.iter().rev().find(|(k, _)| k == "CODEX_HOME").map(|(_, v)| v.clone()).or_else(|| std::env::var("CODEX_HOME").ok());
    match set.filter(|v| !v.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => std::env::home_dir().map(|h| h.join(".codex")),
    }
}

/// Year, month and day of a count of days since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn head(file: &Path) -> String {
    let mut buf = vec![0u8; 8192];
    let n = std::fs::File::open(file).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
    text.lines().next().unwrap_or_default().to_string()
}

/// A string field of the first line, which may be cut short.
fn field(line: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let mut rest = line;
    while let Some(at) = rest.find(&pattern) {
        rest = rest[at + pattern.len()..].trim_start();
        let Some(value) = rest.strip_prefix(':').map(str::trim_start).and_then(|r| r.strip_prefix('"')) else { continue };
        let mut end = None;
        let mut escaped = false;
        for (i, c) in value.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => {
                    end = Some(i);
                    break;
                }
                _ => escaped = false,
            }
        }
        return serde_json::from_str::<String>(&format!("\"{}\"", &value[..end?])).ok();
    }
    None
}

fn read_head(line: &str) -> Option<(String, PathBuf)> {
    if !line.contains("\"session_meta\"") {
        return None;
    }
    let id = field(line, "id").or_else(|| field(line, "session_id"))?;
    let cwd = field(line, "cwd")?;
    Some((id, PathBuf::from(cwd)))
}

pub fn threads_since(home: &Path, since_ms: u64, now_ms: u64) -> Vec<Thread> {
    let mut out = Vec::new();
    let first = (since_ms / DAY_MS).saturating_sub(1).max((now_ms / DAY_MS).saturating_sub(60));
    for day in first..=now_ms / DAY_MS + 1 {
        let (y, m, d) = civil(day as i64);
        let dir = home.join("sessions").join(y.to_string()).join(format!("{m:02}")).join(format!("{d:02}"));
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            let Some(written_ms) = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64) else { continue };
            if written_ms < since_ms {
                continue;
            }
            if let Some((id, cwd)) = read_head(&head(&entry.path())) {
                out.push(Thread { id, cwd, written_ms });
            }
        }
    }
    out
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let text = p.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        let text = text.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(text);
        if cfg!(windows) { text.to_lowercase() } else { text }
    };
    norm(a) == norm(b)
}

/// The one conversation in this folder written in the last few seconds, if only one was.
pub fn just_written(threads: &[Thread], cwd: &Path, taken: &HashSet<String>, now_ms: u64) -> Option<String> {
    let mut fit = threads.iter().filter(|t| now_ms.saturating_sub(t.written_ms) <= 15_000 && !taken.contains(&t.id) && same_folder(&t.cwd, cwd));
    let first = fit.next()?;
    fit.next().is_none().then(|| first.id.clone())
}

/// The newest conversation in this folder since a time.
pub fn latest_since(threads: &[Thread], cwd: &Path, since_ms: u64, taken: &HashSet<String>) -> Option<String> {
    threads.iter().filter(|t| t.written_ms >= since_ms && !taken.contains(&t.id) && same_folder(&t.cwd, cwd)).max_by_key(|t| t.written_ms).map(|t| t.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_from_days() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_804), (2026, 12, 17));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn reads_a_cut_first_line() {
        let line = r#"{"timestamp":"2026-12-17T10:00:00Z","type":"session_meta","payload":{"id":"0199a-b","timestamp":"x","cwd":"/Users/me/my \"app\"","instructions":"long and cut"#;
        assert_eq!(read_head(line), Some(("0199a-b".into(), PathBuf::from("/Users/me/my \"app\""))));
        assert_eq!(read_head(r#"{"type":"response_item"}"#), None);
    }

    #[test]
    fn finds_the_conversation_of_a_session() {
        let home = std::env::temp_dir().join(format!("step-codex-{}", std::process::id()));
        let now = stepbro_proto::now_ms();
        let (y, m, d) = civil((now / DAY_MS) as i64);
        let dir = home.join("sessions").join(y.to_string()).join(format!("{m:02}")).join(format!("{d:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = std::env::temp_dir();
        let meta = serde_json::json!({ "type": "session_meta", "payload": { "id": "abc", "cwd": cwd } });
        std::fs::write(dir.join("rollout-1.jsonl"), format!("{meta}\n")).unwrap();
        let threads = threads_since(&home, now - 60_000, now + 1_000);
        assert_eq!(just_written(&threads, &cwd, &HashSet::new(), now + 1_000).as_deref(), Some("abc"));
        assert_eq!(latest_since(&threads, &cwd, now - 60_000, &HashSet::from(["abc".to_string()])), None);
        let _ = std::fs::remove_dir_all(&home);
    }
}
