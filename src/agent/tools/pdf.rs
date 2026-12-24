//! PDF reading, conversion, OCR, highlights, page rendering and version diffs.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[cfg(not(windows))]
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{data::model::Item, pdf};

use super::{ToolOutcome, item_by_args, open_library, resolve_allowed_path, truncate};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "pdf_info",
                "description": "Inspect a PDF: page count, page sizes, text-layer availability, document title and file size. Provide item_id/key for a library item or path for any allowed PDF.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_read",
                "description": "Read the text layer of a PDF. Use pages='1-5' (1-based) or a single page; omit pages to read the first pages. Scanned pages return no text; use pdf_ocr for those.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "pages": {"type": "string", "description": "1-based page range such as '1-5' or '3'."},
                        "start_page": {"type": "integer"},
                        "end_page": {"type": "integer"},
                        "max_chars": {"type": "integer", "minimum": 1000, "maximum": 200000, "default": 60000}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_search",
                "description": "Search the text layer of a PDF for a word or phrase. Returns matching pages with surrounding snippets. Use this to locate evidence in a paper before reading whole pages.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "query": {"type": "string", "description": "Word or phrase to find, case-insensitive."},
                        "max_results": {"type": "integer", "minimum": 1, "maximum": 30, "default": 10},
                        "context_chars": {"type": "integer", "minimum": 40, "maximum": 800, "default": 240}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_outline",
                "description": "Guess the section outline of a PDF from font sizes and line lengths. Use it to plan section-by-section reading when the PDF has no embedded bookmarks.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "max_pages": {"type": "integer", "minimum": 1, "maximum": 200, "default": 40}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_to_markdown",
                "description": "Convert PDF pages to a Markdown file with page markers and heading guesses. Tables, formulas and figures are not structurally extracted; page images can be rendered separately.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "output_path": {"type": "string", "description": "Defaults to paper.md inside the item folder (or next to the PDF)."},
                        "pages": {"type": "string"},
                        "start_page": {"type": "integer"},
                        "end_page": {"type": "integer"},
                        "include_images": {"type": "boolean", "default": false, "description": "Render page images and link them in the Markdown."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_ocr",
                "description": "OCR scanned pages. Windows uses the built-in OCR engine; macOS/Linux require the tesseract executable on PATH.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "pages": {"type": "string"},
                        "start_page": {"type": "integer"},
                        "end_page": {"type": "integer"},
                        "language": {"type": "string", "default": "eng", "description": "tesseract language pack, e.g. eng or chi_sim+eng."},
                        "max_chars": {"type": "integer", "minimum": 1000, "maximum": 200000, "default": 40000}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_annotations",
                "description": "List, add or remove persisted highlights. Add accepts a quote (text on the page) or a normalized rect [x,y,w,h]; pages are 1-based.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["list", "add", "remove"], "default": "list"},
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "page": {"type": "integer"},
                        "quote": {"type": "string"},
                        "rect": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4},
                        "kind": {"type": "string", "enum": ["highlight", "underline", "wavy"], "default": "highlight"},
                        "color": {"type": "string", "description": "Hex color such as #ffd400."},
                        "comment": {"type": "string"},
                        "annotation_id": {"type": "integer"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_render_pages",
                "description": "Render PDF pages to PNG files (useful for figures and visual inspection). Returns the written paths.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string"},
                        "pages": {"type": "string"},
                        "start_page": {"type": "integer"},
                        "end_page": {"type": "integer"},
                        "output_dir": {"type": "string"},
                        "scale": {"type": "number", "minimum": 0.75, "maximum": 6.0, "default": 2.0}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_compare",
                "description": "Compare the text of two PDFs (for example a preprint and the published version) page by page. Returns line counts and representative additions/removals.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "left_item_id": {"type": "integer"},
                        "left_key": {"type": "string"},
                        "left_path": {"type": "string"},
                        "right_item_id": {"type": "integer"},
                        "right_key": {"type": "string"},
                        "right_path": {"type": "string"},
                        "max_pages": {"type": "integer", "minimum": 1, "maximum": 200, "default": 60}
                    }
                }
            }
        }),
    ]
}

