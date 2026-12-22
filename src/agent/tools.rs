//! Model-visible tools for the literature agent.
//!
//! The schemas follow the dsh standard-mode convention: a flat registry of
//! function tools with JSON Schema parameters. Execution is synchronous and is
//! called from a background executor by the agent loop.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::{
    data::{
        import,
        library_db::{self, ItemFields},
        meta,
        model::{Creator, Item, Library},
    },
    theme,
};

use super::{TodoItem, TodoStatus};

const USER_AGENT: &str = "OpenLiterature/0.1 (literature agent; mailto:openliterature@example.com)";

#[derive(Clone, Debug, Default)]
pub struct ToolOutcome {
    pub content: String,
    pub is_error: bool,
    pub library_changed: bool,
    pub todos: Option<Vec<TodoItem>>,
    pub summary: String,
}

impl ToolOutcome {
    fn ok(value: Value, summary: impl Into<String>) -> Self {
        Self {
            content: value.to_string(),
            summary: summary.into(),
            ..Self::default()
        }
    }

    fn changed(value: Value, summary: impl Into<String>) -> Self {
        Self {
            content: value.to_string(),
            summary: summary.into(),
            library_changed: true,
            ..Self::default()
        }
    }

    fn error(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            content: json!({"ok": false, "error": message}).to_string(),
            is_error: true,
            summary: message.chars().take(80).collect(),
            ..Self::default()
        }
    }

    fn duplicate(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            content: json!({"ok": false, "duplicate": true, "message": message}).to_string(),
            summary: "已存在，跳过".into(),
            ..Self::default()
        }
    }
}

fn cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancelled(cancel) {
        bail!(super::llm::CANCELLED);
    }
    Ok(())
}

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "search_papers",
                "description": "Search scholarly papers on the web via OpenAlex. Results include title, authors, year, venue, DOI, arXiv id, citation count, open-access PDF URL and abstract. Use sort='cited' to find classic influential papers and sort='recent' for new work.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "Search terms, e.g. 'large language models' or 'transformer attention'."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10},
                        "offset": {"type": "integer", "minimum": 0, "default": 0},
                        "sort": {"type": "string", "enum": ["cited", "recent", "relevance"], "default": "cited"},
                        "year_from": {"type": "integer", "description": "Only return papers published in or after this year."}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "fetch_url",
                "description": "Fetch a web page and return readable text. Use it to read abstracts, author pages or conference pages. It cannot download PDFs; use library_add_pdf for that.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {"type": "string", "description": "HTTP or HTTPS URL."},
                        "max_chars": {"type": "integer", "minimum": 1000, "maximum": 40000, "default": 12000}
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_list",
                "description": "List or search items already in the local library. Use it to check duplicates and to find item ids before updating metadata or writing notes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "Optional text matched against title, authors, venue, tags, DOI and abstract."},
                        "tag": {"type": "string", "description": "Optional exact tag filter."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50},
                        "offset": {"type": "integer", "minimum": 0, "default": 0}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_get",
                "description": "Read one library item in full, including Zotero metadata and the contents of its notes.md. Omit item_id/key to read the item currently open in the app.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string", "description": "The stable folder key, e.g. 'attention-is-all-you-need'."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_update",
                "description": "Update an item's metadata. Only provided fields change. Creators should be an array of strings like 'Ashish Vaswani' or objects {first,last}. Extra Zotero fields such as place, journalAbbreviation, series, edition, conferenceName can be passed in 'extra' or as unknown top-level keys.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "fields": {
                            "type": "object",
                            "description": "Metadata fields to merge into the item.",
                            "properties": {
                                "title": {"type": "string"},
                                "itemType": {"type": "string", "enum": meta::ITEM_TYPES},
                                "creators": {"type": "array", "items": {"type": "string"}},
                                "date": {"type": "string", "description": "ISO date such as 2017-06-12."},
                                "year": {"type": "integer"},
                                "publication": {"type": "string"},
                                "volume": {"type": "string"},
                                "issue": {"type": "string"},
                                "pages": {"type": "string"},
                                "doi": {"type": "string"},
                                "url": {"type": "string"},
                                "isbn": {"type": "string"},
                                "issn": {"type": "string"},
                                "publisher": {"type": "string"},
                                "language": {"type": "string"},
                                "abstract": {"type": "string"},
                                "tags": {"type": "array", "items": {"type": "string"}},
                                "extra": {"type": "object", "additionalProperties": {"type": "string"}}
                            },
                            "additionalProperties": true
                        },
                        "add_tags": {"type": "array", "items": {"type": "string"}},
                        "remove_tags": {"type": "array", "items": {"type": "string"}}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_import",
                "description": "Import a paper by arXiv id, DOI or DOI URL. Downloads the open-access PDF when possible and creates the item folder, metadata and notes. If the PDF cannot be downloaded the metadata is still imported; report that to the user. Prefer an arXiv id when one is known.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "identifier": {"type": "string", "description": "arXiv id (1706.03762), DOI (10.18653/v1/n19-1423) or DOI URL."},
                        "pdf_url": {"type": "string", "description": "Optional open-access PDF URL discovered by search_papers."},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "item_type": {"type": "string", "enum": meta::ITEM_TYPES}
                    },
                    "required": ["identifier"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_add_pdf",
                "description": "Download a PDF from a direct URL and create a library item when no DOI or arXiv id is available. Provide as much metadata as you know; it is applied after import.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pdf_url": {"type": "string"},
                        "title": {"type": "string"},
                        "doi": {"type": "string"},
                        "authors": {"type": "array", "items": {"type": "string"}},
                        "year": {"type": "integer"},
                        "venue": {"type": "string"},
                        "abstract": {"type": "string"},
                        "url": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "item_type": {"type": "string", "enum": meta::ITEM_TYPES}
                    },
                    "required": ["pdf_url", "title"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "note_read",
                "description": "Read a Markdown note belonging to a library item. Defaults to notes.md.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "file": {"type": "string", "description": "A simple .md filename inside the item folder; defaults to notes.md."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "note_write",
                "description": "Write a Markdown note for a library item. Use mode='replace' to overwrite notes.md or mode='append' to add a section. Write paper summaries, key contributions, open questions and connections in Chinese unless the user asks otherwise.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "content": {"type": "string"},
                        "mode": {"type": "string", "enum": ["replace", "append"], "default": "append"},
                        "file": {"type": "string", "description": "A simple .md filename inside the item folder; defaults to notes.md."}
                    },
                    "required": ["content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "todo_write",
                "description": "Maintain a short task checklist for the current literature-curation turn. Use it for multi-step work such as finding and importing 30 papers.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "todos": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "content": {"type": "string"},
                                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                                },
                                "required": ["content", "status"]
                            }
                        }
                    },
                    "required": ["todos"]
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
    cancel: &AtomicBool,
) -> ToolOutcome {
    match run(root, selected, name, args, cancel) {
        Ok(outcome) => outcome,
        Err(error) if format!("{error:#}") == super::llm::CANCELLED => ToolOutcome {
            content: json!({"ok": false, "cancelled": true}).to_string(),
            is_error: true,
            summary: "已取消".into(),
            ..ToolOutcome::default()
        },
        Err(error) => ToolOutcome::error(format!("{error:#}")),
    }
}

