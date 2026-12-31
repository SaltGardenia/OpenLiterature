//! Rasterized LaTeX math for the rich-text view.
//!
//! The renderer is pure Rust (`latex-rust` + STIX metrics), so inline and
//! display formulas can be shown without a browser or JavaScript runtime. PNGs
//! are cached in the machine-local config directory and keyed by the formula,
//! display mode and glyph color.

use std::fs;
use std::path::{Path, PathBuf};

use latex_rust::{Color, Dim, MathFont, PngBackground, PngOptions, latex_to_png};

use crate::config;

#[derive(Clone, Debug)]
pub struct MathImage {
    pub path: PathBuf,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub dpi: f32,
}

impl MathImage {
    /// Height in CSS points (72 per inch) before any UI scaling.
    pub fn point_height(&self) -> f32 {
        self.pixel_height as f32 * 72.0 / self.dpi
    }

    /// Width in CSS points (72 per inch) before any UI scaling.
    pub fn point_width(&self) -> f32 {
        self.pixel_width as f32 * 72.0 / self.dpi
    }
}

/// Remove layout-only commands that the math renderer should not see.
pub fn sanitize_math(latex: &str) -> String {
    let mut text = latex.to_string();
    for command in ["\\label", "\\nonumber", "\\notag", "\\hspace", "\\vspace"] {
        text = remove_command_with_group(&text, command);
    }
    text
}

fn remove_command_with_group(text: &str, command: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(position) = text[cursor..].find(command) {
        let start = cursor + position;
        out.push_str(&text[cursor..start]);
        let after = start + command.len();
        let rest = &text[after..];
        let trimmed = rest.trim_start();
        if let Some(group) = trimmed.strip_prefix('{') {
            if let Some(close) = matching_brace(group) {
                cursor = after + (rest.len() - trimmed.len()) + close + 2;
                continue;
            }
        }
        cursor = after;
    }
    out.push_str(&text[cursor..]);
    out
}

fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (index, character) in text.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// Render one formula to a cached PNG. `color` is the theme's text color.
pub fn render_math(latex: &str, display: bool, color: u32) -> Option<MathImage> {
    let latex = sanitize_math(latex);
    let latex = latex.trim();
    if latex.is_empty() {
        return None;
    }
    let font_size_pt = if display { 14 } else { 12 };
    let dpi: i64 = 192;
    let key = format!(
        "{}{}-{:06x}",
        if display { "d:" } else { "i:" },
        latex,
        color & 0xffffff
    );
    let dir = config::app_config_dir().join("paper_math");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(format!("{:016x}.png", fnv(&key)));
    if path.is_file() {
        let dims = image::image_dimensions(&path).ok()?;
        return Some(MathImage {
            path,
            pixel_width: dims.0,
            pixel_height: dims.1,
            dpi: dpi as f32,
        });
    }

    let font = MathFont::stix_two_math().ok()?;
    let mut options = PngOptions::new();
    options.font_size_pt = Dim::from_i64(font_size_pt);
    options.dpi = Dim::from_i64(dpi);
    options.display = display;
    options.background = PngBackground::Transparent;
    options.color = Color::rgb(
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    );
    let png = latex_to_png(&latex, &font, &options).ok()?;
    let temporary = path.with_extension("png.tmp");
    fs::write(&temporary, &png).ok()?;
    fs::rename(&temporary, &path).ok()?;
    let dims = image::image_dimensions(&path).ok()?;
    Some(MathImage {
        path,
        pixel_width: dims.0,
        pixel_height: dims.1,
        dpi: dpi as f32,
    })
}

fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Whether a rendered file still exists (the cache may be cleared externally).
pub fn image_available(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_formula_to_png() {
        let image = render_math(
            r"R(N,s) = 1 - \exp\left(-a N^{\alpha} s^{\beta}\right)",
            true,
            0x1f2328,
        )
        .expect("math render");
        assert!(image.pixel_width > 10);
        assert!(image.pixel_height > 10);
        assert!(image.path.is_file());
        assert!(image.point_height() > 5.0);
    }

    #[test]
    fn sanitize_removes_labels_and_numbering() {
        let cleaned = sanitize_math(r"a=b \label{eq:x}\nonumber");
        assert!(!cleaned.contains("label"));
        assert!(!cleaned.contains("nonumber"));
        assert!(cleaned.contains("a=b"));
    }

    #[test]
    fn unsupported_formula_fails_without_panicking() {
        assert!(render_math(r"\thiscommanddoesnotexist", false, 0).is_none());
    }
}
