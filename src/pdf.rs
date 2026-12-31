//! CPU rendering of PDF pages plus the text layer and annotation store used by
//! the reading pane.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context as InterpretContext, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, SoftMask, TransformExt,
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    interpret_page,
    kurbo::{BezPath, Point, Rect},
};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, render, vello_cpu::color::palette::css::WHITE,
};
use serde::{Deserialize, Serialize};

/// One character discovered in the PDF text layer or by OCR. Coordinates are
/// normalized to the page (`0..1`), with the origin at the top-left.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextChar {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A word discovered in the PDF text layer or by OCR. Coordinates are
/// normalized to the page (`0..1`), with the origin at the top-left.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Glyph-level boxes. Empty for legacy callers that only know a word box;
    /// [`TextWord::ensure_chars`] fills those with evenly divided boxes.
    #[serde(default)]
    pub chars: Vec<TextChar>,
}

impl TextWord {
    /// Build a word that only has a word-level box, such as an OCR result.
    pub fn from_box(text: String, x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut word = Self {
            text,
            x,
            y,
            w,
            h,
            chars: Vec::new(),
        };
        word.ensure_chars();
        word
    }

    /// Fill in approximate character boxes when only a word box is available.
    pub fn ensure_chars(&mut self) {
        if !self.chars.is_empty() {
            return;
        }
        let count = self.text.chars().count();
        if count == 0 {
            return;
        }
        let width = self.w / count as f32;
        self.chars = self
            .text
            .chars()
            .enumerate()
            .map(|(index, character)| TextChar {
                text: character.to_string(),
                x: self.x + width * index as f32,
                y: self.y,
                w: width,
                h: self.h,
            })
            .collect();
    }
}

pub struct RenderedPage {
    pub png_path: PathBuf,
    pub page_count: usize,
    pub width: u32,
    pub height: u32,
    /// Rendered pixels per PDF point. `width / scale` is the page width in
    /// CSS pixels at 100% zoom.
    pub scale: f32,
}

/// Render one page of a PDF to a PNG file inside `output_dir`.
pub fn render_page(pdf_path: &Path, page_index: usize, output_dir: &Path) -> Result<RenderedPage> {
    render_page_at(pdf_path, page_index, output_dir, 2.5)
}

/// Render one page at an explicit pixel density (pixels per PDF point).
pub fn render_page_at(
    pdf_path: &Path,
    page_index: usize,
    output_dir: &Path,
    scale: f32,
) -> Result<RenderedPage> {
    let data = fs::read(pdf_path).with_context(|| format!("reading {}", pdf_path.display()))?;
    let pdf = Pdf::new(data).map_err(|error| anyhow!("could not parse PDF: {error}"))?;
    let pages = pdf.pages();
    let page_count = pages.len();
    if page_count == 0 {
        bail!("the PDF has no pages");
    }
    let page_index = page_index.min(page_count - 1);
    let Some(page) = pages.iter().nth(page_index) else {
        bail!("page {} does not exist", page_index + 1);
    };

    let scale = scale.clamp(0.75, 6.0);
    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let pixmap = render(
        page,
        &cache,
        &interpreter,
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let width = u32::from(pixmap.width());
    let height = u32::from(pixmap.height());
    let png = pixmap
        .into_png()
        .map_err(|error| anyhow!("encoding PDF page: {error}"))?;
    fs::create_dir_all(output_dir).with_context(|| format!("creating {}", output_dir.display()))?;
    let png_path = output_dir.join(format!("page-{}-s{scale:.2}.png", page_index + 1));
    fs::write(&png_path, png).with_context(|| format!("writing {}", png_path.display()))?;

    Ok(RenderedPage {
        png_path,
        page_count,
        width,
        height,
        scale,
    })
}

/// Remove stale renders of one page, keeping the newest scale.
pub fn prune_page_renders(output_dir: &Path, page_index: usize, keep: &Path) {
    let prefix = format!("page-{}-", page_index + 1);
    let legacy = format!("page-{}.png", page_index + 1);
    let Ok(entries) = fs::read_dir(output_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with(&prefix) || name == legacy) && entry.path() != keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Page dimensions in PDF points, in reading orientation.
pub fn page_sizes(pdf_path: &Path) -> Result<Vec<(f32, f32)>> {
    let data = fs::read(pdf_path).with_context(|| format!("reading {}", pdf_path.display()))?;
    let pdf = Pdf::new(data).map_err(|error| anyhow!("could not parse PDF: {error}"))?;
    Ok(pdf
        .pages()
        .iter()
        .map(|page| page.render_dimensions())
        .collect())
}

/// Return the paper title stored in the PDF (document info or, as a fallback,
/// the largest text line on the first page).
pub fn document_title(pdf_path: &Path) -> Option<String> {
    // The largest line on the first page is usually the real title; many
    // publisher PDFs put author names or filenames in the document info dict.
    if let Ok(words) = extract_text(pdf_path, 0)
        && let Some(title) = guess_title_from_words(&words)
    {
        return Some(title);
    }
    let data = fs::read(pdf_path).ok()?;
    let pdf = Pdf::new(data).ok()?;
    let raw_title = pdf.metadata().title.as_deref()?;
    let title = clean_title(&decode_pdf_text(raw_title));
    plausible_title(&title).then_some(title)
}

fn decode_pdf_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = rest
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes)
            .trim_matches(char::from(0))
            .to_string()
    }
}

