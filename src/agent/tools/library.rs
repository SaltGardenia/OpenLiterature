//! Library structure tools: collections, tags, reading status, relations,
//! projects, duplicate detection, merging, attachments and exports.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{
    data::{
        formats, library_db,
        model::{Item, Library},
    },
    pdf,
};

use super::{ToolOutcome, item_by_args, open_library, resolve_allowed_path};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "library_stats",
                "description": "Report library health: counts, missing metadata fields, duplicate candidates, collection tree, tag usage, reading status and projects. Start a library check or cleanup task with this tool.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_duplicates",
                "description": "Find duplicate item groups by DOI, arXiv id, URL or normalized title. Use library_merge to combine a group.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                        "query": {"type": "string", "description": "Optional text filter applied to the item title."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_merge",
                "description": "Merge a duplicate item into a target item. Tags, collections, projects, relations, notes and attachments are combined and the source is moved to .trash. Requires confirm=true.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "target_item_id": {"type": "integer"},
                        "target_key": {"type": "string"},
                        "source_item_id": {"type": "integer"},
                        "source_key": {"type": "string"},
                        "confirm": {"type": "boolean", "description": "Must be true; the source item is removed from the library and moved to .trash."}
                    },
                    "required": ["confirm"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_trash",
                "description": "Move one item folder to .trash and remove its index rows. Recoverable but requires confirm=true. Prefer library_merge when the item is a duplicate.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "confirm": {"type": "boolean"}
                    },
                    "required": ["confirm"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "attachment_add",
                "description": "Attach a local file or download a URL into an item folder. Use it for datasets, supplementary material, code archives and extra PDFs.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "path": {"type": "string", "description": "Local file path, relative to the library or inside an allowed root."},
                        "url": {"type": "string", "description": "HTTP/HTTPS URL to download instead of a local path."},
                        "title": {"type": "string"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "attachment_remove",
                "description": "Remove an attachment record from an item. The file is kept on disk for safety.",
                "parameters": {
                    "type": "object",
                    "properties": {"attachment_id": {"type": "integer"}},
                    "required": ["attachment_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "pdf_rename",
                "description": "Rename an item's primary PDF with a readable template. Placeholders: {year}, {author}, {title}, {venue}, {key}. Default: {year}_{author}_{title}.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "pattern": {"type": "string", "default": "{year}_{author}_{title}"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "collection_list",
                "description": "List collections as a tree with direct and total item counts.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "collection_create",
                "description": "Create a collection, optionally under a parent collection. This is how you build a multi-level research classification.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "parent_id": {"type": "integer"}
                    },
                    "required": ["name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "collection_update",
                "description": "Rename a collection or move it under another collection.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "collection_id": {"type": "integer"},
                        "name": {"type": "string"},
                        "parent_id": {"type": ["integer", "null"], "description": "New parent id; use null to move to the root."}
                    },
                    "required": ["collection_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "collection_delete",
                "description": "Delete a collection. Child collections are re-parented, items stay in the library.",
                "parameters": {
                    "type": "object",
                    "properties": {"collection_id": {"type": "integer"}},
                    "required": ["collection_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "collection_items",
                "description": "Add or remove items from a collection. Pass item_ids in batches.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "collection_id": {"type": "integer"},
                        "item_ids": {"type": "array", "items": {"type": "integer"}},
                        "action": {"type": "string", "enum": ["add", "remove"], "default": "add"}
                    },
                    "required": ["collection_id", "item_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "tag_list",
                "description": "List tags with usage counts, optionally filtered by a substring.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 1000, "default": 200}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "tag_rename",
                "description": "Rename a tag. If the target name exists the two tags are merged.",
                "parameters": {
                    "type": "object",
                    "properties": {"old": {"type": "string"}, "new": {"type": "string"}},
                    "required": ["old", "new"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "tag_delete",
                "description": "Delete a tag and remove it from every item.",
                "parameters": {
                    "type": "object",
                    "properties": {"name": {"type": "string"}},
                    "required": ["name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "reading_status_set",
                "description": "Set an item's reading status: to_read, reading, read, important or archived. Empty string clears it.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "status": {"type": "string", "enum": ["to_read", "reading", "read", "important", "archived", ""]}
                    },
                    "required": ["status"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "reading_status_list",
                "description": "List items by reading status, or summarize status counts.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string", "description": "Optional exact status filter."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "relation_add",
                "description": "Create a typed relation between two items. Common kinds: version_of, preprint_of, cites, cited_by, related, code, dataset, project.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "target_item_id": {"type": "integer"},
                        "target_key": {"type": "string"},
                        "kind": {"type": "string"},
                        "note": {"type": "string"}
                    },
                    "required": ["kind"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "relation_remove",
                "description": "Remove a typed relation between two items.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"},
                        "target_item_id": {"type": "integer"},
                        "target_key": {"type": "string"},
                        "kind": {"type": "string"}
                    },
                    "required": ["kind"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_list",
                "description": "List research projects with item counts.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_create",
                "description": "Create a research project that groups items independently of collections.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "description": {"type": "string"}
                    },
                    "required": ["name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_update",
                "description": "Rename a project or change its description/status.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "project_id": {"type": "integer"},
                        "name": {"type": "string"},
                        "description": {"type": "string"},
                        "status": {"type": "string", "enum": ["active", "paused", "archived"]}
                    },
                    "required": ["project_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_delete",
                "description": "Delete a project. Items stay in the library.",
                "parameters": {
                    "type": "object",
                    "properties": {"project_id": {"type": "integer"}},
                    "required": ["project_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_items",
                "description": "Add or remove items from a project.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "project_id": {"type": "integer"},
                        "item_ids": {"type": "array", "items": {"type": "integer"}},
                        "action": {"type": "string", "enum": ["add", "remove"], "default": "add"},
                        "role": {"type": "string", "description": "Optional role such as core, background or method."}
                    },
                    "required": ["project_id", "item_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "citation_format",
                "description": "Format library items as IEEE, ACM or APA references, or return the plain citation line. Useful for manuscripts and reading lists.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "style": {"type": "string", "enum": ["ieee", "acm", "apa", "plain"], "default": "ieee"},
                        "item_ids": {"type": "array", "items": {"type": "integer"}},
                        "collection_id": {"type": "integer"}
                    },
                    "required": ["style"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "library_export",
                "description": "Export the library or a selection as BibTeX, RIS, CSL-JSON or a Markdown knowledge base (one file per item including notes and annotations).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "format": {"type": "string", "enum": ["bibtex", "ris", "csl-json", "markdown"]},
                        "output_path": {"type": "string", "description": "File or directory path. Defaults to exports/ inside the library."},
                        "item_ids": {"type": "array", "items": {"type": "integer"}},
                        "collection_id": {"type": "integer"},
                        "include_notes": {"type": "boolean", "default": true},
                        "include_annotations": {"type": "boolean", "default": true}
                    },
                    "required": ["format"]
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
        "library_stats" => library_stats(root),
        "library_duplicates" => library_duplicates(root, args),
        "library_merge" => library_merge(root, selected, args),
        "library_trash" => library_trash(root, selected, args),
        "attachment_add" => attachment_add(root, selected, args),
        "attachment_remove" => attachment_remove(root, args),
        "pdf_rename" => pdf_rename(root, selected, args),
        "collection_list" => collection_list(root),
        "collection_create" => collection_create(root, args),
        "collection_update" => collection_update(root, args),
        "collection_delete" => collection_delete(root, args),
        "collection_items" => collection_items(root, args),
        "tag_list" => tag_list(root, args),
        "tag_rename" => tag_rename(root, args),
        "tag_delete" => tag_delete(root, args),
        "reading_status_set" => reading_status_set(root, selected, args),
        "reading_status_list" => reading_status_list(root, args),
        "relation_add" => relation_add(root, selected, args),
        "relation_remove" => relation_remove(root, selected, args),
        "project_list" => project_list(root),
        "project_create" => project_create(root, args),
        "project_update" => project_update(root, args),
        "project_delete" => project_delete(root, args),
        "project_items" => project_items(root, args),
        "citation_format" => citation_format(root, args),
        "library_export" => library_export(root, args),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Health and duplicates

fn library_stats(root: &Path) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let mut missing = BTreeMap::<String, usize>::new();
    let fields: [(&str, fn(&Item) -> bool); 8] = [
        ("title", |item| item.title.trim().is_empty()),
        ("authors", |item| item.creators.is_empty()),
        ("doi", |item| item.doi.trim().is_empty()),
        ("publication", |item| item.publication.trim().is_empty()),
        ("year", |item| {
            item.year.is_none() && item.date.trim().is_empty()
        }),
        ("volume", |item| item.volume.trim().is_empty()),
        ("issue", |item| item.issue.trim().is_empty()),
        ("pages", |item| item.pages.trim().is_empty()),
    ];
    for (name, predicate) in fields {
        missing.insert(
            name.to_string(),
            library.items.iter().filter(|item| predicate(item)).count(),
        );
    }
    let mut status_counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in &library.items {
        *status_counts
            .entry(if item.status.is_empty() {
                "unset".to_string()
            } else {
                item.status.clone()
            })
            .or_default() += 1;
    }
    let duplicates = duplicate_groups(&library, None, 20);
    let value = json!({
        "items": library.items.len(),
        "with_pdf": library.items.iter().filter(|item| item.has_pdf()).count(),
        "without_pdf": library.items.iter().filter(|item| !item.has_pdf()).count(),
        "collections": library.collections.len(),
        "tags": library.tags.len(),
        "projects": library.projects.len(),
        "missing": missing,
        "status": status_counts,
        "unfiled": library.stats.unfiled,
        "duplicate_groups": duplicates.iter().take(20).collect::<Vec<_>>(),
        "duplicate_groups_total": duplicates.len(),
        "collections_tree": collection_tree(&library),
        "tag_usage": library.tags.iter().take(100).map(|tag| json!({"tag": tag.name, "count": tag.count})).collect::<Vec<_>>(),
        "orphan_notes": orphan_note_count(&library),
    });
    Ok(ToolOutcome::ok(
        value,
        format!(
            "书库体检：{} 条，{} 组疑似重复",
            library.items.len(),
            duplicates.len()
        ),
    ))
}

fn orphan_note_count(library: &Library) -> usize {
    library
        .items
        .iter()
        .filter(|item| item.note_path.is_none() && item.title.trim().is_empty())
        .count()
}

fn library_duplicates(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 500) as usize;
    let groups = duplicate_groups(&library, Some(&query), limit);
    Ok(ToolOutcome::ok(
        json!({"groups": groups, "total": groups.len()}),
        format!("找到 {} 组疑似重复", groups.len()),
    ))
}

fn duplicate_groups(library: &Library, query: Option<&str>, limit: usize) -> Vec<Value> {
    let mut buckets: HashMap<String, Vec<&Item>> = HashMap::new();
    for item in &library.items {
        if let Some(query) = query {
            if !query.is_empty() && !item.title.to_lowercase().contains(query) {
                continue;
            }
        }
        let mut keys = Vec::new();
        if !item.doi.trim().is_empty() {
            keys.push(format!("doi:{}", item.doi.trim().to_lowercase()));
        }
        if let Some(arxiv) = arxiv_id(&item.url) {
            keys.push(format!("arxiv:{arxiv}"));
        }
        let title = normalize_title(&item.title);
        if title.len() >= 12 {
            keys.push(format!("title:{title}"));
        }
        for key in keys {
            buckets.entry(key).or_default().push(item);
        }
    }
    let mut seen: Vec<Vec<i64>> = Vec::new();
    let mut groups = Vec::new();
    for (reason, items) in buckets {
        if items.len() < 2 {
            continue;
        }
        let ids: Vec<i64> = items.iter().map(|item| item.id).collect();
        if seen.iter().any(|existing| existing == &ids) {
            continue;
        }
        seen.push(ids);
        groups.push(json!({
            "reason": reason,
            "count": items.len(),
            "items": items.iter().map(|item| json!({
                "item_id": item.id,
                "key": item.key,
                "title": item.title,
                "year": item.year,
                "doi": item.doi,
                "has_pdf": item.has_pdf(),
            })).collect::<Vec<_>>(),
        }));
        if groups.len() >= limit {
            break;
        }
    }
    groups.sort_by(|a, b| {
        b["count"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["count"].as_u64().unwrap_or(0))
    });
    groups
}

fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn arxiv_id(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    for marker in ["arxiv.org/abs/", "arxiv.org/pdf/"] {
        if let Some(index) = lower.find(marker) {
            let rest = &url[index + marker.len()..];
            let id = rest
                .split(['?', '#', '/'])
                .next()
                .unwrap_or_default()
                .trim_end_matches(".pdf");
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Merge / trash

fn library_merge(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    if !args
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bail!("合并会移走源条目，必须传 confirm=true");
    }
    let library = open_library(root)?;
    let target = item_from(args, &library, selected, "target_item_id", "target_key")
        .or_else(|_| item_by_args(&library, selected, args))?;
    let source = item_from(args, &library, selected, "source_item_id", "source_key")?;
    let summary = library_db::merge_items(root, target.id, &target.key, source.id, &source.key)?;
    Ok(ToolOutcome::changed(
        json!({
            "target": summary.target_key,
            "source": summary.source_key,
            "tags_added": summary.tags,
            "collections_added": summary.collections,
            "projects_added": summary.projects,
            "relations_added": summary.relations,
            "attachments_added": summary.attachments,
            "note_chars": summary.note_chars,
        }),
        format!("合并到 {}", summary.target_key),
    ))
}

fn library_trash(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    if !args
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bail!("移入回收站需要 confirm=true");
    }
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let destination = library_db::trash_item(root, item.id, &item.key)?;
    Ok(ToolOutcome::changed(
        json!({"trashed": item.key, "path": destination.display().to_string()}),
        "已移入回收站",
    ))
}

// ---------------------------------------------------------------------------
// Attachments and PDF naming

fn attachment_add(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut temporary: Option<tempfile::NamedTempFile> = None;
    let source: PathBuf = if let Some(path) = args.get("path").and_then(Value::as_str) {
        super::import_tools::resolve_import_path(root, path)?
    } else if let Some(url) = args.get("url").and_then(Value::as_str) {
        let bytes = download(url)?;
        let extension = url
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit('.')
            .next()
            .filter(|extension| extension.len() <= 5)
            .unwrap_or("bin");
        let file = tempfile::Builder::new()
            .suffix(&format!(".{extension}"))
            .tempfile()
            .context("creating a temporary download")?;
        fs::write(file.path(), bytes)?;
        temporary = Some(file);
        temporary.as_ref().unwrap().path().to_path_buf()
    } else {
        bail!("需要 path 或 url");
    };
    let (attachment_id, display) =
        library_db::add_attachment(root, item.id, &item.key, &source, title)?;
    drop(temporary);
    Ok(ToolOutcome::changed(
        json!({"attachment_id": attachment_id, "title": display, "item": item.key}),
        "已添加附件",
    ))
}

fn attachment_remove(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let attachment_id = args
        .get("attachment_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 attachment_id"))?;
    let path = library_db::remove_attachment(root, attachment_id)?;
    Ok(ToolOutcome::changed(
        json!({"attachment_id": attachment_id, "kept_file": path}),
        "已移除附件记录",
    ))
}

fn pdf_rename(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .unwrap_or("{year}_{author}_{title}");
    let author = item
        .creators
        .iter()
        .find(|creator| creator.is_author())
        .map(|creator| creator.last_name.clone())
        .unwrap_or_else(|| "Unknown".to_string());
    let name = pattern
        .replace(
            "{year}",
            &item
                .year
                .map(|year| year.to_string())
                .unwrap_or_else(|| "n.d.".into()),
        )
        .replace("{author}", &author)
        .replace("{title}", &item.title)
        .replace("{venue}", &item.publication)
        .replace("{key}", &item.key);
    let name = sanitize_file_name(&name);
    let path = library_db::rename_pdf(root, item.id, &item.key, &name)?;
    Ok(ToolOutcome::changed(
        json!({"path": path, "item": item.key}),
        "已重命名 PDF",
    ))
}

fn sanitize_file_name(name: &str) -> String {
    let mut output = String::new();
    let mut last_sep = false;
    for character in name.chars() {
        let allowed = character.is_alphanumeric() || matches!(character, '-' | '_' | '.');
        if allowed {
            output.push(character);
            last_sep = false;
        } else if !last_sep && !output.is_empty() {
            output.push('_');
            last_sep = true;
        }
        if output.chars().count() >= 120 {
            break;
        }
    }
    output.trim_matches(['_', '.']).to_string()
}

fn download(url: &str) -> Result<Vec<u8>> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        bail!("只支持 HTTP/HTTPS 链接");
    }
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .proxy(crate::net::proxy_from_env())
        .user_agent("OpenLiterature/0.1 (literature agent)")
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent
        .get(url)
        .call()
        .with_context(|| format!("下载 {url}"))?;
    let status = response.status();
    if !status.is_success() {
        bail!("HTTP {}：{url}", status.as_u16());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()
        .context("读取下载内容")?;
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Collections

fn collection_list(root: &Path) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    Ok(ToolOutcome::ok(
        json!({"collections": collection_tree(&library), "total": library.collections.len()}),
        format!("{} 个集合", library.collections.len()),
    ))
}

fn collection_tree(library: &Library) -> Vec<Value> {
    fn walk(library: &Library, parent: Option<i64>) -> Vec<Value> {
        library
            .collections
            .iter()
            .filter(|collection| collection.parent == parent)
            .map(|collection| {
                let direct = library
                    .items
                    .iter()
                    .filter(|item| item.collection_ids.contains(&collection.id))
                    .count();
                let children = walk(library, Some(collection.id));
                let total = direct
                    + children
                        .iter()
                        .map(|child| child["total"].as_u64().unwrap_or(0) as usize)
                        .sum::<usize>();
                json!({
                    "id": collection.id,
                    "name": collection.name,
                    "parent": collection.parent,
                    "direct_items": direct,
                    "total": total,
                    "children": children,
                })
            })
            .collect()
    }
    let mut tree = walk(library, None);
    // Also expose collections whose parent is missing, so imported broken trees
    // are visible instead of silently dropped.
    let known: Vec<i64> = library
        .collections
        .iter()
        .map(|collection| collection.id)
        .collect();
    for collection in &library.collections {
        if let Some(parent) = collection.parent {
            if !known.contains(&parent) {
                tree.push(json!({
                    "id": collection.id,
                    "name": collection.name,
                    "parent": parent,
                    "orphan": true,
                }));
            }
        }
    }
    tree
}

fn collection_create(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 name"))?;
    let parent = args.get("parent_id").and_then(Value::as_i64);
    let (id, key) = library_db::create_collection(root, name, parent)?;
    Ok(ToolOutcome::changed(
        json!({"collection_id": id, "key": key, "name": name, "parent": parent}),
        "已创建集合",
    ))
}

fn collection_update(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("collection_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 collection_id"))?;
    if let Some(name) = args.get("name").and_then(Value::as_str) {
        library_db::rename_collection(root, id, name)?;
    }
    if args.get("parent_id").is_some() {
        let parent = args.get("parent_id").and_then(Value::as_i64);
        library_db::move_collection(root, id, parent)?;
    }
    Ok(ToolOutcome::changed(
        json!({"collection_id": id}),
        "已更新集合",
    ))
}

fn collection_delete(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("collection_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 collection_id"))?;
    library_db::delete_collection(root, id)?;
    Ok(ToolOutcome::changed(
        json!({"collection_id": id}),
        "已删除集合",
    ))
}

fn collection_items(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let collection_id = args
        .get("collection_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 collection_id"))?;
    let item_ids: Vec<i64> = args
        .get("item_ids")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    if item_ids.is_empty() {
        bail!("item_ids 不能为空");
    }
    let add = args.get("action").and_then(Value::as_str).unwrap_or("add") != "remove";
    let touched = library_db::set_collection_items(root, collection_id, &item_ids, add)?;
    Ok(ToolOutcome::changed(
        json!({"collection_id": collection_id, "touched": touched, "action": if add {"add"} else {"remove"}}),
        format!("集合{} {} 条", if add { "加入" } else { "移除" }, touched),
    ))
}

// ---------------------------------------------------------------------------
// Tags

fn tag_list(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .clamp(1, 1000) as usize;
    let tags: Vec<Value> = library
        .tags
        .iter()
        .filter(|tag| query.is_empty() || tag.name.to_lowercase().contains(&query))
        .take(limit)
        .map(|tag| json!({"tag": tag.name, "count": tag.count}))
        .collect();
    Ok(ToolOutcome::ok(
        json!({"tags": tags, "returned": tags.len(), "total": library.tags.len()}),
        format!("{} 个标签", tags.len()),
    ))
}

fn tag_rename(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let old = args
        .get("old")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 old"))?;
    let new = args
        .get("new")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 new"))?;
    let affected = library_db::rename_tag(root, old, new)?;
    Ok(ToolOutcome::changed(
        json!({"old": old, "new": new, "items": affected}),
        format!("标签已合并，影响 {affected} 条"),
    ))
}

fn tag_delete(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 name"))?;
    let affected = library_db::delete_tag(root, name)?;
    Ok(ToolOutcome::changed(
        json!({"tag": name, "items": affected}),
        format!("已删除标签，影响 {affected} 条"),
    ))
}

// ---------------------------------------------------------------------------
// Reading status

fn reading_status_set(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let status = args
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    library_db::set_item_status(root, item.id, status)?;
    Ok(ToolOutcome::changed(
        json!({"item": item.key, "status": status}),
        "已更新阅读状态",
    ))
}

fn reading_status_list(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let filter = args
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 500) as usize;
    let items: Vec<Value> = library
        .items
        .iter()
        .filter(|item| filter.is_empty() || item.status == filter)
        .take(limit)
        .map(|item| {
            json!({
                "item_id": item.id,
                "key": item.key,
                "title": item.title,
                "status": item.status,
                "year": item.year,
            })
        })
        .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in &library.items {
        *counts
            .entry(if item.status.is_empty() {
                "unset".into()
            } else {
                item.status.clone()
            })
            .or_default() += 1;
    }
    Ok(ToolOutcome::ok(
        json!({"items": items, "counts": counts}),
        format!("{} 条", items.len()),
    ))
}

// ---------------------------------------------------------------------------
// Relations

fn relation_add(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let target = item_from(args, &library, selected, "target_item_id", "target_key")?;
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 kind"))?;
    let note = args.get("note").and_then(Value::as_str).unwrap_or_default();
    library_db::add_relation(root, item.id, target.id, kind, note)?;
    Ok(ToolOutcome::changed(
        json!({"item": item.key, "target": target.key, "kind": kind}),
        "已建立关系",
    ))
}

fn relation_remove(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let item = item_by_args(&library, selected, args)?;
    let target = item_from(args, &library, selected, "target_item_id", "target_key")?;
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 kind"))?;
    library_db::remove_relation(root, item.id, target.id, kind)?;
    Ok(ToolOutcome::changed(
        json!({"item": item.key, "target": target.key, "kind": kind}),
        "已移除关系",
    ))
}

// ---------------------------------------------------------------------------
// Projects

fn project_list(root: &Path) -> Result<ToolOutcome> {
    let library = open_library(root)?;
    let projects: Vec<Value> = library
        .projects
        .iter()
        .map(|project| {
            let items = library
                .items
                .iter()
                .filter(|item| item.project_ids.contains(&project.id))
                .count();
            json!({
                "project_id": project.id,
                "key": project.key,
                "name": project.name,
                "description": project.description,
                "status": project.status,
                "items": items,
            })
        })
        .collect();
    Ok(ToolOutcome::ok(
        json!({"projects": projects}),
        format!("{} 个项目", projects.len()),
    ))
}

fn project_create(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 name"))?;
    let description = args
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (id, key) = library_db::create_project(root, name, description)?;
    Ok(ToolOutcome::changed(
        json!({"project_id": id, "key": key, "name": name}),
        "已创建项目",
    ))
}

fn project_update(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("project_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 project_id"))?;
    library_db::update_project(
        root,
        id,
        args.get("name").and_then(Value::as_str),
        args.get("description").and_then(Value::as_str),
        args.get("status").and_then(Value::as_str),
    )?;
    Ok(ToolOutcome::changed(
        json!({"project_id": id}),
        "已更新项目",
    ))
}

fn project_delete(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("project_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 project_id"))?;
    library_db::delete_project(root, id)?;
    Ok(ToolOutcome::changed(
        json!({"project_id": id}),
        "已删除项目",
    ))
}

fn project_items(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let project_id = args
        .get("project_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("需要 project_id"))?;
    let item_ids: Vec<i64> = args
        .get("item_ids")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    if item_ids.is_empty() {
        bail!("item_ids 不能为空");
    }
    let add = args.get("action").and_then(Value::as_str).unwrap_or("add") != "remove";
    let role = args.get("role").and_then(Value::as_str).unwrap_or_default();
    let touched = library_db::set_project_items(root, project_id, &item_ids, add, role)?;
    Ok(ToolOutcome::changed(
        json!({"project_id": project_id, "touched": touched}),
        format!("项目条目更新 {touched} 条"),
    ))
}

// ---------------------------------------------------------------------------
// Citation formatting

fn citation_format(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let style = args
        .get("style")
        .and_then(Value::as_str)
        .unwrap_or("ieee")
        .to_ascii_lowercase();
    let library = open_library(root)?;
    let mut items: Vec<&Item> = library.items.iter().collect();
    if let Some(collection_id) = args.get("collection_id").and_then(Value::as_i64) {
        items.retain(|item| item.collection_ids.contains(&collection_id));
    }
    if let Some(ids) = args.get("item_ids").and_then(Value::as_array) {
        let ids: Vec<i64> = ids.iter().filter_map(Value::as_i64).collect();
        items.retain(|item| ids.contains(&item.id));
    }
    if items.is_empty() {
        bail!("没有可格式化的条目");
    }
    let citations: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            json!({
                "item_id": item.id,
                "key": item.key,
                "citation": format_citation(item, &style, index + 1),
            })
        })
        .collect();
    Ok(ToolOutcome::ok(
        json!({"style": style, "citations": citations}),
        format!("格式化 {} 条引用", citations.len()),
    ))
}

