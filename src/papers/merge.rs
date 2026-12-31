//! Three-way merge between the last pushed source, local edits and the copy
//! another tool saved on disk.
//!
//! The merge works on lines, combines hunks that touch different regions into
//! one document, drops edits that are identical on both sides, and leaves
//! genuinely overlapping edits as conflict blocks that the UI can resolve.

use similar::{DiffOp, TextDiff};

#[derive(Clone, Debug, PartialEq)]
pub struct MergeConflict {
    /// Byte range of the conflict block inside the merged text, including the
    /// `<<<<<<<` / `=======` / `>>>>>>>` markers.
    pub start: usize,
    pub end: usize,
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MergeOutcome {
    pub merged: String,
    pub conflicts: Vec<MergeConflict>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Ours,
    Theirs,
}

#[derive(Clone, Debug)]
struct Hunk {
    start: usize,
    end: usize,
    lines: Vec<String>,
    side: Side,
}

fn split_lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

fn hunks(base: &str, other: &str, side: Side) -> Vec<Hunk> {
    let base_lines = split_lines(base);
    let other_lines = split_lines(other);
    let base_refs: Vec<&str> = base_lines.iter().map(String::as_str).collect();
    let other_refs: Vec<&str> = other_lines.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&base_refs, &other_refs);
    let mut hunks = Vec::new();
    for operation in diff.ops() {
        let (range, lines) = match operation {
            DiffOp::Equal { .. } => continue,
            DiffOp::Delete {
                old_index, old_len, ..
            } => (*old_index..old_index + old_len, Vec::new()),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
                ..
            } => (
                *old_index..*old_index,
                other_lines[*new_index..new_index + new_len].to_vec(),
            ),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => (
                *old_index..old_index + old_len,
                other_lines[*new_index..new_index + new_len].to_vec(),
            ),
        };
        hunks.push(Hunk {
            start: range.start,
            end: range.end,
            lines,
            side,
        });
    }
    hunks
}

fn text_of(lines: &[String]) -> String {
    lines.concat()
}

/// Merge `ours` and `theirs` against their common `base`.
pub fn merge(base: &str, ours: &str, theirs: &str) -> MergeOutcome {
    let base_lines = split_lines(base);
    let mut all: Vec<Hunk> = hunks(base, ours, Side::Ours)
        .into_iter()
        .chain(hunks(base, theirs, Side::Theirs))
        .collect();
    all.sort_by_key(|hunk| (hunk.start, hunk.end));

    // Cluster hunks whose base ranges overlap or touch, so each region is
    // decided once.
    let mut clusters: Vec<Vec<Hunk>> = Vec::new();
    for hunk in all {
        match clusters.last_mut() {
            Some(cluster) if hunk.start <= cluster.last().map(|last| last.end).unwrap_or(0) => {
                cluster.push(hunk);
            }
            _ => clusters.push(vec![hunk]),
        }
    }

    let mut output = String::new();
    let mut conflicts = Vec::new();
    let mut cursor = 0usize;
    for cluster in clusters {
        let start = cluster
            .iter()
            .map(|hunk| hunk.start)
            .min()
            .unwrap_or(cursor);
        let end = cluster
            .iter()
            .map(|hunk| hunk.end)
            .max()
            .unwrap_or(start)
            .max(start);
        if start > cursor {
            output.push_str(&text_of(&base_lines[cursor..start]));
        }
        let base_text = base_lines[start..end].concat();
        let ours_lines: Vec<String> = cluster
            .iter()
            .filter(|hunk| hunk.side == Side::Ours)
            .flat_map(|hunk| hunk.lines.clone())
            .collect();
        let theirs_lines: Vec<String> = cluster
            .iter()
            .filter(|hunk| hunk.side == Side::Theirs)
            .flat_map(|hunk| hunk.lines.clone())
            .collect();
        let has_ours = cluster.iter().any(|hunk| hunk.side == Side::Ours);
        let has_theirs = cluster.iter().any(|hunk| hunk.side == Side::Theirs);
        match (has_ours, has_theirs) {
            (true, false) => output.push_str(&text_of(&ours_lines)),
            (false, true) => output.push_str(&text_of(&theirs_lines)),
            (true, true) => {
                if ours_lines == theirs_lines {
                    output.push_str(&text_of(&ours_lines));
                } else if text_of(&ours_lines) == base_text {
                    output.push_str(&text_of(&theirs_lines));
                } else if text_of(&theirs_lines) == base_text {
                    output.push_str(&text_of(&ours_lines));
                } else {
                    let block_start = output.len();
                    output.push_str("<<<<<<< 我的\n");
                    output.push_str(&text_of(&ours_lines));
                    if !output.ends_with('\n') {
                        output.push('\n');
                    }
                    output.push_str("=======\n");
                    output.push_str(&text_of(&theirs_lines));
                    if !output.ends_with('\n') {
                        output.push('\n');
                    }
                    output.push_str(">>>>>>> 最新\n");
                    conflicts.push(MergeConflict {
                        start: block_start,
                        end: output.len(),
                        base: base_text,
                        ours: text_of(&ours_lines),
                        theirs: text_of(&theirs_lines),
                    });
                }
            }
            (false, false) => output.push_str(&base_text),
        }
        cursor = end;
    }
    if cursor < base_lines.len() {
        output.push_str(&text_of(&base_lines[cursor..]));
    }
    MergeOutcome {
        merged: output,
        conflicts,
    }
}