fn clean_title(title: &str) -> String {
    let mut title = title.trim().trim_matches(char::from(0)).trim().to_string();
    for prefix in ["Microsoft Word - ", "Microsoft Word -"] {
        if let Some(rest) = title.strip_prefix(prefix) {
            title = rest.trim().to_string();
        }
    }
    for suffix in [".docx", ".doc", ".pdf"] {
        if title.to_ascii_lowercase().ends_with(suffix) {
            title.truncate(title.len() - suffix.len());
        }
    }
    title.trim().to_string()
}

fn plausible_title(title: &str) -> bool {
    let trimmed = title.trim();
    if trimmed.len() < 4 || trimmed.len() > 300 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "untitled"
        || lower == "title"
        || lower.contains("microsoft word")
        || lower.contains("untitled document")
    {
        return false;
    }
    trimmed.chars().any(|character| character.is_alphanumeric())
}

fn guess_title_from_words(words: &[TextWord]) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    let mut lines: Vec<(f32, f32, Vec<&TextWord>)> = Vec::new();
    for word in words {
        if word.y < 0.02 || word.y > 0.58 || word.x < 0.08 || word.x > 0.92 {
            continue;
        }
        if let Some((_, _, line)) = lines
            .iter_mut()
            .find(|(y, _, _)| (word.y - *y).abs() <= word.h * 0.6)
        {
            line.push(word);
        } else {
            lines.push((word.y, word.h, vec![word]));
        }
    }
    let mut candidates = lines
        .into_iter()
        .filter_map(|(y, _, mut line)| {
            line.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            line.retain(|word| word.text.chars().any(char::is_alphabetic));
            if line.is_empty() {
                return None;
            }
            let mut sizes = line.iter().map(|word| word.h).collect::<Vec<_>>();
            sizes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let size = sizes[sizes.len() / 2];
            let text = linear_words(&line);
            let lower = text.to_ascii_lowercase();
            let letters = text.chars().filter(|c| c.is_alphabetic()).count();
            if !plausible_title(&text)
                || letters < 8
                || (line.len() < 2 && letters < 12)
                || lower.contains("arxiv")
                || lower.contains("preprint")
                || lower.contains("doi:")
                || lower.contains("copyright")
                || lower.contains("abstract")
                || lower.contains("openai")
                || lower.contains("conference")
                || lower.contains("proceedings")
                || lower.starts_with("introduction")
            {
                return None;
            }
            Some((y, size, text))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    let (_, _, text) = candidates.first()?;
    Some(text.clone())
}

fn linear_words(words: &[&TextWord]) -> String {
    let mut text = String::new();
    let mut previous: Option<&TextWord> = None;
    for word in words {
        if let Some(last) = previous {
            let left = last.text.chars().last().unwrap_or(' ');
            let right = word.text.chars().next().unwrap_or(' ');
            if space_between(left, right) {
                text.push(' ');
            }
        }
        text.push_str(&word.text);
        previous = Some(word);
    }
    text.trim().to_string()
}

/// Render the first page as a stable preview image used by imported notes.
pub fn render_cover(pdf_path: &Path, output_dir: &Path) -> Result<(PathBuf, usize)> {
    let rendered = render_page(pdf_path, 0, output_dir)?;
    let cover = output_dir.join("first-page.png");
    fs::copy(&rendered.png_path, &cover).with_context(|| format!("writing {}", cover.display()))?;
    let _ = fs::remove_file(&rendered.png_path);
    Ok((cover, rendered.page_count))
}

struct GlyphBox {
    text: String,
    x: f32,
    y: f32,
    size: f32,
    advance: f32,
    /// Position in the page content stream, used to recover reading order.
    order: usize,
}

/// Split a glyph into one box per Unicode character. Ligatures and other
/// multi-character glyphs share the glyph advance evenly.
fn glyph_chars(glyph: &GlyphBox) -> Vec<TextChar> {
    let count = glyph.text.chars().count();
    if count == 0 {
        return Vec::new();
    }
    let advance = if glyph.advance.is_finite() && glyph.advance > 0.0 {
        glyph.advance
    } else {
        estimate_advance(&glyph.text, glyph.size)
    };
    let width = advance / count as f32;
    let top = glyph.y - glyph.size * 0.8;
    glyph
        .text
        .chars()
        .enumerate()
        .map(|(index, character)| TextChar {
            text: character.to_string(),
            x: glyph.x + width * index as f32,
            y: top,
            w: width,
            h: glyph.size * 1.15,
        })
        .collect()
}

struct TextDevice {
    glyphs: Vec<GlyphBox>,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(&mut self, glyph_run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in glyph_run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let text = match unicode {
                BfString::Char(character) => character.to_string(),
                BfString::String(text) => text,
            };
            if text.is_empty() {
                continue;
            }
            let transform = props.transform * glyph.transform();
            let origin = transform * Point::new(0.0, 0.0);
            let [_, _, c, d, _, _] = transform.as_coeffs();
            // Glyph transforms map font units (1000 per em) to PDF points, so
            // the linear scale has to be multiplied by UNITS_PER_EM.
            let size = (c * c + d * d).sqrt() as f32 * 1000.0;
            if !size.is_finite() || size < 1.0 {
                continue;
            }
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline
                    .advance_width()
                    .map(|units| units / 1000.0 * size)
                    .unwrap_or_else(|| estimate_advance(&text, size)),
                Glyph::Type3(_) => estimate_advance(&text, size),
            };
            let order = self.glyphs.len();
            self.glyphs.push(GlyphBox {
                text,
                x: origin.x as f32,
                y: origin.y as f32,
                size,
                advance,
                order,
            });
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}
}