pub fn execute(
    root: &Path,
    selected: Option<i64>,
    name: &str,
    args: &Value,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "pdf_info" => pdf_info(root, selected, args),
        "pdf_read" => pdf_read(root, selected, args),
        "pdf_search" => pdf_search(root, selected, args),
        "pdf_outline" => pdf_outline(root, selected, args),
        "pdf_to_markdown" => pdf_to_markdown(root, selected, args),
        "pdf_ocr" => pdf_ocr_tool(root, selected, args),
        "pdf_annotations" => pdf_annotations(root, selected, args),
        "pdf_render_pages" => pdf_render_pages(root, selected, args),
        "pdf_compare" => pdf_compare(root, selected, args),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Locating PDFs

struct PdfTarget {
    path: PathBuf,
    folder: PathBuf,
    key: String,
    title: String,
}

fn pdf_target(root: &Path, selected: Option<i64>, args: &Value) -> Result<PdfTarget> {
    if let Some(raw) = args.get("path").and_then(Value::as_str) {
        let path = resolve_allowed_path(root, raw, false)?;
        if !path.is_file() {
            bail!("PDF 不存在：{}", path.display());
        }
        let folder = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf());
        return Ok(PdfTarget {
            title: path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("PDF")
                .to_string(),
            path,
            folder,
            key: String::new(),
        });
    }
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let path = primary_pdf(item).ok_or_else(|| anyhow!("条目「{}」没有 PDF", item.title))?;
    Ok(PdfTarget {
        path,
        folder: item.folder.clone(),
        key: item.key.clone(),
        title: item.title.clone(),
    })
}

pub(super) fn primary_pdf(item: &Item) -> Option<PathBuf> {
    item.attachments
        .iter()
        .filter(|attachment| {
            attachment.content_type.to_ascii_lowercase().contains("pdf")
                || attachment
                    .path
                    .as_ref()
                    .and_then(|path| path.extension())
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        })
        .find_map(|attachment| attachment.path.clone().filter(|path| path.is_file()))
        .or_else(|| {
            let fallback = item.folder.join("paper.pdf");
            fallback.is_file().then_some(fallback)
        })
}

// ---------------------------------------------------------------------------
// Pages

fn page_range(args: &Value, page_count: usize, default_end: usize) -> Result<(usize, usize)> {
    if let Some(raw) = args.get("pages").and_then(Value::as_str) {
        let raw = raw.trim();
        if let Some((start, end)) = raw.split_once('-') {
            let start: usize = start.trim().parse().context("pages 起始页格式错误")?;
            let end: usize = end.trim().parse().context("pages 结束页格式错误")?;
            return clamp_range(start.saturating_sub(1), end, page_count);
        }
        let page: usize = raw.parse().context("pages 页码格式错误")?;
        return clamp_range(page.saturating_sub(1), page, page_count);
    }
    let start = args
        .get("start_page")
        .and_then(Value::as_u64)
        .map(|page| page.saturating_sub(1) as usize)
        .unwrap_or(0);
    let end = args
        .get("end_page")
        .and_then(Value::as_u64)
        .map(|page| page as usize)
        .unwrap_or(default_end);
    clamp_range(start, end, page_count)
}

fn clamp_range(start: usize, end: usize, page_count: usize) -> Result<(usize, usize)> {
    if page_count == 0 {
        bail!("PDF 没有页面");
    }
    let start = start.min(page_count - 1);
    let end = end.max(start + 1).min(page_count);
    Ok((start, end))
}