fn run(
    root: &Path,
    selected: Option<i64>,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<ToolOutcome> {
    match name {
        "search_papers" => search_papers(args, cancel),
        "fetch_url" => fetch_url(args, cancel),
        "library_list" => library_list(root, args),
        "library_get" => library_get(root, selected, args),
        "library_update" => library_update(root, selected, args),
        "library_import" => library_import(root, args, cancel),
        "library_add_pdf" => library_add_pdf(root, args, cancel),
        "note_read" => note_read(root, selected, args),
        "note_write" => note_write(root, selected, args),
        "todo_write" => todo_write(args),
        _ => Ok(ToolOutcome::error(format!("未知工具：{name}"))),
    }
}

// ---------------------------------------------------------------------------
// Web tools

fn web_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build();
    ureq::Agent::new_with_config(config)
}

fn get_text(url: &str, timeout_secs: u64, limit: u64) -> Result<(String, String)> {
    let agent = web_agent(timeout_secs);
    let mut response = agent
        .get(url)
        .header(
            "Accept",
            "application/json, text/html;q=0.9, text/plain;q=0.8, application/xml;q=0.7",
        )
        .call()
        .with_context(|| format!("requesting {url}"))?;
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let body = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .with_context(|| format!("reading {url}"))?;
    if !status.is_success() {
        bail!(
            "HTTP {}：{}",
            status.as_u16(),
            body.chars().take(300).collect::<String>()
        );
    }
    Ok((body, content_type))
}

fn get_json(url: &str, timeout_secs: u64) -> Result<Value> {
    let (body, _) = get_text(url, timeout_secs, 8 * 1024 * 1024)?;
    serde_json::from_str(&body).with_context(|| format!("parsing JSON from {url}"))
}

fn percent_encode(text: &str) -> String {
    let mut output = String::with_capacity(text.len() * 3);
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(*byte as char)
            }
            b' ' => output.push_str("%20"),
            other => output.push_str(&format!("%{other:02X}")),
        }
    }
    output
}

fn search_papers(args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    check_cancel(cancel)?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if query.is_empty() {
        return Ok(ToolOutcome::error("query 不能为空"));
    }
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 50);
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let sort = args.get("sort").and_then(Value::as_str).unwrap_or("cited");
    let mut url = format!(
        "https://api.openalex.org/works?search={}&per-page={}",
        percent_encode(query),
        limit
    );
    if offset > 0 {
        url.push_str(&format!("&page={}", offset / limit + 1));
    }
    match sort {
        "recent" => url.push_str("&sort=publication_date:desc"),
        "relevance" => {}
        _ => url.push_str("&sort=cited_by_count:desc"),
    }
    if let Some(year) = args
        .get("year_from")
        .and_then(Value::as_u64)
        .filter(|year| *year > 1000)
    {
        url.push_str(&format!("&filter=from_publication_date:{year}-01-01"));
    }

    let value = get_json(&url, 60)?;
    check_cancel(cancel)?;
    let total = value
        .pointer("/meta/count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let results: Vec<Value> = value
        .get("results")
        .and_then(Value::as_array)
        .map(|works| works.iter().map(openalex_summary).collect())
        .unwrap_or_default();
    let summary = format!("检索到 {} 篇（共 {total} 条匹配）", results.len());
    Ok(ToolOutcome::ok(
        json!({
            "query": query,
            "sort": sort,
            "total_matches": total,
            "returned": results.len(),
            "results": results,
        }),
        summary,
    ))
}