fn estimate_advance(text: &str, size: f32) -> f32 {
    if text.chars().all(char::is_whitespace) {
        return size * 0.3;
    }
    let mut advance = 0.0;
    for character in text.chars() {
        advance += if character.is_ascii() && !character.is_ascii_whitespace() {
            size * 0.52
        } else {
            size
        };
    }
    advance.max(size * 0.25)
}

/// Number of pages in a PDF.
pub fn page_count(pdf_path: &Path) -> Result<usize> {
    let data = fs::read(pdf_path).with_context(|| format!("reading {}", pdf_path.display()))?;
    let pdf = Pdf::new(data).map_err(|error| anyhow!("could not parse PDF: {error}"))?;
    Ok(pdf.pages().len())
}

/// Group normalized word boxes into reading-order lines with their height.
pub fn page_lines(words: &[TextWord]) -> Vec<(String, f32)> {
    let mut sorted: Vec<&TextWord> = words
        .iter()
        .filter(|word| word.x + word.w < 0.985 && !(word.x < 0.06 && word.w < 0.12))
        .collect();
    sorted.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lines: Vec<(f32, f32, String)> = Vec::new();
    for word in sorted {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(last) = lines.last_mut() {
            let tolerance = (last.1.max(word.h) * 0.55).max(0.004);
            if (word.y - last.0).abs() <= tolerance {
                let separator = if last.2.chars().last().is_some_and(char::is_whitespace)
                    || text.chars().next().is_some_and(|character| {
                        matches!(character, ',' | '.' | ';' | ':' | ')' | ']' | '}' | '%')
                    }) {
                    ""
                } else {
                    " "
                };
                last.2.push_str(separator);
                last.2.push_str(text);
                last.1 = last.1.max(word.h);
                continue;
            }
        }
        lines.push((word.y, word.h, text.to_string()));
    }
    lines
        .into_iter()
        .map(|(_, height, text)| {
            (
                text.split_whitespace().collect::<Vec<_>>().join(" "),
                height,
            )
        })
        .filter(|(line, _)| !line.is_empty())
        .collect()
}

