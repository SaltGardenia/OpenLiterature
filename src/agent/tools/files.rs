//! Workspace file tools and citation-file checks (BibTeX + LaTeX).

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::data::{formats, library_db};

use super::{ToolOutcome, resolve_allowed_path, truncate};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "file_list",
                "description": "List files under the library root or a configured allowed root. Use it to find templates, LaTeX sources, .bib files and exported notes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "directory": {"type": "string", "description": "Defaults to the library root."},
                        "recursive": {"type": "boolean", "default": true},
                        "pattern": {"type": "string", "description": "Case-insensitive substring or extension filter, e.g. '.tex' or 'related'."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 2000, "default": 500}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "file_read",
                "description": "Read a UTF-8 text file inside the library or an allowed root. Refuses binary files and very large files.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "max_chars": {"type": "integer", "minimum": 1000, "maximum": 500000, "default": 60000}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "file_write",
                "description": "Write UTF-8 text inside the library or an allowed root. mode=replace overwrites, mode=append adds a section.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "content": {"type": "string"},
                        "mode": {"type": "string", "enum": ["replace", "append"], "default": "replace"}
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "file_move",
                "description": "Move or rename a file inside the allowed roots.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "from": {"type": "string"},
                        "to": {"type": "string"}
                    },
                    "required": ["from", "to"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "file_search",
                "description": "Search text files for a substring and return matching lines with file and line number.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "directory": {"type": "string"},
                        "extensions": {"type": "array", "items": {"type": "string"}, "description": "Optional extensions such as ['tex','bib','md']."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                        "case_sensitive": {"type": "boolean", "default": false}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "bibtex_check",
                "description": "Check a .bib file or inline BibTeX: entry count, duplicate keys, duplicate DOIs, missing title/author/year and malformed entries.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "text": {"type": "string"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "bibtex_transform",
                "description": "Merge, deduplicate or rename keys in BibTeX files. Use it before submitting a paper or when consolidating multiple .bib exports.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["merge", "dedupe", "rename_keys"], "default": "merge"},
                        "paths": {"type": "array", "items": {"type": "string"}},
                        "text": {"type": "string"},
                        "output_path": {"type": "string"},
                        "pattern": {"type": "string", "default": "{author}{year}{title}", "description": "For rename_keys: {author}, {year}, {title}, {key}."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "latex_check",
                "description": "Check LaTeX citation consistency between a .tex file and a .bib file: cited-but-missing keys, unused entries, duplicate keys and entries missing required fields.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tex_path": {"type": "string"},
                        "bib_path": {"type": "string"}
                    },
                    "required": ["tex_path", "bib_path"]
                }
            }
        }),
    ]
}

pub fn execute(
    root: &Path,
    _selected: Option<i64>,
    name: &str,
    args: &Value,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "file_list" => file_list(root, args),
        "file_read" => file_read(root, args),
        "file_write" => file_write(root, args),
        "file_move" => file_move(root, args),
        "file_search" => file_search(root, args),
        "bibtex_check" => bibtex_check(root, args),
        "bibtex_transform" => bibtex_transform(root, args),
        "latex_check" => latex_check(root, args),
        _ => return None,
    };
    Some(result)
}

fn file_list(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let directory = match args.get("directory").and_then(Value::as_str) {
        Some(raw) => resolve_allowed_path(root, raw, false)?,
        None => root.to_path_buf(),
    };
    if !directory.is_dir() {
        bail!("不是目录：{}", directory.display());
    }
    let recursive = args
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(500)
        .clamp(1, 2000) as usize;
    let mut files = Vec::new();
    collect_files(&directory, recursive, 0, &mut files);
    files.sort();
    let mut entries = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        if !pattern.is_empty()
            && !relative.to_lowercase().contains(&pattern)
            && !path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    format!(".{}", extension.to_lowercase()).contains(&pattern)
                })
        {
            continue;
        }
        let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        entries.push(json!({"path": relative, "bytes": size}));
        if entries.len() >= limit {
            break;
        }
    }
    Ok(ToolOutcome::ok(
        json!({"files": entries, "returned": entries.len()}),
        format!("{} 个文件", entries.len()),
    ))
}

fn collect_files(directory: &Path, recursive: bool, depth: usize, output: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if recursive {
                collect_files(&path, recursive, depth + 1, output);
            }
        } else if path.is_file() {
            output.push(path);
        }
    }
}

