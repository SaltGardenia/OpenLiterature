//! Import tools: local PDFs, directory scans, BibTeX/RIS/CSL files and
//! full Zotero data-directory migration.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{
    data::{
        formats, import,
        library_db::{self, ItemFields},
        zotero,
    },
    pdf,
};

use super::{ToolOutcome, open_library};

/// Import sources are read-only and may live outside the library (a Zotero
/// data directory or a downloads folder). Writes still go through
/// `resolve_allowed_path`.
pub(super) fn resolve_import_path(root: &Path, raw: &str) -> Result<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("路径不能为空");
    }
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        dirs::home_dir()
            .map(|home| home.join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    if !path.exists() {
        bail!("路径不存在：{}", path.display());
    }
    Ok(path.canonicalize().unwrap_or(path))
}

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "library_import_pdf",
                "description": "Import one local PDF file as a new library item. The title is taken from the PDF text layer and the file becomes paper.pdf.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "item_type": {"type": "string", "enum": crate::data::meta::ITEM_TYPES}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_scan_dir",
                "description": "Scan a directory for PDFs, identify them by DOI/title, attach PDFs to matching library items, and import the rest. Use dry_run first on large folders.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "directory": {"type": "string"},
                        "recursive": {"type": "boolean", "default": true},
                        "dry_run": {"type": "boolean", "default": false},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500},
                        "tags": {"type": "array", "items": {"type": "string"}}
                    },
                    "required": ["directory"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_import_file",
                "description": "Import BibTeX, RIS or CSL-JSON from a file path or inline text. Collections are not restored unless the format carries them; use collection_items afterwards.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "text": {"type": "string"},
                        "format": {"type": "string", "enum": ["auto", "bibtex", "ris", "csl-json"], "default": "auto"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "collection_id": {"type": "integer"},
                        "skip_existing": {"type": "boolean", "default": true},
                        "dry_run": {"type": "boolean", "default": false}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "zotero_import",
                "description": "Migrate a Zotero data directory (the folder containing Zotero.sqlite and storage/) into this library, preserving collections, tags, notes, attachments and highlights. Use dry_run first.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "zotero_dir": {"type": "string", "description": "Zotero data directory or path to Zotero.sqlite."},
                        "dry_run": {"type": "boolean", "default": false},
                        "limit": {"type": "integer", "minimum": 1},
                        "skip_existing": {"type": "boolean", "default": true},
                        "merge_existing": {"type": "boolean", "default": true, "description": "Merge tags, notes, attachments and annotations into an existing matching item."},
                        "annotations": {"type": "boolean", "default": true}
                    },
                    "required": ["zotero_dir"]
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
        "library_import_pdf" => library_import_pdf(root, args),
        "library_scan_dir" => library_scan_dir(root, args),
        "library_import_file" => library_import_file(root, args),
        "zotero_import" => zotero_import(root, args),
        _ => return None,
    };
    let _ = selected;
    Some(result)
}

