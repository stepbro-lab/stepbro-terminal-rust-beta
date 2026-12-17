use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;

/// A Claude Code conversation, as its prompt history in ~/.claude/history.jsonl tells it.
#[derive(Clone)]
pub struct Conversation {
    pub id: String,
    pub project: PathBuf,
    pub title: String,
    pub last_ms: u64,
    pub prompts: usize,
}

static CACHE: Mutex<Option<(SystemTime, u64, Arc<Vec<Conversation>>)>> = Mutex::new(None);

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| dirs_home().map(|h| h.join(".claude")))?;
    Some(base.join("history.jsonl"))
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn tidy(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() > 120 { format!("{}…", joined.chars().take(119).collect::<String>()) } else { joined }
}

pub fn parse(text: &str) -> Vec<Conversation> {
    let mut list: Vec<Conversation> = Vec::new();
    let mut index = std::collections::HashMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let (Some(id), Some(project)) = (value["sessionId"].as_str(), value["project"].as_str()) else { continue };
        let display = value["display"].as_str().unwrap_or_default();
        let ts = value["timestamp"].as_u64().unwrap_or(0);
        match index.get(id) {
            None => {
                index.insert(id.to_string(), list.len());
                list.push(Conversation { id: id.into(), project: project.into(), title: tidy(display), last_ms: ts, prompts: 1 });
            }
            Some(&i) => {
                let c = &mut list[i];
                c.prompts += 1;
                c.last_ms = c.last_ms.max(ts);
                if (c.title.is_empty() || c.title.starts_with('/')) && !display.is_empty() && !display.starts_with('/') {
                    c.title = tidy(display);
                }
            }
        }
    }
    list
}

/// Every conversation, read again only when the file changed since the last look.
pub fn all() -> Arc<Vec<Conversation>> {
    let Some(path) = file() else { return Arc::default() };
    let Ok(meta) = std::fs::metadata(&path) else { return Arc::default() };
    let stamp = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some((modified, len, list)) = CACHE.lock().as_ref()
        && (*modified, *len) == stamp
    {
        return list.clone();
    }
    let list = Arc::new(std::fs::read_to_string(&path).map(|t| parse(&t)).unwrap_or_default());
    *CACHE.lock() = Some((stamp.0, stamp.1, list.clone()));
    list
}

fn same(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    let (a, b) = (a.trim_end_matches(['/', '\\']), b.trim_end_matches(['/', '\\']));
    if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// The conversations held in a folder that are not open already, newest first.
pub fn for_project(list: &[Conversation], project: &Path, open: &[String]) -> Vec<Conversation> {
    let mut out: Vec<Conversation> =
        list.iter().filter(|c| same(&c.project, project) && !open.contains(&c.id) && !c.title.starts_with('/')).cloned().collect();
    out.sort_by(|a, b| b.last_ms.cmp(&a.last_ms));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_prompts_by_conversation() {
        let text = r#"{"display":"/clear","project":"/p","sessionId":"a","timestamp":1}
{"display":"fix   the bug","project":"/p","sessionId":"a","timestamp":5}
{"display":"other","project":"/q","sessionId":"b","timestamp":3}
not json"#;
        let list = parse(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "fix the bug");
        assert_eq!(list[0].prompts, 2);
        assert_eq!(list[0].last_ms, 5);
        let mine = for_project(&list, Path::new("/p/"), &[]);
        assert_eq!(mine.len(), 1);
        assert!(for_project(&list, Path::new("/p"), &["a".into()]).is_empty());
    }
}
