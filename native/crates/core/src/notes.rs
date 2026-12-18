use std::path::PathBuf;

use parking_lot::Mutex;
use stepbro_proto::{Note, now_ms};

pub struct Notes {
    file: PathBuf,
    list: Mutex<Vec<Note>>,
}

impl Notes {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, list: Mutex::new(list) }
    }

    fn save(&self, list: &[Note]) {
        if let Ok(json) = serde_json::to_vec_pretty(list) {
            let tmp = self.file.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &self.file);
            }
        }
    }

    pub fn add(&self, text: &str, preset: Option<String>, title: Option<String>, session: Option<String>) -> Note {
        let mut list = self.list.lock();
        let note = Note { id: format!("n{:x}", now_ms()), text: text.trim().to_string(), done: false, created_ms: now_ms(), preset, title, session };
        list.push(note.clone());
        self.save(&list);
        note
    }

    /// Adds the notes whose id is not here yet; true if any was.
    pub fn import(&self, notes: Vec<Note>) -> bool {
        let mut list = self.list.lock();
        let before = list.len();
        for note in notes {
            if !list.iter().any(|n| n.id == note.id) {
                list.push(note);
            }
        }
        let added = list.len() > before;
        if added {
            self.save(&list);
        }
        added
    }

    pub fn all(&self) -> Vec<Note> {
        self.list.lock().clone()
    }

    pub fn list(&self, include_done: bool) -> Vec<Note> {
        let mut notes: Vec<Note> = self.list.lock().iter().filter(|n| include_done || !n.done).cloned().collect();
        notes.sort_by(|a, b| a.done.cmp(&b.done).then(b.created_ms.cmp(&a.created_ms)));
        notes
    }

    pub fn update(&self, id: &str, text: Option<&str>, done: Option<bool>) -> bool {
        let mut list = self.list.lock();
        let Some(note) = list.iter_mut().find(|n| n.id == id) else { return false };
        if let Some(text) = text {
            note.text = text.trim().to_string();
        }
        if let Some(done) = done {
            note.done = done;
        }
        self.save(&list);
        true
    }

    pub fn delete(&self, id: &str) -> bool {
        let mut list = self.list.lock();
        let before = list.len();
        list.retain(|n| n.id != id);
        let changed = list.len() != before;
        if changed {
            self.save(&list);
        }
        changed
    }
}