fn file_read(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 path"))?;
    let path = resolve_allowed_path(root, raw, false)?;
    if !path.is_file() {
        bail!("文件不存在：{}", path.display());
    }
    if is_binary(&path)? {
        bail!("拒绝读取二进制文件：{}", path.display());
    }
    let text = fs::read_to_string(&path)?;
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .unwrap_or(60_000)
        .clamp(1000, 500_000) as usize;
    let content = truncate(&text, max_chars);
    Ok(ToolOutcome::ok(
        json!({
            "path": path.display().to_string(),
            "chars": text.chars().count(),
            "truncated": text.chars().count() > max_chars,
            "content": content,
        }),
        format!("读取 {} 字符", content.chars().count()),
    ))
}

fn is_binary(path: &Path) -> Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut buffer = [0u8; 4096];
    use std::io::Read;
    let read = file.read(&mut buffer)?;
    Ok(buffer[..read].contains(&0))
}

fn file_write(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 path"))?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 content"))?;
    let path = resolve_allowed_path(root, raw, true)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        name,
        "library.sqlite" | "metadata.json" | ".annotations.json"
    ) || extension == "pdf"
    {
        bail!("拒绝用文本工具覆盖数据文件：{}", path.display());
    }
    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("replace");
    let next = if mode == "append" {
        let existing = fs::read_to_string(&path).unwrap_or_default();
        if existing.trim().is_empty() {
            content.to_string()
        } else {
            format!("{}\n\n{}", existing.trim_end(), content.trim_start())
        }
    } else {
        content.to_string()
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &next)?;
    Ok(ToolOutcome::changed(
        json!({"path": path.display().to_string(), "chars": next.chars().count(), "mode": mode}),
        "已写入文件",
    ))
}

fn file_move(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let from = args
        .get("from")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 from"))?;
    let to = args
        .get("to")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 to"))?;
    let from = resolve_allowed_path(root, from, false)?;
    let to = resolve_allowed_path(root, to, true)?;
    for path in [&from, &to] {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if matches!(
            name,
            "library.sqlite" | "metadata.json" | ".annotations.json"
        ) {
            bail!("拒绝移动数据文件：{}", path.display());
        }
    }
    if to.exists() {
        bail!("目标已存在：{}", to.display());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if from.is_dir() && library_db::is_inside_items(root, &from) {
        library_db::move_tree(root, &from, &to)?;
    } else {
        fs::rename(&from, &to)
            .with_context(|| format!("moving {} to {}", from.display(), to.display()))?;
        if from.is_file() {
            let _ = library_db::detach_file_path(root, &from);
        }
    }
    Ok(ToolOutcome::changed(
        json!({"from": from.display().to_string(), "to": to.display().to_string()}),
        "已移动文件",
    ))
}

fn file_search(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    if query.is_empty() {
        bail!("query 不能为空");
    }
    let directory = match args.get("directory").and_then(Value::as_str) {
        Some(raw) => resolve_allowed_path(root, raw, false)?,
        None => root.to_path_buf(),
    };
    let extensions: Vec<String> = args
        .get("extensions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|value| value.trim_start_matches('.').to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let case_sensitive = args
        .get("case_sensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 500) as usize;
    let mut files = Vec::new();
    collect_files(&directory, true, 0, &mut files);
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let mut matches = Vec::new();
    'files: for path in files {
        if !extensions.is_empty()
            && !path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extensions
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(extension))
                })
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            let haystack = if case_sensitive {
                line.to_string()
            } else {
                line.to_lowercase()
            };
            if haystack.contains(&needle) {
                matches.push(json!({
                    "path": path.strip_prefix(root).unwrap_or(&path).display().to_string(),
                    "line": number + 1,
                    "text": truncate(line.trim(), 300),
                }));
                if matches.len() >= limit {
                    break 'files;
                }
            }
        }
    }
    Ok(ToolOutcome::ok(
        json!({"matches": matches, "returned": matches.len()}),
        format!("{} 处匹配", matches.len()),
    ))
}

// ---------------------------------------------------------------------------
// Citation files

