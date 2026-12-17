use std::io::Write;
use std::path::PathBuf;

use stepbro_proto::PromptRecord;

const MAX: usize = 2000;

fn file() -> PathBuf {
    stepbro_proto::core_dir().join("prompts.jsonl")
}

pub fn add(record: &PromptRecord) {
    let Ok(line) = serde_json::to_string(record) else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) {
        let _ = writeln!(f, "{line}");
    }
}

/// What was sent, newest first, each text once.
pub fn list() -> Vec<PromptRecord> {
    let text = std::fs::read_to_string(file()).unwrap_or_default();
    let all: Vec<PromptRecord> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if all.len() > MAX * 2 {
        let keep = &all[all.len() - MAX..];
        let body: String = keep.iter().filter_map(|r| serde_json::to_string(r).ok()).map(|l| l + "\n").collect();
        let _ = std::fs::write(file(), body);
    }
    let mut seen = std::collections::HashSet::new();
    all.into_iter().rev().filter(|r| seen.insert(r.text.trim().to_string())).take(MAX).collect()
}