fn pdf_info(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let sizes = pdf::page_sizes(&target.path)?;
    let file_size = fs::metadata(&target.path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let has_text = pdf::has_text_layer(&target.path);
    let value = json!({
        "path": target.path.display().to_string(),
        "title": target.title,
        "item": target.key,
        "pages": sizes.len(),
        "page_sizes": sizes.iter().take(20).map(|(width, height)| json!({"width": width, "height": height})).collect::<Vec<_>>(),
        "has_text_layer": has_text,
        "bytes": file_size,
    });
    Ok(ToolOutcome::ok(
        value,
        format!(
            "{} 页，{}文本层",
            sizes.len(),
            if has_text { "有" } else { "无" }
        ),
    ))
}

fn pdf_read(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let pages = pdf::page_count(&target.path)?;
    let (start, end) = page_range(args, pages, 5)?;
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .unwrap_or(60_000)
        .clamp(1000, 200_000) as usize;
    let mut text_pages = Vec::new();
    let mut total = 0usize;
    for page in start..end {
        let text = pdf::page_text(&target.path, page).unwrap_or_default();
        total += text.chars().count();
        text_pages.push(json!({"page": page + 1, "text": text}));
        if total >= max_chars {
            break;
        }
    }
    let value = json!({
        "path": target.path.display().to_string(),
        "item": target.key,
        "pages_total": pages,
        "range": [start + 1, end],
        "chars": total,
        "pages": text_pages,
    });
    Ok(ToolOutcome::ok(
        value,
        format!("读取第 {}-{} 页，{} 字符", start + 1, end, total),
    ))
}

fn pdf_search(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(|query| query.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|query| !query.is_empty())
        .ok_or_else(|| anyhow!("需要 query"))?;
    let needle = query.to_ascii_lowercase();
    if needle.is_empty() {
        bail!("query 不能为空");
    }
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 30) as usize;
    let context_chars = args
        .get("context_chars")
        .and_then(Value::as_u64)
        .unwrap_or(240)
        .clamp(40, 800) as usize;
    let page_count = pdf::page_count(&target.path)?;
    let mut matches = Vec::new();
    let mut total = 0usize;
    let mut searched_chars = 0usize;
    for page in 0..page_count {
        let text = pdf::page_text(&target.path, page).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        searched_chars += text.chars().count();
        let haystack = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let lower = haystack.to_ascii_lowercase();
        let mut from = 0usize;
        while from < lower.len() {
            let Some(found) = lower[from..].find(&needle) else {
                break;
            };
            let position = from + found;
            let at_boundary =
                lower.is_char_boundary(position) && lower.is_char_boundary(position + needle.len());
            if at_boundary {
                total += 1;
                if matches.len() < max_results {
                    matches.push(json!({
                        "page": page + 1,
                        "snippet": search_snippet(&haystack, position, needle.len(), context_chars),
                    }));
                }
            }
            from = position + needle.len().max(1);
        }
    }
    let value = json!({
        "path": target.path.display().to_string(),
        "item": target.key,
        "query": query,
        "pages_total": page_count,
        "searched_chars": searched_chars,
        "total": total,
        "matches": matches,
    });
    let summary = if total == 0 {
        format!("未找到「{}」（共 {} 页）", query, page_count)
    } else {
        format!("找到 {} 处「{}」", total, query)
    };
    Ok(ToolOutcome::ok(value, summary))
}

fn search_snippet(text: &str, position: usize, needle_len: usize, context: usize) -> String {
    let mut start = position.saturating_sub(context);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = position
        .saturating_add(needle_len)
        .saturating_add(context)
        .min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let mut snippet = text[start..end].trim().to_string();
    if start > 0 {
        snippet.insert_str(0, "…");
    }
    if end < text.len() {
        snippet.push('…');
    }
    snippet
}

fn pdf_outline(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let pages = pdf::page_count(&target.path)?;
    let max_pages = args
        .get("max_pages")
        .and_then(Value::as_u64)
        .unwrap_or(40)
        .clamp(1, 200) as usize;
    let end = pages.min(max_pages);
    let mut headings = Vec::new();
    for page in 0..end {
        let words = pdf::extract_text(&target.path, page).unwrap_or_default();
        if words.is_empty() {
            continue;
        }
        let lines = pdf::page_lines(&words);
        if lines.is_empty() {
            continue;
        }
        let mut heights: Vec<f32> = lines.iter().map(|(_, height)| *height).collect();
        heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = heights
            .get(heights.len() / 2)
            .copied()
            .unwrap_or(0.01)
            .max(0.001);
        for (line, height) in lines {
            if line.chars().count() > 90 || !line.chars().any(char::is_alphabetic) {
                continue;
            }
            let lower = line.to_lowercase();
            let known = matches!(
                lower.as_str(),
                "abstract"
                    | "introduction"
                    | "related work"
                    | "method"
                    | "methods"
                    | "experiments"
                    | "results"
                    | "discussion"
                    | "conclusion"
                    | "conclusions"
                    | "references"
                    | "appendix"
            );
            let numbered = line.split_whitespace().next().is_some_and(|token| {
                token.contains('.')
                    && token
                        .chars()
                        .all(|character| character.is_ascii_digit() || character == '.')
            }) && line
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_digit());
            if height <= median * 1.35 && !known && !numbered {
                continue;
            }
            headings.push(json!({"page": page + 1, "heading": line}));
        }
    }
    Ok(ToolOutcome::ok(
        json!({"headings": headings, "pages_scanned": end, "pages_total": pages}),
        format!("找到 {} 个疑似标题", headings.len()),
    ))
}

