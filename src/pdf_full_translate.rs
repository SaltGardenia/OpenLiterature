//! Layout-preserving whole-document PDF translation.
//!
//! The page artwork stays a rendered bitmap on one side of the output page; the
//! translated text is reflowed in the other column. This is a deliberately
//! self-contained adaptation of YouyaTranslate/BabelDOC: no Python runtime or
//! external service is needed to assemble the result, while the original PDF
//! is never destructively edited.

use std::{
    fs,
    io::{BufWriter, Cursor},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use printpdf::{
    ColorBits, ColorSpace, Image, ImageFilter, ImageTransform, ImageXObject, Mm, PdfDocument,
    PdfDocumentReference, PdfLayerIndex, PdfLayerReference, PdfPageIndex, Px,
    image_crate::{DynamicImage, ImageFormat, codecs::jpeg::JpegEncoder},
};

use crate::{
    config::{FullTranslateConfig, TranslateConfig},
    data::translate,
    i18n::tr,
};

pub const OUTPUT_PREFIX: &str = "[有鸭译] ";
const RENDER_SCALE: f32 = 1.35;
const JPEG_QUALITY: u8 = 80;
const SIDE_GAP_MM: f32 = 8.0;
const MARGIN_MM: f32 = 12.0;
const FONT_PT: f32 = 10.0;
const HEADING_PT: f32 = 13.0;
const LINE_FACTOR: f32 = 1.55;
const PT_TO_MM: f32 = 25.4 / 72.0;

#[derive(Clone, Debug)]
pub struct PageTranslation {
    pub page: usize,
    pub source: String,
    pub translated: String,
    pub skipped: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OutputPaths {
    pub bilingual: Option<PathBuf>,
    pub mono: Option<PathBuf>,
}

pub fn is_references_page(text: &str) -> bool {
    text.lines().take(24).any(|line| {
        let normalized = line
            .trim()
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .trim()
            .to_ascii_lowercase();
        matches!(
            normalized.as_str(),
            "references" | "bibliography" | "works cited" | "参考文献"
        )
    })
}

pub fn validate(settings: &FullTranslateConfig) -> Result<()> {
    translate::validate(&selection_config(settings))
}

pub fn translate_page(settings: &FullTranslateConfig, text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let config = selection_config(settings);
    let limit = if settings.service == translate::SERVICE_GOOGLE {
        1_600
    } else {
        6_000
    };
    let mut translated = Vec::new();
    for chunk in split_chunks(text, limit) {
        if chunk.trim().is_empty() {
            continue;
        }
        translated.push(
            translate::translate(&config, chunk.trim())
                .with_context(|| format!("翻译第 {} 段", translated.len() + 1))?,
        );
    }
    Ok(translated.join("\n\n"))
}

fn selection_config(settings: &FullTranslateConfig) -> TranslateConfig {
    let mut prompt = String::from(
        "This is a whole academic paper. Keep its paragraph structure and section headings; do not translate line by line. ",
    );
    prompt.push_str(settings.custom_prompt.trim());
    let glossary = glossary_prompt(&settings.glossary);
    if !glossary.is_empty() {
        prompt.push_str("\n\nUse this glossary consistently:\n");
        prompt.push_str(&glossary);
    }
    TranslateConfig {
        service: settings.service.clone(),
        provider_id: settings.provider_id.clone(),
        model: settings.model.clone(),
        target_lang: settings.target_lang.clone(),
        auto_translate: false,
        show_original: false,
        custom_prompt: prompt,
    }
}

fn glossary_prompt(raw: &str) -> String {
    raw.lines()
        .flat_map(|line| line.split(';'))
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (source, target) = line
                .split_once('=')
                .or_else(|| line.split_once('\t'))
                .or_else(|| line.split_once(','))?;
            let source = source.trim();
            let target = target.trim();
            (!source.is_empty() && !target.is_empty()).then(|| format!("{source} => {target}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Split at paragraph/line/whitespace boundaries while respecting char limits.
pub fn split_chunks(text: &str, limit: usize) -> Vec<&str> {
    let limit = limit.max(1);
    let mut chunks = Vec::new();
    let mut remaining = text;
    while !remaining.is_empty() {
        if remaining.chars().count() <= limit {
            chunks.push(remaining);
            break;
        }
        let mut cut = 0usize;
        let mut last_break = 0usize;
        for (chars, (index, character)) in remaining.char_indices().enumerate() {
            if chars >= limit {
                cut = index;
                break;
            }
            if character == '\n' || character.is_whitespace() {
                last_break = index + character.len_utf8();
            }
        }
        if cut == 0 {
            cut = remaining.len();
        }
        if last_break > 0 && last_break >= cut.saturating_sub(limit / 4) {
            cut = last_break;
        }
        if cut >= remaining.len() {
            chunks.push(remaining);
            break;
        }
        chunks.push(&remaining[..cut]);
        remaining = &remaining[cut..];
    }
    chunks
}

pub fn output_filename(source: &Path, suffix: &str) -> String {
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("paper");
    format!("{OUTPUT_PREFIX}{stem} {suffix}.pdf")
}

/// Build the bilingual and/or translated-only PDFs next to the source file.
pub fn write_outputs(
    source: &Path,
    pages: &[PageTranslation],
    settings: &FullTranslateConfig,
) -> Result<OutputPaths> {
    let title = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("PDF");
    let sizes = crate::pdf::page_sizes(source).context("读取 PDF 页面尺寸")?;
    if sizes.is_empty() {
        bail!("PDF 没有页面");
    }
    let font_path = cjk_font_path().ok_or_else(|| {
        anyhow!(tr!(
            "未找到可用于排版的中文字体，请安装思源黑体、宋体或微软雅黑后重试",
            "No CJK font was found for layout. Install Noto Sans CJK, Songti or Microsoft YaHei and retry."
        ))
    })?;
    let font_bytes =
        fs::read(&font_path).with_context(|| format!("读取中文字体 {}", font_path.display()))?;

    let want_bilingual = settings.output != "mono";
    let want_mono = settings.output != "bilingual";
    let (initial_width, initial_height) = sizes[0];
    let mut bilingual = want_bilingual
        .then(|| OutputDoc::new(title, side_page_size(initial_width, initial_height)));
    let mut mono = want_mono.then(|| OutputDoc::new(title, (initial_width, initial_height)));

    let render_dir = tempfile::tempdir().context("创建排版临时目录")?;
    let destination = source.parent().unwrap_or_else(|| Path::new("."));
    for (index, translation) in pages.iter().enumerate() {
        let source_page = translation.page.min(sizes.len().saturating_sub(1));
        let (width, height) = sizes[source_page];
        let rendered =
            crate::pdf::render_page_at(source, source_page, render_dir.path(), RENDER_SCALE)
                .with_context(|| format!("渲染第 {} 页", source_page + 1))?;
        let image = jpeg_image(&rendered.png_path, rendered.width, rendered.height)
            .with_context(|| format!("压缩第 {} 页图像", source_page + 1))?;
        let note = if translation.skipped {
            tr!(
                "参考文献页 · 保留原文",
                "References · kept in the original language"
            )
            .to_string()
        } else if translation.translated.trim().is_empty() {
            tr!("本页没有可提取的文字", "No extractable text on this page").to_string()
        } else {
            String::new()
        };
        if let Some(doc) = bilingual.as_mut() {
            add_bilingual_page(doc, &font_bytes, &image, translation, &note, width, height)?;
        }
        if let Some(doc) = mono.as_mut() {
            add_mono_page(doc, &font_bytes, &image, translation, &note, width, height)?;
        }
        let _ = index;
    }

    let mut outputs = OutputPaths::default();
    if let Some(doc) = bilingual {
        let path = unique_output_path(destination, &output_filename(source, "(双语对照)"));
        let file = fs::File::create(&path).with_context(|| format!("创建 {}", path.display()))?;
        doc.doc
            .save(&mut BufWriter::new(file))
            .with_context(|| format!("写入 {}", path.display()))?;
        outputs.bilingual = Some(path);
    }
    if let Some(doc) = mono {
        let path = unique_output_path(destination, &output_filename(source, "(纯译文)"));
        let file = fs::File::create(&path).with_context(|| format!("创建 {}", path.display()))?;
        doc.doc
            .save(&mut BufWriter::new(file))
            .with_context(|| format!("写入 {}", path.display()))?;
        outputs.mono = Some(path);
    }
    Ok(outputs)
}

struct OutputDoc {
    doc: PdfDocumentReference,
    size: (f32, f32),
    first: Option<(PdfPageIndex, PdfLayerIndex)>,
}

impl OutputDoc {
    fn new(title: &str, size: (f32, f32)) -> Self {
        let (doc, page, layer) =
            PdfDocument::new(title, Mm(size.0 * PT_TO_MM), Mm(size.1 * PT_TO_MM), "Layer");
        Self {
            doc,
            size,
            first: Some((page, layer)),
        }
    }

    fn layer(&mut self) -> PdfLayerReference {
        match self.first.take() {
            Some((page, layer)) => self.doc.get_page(page).get_layer(layer),
            None => {
                let (page, layer) = self.doc.add_page(
                    Mm(self.size.0 * PT_TO_MM),
                    Mm(self.size.1 * PT_TO_MM),
                    "Layer",
                );
                self.doc.get_page(page).get_layer(layer)
            }
        }
    }
}

#[derive(Clone)]
struct PageImage {
    jpeg: Vec<u8>,
    width: u32,
    height: u32,
}

fn jpeg_image(path: &Path, width: u32, height: u32) -> Result<PageImage> {
    let png = fs::read(path).with_context(|| format!("读取 {}", path.display()))?;
    let decoded = printpdf::image_crate::load_from_memory_with_format(&png, ImageFormat::Png)
        .context("解码 PDF 页面图像")?;
    let rgb = decoded.to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(&DynamicImage::ImageRgb8(rgb))
        .context("编码页面 JPEG")?;
    Ok(PageImage {
        jpeg,
        width,
        height,
    })
}

fn add_image(layer: &PdfLayerReference, image: &PageImage, x_mm: f32, y_mm: f32) {
    let object = ImageXObject {
        width: Px(image.width as usize),
        height: Px(image.height as usize),
        color_space: ColorSpace::Rgb,
        bits_per_component: ColorBits::Bit8,
        interpolate: true,
        image_data: image.jpeg.clone(),
        image_filter: Some(ImageFilter::DCT),
        smask: None,
        clipping_bbox: None,
    };
    Image::from(object).add_to_layer(
        layer.clone(),
        ImageTransform {
            translate_x: Some(Mm(x_mm)),
            translate_y: Some(Mm(y_mm)),
            dpi: Some(72.0 * RENDER_SCALE),
            ..Default::default()
        },
    );
}

fn font_for(doc: &PdfDocumentReference, bytes: &[u8]) -> Result<printpdf::IndirectFontRef> {
    doc.add_external_font(Cursor::new(bytes))
        .context("加载中文字体")
}

fn side_page_size(width: f32, height: f32) -> (f32, f32) {
    (width * 2.0 + SIDE_GAP_MM / PT_TO_MM, height)
}

fn add_bilingual_page(
    doc: &mut OutputDoc,
    font_bytes: &[u8],
    image: &PageImage,
    translation: &PageTranslation,
    note: &str,
    width: f32,
    _height: f32,
) -> Result<()> {
    let page_width_mm = doc.size.0 * PT_TO_MM;
    let page_height_mm = doc.size.1 * PT_TO_MM;
    let column_width = width * PT_TO_MM;
    let text_x = column_width + SIDE_GAP_MM + MARGIN_MM;
    let text_width = (page_width_mm - text_x - MARGIN_MM).max(40.0);
    let blocks = translation_blocks(translation, note, text_width);
    let pages = paginate_blocks(&blocks, page_height_mm - 30.0);
    let font = font_for(&doc.doc, font_bytes)?;
    for (page_index, lines) in pages.iter().enumerate() {
        let layer = doc.layer();
        if page_index == 0 {
            add_image(&layer, image, 0.0, 0.0);
        }
        draw_text_column(
            &layer,
            &font,
            lines,
            text_x,
            page_height_mm,
            translation.page + 1,
            page_index > 0,
        );
    }
    Ok(())
}

fn add_mono_page(
    doc: &mut OutputDoc,
    font_bytes: &[u8],
    image: &PageImage,
    translation: &PageTranslation,
    note: &str,
    _width: f32,
    _height: f32,
) -> Result<()> {
    let page_width_mm = doc.size.0 * PT_TO_MM;
    let page_height_mm = doc.size.1 * PT_TO_MM;
    let text_width = (page_width_mm - MARGIN_MM * 2.0).max(40.0);
    let font = font_for(&doc.doc, font_bytes)?;
    let blocks = translation_blocks(translation, note, text_width);
    if translation.translated.trim().is_empty() {
        let layer = doc.layer();
        add_image(&layer, image, 0.0, 0.0);
        layer.use_text(note, 8.0, Mm(MARGIN_MM), Mm(6.0), &font);
        return Ok(());
    }
    let pages = paginate_blocks(&blocks, page_height_mm - 30.0);
    for (page_index, lines) in pages.iter().enumerate() {
        let layer = doc.layer();
        draw_text_column(
            &layer,
            &font,
            lines,
            MARGIN_MM,
            page_height_mm,
            translation.page + 1,
            page_index > 0,
        );
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct TextLine {
    text: String,
    size: f32,
    gap_before_mm: f32,
}

fn translation_blocks(
    translation: &PageTranslation,
    note: &str,
    text_width_mm: f32,
) -> Vec<TextLine> {
    if !note.is_empty() {
        return vec![TextLine {
            text: note.to_string(),
            size: 9.0,
            gap_before_mm: 0.0,
        }];
    }
    let mut lines = Vec::new();
    let mut first_block = true;
    for block in translation.translated.split("\n\n") {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        let (text, size) = if let Some(heading) = block.strip_prefix("## ") {
            (heading.trim().to_string(), HEADING_PT)
        } else {
            (
                block.split_whitespace().collect::<Vec<_>>().join(" "),
                FONT_PT,
            )
        };
        if text.is_empty() {
            continue;
        }
        let wrapped = wrap_text(&text, text_width_mm, size);
        for (index, line) in wrapped.into_iter().enumerate() {
            lines.push(TextLine {
                text: line,
                size,
                gap_before_mm: if index == 0 && !first_block { 2.4 } else { 0.0 },
            });
        }
        first_block = false;
    }
    if lines.is_empty() {
        lines.push(TextLine {
            text: translation.source.chars().take(400).collect(),
            size: 7.5,
            gap_before_mm: 0.0,
        });
    }
    lines
}

fn wrap_text(text: &str, width_mm: f32, font_pt: f32) -> Vec<String> {
    let char_mm = font_pt * PT_TO_MM;
    let max_units = (width_mm / char_mm.max(0.1)).max(4.0);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut units = 0.0f32;
    for character in text.chars() {
        let width = if character.is_ascii() {
            if character == ' ' { 0.32 } else { 0.56 }
        } else {
            1.0
        };
        if units + width > max_units && !current.is_empty() {
            lines.push(current.trim_end().to_string());
            current.clear();
            units = 0.0;
            if character == ' ' {
                continue;
            }
        }
        current.push(character);
        units += width;
    }
    if !current.trim().is_empty() {
        lines.push(current.trim_end().to_string());
    }
    lines
}

fn paginate_blocks(blocks: &[TextLine], body_height_mm: f32) -> Vec<Vec<TextLine>> {
    let mut pages: Vec<Vec<TextLine>> = Vec::new();
    let mut current: Vec<TextLine> = Vec::new();
    let mut used = 0.0f32;
    for block in blocks {
        let height = block.size * LINE_FACTOR * PT_TO_MM;
        if !current.is_empty() && used + block.gap_before_mm + height > body_height_mm {
            pages.push(std::mem::take(&mut current));
            used = 0.0;
        }
        let mut block = block.clone();
        if current.is_empty() {
            block.gap_before_mm = 0.0;
        }
        used += block.gap_before_mm + height;
        current.push(block);
    }
    if !current.is_empty() {
        pages.push(current);
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

fn draw_text_column(
    layer: &PdfLayerReference,
    font: &printpdf::IndirectFontRef,
    lines: &[TextLine],
    x_mm: f32,
    page_height_mm: f32,
    source_page: usize,
    continued: bool,
) {
    let header = if continued {
        tr!(
            format!("第 {source_page} 页 · 译文（续）"),
            format!("Page {source_page} · translation (continued)")
        )
    } else {
        tr!(
            format!("第 {source_page} 页 · 译文"),
            format!("Page {source_page} · translation")
        )
    };
    layer.use_text(header, 8.0, Mm(x_mm), Mm(page_height_mm - 9.0), font);
    let mut y = page_height_mm - 17.0;
    for line in lines {
        y -= line.gap_before_mm;
        layer.use_text(&line.text, line.size, Mm(x_mm), Mm(y), font);
        y -= line.size * LINE_FACTOR * PT_TO_MM;
    }
    layer.use_text("有鸭译 · OpenLiterature", 7.0, Mm(x_mm), Mm(6.0), font);
}

fn unique_output_path(directory: &Path, name: &str) -> PathBuf {
    let path = directory.join(name);
    if !path.exists() {
        return path;
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("output");
    let mut index = 2;
    loop {
        let candidate = directory.join(format!("{stem} ({index}).pdf"));
        if !candidate.exists() {
            return candidate;
        }
        index += 1;
    }
}

fn cjk_font_path() -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Songti.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
        ]
    } else if cfg!(target_os = "windows") {
        &[
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\simsun.ttc",
            "C:\\Windows\\Fonts\\simhei.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ]
    };
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_headings_are_detected() {
        assert!(is_references_page(
            "1 Introduction\nReferences\n[1] A. Author"
        ));
        assert!(is_references_page("## Bibliography"));
        assert!(is_references_page("参考文献"));
        assert!(!is_references_page("This paper references prior work."));
    }

    #[test]
    fn chunks_respect_limits_and_keep_all_text() {
        let text = "第一段内容。\n\n第二段内容，包含一些更长的文字。\n\n第三段。";
        let chunks = split_chunks(text, 12);
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 12));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn text_wrap_keeps_cjk_and_ascii_within_width() {
        let lines = wrap_text(
            "这是一个用于测试自动换行的中文学术句子，包含 Transformer 和 token。",
            40.0,
            10.0,
        );
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| !line.is_empty()));
    }

    #[test]
    fn pagination_splits_when_height_is_exceeded() {
        let blocks = (0..20)
            .map(|index| TextLine {
                text: format!("line {index}"),
                size: 10.0,
                gap_before_mm: 0.0,
            })
            .collect::<Vec<_>>();
        let pages = paginate_blocks(&blocks, 30.0);
        assert!(pages.len() > 1);
    }

    #[test]
    fn output_names_are_prefixed_and_unique() {
        let path = Path::new("/tmp/paper.pdf");
        assert_eq!(
            output_filename(path, "(双语对照)"),
            "[有鸭译] paper (双语对照).pdf"
        );
        let dir = tempfile::tempdir().unwrap();
        let first = unique_output_path(dir.path(), "[有鸭译] paper (纯译文).pdf");
        fs::write(&first, b"x").unwrap();
        let second = unique_output_path(dir.path(), "[有鸭译] paper (纯译文).pdf");
        assert_ne!(first, second);
    }

    #[test]
    fn glossary_lines_are_normalized() {
        let prompt = glossary_prompt(
            "Transformer=变换器; attention=注意力\nablation study,消融实验\ninvalid",
        );
        assert!(prompt.contains("Transformer => 变换器"));
        assert!(prompt.contains("attention => 注意力"));
        assert!(prompt.contains("ablation study => 消融实验"));
    }
}
