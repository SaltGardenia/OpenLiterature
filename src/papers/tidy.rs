//! "TeX 梳理": put one sentence per line and keep a blank line between
//! paragraphs without touching preambles, math, figures, tables or comments.

use super::tex::{self, BlockKind};

/// Reflow only prose paragraphs; every other block keeps its exact source.
pub fn tidy(source: &str) -> String {
    let blocks = tex::parse_blocks(source);
    let mut output = source.to_string();
    for block in blocks.iter().rev() {
        if !matches!(block.kind, BlockKind::Paragraph { .. }) {
            continue;
        }
        let text = block.source(&output);
        let reflowed = reflow(text);
        if reflowed == text {
            continue;
        }
        output.replace_range(block.span.start..block.span.end, &reflowed);
    }
    output
}

/// Split prose into one sentence per line, ignoring punctuation inside inline
/// math and escaped symbols.
pub fn reflow(text: &str) -> String {
    let mut sentences = Vec::new();
    let mut current = String::new();
    let mut math = false;
    let mut escaped = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if escaped {
            current.push(character);
            escaped = false;
            continue;
        }
        match character {
            '\\' => {
                if characters.peek() == Some(&'\\') {
                    // A forced line break ends the sentence.
                    current.push_str("\\\\");
                    characters.next();
                    push_sentence(&mut sentences, &mut current);
                    continue;
                }
                escaped = true;
                current.push(character);
                continue;
            }
            '$' => {
                math = !math;
                current.push(character);
                continue;
            }
            _ => {}
        }
        if math {
            current.push(character);
            continue;
        }
        if character.is_whitespace() {
            if !current.ends_with(' ') {
                current.push(' ');
            }
            continue;
        }
        current.push(character);
        if matches!(character, '。' | '！' | '？' | '；' | '!' | '?' | ';') {
            push_sentence(&mut sentences, &mut current);
        } else if character == '.' {
            // Only break on a full stop followed by whitespace, a CJK glyph or
            // the end of the paragraph.
            let next = characters.peek().copied();
            if next.is_none_or(|next| next.is_whitespace() || is_cjk(next)) {
                push_sentence(&mut sentences, &mut current);
            }
        }
    }
    push_sentence(&mut sentences, &mut current);
    sentences.join("\n")
}

fn is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x2E80..=0x2EFF | 0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
    )
}

fn push_sentence(sentences: &mut Vec<String>, current: &mut String) {
    let sentence = current.trim();
    if !sentence.is_empty() {
        sentences.push(sentence.to_string());
    }
    current.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_cjk_and_latin_sentences() {
        assert_eq!(
            reflow("第一句。第二句！Third sentence. Fourth one."),
            "第一句。\n第二句！\nThird sentence.\nFourth one."
        );
    }

    #[test]
    fn keeps_math_periods_intact() {
        assert_eq!(
            reflow("Value $1.5$ is small. It stops here."),
            "Value $1.5$ is small.\nIt stops here."
        );
    }

    #[test]
    fn collapses_soft_wraps_but_keeps_forced_breaks() {
        assert_eq!(reflow("one\ntwo three. four"), "one two three.\nfour");
        assert_eq!(reflow("line one \\\\ line two"), "line one \\\\\nline two");
    }

    #[test]
    fn tidy_leaves_environments_and_preamble_alone() {
        let source = "\\documentclass{article}\n\\begin{document}\nA sentence. Another one.\n\n\\begin{equation}\na. b.\n\\end{equation}\n\nLast one.\n\\end{document}\n";
        let tidied = tidy(source);
        assert!(tidied.contains("A sentence.\nAnother one."));
        assert!(tidied.contains("\\begin{equation}\na. b.\n\\end{equation}"));
        assert!(tidied.contains("\\documentclass{article}"));
    }
}