fn pdf_to_markdown(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let pages = pdf::page_count(&target.path)?;
    let (start, end) = page_range(args, pages, pages)?;
    let output = match args.get("output_path").and_then(Value::as_str) {
        Some(raw) => resolve_allowed_path(root, raw, true)?,
        None => target.folder.join("paper.md"),
    };
    let mut markdown = format!("# {}\n\n", target.title);
    let include_images = args
        .get("include_images")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let images_dir = output
        .parent()
        .map(|parent| parent.join("images"))
        .unwrap_or_else(|| target.folder.join("images"));
    for page in start..end {
        markdown.push_str(&format!("\n## 第 {} 页\n\n", page + 1));
        let text = pdf::page_markdown(&target.path, page).unwrap_or_default();
        markdown.push_str(text.trim());
        markdown.push('\n');
        if include_images {
            if let Ok(rendered) = pdf::render_page_at(&target.path, page, &images_dir, 2.0) {
                let relative = rendered
                    .png_path
                    .strip_prefix(images_dir.parent().unwrap_or(&images_dir))
                    .unwrap_or(&rendered.png_path)
                    .display()
                    .to_string();
                markdown.push_str(&format!("\n![第 {} 页]({relative})\n", page + 1));
            }
        }
    }
    fs::write(&output, &markdown)?;
    let chars = markdown.chars().count();
    Ok(ToolOutcome::changed(
        json!({
            "path": output.display().to_string(),
            "pages": [start + 1, end],
            "chars": chars,
        }),
        format!("转换 {} 页为 Markdown", end - start),
    ))
}

fn pdf_ocr_tool(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let pages = pdf::page_count(&target.path)?;
    let (start, end) = page_range(args, pages, 3)?;
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .unwrap_or(40_000)
        .clamp(1000, 200_000) as usize;
    let language = args
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or("eng");
    let temp = tempfile::tempdir().context("creating an OCR scratch directory")?;
    let mut pages_out = Vec::new();
    let mut total = 0usize;
    for page in start..end {
        let rendered = pdf::render_page_at(&target.path, page, temp.path(), 2.5)?;
        let text = ocr_page(
            &rendered.png_path,
            rendered.width,
            rendered.height,
            language,
        )
        .unwrap_or_else(|error| format!("[OCR 失败：{error}]"));
        total += text.chars().count();
        pages_out.push(json!({"page": page + 1, "text": text}));
        if total >= max_chars {
            break;
        }
    }
    Ok(ToolOutcome::ok(
        json!({
            "path": target.path.display().to_string(),
            "range": [start + 1, end],
            "chars": total,
            "pages": pages_out,
        }),
        format!("OCR 第 {}-{} 页", start + 1, end),
    ))
}