/// Group normalized word boxes into reading-order lines.
pub fn words_to_lines(words: &[TextWord]) -> Vec<String> {
    page_lines(words)
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

/// Extract one page as a text string with line breaks.
pub fn page_text(pdf_path: &Path, page_index: usize) -> Result<String> {
    let words = extract_text(pdf_path, page_index)?;
    Ok(words_to_lines(&words).join("\n"))
}

/// Whether the first page carries a real text layer. Scanned PDFs return
/// almost no glyphs.
pub fn has_text_layer(pdf_path: &Path) -> bool {
    extract_text(pdf_path, 0)
        .map(|words| {
            words
                .iter()
                .map(|word| word.text.chars().count())
                .sum::<usize>()
                > 32
        })
        .unwrap_or(false)
}

/// Find the words that make up a quote on one page. The match ignores
/// whitespace differences and returns an empty list when the quote is absent.
pub fn find_quote(pdf_path: &Path, page_index: usize, quote: &str) -> Result<Vec<TextWord>> {
    let words = extract_text(pdf_path, page_index)?;
    let needle: String = quote
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let mut haystack = String::new();
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(words.len());
    for word in &words {
        let normalized: String = word
            .text
            .chars()
            .filter(|character| !character.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        let start = haystack.len();
        haystack.push_str(&normalized);
        spans.push((start, haystack.len()));
    }
    let Some(position) = haystack.find(&needle) else {
        return Ok(Vec::new());
    };
    let end = position + needle.len();
    Ok(words
        .into_iter()
        .zip(spans)
        .filter(|(_, (start, stop))| *stop > position && *start < end)
        .map(|(word, _)| word)
        .collect())
}

/// All occurrences of a quote on one page, each as the words it covers.
pub fn find_quotes(pdf_path: &Path, page_index: usize, quote: &str) -> Result<Vec<Vec<TextWord>>> {
    let words = extract_text(pdf_path, page_index)?;
    let needle: String = quote
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let mut haystack = String::new();
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(words.len());
    for word in &words {
        let normalized: String = word
            .text
            .chars()
            .filter(|character| !character.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        let start = haystack.len();
        haystack.push_str(&normalized);
        spans.push((start, haystack.len()));
    }
    let mut results = Vec::new();
    let mut from = 0;
    while let Some(offset) = haystack[from..].find(&needle) {
        let position = from + offset;
        let end = position + needle.len();
        results.push(
            words
                .iter()
                .cloned()
                .zip(spans.iter())
                .filter(|(_, (start, stop))| *stop > position && *start < end)
                .map(|(word, _)| word)
                .collect(),
        );
        from = end.max(position + 1);
        if from >= haystack.len() {
            break;
        }
    }
    Ok(results)
}

/// Bounding box (normalized) that covers a set of words on one page.
pub fn words_bounds(words: &[TextWord]) -> Option<(f32, f32, f32, f32)> {
    let first = words.first()?;
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x + first.w;
    let mut max_y = first.y + first.h;
    for word in words.iter().skip(1) {
        min_x = min_x.min(word.x);
        min_y = min_y.min(word.y);
        max_x = max_x.max(word.x + word.w);
        max_y = max_y.max(word.y + word.h);
    }
    Some((
        min_x.clamp(0.0, 1.0),
        min_y.clamp(0.0, 1.0),
        (max_x - min_x).clamp(0.0, 1.0),
        (max_y - min_y).clamp(0.0, 1.0),
    ))
}

/// Extract a page range as Markdown-ish text. Headings are guessed from the
/// line's font height relative to the page median.
pub fn page_markdown(pdf_path: &Path, page_index: usize) -> Result<String> {
    let words = extract_text(pdf_path, page_index)?;
    if words.is_empty() {
        return Ok(String::new());
    }
    let mut heights: Vec<f32> = words.iter().map(|word| word.h).collect();
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = heights
        .get(heights.len() / 2)
        .copied()
        .unwrap_or(0.01)
        .max(0.001);
    let mut sorted: Vec<&TextWord> = words
        .iter()
        .filter(|word| word.x + word.w < 0.985 && !(word.x < 0.06 && word.w < 0.12))
        .collect();
    sorted.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lines: Vec<(f32, f32, String)> = Vec::new();
    for word in &sorted {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        let height = word.h;
        if let Some(last) = lines.last_mut() {
            let tolerance = (height * 0.55).max(0.004);
            if (word.y - last.0).abs() <= tolerance {
                last.2.push(' ');
                last.2.push_str(text);
                last.1 = last.1.max(height);
                continue;
            }
        }
        lines.push((word.y, height, text.to_string()));
    }
    let mut output = String::new();
    for (_, height, mut line) in lines {
        line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        let heading = height > median * 1.55
            && line.chars().count() < 100
            && line.chars().any(|character| character.is_alphabetic())
            && !line.chars().all(|character| character.is_ascii_digit());
        if heading {
            output.push_str("## ");
        }
        output.push_str(&line);
        output.push_str("\n\n");
    }
    Ok(output)
}

/// Whether a visual gap between two glyphs should become a space in extracted
/// text. Punctuation stays attached to the word it follows/opens.
pub fn space_between(previous: char, next: char) -> bool {
    if previous.is_whitespace() || next.is_whitespace() {
        return false;
    }
    if matches!(
        next,
        ',' | '.' | ';' | ':' | ')' | ']' | '}' | '?' | '!' | '%' | '’' | '\'' | '-'
    ) {
        return false;
    }
    if matches!(previous, '(' | '[' | '{' | '/' | '—' | '–' | '-') {
        return false;
    }
    let cjk = |character: char| {
        matches!(
            character as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
        )
    };
    if cjk(previous) && cjk(next) {
        return false;
    }
    true
}

/// Extract the PDF text layer of one page as normalized word boxes.
pub fn extract_text(pdf_path: &Path, page_index: usize) -> Result<Vec<TextWord>> {
    let data = fs::read(pdf_path).with_context(|| format!("reading {}", pdf_path.display()))?;
    let pdf = Pdf::new(data).map_err(|error| anyhow!("could not parse PDF: {error}"))?;
    let pages = pdf.pages();
    let page_count = pages.len();
    if page_count == 0 {
        bail!("the PDF has no pages");
    }
    let page_index = page_index.min(page_count - 1);
    let Some(page) = pages.iter().nth(page_index) else {
        bail!("page {} does not exist", page_index + 1);
    };

    let (width, height) = page.render_dimensions();
    let width = width.max(1.0);
    let height = height.max(1.0);
    let transform = page.initial_transform(true).to_kurbo();
    let cache = InterpreterCache::new();
    let mut context = InterpretContext::new(
        transform,
        Rect::new(0.0, 0.0, width as f64, height as f64),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut device = TextDevice { glyphs: Vec::new() };
    interpret_page(&page, &mut context, &mut device);

    let mut glyphs = device.glyphs;
    glyphs.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });

    // Words are assembled from geometrically sorted glyphs, but returned in
    // content-stream order. The latter is the reading order for the common
    // single- and two-column PDF generators, and lets a drag inside one column
    // stop at that column instead of sweeping across the whole page width.
    let mut words: Vec<(usize, TextWord)> = Vec::new();
    for glyph in glyphs {
        let mut merged = false;
        if let Some((order, word)) = words.last_mut() {
            let baseline = word.y + word.h * 0.8;
            let size = (word.h / 1.15).max(glyph.size * 0.5);
            let same_line = (glyph.y - baseline).abs() <= size * 0.45;
            let gap = glyph.x - (word.x + word.w);
            if same_line && gap >= -size * 0.35 && gap <= size * 0.55 {
                let last = word.text.chars().last().unwrap_or(' ');
                let next = glyph.text.chars().next().unwrap_or(' ');
                if glyph.text.chars().all(char::is_whitespace) {
                    if !word.text.ends_with(' ') {
                        word.text.push(' ');
                        word.chars.extend(glyph_chars(&glyph));
                    }
                } else {
                    let needs_space =
                        gap > size * 0.17 && !word.text.ends_with(' ') && space_between(last, next);
                    if needs_space {
                        word.text.push(' ');
                    }
                    word.text.push_str(&glyph.text);
                    word.chars.extend(glyph_chars(&glyph));
                }
                word.w = (glyph.x + glyph.advance - word.x).max(0.0);
                word.h = word.h.max(glyph.size * 1.15);
                *order = (*order).min(glyph.order);
                merged = true;
            }
        }
        if !merged {
            if glyph.text.chars().all(char::is_whitespace) {
                continue;
            }
            let chars = glyph_chars(&glyph);
            words.push((
                glyph.order,
                TextWord {
                    text: glyph.text,
                    x: glyph.x,
                    y: glyph.y - glyph.size * 0.8,
                    w: glyph.advance,
                    h: glyph.size * 1.15,
                    chars,
                },
            ));
        }
    }
    words.sort_by_key(|(order, _)| *order);

    Ok(words
        .into_iter()
        .filter_map(|(_, word)| {
            if word.text.trim().is_empty() {
                return None;
            }
            let x = (word.x / width).clamp(0.0, 1.0);
            let y = (word.y / height).clamp(0.0, 1.0);
            let w = (word.w / width).clamp(0.0, 1.0);
            let h = (word.h / height).clamp(0.0, 1.0);
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let chars = word
                .chars
                .into_iter()
                .filter_map(|character| {
                    let left = (character.x / width).clamp(0.0, 1.0);
                    let top = (character.y / height).clamp(0.0, 1.0);
                    let right = ((character.x + character.w) / width).clamp(0.0, 1.0);
                    let bottom = ((character.y + character.h) / height).clamp(0.0, 1.0);
                    let cw = right - left;
                    let ch = bottom - top;
                    (cw > 0.0 && ch > 0.0).then_some(TextChar {
                        text: character.text,
                        x: left,
                        y: top,
                        w: cw,
                        h: ch,
                    })
                })
                .collect::<Vec<_>>();
            let mut normalized = TextWord {
                text: word.text,
                x,
                y,
                w,
                h,
                chars,
            };
            normalized.ensure_chars();
            Some(normalized)
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Highlight,
    Underline,
    Wavy,
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationStyle {
    Thin,
    Medium,
    Thick,
}

impl AnnotationStyle {
    pub fn cycle(self) -> Self {
        match self {
            Self::Thin => Self::Medium,
            Self::Medium => Self::Thick,
            Self::Thick => Self::Thin,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Thin => "细",
            Self::Medium => "中",
            Self::Thick => "粗",
        }
    }
}

/// One normalized rectangle of a text annotation. A selection can span several
/// lines, so an annotation keeps one rectangle per visual line.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct AnnotationRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A persisted PDF annotation. `x`, `y`, `w` and `h` are normalized to the
/// page and `color` is `0xRRGGBB`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub page: usize,
    pub kind: AnnotationKind,
    pub style: AnnotationStyle,
    pub color: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Per-line rectangles. Older annotations only have the bounding box.
    #[serde(default)]
    pub rects: Vec<AnnotationRect>,
    /// Text covered by the annotation, when the tool could resolve it.
    #[serde(default)]
    pub text: String,
    /// Free-form note attached to the annotation.
    #[serde(default)]
    pub comment: String,
    /// Creation timestamp (ISO-8601 or RFC 3339), when known.
    #[serde(default)]
    pub created: String,
}

/// The line rectangles of an annotation, falling back to the bounding box of
/// annotations written before per-line rectangles existed.
pub fn annotation_rects(annotation: &Annotation) -> Vec<AnnotationRect> {
    if annotation.rects.is_empty() {
        vec![AnnotationRect {
            x: annotation.x,
            y: annotation.y,
            w: annotation.w,
            h: annotation.h,
        }]
    } else {
        annotation.rects.clone()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct AnnotationFile {
    version: u32,
    #[serde(default)]
    annotations: Vec<Annotation>,
}

const ANNOTATION_FILE: &str = ".annotations.json";

/// Load the hidden annotation file that lives next to the PDF inside the item
/// folder. A missing or malformed file yields an empty list.
pub fn load_annotations(folder: &Path) -> Vec<Annotation> {
    let path = folder.join(ANNOTATION_FILE);
    let Ok(data) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<AnnotationFile>(&data)
        .map(|file| file.annotations)
        .unwrap_or_default()
}

pub fn save_annotations(folder: &Path, annotations: &[Annotation]) -> Result<()> {
    let path = folder.join(ANNOTATION_FILE);
    let file = AnnotationFile {
        version: 1,
        annotations: annotations.to_vec(),
    };
    let data = serde_json::to_string_pretty(&file)?;
    fs::write(&path, data).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_box_splits_into_character_boxes() {
        let word = TextWord::from_box("Hi".to_string(), 0.1, 0.2, 0.04, 0.05);
        assert_eq!(word.chars.len(), 2);
        assert!((word.chars[0].x - 0.1).abs() < 1e-6);
        assert!((word.chars[1].x - 0.12).abs() < 1e-6);
        assert!((word.chars[1].w - 0.02).abs() < 1e-6);
        assert!((word.chars[0].h - 0.05).abs() < 1e-6);
    }

    #[test]
    fn note_annotations_round_trip_with_their_comment() {
        let folder = tempfile::tempdir().unwrap();
        let note = Annotation {
            id: 7,
            page: 2,
            kind: AnnotationKind::Note,
            style: AnnotationStyle::Medium,
            color: 0xffd400,
            x: 0.4,
            y: 0.5,
            w: 0.02,
            h: 0.02,
            rects: vec![AnnotationRect {
                x: 0.4,
                y: 0.5,
                w: 0.02,
                h: 0.02,
            }],
            text: String::new(),
            comment: "remember this".to_string(),
            created: String::new(),
        };
        save_annotations(folder.path(), std::slice::from_ref(&note)).unwrap();
        let loaded = load_annotations(folder.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].kind, AnnotationKind::Note);
        assert_eq!(loaded[0].comment, "remember this");
    }

    #[test]
    fn old_annotations_fall_back_to_their_bounding_box() {
        let annotation = Annotation {
            id: 1,
            page: 0,
            kind: AnnotationKind::Highlight,
            style: AnnotationStyle::Medium,
            color: 0xffd400,
            x: 0.1,
            y: 0.2,
            w: 0.3,
            h: 0.04,
            rects: Vec::new(),
            text: String::new(),
            comment: String::new(),
            created: String::new(),
        };
        let rects = annotation_rects(&annotation);
        assert_eq!(rects.len(), 1);
        assert!((rects[0].x - 0.1).abs() < 1e-6);
        assert!((rects[0].w - 0.3).abs() < 1e-6);
    }
}
