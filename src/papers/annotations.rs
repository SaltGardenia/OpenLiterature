//! Annotations attached to a paper's PDF.
//!
//! They live next to the app config, keyed by the paper's path, so the paper
//! folder stays a clean LaTeX project.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperNote {
    pub id: u64,
    /// 0-based page index.
    pub page: usize,
    pub quote: String,
    #[serde(default)]
    pub note: String,
    pub rects: Vec<NoteRect>,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub source_line: Option<usize>,
    #[serde(default)]
    pub created: u64,
    /// Set when the quoted text can no longer be found on its page.
    #[serde(default)]
    pub orphaned: bool,
}

fn hash_path(path: &Path) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn store_path(tex_path: &Path) -> PathBuf {
    crate::config::app_config_dir()
        .join("paper_notes")
        .join(format!("{}.json", hash_path(tex_path)))
}

pub fn load(tex_path: &Path) -> Vec<PaperNote> {
    let path = store_path(tex_path);
    let Ok(data) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<PaperNote>>(&data).unwrap_or_default()
}

pub fn save(tex_path: &Path, notes: &[PaperNote]) -> Result<()> {
    let path = store_path(tex_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let data = serde_json::to_string_pretty(notes)?;
    fs::write(&path, data).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub fn next_id(notes: &[PaperNote]) -> u64 {
    notes.iter().map(|note| note.id).max().unwrap_or(0) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_increase_monotonically() {
        let mut notes = Vec::new();
        let first = next_id(&notes);
        notes.push(PaperNote {
            id: first,
            page: 0,
            quote: "x".into(),
            note: String::new(),
            rects: Vec::new(),
            color: 0,
            source_line: None,
            created: 0,
            orphaned: false,
        });
        assert_eq!(next_id(&notes), first + 1);
    }

    #[test]
    fn store_path_is_stable_and_outside_the_paper() {
        let path = Path::new("/tmp/library/papers/Demo/main.tex");
        assert_eq!(store_path(path), store_path(path));
        assert_eq!(
            store_path(path).extension().and_then(|ext| ext.to_str()),
            Some("json")
        );
    }
}
