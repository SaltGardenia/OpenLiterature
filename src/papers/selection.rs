//! Character-level text selection over the PDF page text layer.

use crate::pdf::TextWord;

#[derive(Clone, Debug)]
pub struct CharRef {
    pub word: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Flatten words into characters in reading order.
pub fn flatten(words: &[TextWord]) -> Vec<CharRef> {
    let mut chars = Vec::new();
    for (word_index, word) in words.iter().enumerate() {
        let mut word = word.clone();
        word.ensure_chars();
        for character in &word.chars {
            chars.push(CharRef {
                word: word_index,
                text: character.text.clone(),
                x: character.x,
                y: character.y,
                w: character.w,
                h: character.h,
            });
        }
    }
    chars
}

/// Index of the character nearest to a point, preferring boxes that contain it.
pub fn nearest(chars: &[CharRef], x: f32, y: f32) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (index, character) in chars.iter().enumerate() {
        let center_x = character.x + character.w / 2.0;
        let center_y = character.y + character.h / 2.0;
        let dx = (x - center_x)
            .abs()
            .max(character.x - x)
            .max(x - (character.x + character.w));
        let dy = (y - center_y)
            .abs()
            .max(character.y - y)
            .max(y - (character.y + character.h));
        let distance = dx.max(0.0) * dx.max(0.0) + dy.max(0.0) * dy.max(0.0);
        if best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, index));
        }
    }
    best.map(|(_, index)| index)
}

/// Selected text and one rectangle per selected word fragment.
pub fn range(chars: &[CharRef], start: usize, end: usize) -> (String, Vec<(f32, f32, f32, f32)>) {
    if chars.is_empty() {
        return (String::new(), Vec::new());
    }
    let start = start.min(chars.len() - 1);
    let end = end.min(chars.len() - 1);
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let mut text = String::new();
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut previous: Option<&CharRef> = None;
    for character in &chars[start..=end] {
        if let Some(previous) = previous {
            let gap = character.x - (previous.x + previous.w);
            if (character.y - previous.y).abs() > previous.h * 0.5 {
                text.push('\n');
            } else if !text.ends_with(' ')
                && !character.text.chars().all(char::is_whitespace)
                && !previous.text.chars().all(char::is_whitespace)
                && (character.word != previous.word || gap > character.h * 0.2)
            {
                text.push(' ');
            }
        }
        text.push_str(&character.text);
        match rects.last_mut() {
            Some(rect)
                if (character.y - rect.1).abs() <= character.h * 0.5
                    && character.x <= rect.0 + rect.2 + character.h * 0.8 =>
            {
                let right = (rect.0 + rect.2).max(character.x + character.w);
                let bottom = (rect.1 + rect.3).max(character.y + character.h);
                rect.0 = rect.0.min(character.x);
                rect.1 = rect.1.min(character.y);
                rect.2 = right - rect.0;
                rect.3 = bottom - rect.1;
            }
            _ => rects.push((character.x, character.y, character.w, character.h)),
        }
        previous = Some(character);
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (text, rects)
}

/// Select every character whose centre falls inside a rectangle, preserving
/// reading order. Used by rectangle box selection.
pub fn boxed(
    chars: &[CharRef],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> (String, Vec<(f32, f32, f32, f32)>) {
    let left = x0.min(x1);
    let right = x0.max(x1);
    let top = y0.min(y1);
    let bottom = y0.max(y1);
    let mut text = String::new();
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut previous: Option<&CharRef> = None;
    for character in chars {
        let center_x = character.x + character.w / 2.0;
        let center_y = character.y + character.h / 2.0;
        if center_x < left || center_x > right || center_y < top || center_y > bottom {
            continue;
        }
        if let Some(previous) = previous {
            let gap = character.x - (previous.x + previous.w);
            if (character.y - previous.y).abs() > previous.h * 0.5 {
                text.push('\n');
            } else if !text.ends_with(' ')
                && !character.text.chars().all(char::is_whitespace)
                && !previous.text.chars().all(char::is_whitespace)
                && (character.word != previous.word || gap > character.h * 0.2)
            {
                text.push(' ');
            }
        }
        text.push_str(&character.text);
        match rects.last_mut() {
            Some(rect)
                if (character.y - rect.1).abs() <= character.h * 0.5
                    && character.x <= rect.0 + rect.2 + character.h * 0.8 =>
            {
                let right = (rect.0 + rect.2).max(character.x + character.w);
                let bottom = (rect.1 + rect.3).max(character.y + character.h);
                rect.0 = rect.0.min(character.x);
                rect.1 = rect.1.min(character.y);
                rect.2 = right - rect.0;
                rect.3 = bottom - rect.1;
            }
            _ => rects.push((character.x, character.y, character.w, character.h)),
        }
        previous = Some(character);
    }
    (text.split_whitespace().collect::<Vec<_>>().join(" "), rects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::TextChar;

    fn word(text: &str, x: f32, y: f32, w: f32) -> TextWord {
        let mut word = TextWord::from_box(text.to_string(), x, y, w, 10.0);
        word.chars = text
            .chars()
            .enumerate()
            .map(|(index, character)| TextChar {
                text: character.to_string(),
                x: x + index as f32 * w / text.chars().count() as f32,
                y,
                w: w / text.chars().count() as f32,
                h: 10.0,
            })
            .collect();
        word
    }

    #[test]
    fn nearest_finds_the_char_under_the_pointer() {
        let words = vec![word("abc", 0.0, 0.0, 30.0)];
        let chars = flatten(&words);
        assert_eq!(nearest(&chars, 16.0, 5.0), Some(1));
        assert_eq!(nearest(&chars, 29.0, 2.0), Some(2));
    }

    #[test]
    fn box_selection_keeps_only_inside_chars() {
        let words = vec![word("ab", 0.0, 0.0, 20.0), word("cd", 0.0, 20.0, 20.0)];
        let chars = flatten(&words);
        let (text, _) = boxed(&chars, -1.0, -1.0, 21.0, 11.0);
        assert_eq!(text, "ab");
    }

    #[test]
    fn selection_joins_words_and_wraps_lines() {
        let words = vec![word("ab", 0.0, 0.0, 20.0), word("cd", 30.0, 0.0, 20.0)];
        let chars = flatten(&words);
        let (text, rects) = range(&chars, 0, 3);
        assert_eq!(text, "ab cd");
        assert!(!rects.is_empty());
    }
}