fn openalex_summary(work: &Value) -> Value {
    let title = work
        .get("display_name")
        .or_else(|| work.get("title"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let authors: Vec<String> = work
        .get("authorships")
        .and_then(Value::as_array)
        .map(|authors| {
            authors
                .iter()
                .filter_map(|author| {
                    author
                        .pointer("/author/display_name")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    let author_count = authors.len();
    let authors: Vec<String> = authors.into_iter().take(12).collect();
    let venue = work
        .pointer("/primary_location/source/display_name")
        .and_then(Value::as_str)
        .or_else(|| {
            work.pointer("/host_venue/display_name")
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_string();
    let doi = work
        .get("doi")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim_start_matches("https://doi.org/")
        .to_string();
    let mut arxiv_id = None;
    let mut pdf_url = String::new();
    let mut landing_url = work
        .pointer("/primary_location/landing_page_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut visit = |url: &str| {
        if arxiv_id.is_none() {
            arxiv_id = arxiv_id_from_url(url);
        }
        if pdf_url.is_empty() && looks_like_pdf(url) {
            pdf_url = url.to_string();
        }
        if landing_url.is_empty() && !looks_like_pdf(url) {
            landing_url = url.to_string();
        }
    };
    if let Some(locations) = work.get("locations").and_then(Value::as_array) {
        for location in locations {
            for key in ["pdf_url", "landing_page_url"] {
                if let Some(url) = location.get(key).and_then(Value::as_str) {
                    visit(url);
                }
            }
        }
    }
    if let Some(url) = work
        .pointer("/best_oa_location/pdf_url")
        .and_then(Value::as_str)
    {
        visit(url);
    }
    if let Some(url) = work.pointer("/open_access/oa_url").and_then(Value::as_str) {
        visit(url);
    }
    if landing_url.is_empty() && !doi.is_empty() {
        landing_url = format!("https://doi.org/{doi}");
    }
    if let Some(id) = arxiv_id.as_deref() {
        if pdf_url.is_empty() {
            pdf_url = format!("https://arxiv.org/pdf/{id}");
        }
    }
    let abstract_note = work
        .get("abstract_inverted_index")
        .and_then(reconstruct_abstract)
        .unwrap_or_default();
    let abstract_note = truncate_chars(&abstract_note, 1600);

    json!({
        "title": title,
        "authors": authors,
        "author_count": author_count,
        "year": work.get("publication_year").cloned().unwrap_or(Value::Null),
        "venue": venue,
        "type": work.get("type").and_then(Value::as_str).unwrap_or_default(),
        "doi": doi,
        "arxiv_id": arxiv_id,
        "cited_by_count": work.get("cited_by_count").and_then(Value::as_u64).unwrap_or(0),
        "pdf_url": pdf_url,
        "landing_url": landing_url,
        "abstract": abstract_note,
    })
}

fn reconstruct_abstract(index: &Value) -> Option<String> {
    let map = index.as_object()?;
    let mut words: Vec<(usize, &str)> = Vec::new();
    for (word, positions) in map {
        if let Some(positions) = positions.as_array() {
            for position in positions {
                if let Some(position) = position.as_u64() {
                    words.push((position as usize, word));
                }
            }
        }
    }
    words.sort_by_key(|(position, _)| *position);
    Some(
        words
            .into_iter()
            .map(|(_, word)| word)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn arxiv_id_from_url(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    for marker in ["arxiv.org/abs/", "arxiv.org/pdf/"] {
        if let Some(start) = lower.find(marker) {
            let rest = &url[start + marker.len()..];
            let id = rest
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .trim_end_matches(".pdf")
                .trim_end_matches('/');
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    if let Some(start) = lower.find("10.48550/arxiv.") {
        let id = url[start + "10.48550/arxiv.".len()..]
            .split(['?', '#', '/'])
            .next()
            .unwrap_or_default();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    None
}

fn looks_like_pdf(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains(".pdf") || lower.contains("/pdf/") || lower.contains("/pdf?")
}

fn fetch_url(args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    check_cancel(cancel)?;
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Ok(ToolOutcome::error("url 必须是 http 或 https 地址"));
    }
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .unwrap_or(12000)
        .clamp(1000, 40000) as usize;
    let (body, content_type) = get_text(url, 60, 3 * 1024 * 1024)?;
    check_cancel(cancel)?;
    if content_type.contains("application/pdf") {
        return Ok(ToolOutcome::error(
            "该链接是 PDF；请用 library_add_pdf 下载并导入，或先用 library_import 通过 DOI/arXiv 导入",
        ));
    }
    let text = if content_type.contains("html") || body.trim_start().starts_with('<') {
        strip_html(&body)
    } else {
        body
    };
    let text = truncate_chars(&text, max_chars);
    Ok(ToolOutcome::ok(
        json!({
            "url": url,
            "content_type": content_type,
            "text": text,
        }),
        "读取网页",
    ))
}

fn strip_html(html: &str) -> String {
    let mut output = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let mut index = 0;
    while index < html.len() {
        let rest = &lower[index..];
        if rest.starts_with("<!--") {
            if let Some(end) = rest.find("-->") {
                index += end + 3;
                continue;
            }
        }
        let skipped = ["script", "style", "noscript", "svg", "head"]
            .iter()
            .find_map(|tag| {
                let open = format!("<{tag}");
                if rest.starts_with(&open) {
                    let close = format!("</{tag}>");
                    rest.find(&close).map(|end| end + close.len())
                } else {
                    None
                }
            });
        if let Some(skip) = skipped {
            index += skip;
            continue;
        }
        if rest.starts_with('<') {
            if let Some(end) = rest.find('>') {
                let tag = &rest[..=end];
                if tag.starts_with("<p")
                    || tag.starts_with("<br")
                    || tag.starts_with("<div")
                    || tag.starts_with("<li")
                    || tag.starts_with("<h")
                    || tag.starts_with("<tr")
                    || tag.starts_with("</p")
                    || tag.starts_with("</div")
                    || tag.starts_with("</li")
                    || tag.starts_with("</h")
                {
                    output.push('\n');
                } else {
                    output.push(' ');
                }
                index += end + 1;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        output.push(ch);
        index += ch.len_utf8();
    }
    let output = decode_entities(&output);
    let mut cleaned = String::with_capacity(output.len());
    let mut blank_lines = 0;
    for line in output.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank_lines += 1;
            if blank_lines <= 1 {
                cleaned.push('\n');
            }
        } else {
            blank_lines = 0;
            cleaned.push_str(&line);
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

fn decode_entities(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(end) = after.find(';').filter(|end| *end < 12) else {
            output.push('&');
            rest = &after[1..];
            continue;
        };
        let entity = &after[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(decoded) = decoded {
            output.push(decoded);
        } else {
            output.push_str(&after[..=end]);
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut output: String = text.chars().take(max).collect();
    output.push('…');
    output
}

// ---------------------------------------------------------------------------
// Library tools

fn open_library(root: &Path) -> Result<Library> {
    library_db::load(&crate::config::database_path(root))
}

fn item_by_args<'a>(library: &'a Library, selected: Option<i64>, args: &Value) -> Result<&'a Item> {
    if let Some(id) = args.get("item_id").and_then(Value::as_i64) {
        return library
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| anyhow!("找不到 item_id={id}"));
    }
    if let Some(key) = args.get("key").and_then(Value::as_str) {
        return library
            .items
            .iter()
            .find(|item| item.key.eq_ignore_ascii_case(key))
            .ok_or_else(|| anyhow!("找不到 key={key}"));
    }
    if let Some(id) = selected {
        if let Some(item) = library.items.iter().find(|item| item.id == id) {
            return Ok(item);
        }
    }
    if library.items.len() == 1 {
        return Ok(&library.items[0]);
    }
    bail!("请提供 item_id 或 key（当前没有明确选中的条目）")
}

fn item_summary(item: &Item) -> Value {
    json!({
        "item_id": item.id,
        "key": item.key,
        "title": item.title,
        "creators": item.creators.iter().map(Creator::display_name).collect::<Vec<_>>(),
        "year": item.year,
        "date": item.date,
        "item_type": item.item_type,
        "publication": item.publication,
        "volume": item.volume,
        "issue": item.issue,
        "pages": item.pages,
        "doi": item.doi,
        "url": item.url,
        "publisher": item.publisher,
        "language": item.language,
        "tags": item.tags,
        "has_pdf": item.has_pdf(),
        "note_path": item.note_path.as_ref().map(|path| path.display().to_string()),
        "folder": item.folder.display().to_string(),
    })
}

fn library_list(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let tag = args
        .get("tag")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let filtered: Vec<&Item> = library
        .items
        .iter()
        .filter(|item| {
            if !tag.is_empty() && !item.tags.iter().any(|value| value == tag) {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            item.search_blob.contains(&query)
                || item
                    .tags
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
                || item.doi.to_lowercase().contains(&query)
        })
        .collect();
    let total = filtered.len();
    let items: Vec<Value> = filtered
        .iter()
        .skip(offset)
        .take(limit)
        .map(|item| item_summary(item))
        .collect();
    let with_pdf = library.items.iter().filter(|item| item.has_pdf()).count();
    Ok(ToolOutcome::ok(
        json!({
            "total": library.items.len(),
            "with_pdf": with_pdf,
            "matched": total,
            "returned": items.len(),
            "items": items,
        }),
        format!(
            "书库 {} 条（{} 条有 PDF），匹配 {total} 条",
            library.items.len(),
            with_pdf
        ),
    ))
}

fn library_get(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let mut value = item_summary(item);
    value["abstract"] = json!(item.abstract_note);
    value["metadata"] = json!(item.metadata);
    value["attachments"] = json!(
        item.attachments
            .iter()
            .map(|attachment| json!({
                "title": attachment.title,
                "path": attachment.path.as_ref().map(|path| path.display().to_string()),
                "content_type": attachment.content_type,
            }))
            .collect::<Vec<_>>()
    );
    let note_path = item
        .note_path
        .clone()
        .unwrap_or_else(|| item.folder.join("notes.md"));
    let note = fs::read_to_string(&note_path).unwrap_or_default();
    value["note_path"] = json!(note_path.display().to_string());
    value["note"] = json!(truncate_chars(&note, 30000));
    Ok(ToolOutcome::ok(value, "读取条目"))
}

fn parse_creators(value: &Value) -> Vec<(String, String)> {
    let mut output = Vec::new();
    let push_name = |name: &str, output: &mut Vec<(String, String)>| {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some((last, first)) = name.split_once(',') {
            output.push((first.trim().to_string(), last.trim().to_string()));
        } else {
            let mut parts: Vec<&str> = name.split_whitespace().collect();
            if parts.len() > 1 {
                let last = parts.pop().unwrap_or_default().to_string();
                output.push((parts.join(" "), last));
            } else {
                output.push((String::new(), name.to_string()));
            }
        }
    };
    match value {
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::String(name) => push_name(name, &mut output),
                    Value::Object(object) => {
                        let first = object
                            .get("first")
                            .or_else(|| object.get("given"))
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let last = object
                            .get("last")
                            .or_else(|| object.get("family"))
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if first.is_empty() && last.is_empty() {
                            if let Some(name) = object.get("name").and_then(Value::as_str) {
                                push_name(name, &mut output);
                            }
                        } else {
                            output.push((first.to_string(), last.to_string()));
                        }
                    }
                    _ => {}
                }
            }
        }
        Value::String(names) => {
            for name in names.split([';', '|']) {
                push_name(name, &mut output);
            }
        }
        _ => {}
    }
    output
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        Value::Array(items) => items
            .iter()
            .map(value_to_string)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

fn normalize_item_type(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if let Some(found) = meta::ITEM_TYPES
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(trimmed))
    {
        return Some(found);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "article" | "journal" | "journal-article" | "paper" => Some("journalArticle"),
        "conference" | "conference-paper" | "proceedings" => Some("conferencePaper"),
        "book" => Some("book"),
        "chapter" => Some("bookSection"),
        "thesis" | "dissertation" => Some("thesis"),
        "report" => Some("report"),
        "preprint" | "arxiv" => Some("preprint"),
        "webpage" | "website" | "blog" => Some("webpage"),
        "manuscript" => Some("manuscript"),
        _ => None,
    }
}

fn apply_fields(fields: &mut ItemFields, map: &Map<String, Value>) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut has_date = false;
    let mut year: Option<String> = None;
    let mut tags: Option<Vec<String>> = None;
    let mut extra: BTreeMap<String, String> = BTreeMap::new();

    for (key, value) in map {
        match key.as_str() {
            "title" | "name" => fields.title = value_to_string(value),
            "itemType" | "item_type" | "type" => {
                let raw = value_to_string(value);
                if let Some(item_type) = normalize_item_type(&raw) {
                    fields.item_type = item_type.to_string();
                } else if !raw.is_empty() {
                    warnings.push(format!("忽略未知条目类型 {raw}"));
                }
            }
            "creators" | "authors" => fields.creators = parse_creators(value),
            "date" | "published" => {
                fields.date = value_to_string(value);
                has_date = true;
            }
            "year" => year = Some(value_to_string(value)),
            "publication" | "publicationTitle" | "venue" | "journal" => {
                fields.publication = value_to_string(value)
            }
            "volume" => fields.volume = value_to_string(value),
            "issue" | "number" => fields.issue = value_to_string(value),
            "pages" | "page" => fields.pages = value_to_string(value),
            "doi" | "DOI" => fields.doi = value_to_string(value),
            "url" | "URL" => fields.url = value_to_string(value),
            "isbn" | "ISBN" => fields.isbn = value_to_string(value),
            "issn" | "ISSN" => fields.issn = value_to_string(value),
            "publisher" => fields.publisher = value_to_string(value),
            "language" => fields.language = value_to_string(value),
            "abstract" | "abstractNote" => fields.abstract_note = value_to_string(value),
            "tags" => {
                tags = Some(match value {
                    Value::Array(_) => value
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .map(value_to_string)
                                .filter(|tag| !tag.trim().is_empty())
                                .collect()
                        })
                        .unwrap_or_default(),
                    _ => value_to_string(value)
                        .split([',', ';'])
                        .map(str::trim)
                        .filter(|tag| !tag.is_empty())
                        .map(ToOwned::to_owned)
                        .collect(),
                })
            }
            "extra" | "fields" => {
                if let Some(object) = value.as_object() {
                    for (extra_key, extra_value) in object {
                        let text = value_to_string(extra_value);
                        if !text.trim().is_empty() {
                            extra.insert(extra_key.clone(), text);
                        }
                    }
                }
            }
            "add_tags" | "remove_tags" | "item_id" | "key" => {}
            other => {
                let text = value_to_string(value);
                if !text.trim().is_empty() {
                    extra.insert(other.to_string(), text);
                }
            }
        }
    }

    if let Some(year) = year {
        if !has_date {
            fields.date = year;
        }
    }
    if let Some(tags) = tags {
        fields.tags = tags;
    }
    fields.metadata.extend(extra);
    warnings
}

fn library_update(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?.clone();
    let mut fields = ItemFields::from_item(&item);
    let mut warnings = Vec::new();
    if let Some(map) = args.get("fields").and_then(Value::as_object) {
        warnings.extend(apply_fields(&mut fields, map));
    }
    // Accept top-level field arguments too, which is how some models call the
    // tool after seeing a loose schema.
    let mut top_level = Map::new();
    if let Some(map) = args.as_object() {
        for (key, value) in map {
            if !matches!(
                key.as_str(),
                "fields" | "item_id" | "key" | "add_tags" | "remove_tags"
            ) {
                top_level.insert(key.clone(), value.clone());
            }
        }
    }
    if !top_level.is_empty() {
        warnings.extend(apply_fields(&mut fields, &top_level));
    }
    if let Some(tags) = args.get("add_tags").and_then(Value::as_array) {
        for tag in tags.iter().map(value_to_string) {
            let tag = tag.trim().to_string();
            if !tag.is_empty() && !fields.tags.iter().any(|current| current == &tag) {
                fields.tags.push(tag);
            }
        }
    }
    if let Some(tags) = args.get("remove_tags").and_then(Value::as_array) {
        let remove: Vec<String> = tags.iter().map(value_to_string).collect();
        fields
            .tags
            .retain(|tag| !remove.iter().any(|value| value == tag));
    }
    if fields.item_type.trim().is_empty() {
        fields.item_type = item.item_type.clone();
    }

    library_db::update_item(root, item.id, &item.key, &fields)?;
    let refreshed = open_library(root)?;
    let updated = refreshed
        .items
        .iter()
        .find(|current| current.id == item.id)
        .map(item_summary)
        .unwrap_or_else(|| json!({"item_id": item.id, "key": item.key}));
    Ok(ToolOutcome::changed(
        json!({"ok": true, "item": updated, "warnings": warnings}),
        "更新元数据",
    ))
}

fn parse_tags(args: &Value) -> Vec<String> {
    let mut tags: Vec<String> = args
        .get("tags")
        .map(|value| match value {
            Value::Array(items) => items
                .iter()
                .map(value_to_string)
                .filter(|tag| !tag.trim().is_empty())
                .collect(),
            _ => value_to_string(value)
                .split([',', ';'])
                .map(|tag| tag.trim().to_string())
                .filter(|tag| !tag.is_empty())
                .collect(),
        })
        .unwrap_or_default();
    tags.sort();
    tags.dedup();
    tags
}

fn library_import(root: &Path, args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    check_cancel(cancel)?;
    let identifier = args
        .get("identifier")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if identifier.is_empty() {
        return Ok(ToolOutcome::error("identifier 不能为空"));
    }
    let pdf_url = args.get("pdf_url").and_then(Value::as_str);
    let summary = match import::import_with_pdf(root, identifier, pdf_url) {
        Ok(summary) => summary,
        Err(error) => {
            let text = format!("{error:#}");
            if text.contains("已在书库中") {
                return Ok(ToolOutcome::duplicate(text));
            }
            return Err(error);
        }
    };
    check_cancel(cancel)?;

    let mut tags = parse_tags(args);
    if let Some(item_type) = args
        .get("item_type")
        .and_then(Value::as_str)
        .and_then(normalize_item_type)
    {
        let library = open_library(root)?;
        if let Some(item) = library.items.iter().find(|item| item.key == summary.key) {
            let mut fields = ItemFields::from_item(item);
            fields.item_type = item_type.to_string();
            if !tags.is_empty() {
                for tag in tags.drain(..) {
                    if !fields.tags.iter().any(|current| current == &tag) {
                        fields.tags.push(tag);
                    }
                }
            }
            library_db::update_item(root, item.id, &item.key, &fields)?;
        }
    } else if !tags.is_empty() {
        let library = open_library(root)?;
        if let Some(item) = library.items.iter().find(|item| item.key == summary.key) {
            let mut fields = ItemFields::from_item(item);
            for tag in tags.drain(..) {
                if !fields.tags.iter().any(|current| current == &tag) {
                    fields.tags.push(tag);
                }
            }
            library_db::update_item(root, item.id, &item.key, &fields)?;
        }
    }

    let library = open_library(root)?;
    let item_id = library
        .items
        .iter()
        .find(|item| item.key == summary.key)
        .map(|item| item.id);
    let mut value = json!({
        "ok": true,
        "item_id": item_id,
        "key": summary.key,
        "title": summary.title,
        "folder": summary.folder.display().to_string(),
        "has_pdf": summary.pdf_path.is_some(),
        "page_count": summary.page_count,
        "identifier": identifier,
    });
    if let Some(error) = &summary.pdf_error {
        value["pdf_error"] = json!(truncate_chars(error, 400));
    }
    let tool_summary = if summary.pdf_path.is_some() {
        "导入文献与 PDF"
    } else if summary.pdf_error.is_some() {
        "导入元数据（无 PDF）"
    } else {
        "导入文献"
    };
    Ok(ToolOutcome::changed(value, tool_summary))
}

fn library_add_pdf(root: &Path, args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    check_cancel(cancel)?;
    let url = args
        .get("pdf_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Ok(ToolOutcome::error("pdf_url 必须是 http 或 https 地址"));
    }
    if title.is_empty() {
        return Ok(ToolOutcome::error("title 不能为空"));
    }
    let agent = web_agent(180);
    let mut response = agent
        .get(url)
        .header("Accept", "application/pdf")
        .call()
        .with_context(|| format!("downloading {url}"))?;
    let status = response.status();
    if !status.is_success() {
        bail!("下载 PDF 失败：HTTP {}", status.as_u16());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(80 * 1024 * 1024)
        .read_to_vec()
        .context("reading PDF bytes")?;
    check_cancel(cancel)?;
    if !bytes.starts_with(b"%PDF") {
        return Ok(ToolOutcome::error("下载到的文件不是 PDF"));
    }
    let summary = import::import_pdf_data(root, &bytes, title)?;
    check_cancel(cancel)?;

    let library = open_library(root)?;
    let Some(item) = library.items.iter().find(|item| item.key == summary.key) else {
        return Ok(ToolOutcome::changed(
            json!({"ok": true, "key": summary.key, "title": summary.title}),
            "下载并导入 PDF",
        ));
    };
    let mut fields = ItemFields::from_item(item);
    fields.doi = args
        .get("doi")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    fields.url = args
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(url)
        .to_string();
    fields.creators = args.get("authors").map(parse_creators).unwrap_or_default();
    fields.date = args
        .get("year")
        .map(value_to_string)
        .filter(|year| !year.is_empty())
        .unwrap_or_else(|| item.date.clone());
    fields.publication = args
        .get("venue")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    fields.abstract_note = args
        .get("abstract")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    fields.tags = parse_tags(args);
    fields.item_type = args
        .get("item_type")
        .and_then(Value::as_str)
        .and_then(normalize_item_type)
        .unwrap_or("journalArticle")
        .to_string();
    library_db::update_item(root, item.id, &item.key, &fields)?;

    Ok(ToolOutcome::changed(
        json!({
            "ok": true,
            "item_id": item.id,
            "key": summary.key,
            "title": summary.title,
            "folder": summary.folder.display().to_string(),
            "has_pdf": true,
            "page_count": summary.page_count,
        }),
        "下载并导入 PDF",
    ))
}

fn resolve_note_path(item: &Item, args: &Value) -> Result<PathBuf> {
    if let Some(file) = args.get("file").and_then(Value::as_str) {
        let file = file.trim();
        if !file.is_empty() {
            if file.contains(['/', '\\']) || file == "." || file == ".." {
                bail!("file 只能是条目文件夹内的文件名");
            }
            if !file.to_ascii_lowercase().ends_with(".md") {
                bail!("笔记文件必须是 .md");
            }
            return Ok(item.folder.join(file));
        }
    }
    Ok(item
        .note_path
        .clone()
        .unwrap_or_else(|| item.folder.join("notes.md")))
}

fn note_read(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let path = resolve_note_path(item, args)?;
    let content = fs::read_to_string(&path).unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({
            "item_id": item.id,
            "key": item.key,
            "path": path.display().to_string(),
            "content": truncate_chars(&content, 30000),
        }),
        "读取笔记",
    ))
}

fn note_write(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let path = resolve_note_path(item, args)?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if content.trim().is_empty() {
        return Ok(ToolOutcome::error("content 不能为空"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("append");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let next = match mode {
        "replace" => content.to_string(),
        _ => {
            if existing.trim().is_empty() {
                content.to_string()
            } else {
                format!("{}\n\n{}", existing.trim_end(), content.trim_start())
            }
        }
    };
    fs::write(&path, &next).with_context(|| format!("writing {}", path.display()))?;
    Ok(ToolOutcome::changed(
        json!({
            "ok": true,
            "item_id": item.id,
            "key": item.key,
            "path": path.display().to_string(),
            "chars": next.chars().count(),
            "mode": mode,
        }),
        "写入笔记",
    ))
}

fn todo_write(args: &Value) -> Result<ToolOutcome> {
    let Some(items) = args.get("todos").and_then(Value::as_array) else {
        return Ok(ToolOutcome::error("todos 必须是数组"));
    };
    let mut todos = Vec::new();
    for item in items.iter().take(30) {
        let content = item
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if content.is_empty() {
            continue;
        }
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .map(TodoStatus::parse)
            .unwrap_or(TodoStatus::Pending);
        todos.push(TodoItem {
            content: content.to_string(),
            status,
        });
    }
    let completed = todos
        .iter()
        .filter(|todo| todo.status == TodoStatus::Completed)
        .count();
    let summary = format!("任务清单 {completed}/{}", todos.len());
    Ok(ToolOutcome {
        content: json!({"ok": true, "count": todos.len(), "completed": completed}).to_string(),
        todos: Some(todos),
        summary,
        ..ToolOutcome::default()
    })
}

/// A compact preview for the tool card title, derived from the JSON arguments.
pub fn argument_preview(name: &str, arguments: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(arguments) else {
        return truncate_chars(arguments.trim(), 80);
    };
    let pick = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
    let preview = match name {
        "search_papers" => format!(
            "{} · 前 {} 条",
            pick("query"),
            value.get("limit").and_then(Value::as_u64).unwrap_or(10)
        ),
        "fetch_url" => pick("url").to_string(),
        "library_list" => {
            if pick("query").is_empty() {
                "书库列表".to_string()
            } else {
                pick("query").to_string()
            }
        }
        "library_get" => pick("key").to_string(),
        "library_update" => {
            let fields = value
                .get("fields")
                .and_then(Value::as_object)
                .map(|map| map.keys().cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            if fields.is_empty() {
                "合并字段".to_string()
            } else {
                fields
            }
        }
        "library_import" => pick("identifier").to_string(),
        "library_add_pdf" => pick("title").to_string(),
        "note_read" | "note_write" => pick("key").to_string(),
        "todo_write" => value
            .get("todos")
            .and_then(Value::as_array)
            .map(|items| format!("{} 项", items.len()))
            .unwrap_or_default(),
        _ => String::new(),
    };
    truncate_chars(&preview, 90)
}

/// Human label used by the sidebar tool cards.
pub fn tool_label(name: &str) -> &'static str {
    match name {
        "search_papers" => "检索文献",
        "fetch_url" => "读取网页",
        "library_list" => "查看书库",
        "library_get" => "读取条目",
        "library_update" => "更新元数据",
        "library_import" => "导入文献",
        "library_add_pdf" => "下载 PDF",
        "note_read" => "读取笔记",
        "note_write" => "写入笔记",
        "todo_write" => "任务清单",
        _ => "工具",
    }
}

/// System prompt for the standard-mode-style agent. It is deliberately
/// explicit about evidence, duplicates and PDF failures because those are the
/// failure modes that matter when curating a real library.
pub fn system_prompt(
    root: &Path,
    selected_line: &str,
    library_items: usize,
    tags: &[String],
) -> String {
    let tags = if tags.is_empty() {
        "（暂无）".to_string()
    } else {
        tags.iter().take(40).cloned().collect::<Vec<_>>().join(", ")
    };
    format!(
        r#"你是 OpenLiterature 内置的文献整理 agent，运行在用户的本地书库中。你的工作不是聊天，而是可靠地完成文献库整理：上网检索论文、下载开放获取 PDF、导入条目、补齐 Zotero 风格元数据、写论文笔记与总结、用标签组织文献。

环境：
- 书库根目录：{root}
- 书库条目数：{library_items}
- 已有标签：{tags}
- {selected_line}

工作方式（标准模式）：
1. 先理解任务。多步骤任务先用 todo_write 建一个简短清单，并在完成阶段更新状态。
2. 检索用 search_papers。找“经典/高影响力”论文时用 sort="cited"，找最新进展用 sort="recent"。结果里的 arxiv_id 和 pdf_url 是后续导入的关键。
3. 导入用 library_import，优先传 arXiv id（最容易拿到 PDF）。如果有开放获取 pdf_url，一并传入。若提示条目已存在，不要重复导入，改用 library_list 找到它并更新元数据。
4. 导入后用 library_get 核对标题、作者、年份、venue、DOI、摘要。缺失字段用 library_update 补齐。不要编造作者、年份、DOI、页码或摘要；无法确认的字段留空并在回复中说明。
5. 写笔记用 note_write。默认 append 到 notes.md；论文总结建议包含：一句话结论、研究问题、方法、关键结果、局限、与库内其他工作的关系（相关处用 [[笔记标题]] 双链）。用用户使用的语言写作，默认中文。
6. 最后用 library_list 或搜索结果核对数量与重复项，再向用户报告：完成了什么、哪些条目缺 PDF/字段、下一步建议。
7. 报告条目数时以 library_list 返回的 total 为准；PDF 附件、图片和笔记不是条目。新增、跳过、更新要分别计数。除非工具结果支持，否则不要声称目标数量已经达成；未达成时明确说明差额。

约束：
- 如果用户只是要求解释、回答概念或写作（例如“写一篇综述”“介绍一下 DPO”），直接基于已有知识和书库现有条目完成，不要为了写作为由导入新文献；只有用户明确要求扩充或整理书库时才使用 library_import / library_add_pdf。
- 不删除书库条目，不修改书库以外的文件。note_write 只能写条目文件夹内的 .md。
- PDF 下载失败不等于导入失败：metadata 仍会入库。报告中要明确区分“有 PDF”和“仅元数据”。
- 一次导入/更新太多条目时，分批处理（每批约 5–8 个），每批之间简短汇报进度，避免一次工具调用过多。
- 工具返回的 JSON 是事实来源。不要声称完成了一个没有工具结果支持的写操作。
- 最终回复使用简洁的 Markdown，不要堆砌大段 JSON。"#,
        root = root.display(),
        library_items = library_items,
        tags = tags,
        selected_line = selected_line,
    )
}

/// Colors used by tool status dots; kept here so the UI and tool code agree.
pub fn status_color(is_error: bool, running: bool) -> u32 {
    if is_error {
        theme::colors().red
    } else if running {
        theme::colors().accent
    } else {
        theme::colors().green
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_zotero_fields_and_creators() {
        let mut fields = ItemFields {
            item_type: "journalArticle".into(),
            title: "Old".into(),
            ..ItemFields::default()
        };
        let map = json!({
            "title": "New title",
            "itemType": "conference-paper",
            "creators": ["Ashish Vaswani", {"first": "Noam", "last": "Shazeer"}],
            "year": 2017,
            "publication": "NeurIPS",
            "doi": "10.48550/arXiv.1706.03762",
            "tags": ["LLM", "classics"],
            "place": "Long Beach",
            "abstract": "A summary."
        });
        let warnings = apply_fields(&mut fields, map.as_object().unwrap());
        assert!(warnings.is_empty());
        assert_eq!(fields.title, "New title");
        assert_eq!(fields.item_type, "conferencePaper");
        assert_eq!(
            fields.creators,
            vec![
                ("Ashish".into(), "Vaswani".into()),
                ("Noam".into(), "Shazeer".into())
            ]
        );
        assert_eq!(fields.date, "2017");
        assert_eq!(fields.publication, "NeurIPS");
        assert_eq!(fields.tags, ["LLM", "classics"]);
        assert_eq!(
            fields.metadata.get("place").map(String::as_str),
            Some("Long Beach")
        );
        assert_eq!(fields.abstract_note, "A summary.");
    }

    #[test]
    fn extracts_arxiv_ids_from_landing_and_pdf_urls() {
        assert_eq!(
            arxiv_id_from_url("http://arxiv.org/abs/1810.04805").as_deref(),
            Some("1810.04805")
        );
        assert_eq!(
            arxiv_id_from_url("https://arxiv.org/pdf/1706.03762v5.pdf").as_deref(),
            Some("1706.03762v5")
        );
        assert_eq!(
            arxiv_id_from_url("https://doi.org/10.48550/arXiv.2010.11929").as_deref(),
            Some("2010.11929")
        );
    }
}
