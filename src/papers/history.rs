//! TeXPin-style writing history: `TeXPin/history-*.md`, rotated at 500 lines,
//! with done receipts such as `<!-- texpin-done:<ticket>:1-30 -->`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const WINDOW_LINES: usize = 500;

pub fn history_dir(paper_dir: &Path) -> PathBuf {
    paper_dir.join("TeXPin")
}

fn history_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("history-") && name.ends_with(".md"))
        })
        .collect();
    files.sort();
    files
}

/// Current history file, creating it when the directory is empty.
pub fn current_file(paper_dir: &Path) -> Result<PathBuf> {
    let dir = history_dir(paper_dir);
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    if let Some(file) = history_files(&dir).pop() {
        return Ok(file);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("history-{stamp}.md"));
    fs::write(&path, "# TeXPin history\n\n")?;
    Ok(path)
}

/// Append one entry and rotate the file when it grows past the window.
pub fn append(paper_dir: &Path, entry: &str) -> Result<PathBuf> {
    let path = current_file(paper_dir)?;
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(entry);
    if !entry.ends_with('\n') {
        text.push('\n');
    }
    if text.lines().count() > WINDOW_LINES {
        let dir = history_dir(paper_dir);
        let archive = dir.join("archive");
        fs::create_dir_all(&archive)?;
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("history");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let archived = archive.join(format!("{name}-{stamp}.md"));
        fs::rename(&path, &archived)?;
        fs::write(&path, "# TeXPin history\n\n")?;
        text.clear();
    }
    let mut current = fs::read_to_string(&path).unwrap_or_default();
    if !current.ends_with('\n') {
        current.push('\n');
    }
    current.push_str(entry);
    if !entry.ends_with('\n') {
        current.push('\n');
    }
    fs::write(&path, current)?;
    Ok(path)
}

/// Last `limit` non-empty lines across history files, newest first.
pub fn recent(paper_dir: &Path, limit: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for file in history_files(&history_dir(paper_dir)).into_iter().rev() {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines().rev() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("# TeXPin") {
                continue;
            }
            lines.push(line.to_string());
            if lines.len() >= limit {
                return lines;
            }
        }
    }
    lines
}

#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub ticket: String,
    pub from: usize,
    pub to: usize,
}

/// Parse every `texpin-done:<ticket>:<from>-<to>` receipt in a text.
pub fn receipts(text: &str) -> Vec<Receipt> {
    let mut receipts = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("texpin-done:") {
        rest = &rest[start + "texpin-done:".len()..];
        let Some(end) = rest.find("-->") else {
            break;
        };
        let body = &rest[..end];
        rest = &rest[end..];
        let mut parts = body.split(':');
        let ticket = parts.next().unwrap_or("").trim();
        let range = parts.next().unwrap_or("").trim();
        let (from, to) = range.split_once('-').unwrap_or((range, range));
        if let (Ok(from), Ok(to)) = (from.trim().parse(), to.trim().parse()) {
            receipts.push(Receipt {
                ticket: ticket.to_string(),
                from,
                to,
            });
        }
    }
    receipts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_done_receipts() {
        let text = "work <!-- texpin-done:abc-1:1-30 --> then <!--texpin-done:t2:7-9-->";
        let receipts = receipts(text);
        assert_eq!(receipts.len(), 2);
        assert_eq!(receipts[0].ticket, "abc-1");
        assert_eq!((receipts[0].from, receipts[0].to), (1, 30));
        assert_eq!(receipts[1].ticket, "t2");
    }
}