/// Citation checks are read-only and commonly point at a LaTeX project outside
/// the library, so they accept any existing file.
fn resolve_citation_path(root: &Path, raw: &str) -> Result<PathBuf> {
    match resolve_allowed_path(root, raw, false) {
        Ok(path) => Ok(path),
        Err(_) => {
            let path = if let Some(rest) = raw.trim().strip_prefix("~/") {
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
            if !path.is_file() {
                bail!("文件不存在：{}", path.display());
            }
            Ok(path.canonicalize().unwrap_or(path))
        }
    }
}

fn read_source(
    root: &Path,
    args: &Value,
    path_key: &str,
    text_key: &str,
) -> Result<(String, Option<PathBuf>)> {
    if let Some(raw) = args.get(path_key).and_then(Value::as_str) {
        let path = resolve_citation_path(root, raw)?;
        return Ok((fs::read_to_string(&path)?, Some(path)));
    }
    if let Some(text) = args.get(text_key).and_then(Value::as_str) {
        return Ok((text.to_string(), None));
    }
    bail!("需要 {path_key} 或 {text_key}")
}

fn bibtex_check(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let (text, path) = read_source(root, args, "path", "text")?;
    let records = formats::parse_bibtex(&text)?;
    let mut key_counts: HashMap<String, usize> = HashMap::new();
    let mut doi_counts: HashMap<String, usize> = HashMap::new();
    let mut missing = Vec::new();
    for record in &records {
        if let Some(key) = &record.key {
            *key_counts.entry(key.clone()).or_default() += 1;
        }
        if !record.doi.is_empty() {
            *doi_counts.entry(record.doi.to_lowercase()).or_default() += 1;
        }
        let mut fields = Vec::new();
        if record.title.trim().is_empty() {
            fields.push("title");
        }
        if record.creators.is_empty() {
            fields.push("author");
        }
        if record.date.trim().is_empty() {
            fields.push("year");
        }
        if !fields.is_empty() {
            missing.push(json!({"key": record.key, "title": record.title, "missing": fields}));
        }
    }
    let duplicate_keys: Vec<Value> = key_counts
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(key, count)| json!({"key": key, "count": count}))
        .collect();
    let duplicate_dois: Vec<Value> = doi_counts
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(doi, count)| json!({"doi": doi, "count": count}))
        .collect();
    Ok(ToolOutcome::ok(
        json!({
            "path": path.map(|path| path.display().to_string()),
            "entries": records.len(),
            "duplicate_keys": duplicate_keys,
            "duplicate_dois": duplicate_dois,
            "missing_required": missing,
        }),
        format!(
            "{} 条，{} 个重复 key，{} 条字段缺失",
            records.len(),
            duplicate_keys.len(),
            missing.len()
        ),
    ))
}

