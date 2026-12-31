//! Tracked revisions between the current source and the last pushed snapshot.
//!
//! Blocks are aligned with a small dynamic program so inserting or deleting a
//! paragraph does not shift every following change. Changed blocks report the
//! number of characters added and removed, and formatting-only edits are
//! flagged separately.

use similar::{ChangeTag, DiffOp, TextDiff};

use super::tex::{BlockKind, TexBlock};

#[derive(Clone, Debug, PartialEq)]
pub struct BlockRevision {
    /// Index of the block in the current document, when it still exists.
    pub current: Option<usize>,
    /// Index in the baseline document.
    pub baseline: usize,
    pub removed: usize,
    pub added: usize,
    /// True when the visible text is unchanged and only markup differs.
    pub formatting_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RevisionPlan {
    /// Revisions keyed by current block index. Blocks without an entry are
    /// unchanged.
    pub blocks: Vec<Option<BlockRevision>>,
    /// Baseline blocks that no longer exist, as `(before current index, revision)`.
    pub deleted: Vec<(usize, BlockRevision)>,
}

impl RevisionPlan {
    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(Option::is_none) && self.deleted.is_empty()
    }

    pub fn paragraph_number(&self, index: usize) -> Option<usize> {
        if !self.blocks.get(index).is_some_and(Option::is_some) {
            return None;
        }
        let mut number = 0;
        for (position, block) in self.blocks.iter().enumerate() {
            if block.is_none() {
                continue;
            }
            // Only prose paragraphs carry the tracked numbering.
            if block
                .as_ref()
                .is_some_and(|revision| revision.current == Some(position))
            {
                number += 1;
            }
            if position == index {
                return Some(number);
            }
        }
        None
    }
}

fn editable(kind: &BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Paragraph { .. }
            | BlockKind::Section { .. }
            | BlockKind::DisplayMath { .. }
            | BlockKind::Figure { .. }
            | BlockKind::Table { .. }
            | BlockKind::List { .. }
    )
}

/// Collapse whitespace so reflowing a paragraph without changing words does
/// not count as a revision.
fn normalized(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Visible text with common formatting commands stripped, used to recognise
/// formatting-only edits.
fn visible(source: &str) -> String {
    const FORMATTING: [&str; 14] = [
        "\\textbf",
        "\\textit",
        "\\emph",
        "\\texttt",
        "\\textsc",
        "\\underline",
        "\\mathrm",
        "\\mathbf",
        "\\mathit",
        "\\mathbb",
        "\\mathcal",
        "\\text",
        "\\textrm",
        "\\textsf",
    ];
    let mut text = source.to_string();
    for command in FORMATTING {
        text = text.replace(command, "");
    }
    let text: String = text
        .chars()
        .filter(|character| !matches!(character, '{' | '}' | '\\'))
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Character-level add/remove counts between two blocks.
pub fn char_diff(before: &str, after: &str) -> (usize, usize) {
    let diff = TextDiff::from_chars(before, after);
    let mut removed = 0;
    let mut added = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Delete => removed += 1,
            ChangeTag::Insert => added += 1,
            ChangeTag::Equal => {}
        }
    }
    (removed, added)
}

fn similarity(left: &str, right: &str) -> f32 {
    let left = normalized(left);
    let right = normalized(right);
    if left == right {
        return 1.0;
    }
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let left_length = left.chars().count();
    let right_length = right.chars().count();
    let common = before_suffix_common(&left, &right);
    (2.0 * common as f32) / (left_length + right_length) as f32
}