fn format_citation(item: &Item, style: &str, index: usize) -> String {
    let year = item
        .year
        .map(|year| year.to_string())
        .unwrap_or_else(|| item.date.chars().take(4).collect());
    let authors: Vec<String> = item
        .creators
        .iter()
        .filter(|creator| creator.is_author())
        .map(|creator| creator.display_name())
        .collect();
    let authors = if authors.is_empty() {
        item.creators
            .iter()
            .map(|creator| creator.display_name())
            .collect::<Vec<_>>()
    } else {
        authors
    };
    let venue = if item.publication.is_empty() {
        String::new()
    } else {
        item.publication.clone()
    };
    let volume = if item.volume.is_empty() {
        String::new()
    } else {
        format!("vol. {}, ", item.volume)
    };
    let issue = if item.issue.is_empty() {
        String::new()
    } else {
        format!("no. {}, ", item.issue)
    };
    let pages = if item.pages.is_empty() {
        String::new()
    } else {
        format!("pp. {}, ", item.pages)
    };
    let doi = if item.doi.is_empty() {
        String::new()
    } else {
        format!(" doi: {}.", item.doi)
    };
    match style {
        "apa" => {
            let names: Vec<String> = authors
                .iter()
                .map(|name| {
                    let parts: Vec<&str> = name.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let last = parts.last().copied().unwrap_or_default();
                        let initials: Vec<String> = parts[..parts.len() - 1]
                            .iter()
                            .filter_map(|part| part.chars().next())
                            .map(|initial| format!("{initial}."))
                            .collect();
                        format!("{last}, {}", initials.join(" "))
                    } else {
                        name.clone()
                    }
                })
                .collect();
            let author_text = join_names(&names, ", ", " & ");
            format!(
                "{author_text} ({year}). {}. {}{}{}{}.{}",
                if item.title.is_empty() {
                    "Untitled"
                } else {
                    &item.title
                },
                if venue.is_empty() {
                    String::new()
                } else {
                    format!("{venue}, ")
                },
                volume,
                issue,
                pages.trim_end_matches(", "),
                doi
            )
            .replace(", .", ".")
        }
        "acm" => {
            let author_text = join_names(&authors, ", ", " and ");
            format!(
                "{author_text}. {year}. {}. {}{}{}{}{}",
                item.title,
                if venue.is_empty() {
                    String::new()
                } else {
                    format!("In {venue}. ")
                },
                volume,
                issue,
                pages,
                doi
            )
        }
        "plain" => item.citation(),
        _ => {
            let names: Vec<String> = authors
                .iter()
                .map(|name| {
                    let parts: Vec<&str> = name.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let last = parts.last().copied().unwrap_or_default();
                        let initials: Vec<String> = parts[..parts.len() - 1]
                            .iter()
                            .filter_map(|part| part.chars().next())
                            .map(|initial| format!("{initial}."))
                            .collect();
                        format!("{} {}", initials.join(" "), last)
                    } else {
                        name.clone()
                    }
                })
                .collect();
            let author_text = join_names(&names, ", ", ", ");
            format!(
                "[{index}] {author_text}, \"{}\", {}{}{}{}{}.{}",
                item.title,
                if venue.is_empty() {
                    String::new()
                } else {
                    format!("{venue}, ")
                },
                volume,
                issue,
                pages,
                year,
                doi
            )
        }
    }
}