fn ocr_page(path: &Path, width: u32, height: u32, language: &str) -> Result<String> {
    #[cfg(windows)]
    {
        // `pdf_ocr` is declared at the crate root, not next to this module.
        // Use the explicit crate path so the Windows build resolves it too.
        let words = crate::pdf_ocr::ocr_png(path, width, height)?;
        return Ok(pdf::words_to_lines(
            &words
                .into_iter()
                .map(|word| pdf::TextWord::from_box(word.text, word.x, word.y, word.w, word.h))
                .collect::<Vec<_>>(),
        )
        .join("\n"));
    }
    #[cfg(not(windows))]
    {
        let _ = (width, height);
        let output = Command::new("tesseract")
            .arg(path)
            .arg("stdout")
            .arg("-l")
            .arg(language)
            .output()
            .context("运行 tesseract 失败；请安装 tesseract 或使用 Windows 版内置 OCR")?;
        if !output.status.success() {
            bail!(
                "tesseract 失败：{}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(300)
                    .collect::<String>()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

fn pdf_annotations(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
    let folder = if target.folder.is_dir() {
        target.folder.clone()
    } else {
        target
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf())
    };
    match action {
        "list" => {
            let annotations = pdf::load_annotations(&folder);
            let values: Vec<Value> = annotations
                .iter()
                .map(|annotation| {
                    json!({
                        "id": annotation.id,
                        "page": annotation.page + 1,
                        "kind": annotation.kind,
                        "color": format!("#{:06x}", annotation.color),
                        "rect": [annotation.x, annotation.y, annotation.w, annotation.h],
                        "text": annotation.text,
                        "comment": annotation.comment,
                    })
                })
                .collect();
            Ok(ToolOutcome::ok(
                json!({"annotations": values, "count": values.len()}),
                format!("{} 条批注", values.len()),
            ))
        }
        "add" => {
            let mut annotations = pdf::load_annotations(&folder);
            let page = args
                .get("page")
                .and_then(Value::as_u64)
                .map(|page| page.saturating_sub(1) as usize)
                .unwrap_or(0);
            let page_count = pdf::page_count(&target.path)?;
            if page >= page_count {
                bail!("页码超出范围：{}（共 {} 页）", page + 1, page_count);
            }
            let (text, rect) = if let Some(quote) = args.get("quote").and_then(Value::as_str) {
                let words = pdf::find_quote(&target.path, page, quote)?;
                let bounds = pdf::words_bounds(&words);
                (quote.to_string(), bounds)
            } else if let Some(values) = args.get("rect").and_then(Value::as_array) {
                if values.len() != 4 {
                    bail!("rect 需要 4 个数字");
                }
                let mut parts = [0f32; 4];
                for (index, value) in values.iter().enumerate() {
                    parts[index] = value.as_f64().unwrap_or(0.0) as f32;
                }
                (
                    String::new(),
                    Some((parts[0], parts[1], parts[2], parts[3])),
                )
            } else {
                bail!("需要 quote 或 rect");
            };
            let (x, y, w, h) = rect.ok_or_else(|| anyhow!("未能在该页找到引文"))?;
            let id = annotations
                .iter()
                .map(|annotation| annotation.id)
                .max()
                .unwrap_or(0)
                + 1;
            let kind = match args
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("highlight")
            {
                "underline" => pdf::AnnotationKind::Underline,
                "wavy" => pdf::AnnotationKind::Wavy,
                _ => pdf::AnnotationKind::Highlight,
            };
            annotations.push(pdf::Annotation {
                id,
                page,
                kind,
                style: pdf::AnnotationStyle::Medium,
                color: parse_hex_color(args.get("color").and_then(Value::as_str))
                    .unwrap_or(0xffd400),
                x,
                y,
                w,
                h,
                rects: Vec::new(),
                text,
                comment: args
                    .get("comment")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                created: super::now_iso(),
            });
            pdf::save_annotations(&folder, &annotations)?;
            Ok(ToolOutcome::changed(
                json!({"id": id, "page": page + 1, "rect": [x, y, w, h]}),
                "已添加批注",
            ))
        }
        "remove" => {
            let id = args
                .get("annotation_id")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow!("需要 annotation_id"))?;
            let mut annotations = pdf::load_annotations(&folder);
            let before = annotations.len();
            annotations.retain(|annotation| annotation.id != id);
            if annotations.len() == before {
                bail!("找不到批注 {id}");
            }
            pdf::save_annotations(&folder, &annotations)?;
            Ok(ToolOutcome::changed(json!({"id": id}), "已删除批注"))
        }
        other => bail!("不支持的 action：{other}"),
    }
}

fn parse_hex_color(raw: Option<&str>) -> Option<u32> {
    let raw = raw?.trim().trim_start_matches('#');
    u32::from_str_radix(raw, 16).ok()
}

fn pdf_render_pages(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let target = pdf_target(root, selected, args)?;
    let pages = pdf::page_count(&target.path)?;
    let (start, end) = page_range(args, pages, 1)?;
    let output_dir = match args.get("output_dir").and_then(Value::as_str) {
        Some(raw) => resolve_allowed_path(root, raw, true)?,
        None => {
            let folder = target.folder.join("images");
            fs::create_dir_all(&folder)?;
            folder
        }
    };
    let scale = args
        .get("scale")
        .and_then(Value::as_f64)
        .unwrap_or(2.0)
        .clamp(0.75, 6.0) as f32;
    let mut files = Vec::new();
    for page in start..end {
        let rendered = pdf::render_page_at(&target.path, page, &output_dir, scale)?;
        files.push(json!({
            "page": page + 1,
            "path": rendered.png_path.display().to_string(),
            "width": rendered.width,
            "height": rendered.height,
        }));
    }
    Ok(ToolOutcome::changed(
        json!({"files": files, "count": files.len()}),
        format!("渲染 {} 页", end - start),
    ))
}

fn pdf_compare(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let left = pdf_target_side(root, selected, args, "left")?;
    let right = pdf_target_side(root, selected, args, "right")?;
    let left_pages = pdf::page_count(&left)?;
    let right_pages = pdf::page_count(&right)?;
    let max_pages = args
        .get("max_pages")
        .and_then(Value::as_u64)
        .unwrap_or(60)
        .clamp(1, 200) as usize;
    let mut changed_pages = Vec::new();
    let mut added_total = 0usize;
    let mut removed_total = 0usize;
    for page in 0..left_pages.max(right_pages).min(max_pages) {
        let left_text = (page < left_pages)
            .then(|| pdf::page_text(&left, page).unwrap_or_default())
            .unwrap_or_default();
        let right_text = (page < right_pages)
            .then(|| pdf::page_text(&right, page).unwrap_or_default())
            .unwrap_or_default();
        if left_text == right_text {
            continue;
        }
        let left_lines: HashSet<&str> = left_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let right_lines: HashSet<&str> = right_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let added: Vec<&str> = right_lines.difference(&left_lines).copied().collect();
        let removed: Vec<&str> = left_lines.difference(&right_lines).copied().collect();
        added_total += added.len();
        removed_total += removed.len();
        if changed_pages.len() < 20 {
            changed_pages.push(json!({
                "page": page + 1,
                "added": added.iter().take(8).map(|line| truncate(line, 200)).collect::<Vec<_>>(),
                "removed": removed.iter().take(8).map(|line| truncate(line, 200)).collect::<Vec<_>>(),
                "added_lines": added.len(),
                "removed_lines": removed.len(),
            }));
        }
    }
    Ok(ToolOutcome::ok(
        json!({
            "left": left.display().to_string(),
            "right": right.display().to_string(),
            "left_pages": left_pages,
            "right_pages": right_pages,
            "changed_pages": changed_pages,
            "added_lines": added_total,
            "removed_lines": removed_total,
        }),
        format!(
            "{} 页有差异，新增 {added_total} 行，删除 {removed_total} 行",
            changed_pages.len()
        ),
    ))
}

fn pdf_target_side(
    root: &Path,
    selected: Option<i64>,
    args: &Value,
    side: &str,
) -> Result<PathBuf> {
    let path_key = format!("{side}_path");
    if let Some(raw) = args.get(&path_key).and_then(Value::as_str) {
        let path = resolve_allowed_path(root, raw, false)?;
        if !path.is_file() {
            bail!("PDF 不存在：{}", path.display());
        }
        return Ok(path);
    }
    let library = open_library(root)?;
    let id_key = format!("{side}_item_id");
    let key_key = format!("{side}_key");
    let mut side_args = serde_json::Map::new();
    if let Some(id) = args.get(&id_key) {
        side_args.insert("item_id".into(), id.clone());
    }
    if let Some(key) = args.get(&key_key) {
        side_args.insert("key".into(), key.clone());
    }
    if side_args.is_empty() {
        bail!("需要 {path_key}、{id_key} 或 {key_key}");
    }
    let item = item_by_args(&library, selected, &Value::Object(side_args))?;
    primary_pdf(item).ok_or_else(|| anyhow!("条目「{}」没有 PDF", item.title))
}

#[cfg(test)]
mod tests {
    use super::search_snippet;

    #[test]
    fn snippets_keep_char_boundaries() {
        let text = "注意力机制是 Transformer 的核心，注意力权重决定模型关注的位置。";
        let position = text.find("核心").expect("substring");
        let snippet = search_snippet(text, position, "核心".len(), 4);
        assert!(snippet.contains("核心"));
        assert!(snippet.is_char_boundary(snippet.len()));
    }

    #[test]
    fn snippets_add_ellipses_at_both_edges() {
        let text = "alpha beta gamma delta epsilon";
        let position = text.find("gamma").expect("substring");
        let snippet = search_snippet(text, position, "gamma".len(), 2);
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));
        assert!(snippet.contains("gamma"));
    }
}