/// Longest common prefix plus suffix, a cheap similarity proxy for alignment.
fn before_suffix_common(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut prefix = 0;
    while prefix < left.len() && prefix < right.len() && left[prefix] == right[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix + prefix < left.len()
        && suffix + prefix < right.len()
        && left[left.len() - 1 - suffix] == right[right.len() - 1 - suffix]
    {
        suffix += 1;
    }
    prefix + suffix
}

/// Align current and baseline blocks and return the revision plan.
pub fn plan(
    current: &[TexBlock],
    baseline: &[TexBlock],
    current_source: &str,
    baseline_source: &str,
) -> RevisionPlan {
    let current_indices: Vec<usize> = current
        .iter()
        .enumerate()
        .filter(|(_, block)| editable(&block.kind))
        .map(|(index, _)| index)
        .collect();
    let baseline_indices: Vec<usize> = baseline
        .iter()
        .enumerate()
        .filter(|(_, block)| editable(&block.kind))
        .map(|(index, _)| index)
        .collect();
    let rows = current_indices.len() + 1;
    let columns = baseline_indices.len() + 1;
    let gap = 0.6;
    let mut cost = vec![vec![0.0f32; columns]; rows];
    for row in 1..rows {
        cost[row][0] = cost[row - 1][0] + gap;
    }
    for column in 1..columns {
        cost[0][column] = cost[0][column - 1] + gap;
    }
    for row in 1..rows {
        for column in 1..columns {
            let current_text = current[current_indices[row - 1]].source(current_source);
            let baseline_text = baseline[baseline_indices[column - 1]].source(baseline_source);
            let substitute =
                cost[row - 1][column - 1] + (1.0 - similarity(current_text, baseline_text));
            let delete = cost[row - 1][column] + gap;
            let insert = cost[row][column - 1] + gap;
            cost[row][column] = substitute.min(delete).min(insert);
        }
    }
    let mut pairs: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let (mut row, mut column) = (rows - 1, columns - 1);
    while row > 0 || column > 0 {
        if row > 0 && column > 0 {
            let current_text = current[current_indices[row - 1]].source(current_source);
            let baseline_text = baseline[baseline_indices[column - 1]].source(baseline_source);
            let substitute =
                cost[row - 1][column - 1] + (1.0 - similarity(current_text, baseline_text));
            if (cost[row][column] - substitute).abs() < f32::EPSILON {
                pairs.push((
                    Some(current_indices[row - 1]),
                    Some(baseline_indices[column - 1]),
                ));
                row -= 1;
                column -= 1;
                continue;
            }
        }
        if row > 0
            && (column == 0
                || (cost[row][column] - (cost[row - 1][column] + gap)).abs() < f32::EPSILON)
        {
            pairs.push((Some(current_indices[row - 1]), None));
            row -= 1;
        } else {
            pairs.push((None, Some(baseline_indices[column - 1])));
            column -= 1;
        }
    }
    pairs.reverse();

    let mut result = RevisionPlan {
        blocks: vec![None; current.len()],
        deleted: Vec::new(),
    };
    let mut last_current = 0usize;
    for (current_index, baseline_index) in pairs {
        match (current_index, baseline_index) {
            (Some(current_index), Some(baseline_index)) => {
                last_current = current_index;
                let current_text = current[current_index].source(current_source);
                let baseline_text = baseline[baseline_index].source(baseline_source);
                if normalized(current_text) == normalized(baseline_text) {
                    continue;
                }
                let formatting_only = visible(current_text) == visible(baseline_text);
                let (removed, added) = if formatting_only {
                    (0, 0)
                } else {
                    char_diff(baseline_text, current_text)
                };
                result.blocks[current_index] = Some(BlockRevision {
                    current: Some(current_index),
                    baseline: baseline_index,
                    removed,
                    added,
                    formatting_only,
                });
            }
            (None, Some(baseline_index)) => {
                result.deleted.push((
                    last_current,
                    BlockRevision {
                        current: None,
                        baseline: baseline_index,
                        removed: baseline[baseline_index]
                            .source(baseline_source)
                            .chars()
                            .count(),
                        added: 0,
                        formatting_only: false,
                    },
                ));
            }
            (Some(current_index), None) => {
                last_current = current_index;
                let text = current[current_index].source(current_source);
                result.blocks[current_index] = Some(BlockRevision {
                    current: Some(current_index),
                    baseline: 0,
                    removed: 0,
                    added: text.chars().count(),
                    formatting_only: false,
                });
            }
            (None, None) => {}
        }
    }
    result
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeHunk {
    /// Line range replaced in the baseline.
    pub old_start: usize,
    pub old_end: usize,
    /// Line range replaced in the current text.
    pub new_start: usize,
    pub new_end: usize,
    pub before: String,
    pub after: String,
}

fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

/// Line-level changed hunks between the baseline and the current block.
pub fn hunks(baseline: &str, current: &str) -> Vec<ChangeHunk> {
    let before = lines(baseline);
    let after = lines(current);
    let after_refs: Vec<&str> = after.iter().map(String::as_str).collect();
    let before_refs: Vec<&str> = before.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&after_refs, &before_refs);
    let mut hunks = Vec::new();
    for operation in diff.ops() {
        let (new_range, old_range) = match operation {
            DiffOp::Equal { .. } => continue,
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => (*new_index..*new_index, *old_index..old_index + old_len),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
                ..
            } => (*new_index..new_index + new_len, *old_index..*old_index),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => (
                *new_index..new_index + new_len,
                *old_index..old_index + old_len,
            ),
        };
        hunks.push(ChangeHunk {
            old_start: old_range.start,
            old_end: old_range.end,
            new_start: new_range.start,
            new_end: new_range.end,
            before: before[old_range].concat(),
            after: after[new_range].concat(),
        });
    }
    hunks
}