fn bibtex_transform(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("merge");
    let mut records = Vec::new();
    if let Some(paths) = args.get("paths").and_then(Value::as_array) {
        for path in paths.iter().filter_map(Value::as_str) {
            let path = resolve_citation_path(root, path)?;
            let text = fs::read_to_string(&path)?;
            records.extend(formats::parse_bibtex(&text)?);
        }
    }
    if let Some(text) = args.get("text").and_then(Value::as_str) {
        records.extend(formats::parse_bibtex(text)?);
    }
    if records.is_empty() {
        bail!("没有可处理的 BibTeX 记录");
    }
    let before = records.len();
    if action != "rename_keys" {
        let mut seen_doi: HashSet<String> = HashSet::new();
        let mut seen_title: HashSet<String> = HashSet::new();
        records.retain(|record| {
            let doi = record.doi.to_ascii_lowercase();
            let title: String = record
                .title
                .chars()
                .filter(|character| character.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            let duplicate = (!doi.is_empty() && !seen_doi.insert(doi))
                || (!title.is_empty() && !seen_title.insert(title));
            !duplicate
        });
    }
    if action == "rename_keys" {
        let pattern = args
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or("{author}{year}{title}");
        let mut used: HashSet<String> = HashSet::new();
        for record in &mut records {
            let author = record
                .creators
                .first()
                .map(|(_, last)| last.to_ascii_lowercase())
                .unwrap_or_default();
            let author: String = author
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .collect();
            let year = record.date.get(..4).unwrap_or_default();
            let title = record
                .title
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let title: String = title
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .collect();
            let mut key = pattern
                .replace("{author}", &author)
                .replace("{year}", year)
                .replace("{title}", &title)
                .replace("{key}", record.key.as_deref().unwrap_or("entry"));
            if key.is_empty() {
                key = "entry".to_string();
            }
            let base = key.clone();
            let mut counter = 2;
            while !used.insert(key.clone()) {
                key = format!("{base}{counter}");
                counter += 1;
            }
            record.key = Some(key);
        }
    }
    let output = formats::records_to_bibtex(&records);
    let path = match args.get("output_path").and_then(Value::as_str) {
        Some(raw) => resolve_allowed_path(root, raw, true)?,
        None => root.join("exports").join("transformed.bib"),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &output)?;
    Ok(ToolOutcome::ok(
        json!({
            "path": path.display().to_string(),
            "input": before,
            "output": records.len(),
            "action": action,
        }),
        format!("BibTeX {}：{} -> {} 条", action, before, records.len()),
    ))
}

fn latex_check(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let tex_path = args
        .get("tex_path")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 tex_path"))?;
    let bib_path = args
        .get("bib_path")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 bib_path"))?;
    let tex_path = resolve_citation_path(root, tex_path)?;
    let bib_path = resolve_citation_path(root, bib_path)?;
    let tex = fs::read_to_string(&tex_path)?;
    let bib = fs::read_to_string(&bib_path)?;
    let cited = latex_citation_keys(&tex);
    let defined = formats::bibtex_keys(&bib);
    let records = formats::parse_bibtex(&bib)?;
    let mut missing: Vec<String> = cited
        .iter()
        .filter(|key| !defined.contains(*key))
        .cloned()
        .collect();
    let mut unused: Vec<String> = defined
        .iter()
        .filter(|key| !cited.contains(*key))
        .cloned()
        .collect();
    missing.sort();
    unused.sort();
    let mut missing_fields = Vec::new();
    for record in &records {
        let mut fields = Vec::new();
        if record.title.trim().is_empty() {
            fields.push("title");
        }
        if record.creators.is_empty() {
            fields.push("author");
        }
        if record.date.trim().is_empty() {
            fields.push("year");
        }
        if !fields.is_empty() {
            missing_fields.push(json!({"key": record.key, "missing": fields}));
        }
    }
    Ok(ToolOutcome::ok(
        json!({
            "tex": tex_path.display().to_string(),
            "bib": bib_path.display().to_string(),
            "cited": cited.len(),
            "defined": defined.len(),
            "missing_in_bib": missing,
            "unused_in_tex": unused,
            "missing_fields": missing_fields,
        }),
        format!(
            "引用 {} 个，定义 {} 个，缺失 {}，未引用 {}",
            cited.len(),
            defined.len(),
            missing.len(),
            unused.len()
        ),
    ))
}

fn latex_citation_keys(text: &str) -> HashSet<String> {
    let cleaned = strip_tex_comments(text);
    let commands = [
        "cite",
        "citep",
        "citet",
        "citealp",
        "citealt",
        "citeauthor",
        "citeyear",
        "citeyearpar",
        "autocite",
        "parencite",
        "textcite",
        "footcite",
        "nocite",
        "bibitem",
    ];
    let mut keys = HashSet::new();
    let bytes = cleaned.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\\' {
            index += 1;
            continue;
        }
        index += 1;
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphabetic() || bytes[index] == b'*') {
            index += 1;
        }
        let command = &cleaned[start..index];
        let command = command.trim_end_matches('*');
        if !commands.contains(&command) {
            continue;
        }
        // Skip optional arguments such as [p. 3] or [see][p. 3].
        loop {
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && bytes[index] == b'[' {
                let mut depth = 1;
                index += 1;
                while index < bytes.len() && depth > 0 {
                    match bytes[index] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    index += 1;
                }
                continue;
            }
            break;
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'{' {
            let mut depth = 1;
            index += 1;
            let body_start = index;
            while index < bytes.len() && depth > 0 {
                match bytes[index] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                index += 1;
            }
            let body = &cleaned[body_start..index.saturating_sub(1)];
            for key in body.split(',') {
                let key = key.trim();
                if !key.is_empty() && key != "*" {
                    keys.insert(key.to_string());
                }
            }
        }
    }
    keys
}

fn strip_tex_comments(text: &str) -> String {
    text.lines()
        .map(|line| {
            let mut output = String::new();
            let mut escaped = false;
            for character in line.chars() {
                if character == '%' && !escaped {
                    break;
                }
                escaped = character == '\\' && !escaped;
                if character != '\\' {
                    escaped = false;
                }
                output.push(character);
            }
            output
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[allow(dead_code)]
fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}