fn join_names(names: &[String], separator: &str, last_separator: &str) -> String {
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{}{}{}", names[0], last_separator, names[1]),
        _ => format!(
            "{}{}{}",
            names[..names.len() - 1].join(separator),
            last_separator,
            names.last().cloned().unwrap_or_default()
        ),
    }
}

// ---------------------------------------------------------------------------
// Export

fn library_export(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let format = args
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 format"))?;
    let library = open_library(root)?;
    let mut items: Vec<&Item> = library.items.iter().collect();
    if let Some(collection_id) = args.get("collection_id").and_then(Value::as_i64) {
        items.retain(|item| item.collection_ids.contains(&collection_id));
    }
    if let Some(ids) = args.get("item_ids").and_then(Value::as_array) {
        let ids: Vec<i64> = ids.iter().filter_map(Value::as_i64).collect();
        items.retain(|item| ids.contains(&item.id));
    }
    if items.is_empty() {
        bail!("没有可导出的条目");
    }
    let owned: Vec<Item> = items.iter().map(|item| (*item).clone()).collect();
    let default_name = format!(
        "library-{}",
        super::now_iso()
            .replace([':', 'T'], "-")
            .trim_end_matches('Z')
    );
    match format {
        "bibtex" | "ris" | "csl-json" => {
            let (content, extension) = match format {
                "bibtex" => (formats::to_bibtex(&owned), "bib"),
                "ris" => (formats::to_ris(&owned), "ris"),
                _ => (formats::to_csl_json(&owned), "json"),
            };
            let raw = args
                .get("output_path")
                .and_then(Value::as_str)
                .map(|path| path.to_string());
            let path = match raw {
                Some(path) => {
                    let path = resolve_allowed_path(root, &path, true)?;
                    if path.is_dir() || path.extension().is_none() {
                        fs::create_dir_all(&path)?;
                        path.join(format!("{default_name}.{extension}"))
                    } else {
                        path
                    }
                }
                None => root
                    .join("exports")
                    .join(format!("{default_name}.{extension}")),
            };
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, content)?;
            Ok(ToolOutcome::ok(
                json!({"path": path.display().to_string(), "items": owned.len(), "format": format}),
                format!("导出 {} 条为 {}", owned.len(), format),
            ))
        }
        "markdown" => {
            let include_notes = args
                .get("include_notes")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let include_annotations = args
                .get("include_annotations")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let directory = match args.get("output_path").and_then(Value::as_str) {
                Some(path) => resolve_allowed_path(root, path, true)?,
                None => root.join("exports").join(&default_name),
            };
            fs::create_dir_all(&directory)?;
            let mut written = 0usize;
            for item in &owned {
                let mut text = format!("# {}\n\n", item.title);
                if let Some(year) = item.year {
                    text.push_str(&format!("- 年份：{year}\n"));
                }
                if !item.creators.is_empty() {
                    text.push_str(&format!(
                        "- 作者：{}\n",
                        item.creators
                            .iter()
                            .map(|creator| creator.display_name())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                if !item.publication.is_empty() {
                    text.push_str(&format!("- 发表：{}\n", item.publication));
                }
                if !item.doi.is_empty() {
                    text.push_str(&format!("- DOI：{}\n", item.doi));
                }
                if !item.tags.is_empty() {
                    text.push_str(&format!("- 标签：{}\n", item.tags.join(", ")));
                }
                text.push('\n');
                if !item.abstract_note.is_empty() {
                    text.push_str(&format!("## 摘要\n\n{}\n\n", item.abstract_note));
                }
                if include_notes {
                    let note = item
                        .note_path
                        .clone()
                        .map(|path| fs::read_to_string(path).unwrap_or_default())
                        .unwrap_or_default();
                    if !note.trim().is_empty() {
                        text.push_str("## 笔记\n\n");
                        text.push_str(note.trim());
                        text.push_str("\n\n");
                    }
                }
                if include_annotations {
                    let annotations = pdf::load_annotations(&item.folder);
                    if !annotations.is_empty() {
                        text.push_str("## 批注\n\n");
                        for annotation in annotations {
                            text.push_str(&format!(
                                "- p.{} {}{}\n",
                                annotation.page + 1,
                                annotation.text,
                                if annotation.comment.is_empty() {
                                    String::new()
                                } else {
                                    format!(" — {}", annotation.comment)
                                }
                            ));
                        }
                        text.push('\n');
                    }
                }
                let file_name = item.key.replace('/', "-").replace('\\', "-");
                let file = directory.join(format!("{file_name}.md"));
                fs::write(&file, text)?;
                written += 1;
            }
            Ok(ToolOutcome::ok(
                json!({"path": directory.display().to_string(), "files": written}),
                format!("导出 {written} 篇 Markdown"),
            ))
        }
        other => bail!("不支持的导出格式：{other}"),
    }
}

// ---------------------------------------------------------------------------
// Helpers

fn item_from<'a>(
    args: &Value,
    library: &'a Library,
    selected: Option<i64>,
    id_key: &str,
    key_key: &str,
) -> Result<&'a Item> {
    if let Some(id) = args.get(id_key).and_then(Value::as_i64) {
        return library
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| anyhow!("找不到 {id_key}={id}"));
    }
    if let Some(key) = args.get(key_key).and_then(Value::as_str) {
        return library
            .items
            .iter()
            .find(|item| item.key.eq_ignore_ascii_case(key))
            .ok_or_else(|| anyhow!("找不到 {key_key}={key}"));
    }
    let _ = selected;
    bail!("需要 {id_key} 或 {key_key}")
}