/// Revert one hunk while keeping the other edits intact.
pub fn revert_hunk(current: &str, baseline: &str, hunk: &ChangeHunk) -> String {
    let mut current_lines = lines(current);
    let baseline_lines = lines(baseline);
    if hunk.new_start > current_lines.len() || hunk.new_end > current_lines.len() {
        return current.to_string();
    }
    current_lines.splice(
        hunk.new_start..hunk.new_end,
        baseline_lines[hunk.old_start..hunk.old_end].iter().cloned(),
    );
    current_lines.concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::papers::tex;

    const BASELINE: &str = "\\section{Intro}\n\nAlpha beta gamma.\n\nSecond paragraph.\n";

    #[test]
    fn unchanged_document_has_no_revisions() {
        let blocks = tex::parse_blocks(BASELINE);
        let plan = plan(&blocks, &blocks, BASELINE, BASELINE);
        assert!(plan.is_empty());
    }

    #[test]
    fn edited_paragraph_reports_added_and_removed() {
        let current = BASELINE.replace("Alpha beta gamma.", "Alpha beta delta.");
        let current_blocks = tex::parse_blocks(&current);
        let baseline_blocks = tex::parse_blocks(BASELINE);
        let plan = plan(&current_blocks, &baseline_blocks, &current, BASELINE);
        let revision = plan
            .blocks
            .iter()
            .flatten()
            .find(|revision| revision.removed > 0)
            .expect("edited paragraph");
        assert!(revision.added > 0);
        assert_eq!(revision.formatting_only, false);
    }

    #[test]
    fn formatting_only_edit_is_flagged() {
        let current = BASELINE.replace("Alpha beta gamma.", "\\textbf{Alpha beta gamma.}");
        let current_blocks = tex::parse_blocks(&current);
        let baseline_blocks = tex::parse_blocks(BASELINE);
        let plan = plan(&current_blocks, &baseline_blocks, &current, BASELINE);
        let revision = plan.blocks.iter().flatten().next().expect("revision");
        assert!(revision.formatting_only);
        assert_eq!((revision.removed, revision.added), (0, 0));
    }

    #[test]
    fn inserted_paragraph_only_marks_the_insertion() {
        let current = BASELINE.replace(
            "Second paragraph.",
            "Brand new paragraph.\n\nSecond paragraph.",
        );
        let current_blocks = tex::parse_blocks(&current);
        let baseline_blocks = tex::parse_blocks(BASELINE);
        let plan = plan(&current_blocks, &baseline_blocks, &current, BASELINE);
        let changed: Vec<_> = plan.blocks.iter().flatten().collect();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].removed, 0);
        assert!(changed[0].added > 0);
    }

    #[test]
    fn hunks_can_be_reverted_one_at_a_time() {
        let baseline = "alpha\nbeta\ngamma\n";
        let current = "ALPHA\nbeta\nGAMMA\n";
        let hunks = hunks(baseline, current);
        assert_eq!(hunks.len(), 2);
        let first = revert_hunk(current, baseline, &hunks[0]);
        assert_eq!(first, "alpha\nbeta\nGAMMA\n");
        let second = revert_hunk(&first, baseline, &hunks[1]);
        assert_eq!(second, baseline);
    }

    #[test]
    fn deleted_paragraph_is_reported() {
        let current = BASELINE.replace("Second paragraph.\n", "");
        let current_blocks = tex::parse_blocks(&current);
        let baseline_blocks = tex::parse_blocks(BASELINE);
        let plan = plan(&current_blocks, &baseline_blocks, &current, BASELINE);
        assert_eq!(plan.deleted.len(), 1);
    }
}