/// Choice per conflict, applied in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolution {
    Ours,
    Theirs,
    Manual(String),
}

/// Replace each conflict block in `merged` with the chosen text.
pub fn resolve(merged: &str, conflicts: &[MergeConflict], choices: &[Resolution]) -> String {
    if conflicts.len() != choices.len() {
        return merged.to_string();
    }
    let mut pairs: Vec<(&MergeConflict, &Resolution)> =
        conflicts.iter().zip(choices.iter()).collect();
    pairs.sort_by_key(|(conflict, _)| conflict.start);
    let mut output = String::new();
    let mut cursor = 0;
    for (conflict, choice) in pairs {
        if conflict.start < cursor || conflict.end > merged.len() {
            continue;
        }
        output.push_str(&merged[cursor..conflict.start]);
        match choice {
            Resolution::Ours => output.push_str(&conflict.ours),
            Resolution::Theirs => output.push_str(&conflict.theirs),
            Resolution::Manual(text) => output.push_str(text),
        }
        cursor = conflict.end;
    }
    output.push_str(&merged[cursor.min(merged.len())..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_overlapping_edits_merge() {
        let base = "one\ntwo\nthree\nfour\n";
        let ours = "ONE\ntwo\nthree\nfour\n";
        let theirs = "one\ntwo\nthree\nFOUR\n";
        let outcome = merge(base, ours, theirs);
        assert!(outcome.conflicts.is_empty());
        assert_eq!(outcome.merged, "ONE\ntwo\nthree\nFOUR\n");
    }

    #[test]
    fn identical_edits_are_deduplicated() {
        let base = "one\ntwo\n";
        let ours = "one\nTWO\n";
        let theirs = "one\nTWO\n";
        let outcome = merge(base, ours, theirs);
        assert!(outcome.conflicts.is_empty());
        assert_eq!(outcome.merged, "one\nTWO\n");
    }

    #[test]
    fn overlapping_edits_conflict_and_resolve() {
        let base = "one\ntwo\nthree\n";
        let ours = "one\nmine\nthree\n";
        let theirs = "one\ntheirs\nthree\n";
        let outcome = merge(base, ours, theirs);
        assert_eq!(outcome.conflicts.len(), 1);
        assert!(outcome.merged.contains("<<<<<<< 我的"));
        let resolved = resolve(&outcome.merged, &outcome.conflicts, &[Resolution::Ours]);
        assert_eq!(resolved, "one\nmine\nthree\n");
        let resolved = resolve(
            &outcome.merged,
            &outcome.conflicts,
            &[Resolution::Manual("manual\n".into())],
        );
        assert_eq!(resolved, "one\nmanual\nthree\n");
    }

    #[test]
    fn additions_at_the_same_place_conflict() {
        let base = "one\nthree\n";
        let ours = "one\ntwo\nthree\n";
        let theirs = "one\nTWO\nthree\n";
        let outcome = merge(base, ours, theirs);
        assert_eq!(outcome.conflicts.len(), 1);
    }

    #[test]
    fn deletions_merge_cleanly() {
        let base = "one\ntwo\nthree\n";
        let ours = "one\nthree\n";
        let theirs = "one\ntwo\nthree\nfour\n";
        let outcome = merge(base, ours, theirs);
        assert!(outcome.conflicts.is_empty());
        assert_eq!(outcome.merged, "one\nthree\nfour\n");
    }
}
