use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
}

#[derive(Clone)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub rel: String,
    pub status: FileStatus,
    pub untracked: bool,
    pub by_session: bool,
    pub mtime_ms: u64,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
}

#[derive(Clone, Default)]
pub struct Changes {
    pub root: Option<PathBuf>,
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, PartialEq)]
pub enum FileDiff {
    Text(String),
    Binary,
    Large,
    Empty,
}

fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = crate::store::command("git");
    cmd.args(args).current_dir(cwd);
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn repo_root(cwd: &Path) -> Option<PathBuf> {
    git(cwd, &["rev-parse", "--show-toplevel"]).map(|s| PathBuf::from(s.trim()))
}

fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

fn numstat(root: &Path, cached: bool) -> Vec<(String, usize, usize, bool)> {
    let mut args = vec!["diff", "--numstat", "--no-renames", "-z"];
    if cached {
        args.push("--cached");
    }
    let Some(out) = git(root, &args) else { return Vec::new() };
    out.split('\0')
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '\t');
            let (a, r, path) = (parts.next()?, parts.next()?, parts.next()?);
            let binary = a == "-";
            Some((path.to_string(), a.parse().unwrap_or(0), r.parse().unwrap_or(0), binary))
        })
        .collect()
}

/// Files changed in the repository that holds `project`. Files modified after `since_ms` count as the session's.
pub fn changes(project: &Path, since_ms: u64, touched: &[String]) -> Changes {
    let touched: std::collections::HashSet<String> = touched.iter().map(|f| f.to_lowercase()).collect();
    let Some(root) = repo_root(project) else { return Changes::default() };
    let Some(out) = git(&root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]) else {
        return Changes { root: Some(root), files: Vec::new() };
    };
    let mut files = Vec::new();
    let mut entries = out.split('\0');
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        let (x, y) = (entry.as_bytes()[0], entry.as_bytes()[1]);
        let rel = entry[3..].to_string();
        if x == b'R' || x == b'C' {
            entries.next();
        }
        let untracked = x == b'?' && y == b'?';
        let status = if untracked || x == b'A' {
            FileStatus::Added
        } else if x == b'D' || y == b'D' {
            FileStatus::Deleted
        } else if x == b'R' {
            FileStatus::Renamed
        } else {
            FileStatus::Modified
        };
        let path = root.join(&rel);
        let mtime_ms = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        files.push(ChangedFile {
            by_session: touched.contains(&path.to_string_lossy().to_lowercase()) || (since_ms > 0 && mtime_ms > since_ms),
            path,
            rel,
            status,
            untracked,
            mtime_ms,
            added: 0,
            removed: 0,
            binary: false,
        });
    }
    let stats: Vec<_> = numstat(&root, false).into_iter().chain(numstat(&root, true)).collect();
    for file in files.iter_mut() {
        if file.untracked {
            if let Ok(bytes) = std::fs::read(&file.path)
                && bytes.len() <= 2_000_000
            {
                file.binary = looks_binary(&bytes);
                if !file.binary {
                    file.added = bytes.iter().filter(|b| **b == b'\n').count() + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"));
                }
            }
            continue;
        }
        for (path, added, removed, binary) in stats.iter().filter(|(p, ..)| *p == file.rel) {
            let _ = path;
            file.added += added;
            file.removed += removed;
            file.binary |= binary;
        }
    }
    files.sort_by(|a, b| b.by_session.cmp(&a.by_session).then(b.mtime_ms.cmp(&a.mtime_ms)));
    Changes { root: Some(root), files }
}

pub fn diff(root: &Path, rel: &str, untracked: bool) -> FileDiff {
    if untracked {
        let Ok(bytes) = std::fs::read(root.join(rel)) else { return FileDiff::Empty };
        if looks_binary(&bytes) {
            return FileDiff::Binary;
        }
        if bytes.len() > 400_000 {
            return FileDiff::Large;
        }
        let text = String::from_utf8_lossy(&bytes);
        return FileDiff::Text(text.lines().map(|l| format!("+{l}")).collect::<Vec<_>>().join("\n"));
    }
    let mut out = git(root, &["diff", "--no-color", "--", rel]).unwrap_or_default();
    if out.trim().is_empty() {
        out = git(root, &["diff", "--no-color", "--cached", "--", rel]).unwrap_or_default();
    }
    if out.trim().is_empty() {
        return FileDiff::Empty;
    }
    if out.lines().any(|l| l.starts_with("Binary files ") && l.ends_with(" differ")) {
        return FileDiff::Binary;
    }
    if out.len() > 1_500_000 {
        return FileDiff::Large;
    }
    FileDiff::Text(out)
}

pub fn revert(root: &Path, rel: &str, untracked: bool) -> Result<(), String> {
    if untracked {
        return std::fs::remove_file(root.join(rel)).map_err(|e| e.to_string());
    }
    git(root, &["checkout", "HEAD", "--", rel]).map(|_| ()).ok_or_else(|| "git checkout failed".to_string())
}