fn library_import_pdf(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 path"))?;
    let source = resolve_import_path(root, path)?;
    let summary = import::import_local_pdf(root, &source)?;
    let tags = string_list(args.get("tags"));
    if !tags.is_empty() {
        add_tags(root, &summary.key, &tags)?;
    }
    let page_text = pdf::extract_text(&source, 0)
        .map(|words| {
            words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let doi = find_doi(&page_text);
    let identifier = if !doi.is_empty() {
        doi
    } else {
        find_arxiv(&page_text).unwrap_or_default()
    };
    if !identifier.is_empty() {
        let _ = enrich_from_doi(root, &summary.key, &identifier);
    }
    if let Some(item_type) = args.get("item_type").and_then(Value::as_str) {
        let library = open_library(root)?;
        if let Some(item) = library.items.iter().find(|item| item.key == summary.key) {
            let mut fields = ItemFields::from_item(item);
            fields.item_type = item_type.to_string();
            library_db::update_item(root, item.id, &item.key, &fields)?;
        }
    }
    Ok(ToolOutcome::changed(
        json!({
            "key": summary.key,
            "title": summary.title,
            "folder": summary.folder.display().to_string(),
            "pages": summary.page_count,
            "pdf": summary.pdf_path.as_ref().map(|path| path.display().to_string()),
        }),
        "已导入本地 PDF",
    ))
}

fn library_scan_dir(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let directory = args
        .get("directory")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 directory"))?;
    let directory = resolve_import_path(root, directory)?;
    if !directory.is_dir() {
        bail!("不是目录：{}", directory.display());
    }
    let recursive = args
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let dry_run = args
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|value| value.clamp(1, 500) as usize)
        .unwrap_or(500);
    let tags = string_list(args.get("tags"));

    let mut files = Vec::new();
    collect_pdfs(&directory, recursive, 0, &mut files);
    files.sort();
    let scanned = files.len();
    files.truncate(limit);

    let library = open_library(root)?;
    let existing_paths: HashSet<PathBuf> = library
        .items
        .iter()
        .flat_map(|item| item.attachments.iter())
        .filter_map(|attachment| attachment.path.as_ref())
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    let mut imported = Vec::new();
    let mut matched = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();

    for file in files {
        let canonical = file.canonicalize().unwrap_or_else(|_| file.clone());
        if existing_paths.contains(&canonical) {
            skipped.push(json!({"path": file.display().to_string(), "reason": "already attached"}));
            continue;
        }
        let text = pdf::extract_text(&file, 0)
            .map(|words| {
                words
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let doi = find_doi(&text);
        let title = pdf::document_title(&file).unwrap_or_else(|| {
            file.file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("Untitled")
                .replace(['_', '-'], " ")
        });
        let matched_item = library.items.iter().find(|item| {
            (!doi.is_empty() && item.doi.eq_ignore_ascii_case(&doi))
                || (!title.trim().is_empty()
                    && normalize_title(&item.title) == normalize_title(&title))
        });
        if let Some(item) = matched_item {
            if dry_run {
                matched.push(json!({"path": file.display().to_string(), "item": item.key, "title": item.title}));
                continue;
            }
            match library_db::add_attachment(root, item.id, &item.key, &file, &file_name(&file)) {
                Ok((_, title)) => matched.push(json!({
                    "path": file.display().to_string(),
                    "item": item.key,
                    "attachment": title,
                })),
                Err(error) => errors.push(format!("{}: {error:#}", file.display())),
            }
            continue;
        }
        if dry_run {
            imported.push(json!({"path": file.display().to_string(), "title": title, "doi": doi}));
            continue;
        }
        match import::import_local_pdf(root, &file) {
            Ok(summary) => {
                if !tags.is_empty() {
                    let _ = add_tags(root, &summary.key, &tags);
                }
                let identifier = if !doi.is_empty() {
                    doi.clone()
                } else {
                    find_arxiv(&text).unwrap_or_default()
                };
                if !identifier.is_empty() {
                    let _ = enrich_from_doi(root, &summary.key, &identifier);
                }
                imported.push(json!({
                    "path": file.display().to_string(),
                    "key": summary.key,
                    "title": summary.title,
                    "doi": doi,
                }));
            }
            Err(error) => errors.push(format!("{}: {error:#}", file.display())),
        }
    }
    let value = json!({
        "scanned": scanned,
        "imported": imported,
        "matched": matched,
        "skipped": skipped,
        "errors": errors,
        "dry_run": dry_run,
    });
    let summary = format!(
        "扫描完成：新增 {}，匹配 {}，跳过 {}，失败 {}",
        value["imported"].as_array().map(Vec::len).unwrap_or(0),
        value["matched"].as_array().map(Vec::len).unwrap_or(0),
        value["skipped"].as_array().map(Vec::len).unwrap_or(0),
        value["errors"].as_array().map(Vec::len).unwrap_or(0)
    );
    Ok(if dry_run {
        ToolOutcome::ok(value, summary)
    } else {
        ToolOutcome::changed(value, summary)
    })
}

fn collect_pdfs(directory: &Path, recursive: bool, depth: usize, output: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if recursive {
                collect_pdfs(&path, recursive, depth + 1, output);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        {
            output.push(path);
        }
    }
}

fn find_arxiv(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["arxiv:", "arxiv.org/abs/", "arxiv.org/pdf/"] {
        if let Some(index) = lower.find(marker) {
            let rest = &text[index + marker.len()..];
            let candidate: String = rest
                .trim_start()
                .chars()
                .take_while(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '.' | '/' | '-')
                })
                .collect();
            let candidate = candidate.trim_end_matches(['.', '-', '/']).to_string();
            if candidate.len() >= 6 {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_doi(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    for marker in ["doi.org/", "doi:"] {
        if let Some(index) = lower.find(marker) {
            let rest = &text[index + marker.len()..];
            let candidate: String = rest
                .chars()
                .take_while(|character| {
                    !character.is_whitespace()
                        && !matches!(character, '"' | '\'' | ')' | ']' | '}' | '<' | '>')
                })
                .collect();
            let candidate = candidate.trim_end_matches(['.', ',', ';']).to_string();
            if candidate.starts_with("10.") && candidate.len() > 6 {
                return candidate;
            }
        }
    }
    // A bare DOI often appears at the top of the first page.
    for token in text.split_whitespace() {
        let token = token.trim_matches(|character: char| {
            !character.is_alphanumeric() && character != '.' && character != '/'
        });
        if token.starts_with("10.") && token.contains('/') && token.len() > 8 {
            return token.to_string();
        }
    }
    String::new()
}

fn enrich_from_doi(root: &Path, key: &str, doi: &str) -> Result<()> {
    let metadata = import::fetch_metadata(doi)?;
    let library = open_library(root)?;
    let item = library
        .items
        .iter()
        .find(|item| item.key == key)
        .ok_or_else(|| anyhow!("找不到导入的条目 {key}"))?;
    let mut fields = ItemFields::from_item(item);
    if fields.title.trim().is_empty() || fields.title == item.key.replace('-', " ") {
        fields.title = metadata.title;
    }
    if fields.creators.is_empty() {
        fields.creators = metadata.creators;
    }
    if fields.doi.trim().is_empty() {
        fields.doi = metadata.doi;
    }
    if fields.publication.trim().is_empty() {
        fields.publication = metadata.publication;
    }
    if fields.date.trim().is_empty()
        || (item.item_type == "manuscript" && !metadata.date.trim().is_empty())
    {
        fields.date = metadata.date;
    }
    if fields.abstract_note.trim().is_empty() {
        fields.abstract_note = metadata.abstract_note;
    }
    if fields.volume.trim().is_empty() {
        fields.volume = metadata.volume;
    }
    if fields.issue.trim().is_empty() {
        fields.issue = metadata.issue;
    }
    if fields.pages.trim().is_empty() {
        fields.pages = metadata.pages;
    }
    if fields.publisher.trim().is_empty() {
        fields.publisher = metadata.publisher;
    }
    if fields.url.trim().is_empty() {
        fields.url = metadata.url;
    }
    if fields.item_type == "manuscript" && !metadata.item_type.is_empty() {
        fields.item_type = metadata.item_type;
    }
    library_db::update_item(root, item.id, &item.key, &fields)
}

fn library_import_file(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let (text, path) = if let Some(path) = args.get("path").and_then(Value::as_str) {
        let path = resolve_import_path(root, path)?;
        (fs::read_to_string(&path)?, Some(path))
    } else if let Some(text) = args.get("text").and_then(Value::as_str) {
        (text.to_string(), None)
    } else {
        bail!("需要 path 或 text");
    };
    let format = args.get("format").and_then(Value::as_str).unwrap_or("auto");
    let (detected, records) = if format == "auto" {
        formats::parse(path.as_deref(), &text)?
    } else {
        let records = match format {
            "bibtex" => formats::parse_bibtex(&text)?,
            "ris" => formats::parse_ris(&text)?,
            "csl-json" => formats::parse_csl_json(&text)?,
            other => bail!("不支持的格式：{other}"),
        };
        let detected = match format {
            "bibtex" => formats::Format::Bibtex,
            "ris" => formats::Format::Ris,
            _ => formats::Format::CslJson,
        };
        (detected, records)
    };
    let tags = string_list(args.get("tags"));
    let collection_id = args.get("collection_id").and_then(Value::as_i64);
    let skip_existing = args
        .get("skip_existing")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let dry_run = args
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let library = open_library(root)?;
    let mut existing: HashSet<String> = HashSet::new();
    for item in &library.items {
        if !item.doi.trim().is_empty() {
            existing.insert(format!("doi:{}", item.doi.to_ascii_lowercase()));
        }
        existing.insert(format!("title:{}", normalize_title(&item.title)));
    }
    let mut imported = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();
    for mut record in records {
        if record.tags.is_empty() {
            record.tags = tags.clone();
        }
        let doi_key = if record.doi.is_empty() {
            String::new()
        } else {
            format!("doi:{}", record.doi.to_ascii_lowercase())
        };
        let title_key = format!("title:{}", normalize_title(&record.title));
        if skip_existing && (existing.contains(&doi_key) || existing.contains(&title_key)) {
            skipped.push(json!({"title": record.title, "doi": record.doi}));
            continue;
        }
        if dry_run {
            imported
                .push(json!({"title": record.title, "doi": record.doi, "type": record.item_type}));
            continue;
        }
        match create_item_from_record(root, &record, collection_id) {
            Ok(key) => {
                existing.insert(doi_key);
                existing.insert(title_key);
                imported.push(json!({"key": key, "title": record.title}));
            }
            Err(error) => errors.push(format!("{}: {error:#}", record.title)),
        }
    }
    let counts = (imported.len(), skipped.len(), errors.len());
    let value = json!({
        "format": format!("{:?}", detected).to_lowercase(),
        "imported": imported,
        "skipped": skipped,
        "errors": errors,
        "dry_run": dry_run,
    });
    let summary = format!(
        "导入 {} 条，跳过 {} 条，失败 {} 条",
        counts.0, counts.1, counts.2
    );
    Ok(if dry_run {
        ToolOutcome::ok(value, summary)
    } else {
        ToolOutcome::changed(value, summary)
    })
}

fn create_item_from_record(
    root: &Path,
    record: &formats::Record,
    collection_id: Option<i64>,
) -> Result<String> {
    let base = record
        .key
        .as_deref()
        .filter(|key| !key.trim().is_empty())
        .map(sanitize_key)
        .unwrap_or_else(|| library_db::slug_key(&record.title));
    let items_dir = root.join("items");
    let mut key = base.clone();
    let mut counter = 2;
    while items_dir.join(&key).exists() {
        key = format!("{base}-{counter}");
        counter += 1;
    }
    let folder = items_dir.join(&key);
    fs::create_dir_all(folder.join("images"))?;
    fs::write(
        folder.join("notes.md"),
        format!(
            "# {}\n\n## 摘要\n\n{}\n\n## 笔记\n\n- [ ] \n",
            record.title, record.abstract_note
        ),
    )?;
    let metadata = json!({
        "key": key,
        "type": record.item_type,
        "title": record.title,
        "creators": record.creators.iter().map(|(first, last)| json!({"first": first, "last": last})).collect::<Vec<_>>(),
        "date": record.date,
        "publication": record.publication,
        "volume": record.volume,
        "issue": record.issue,
        "pages": record.pages,
        "doi": record.doi,
        "url": record.url,
        "isbn": record.isbn,
        "issn": record.issn,
        "publisher": record.publisher,
        "language": record.language,
        "abstract_note": record.abstract_note,
        "tags": record.tags,
        "fields": record.metadata,
        "pdf": null,
        "notes": "notes.md",
    });
    fs::write(
        folder.join("metadata.json"),
        serde_json::to_string_pretty(&metadata)?,
    )?;
    let mut item = formats::from_record(record);
    item.key = key.clone();
    let item_id = library_db::add_item(root, &item)?;
    if let Some(collection_id) = collection_id {
        let _ = library_db::set_collection_items(root, collection_id, &[item_id], true);
    }
    Ok(key)
}

fn zotero_import(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let directory = args
        .get("zotero_dir")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 zotero_dir"))?;
    let directory = resolve_import_path(root, directory)?;
    let options = zotero::Options {
        skip_existing: args
            .get("skip_existing")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        dry_run: args
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        limit: args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|value| value as usize),
        annotations: args
            .get("annotations")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        merge_existing: args
            .get("merge_existing")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    let report = zotero::import(root, &directory, &options)?;
    let dry_run = report.dry_run;
    let value = json!({
        "items": report.items,
        "merged": report.merged,
        "skipped_existing": report.skipped_existing,
        "collections": report.collections,
        "notes": report.notes,
        "annotations": report.annotations,
        "pdfs": report.pdfs,
        "attachments": report.attachments,
        "errors": report.errors.iter().take(20).collect::<Vec<_>>(),
        "error_count": report.errors.len(),
        "dry_run": dry_run,
    });
    let summary = format!(
        "Zotero 迁移：{} 条，跳过 {}，集合 {}，批注 {}",
        report.items, report.skipped_existing, report.collections, report.annotations
    );
    Ok(if dry_run {
        ToolOutcome::ok(value, summary)
    } else {
        ToolOutcome::changed(value, summary)
    })
}

fn add_tags(root: &Path, key: &str, tags: &[String]) -> Result<()> {
    let library = open_library(root)?;
    let item = library
        .items
        .iter()
        .find(|item| item.key == key)
        .ok_or_else(|| anyhow!("找不到条目 {key}"))?;
    let mut fields = ItemFields::from_item(item);
    for tag in tags {
        if !fields.tags.iter().any(|existing| existing == tag) {
            fields.tags.push(tag.clone());
        }
    }
    library_db::update_item(root, item.id, &item.key, &fields)
}

fn sanitize_key(raw: &str) -> String {
    let mut output = String::new();
    for character in raw.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            output.push(character.to_ascii_lowercase());
        } else if !output.ends_with('-') {
            output.push('-');
        }
    }
    let output = output.trim_matches('-').to_string();
    if output.is_empty() {
        "item".to_string()
    } else {
        output.chars().take(64).collect()
    }
}

fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment")
        .to_string()
}
