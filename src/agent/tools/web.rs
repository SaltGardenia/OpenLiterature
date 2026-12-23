//! Scholarly web tools: OpenAlex citation graph, Crossref, arXiv and
//! Semantic Scholar search, plus retraction/version checks.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::{
    ToolOutcome, arxiv_id_from_url, get_json, get_text, item_by_args, open_library,
    openalex_summary, percent_encode, strip_html,
};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "paper_lookup",
                "description": "Look up one paper by DOI, arXiv id, OpenAlex id or title. Returns citation counts, retraction flag, venue and open-access links.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "DOI, arXiv id, OpenAlex id (W123) or title."}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "paper_references",
                "description": "List the works a paper cites (its reference list) with metadata and open-access links. This is the backward citation walk.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 25},
                        "offset": {"type": "integer", "minimum": 0, "default": 0}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "paper_citations",
                "description": "List works that cite a paper (forward citation walk). Sort by cited or recent and optionally restrict by publication year.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 25},
                        "offset": {"type": "integer", "minimum": 0, "default": 0},
                        "sort": {"type": "string", "enum": ["recent", "cited"], "default": "recent"},
                        "year_from": {"type": "integer"}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "paper_related",
                "description": "List works OpenAlex considers related to a seed paper, useful for finding the surrounding research line.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 20}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "paper_versions",
                "description": "Find candidate versions of the same work (preprint, conference, journal) by title. Use relation_add kind=version_of to record a confirmed pair.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "DOI, arXiv id or title."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 15}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "paper_status",
                "description": "Check retraction and correction status using OpenAlex and Crossref. Provide query, or item_id/key for a library item.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "item_id": {"type": "integer"},
                        "key": {"type": "string"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "author_search",
                "description": "Search OpenAlex authors and return ids, affiliations, works and citation counts.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 25, "default": 10}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "venue_search",
                "description": "Search OpenAlex venues (journals and conferences) with works counts and ISSNs.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 25, "default": 10}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_crossref",
                "description": "Search Crossref bibliographic metadata. A second database useful when OpenAlex coverage or metadata is weak.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 30, "default": 10},
                        "year_from": {"type": "integer"}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_arxiv",
                "description": "Search arXiv preprints directly. Useful for the newest work that may not yet be indexed elsewhere.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 30, "default": 10},
                        "sort": {"type": "string", "enum": ["relevance", "submitted"], "default": "relevance"}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_semantic_scholar",
                "description": "Search Semantic Scholar. Useful for citation context and papers with strong CS/ML coverage.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 20, "default": 10},
                        "year_from": {"type": "integer"}
                    },
                    "required": ["query"]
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
        "paper_lookup" => paper_lookup(args),
        "paper_references" => paper_references(args),
        "paper_citations" => paper_citations(args),
        "paper_related" => paper_related(args),
        "paper_versions" => paper_versions(args),
        "paper_status" => paper_status(root, selected, args),
        "author_search" => author_search(args),
        "venue_search" => venue_search(args),
        "search_crossref" => search_crossref(args),
        "search_arxiv" => search_arxiv(args),
        "search_semantic_scholar" => search_semantic_scholar(args),
        _ => return None,
    };
    Some(result)
}

/// Used by the main `search_papers` dispatcher when a non-OpenAlex source is
/// requested, so the model sees one stable search tool.
pub(super) fn search_external(source: &str, args: &Value) -> Result<ToolOutcome> {
    match source {
        "crossref" => search_crossref(args),
        "arxiv" => search_arxiv(args),
        "semantic-scholar" => search_semantic_scholar(args),
        other => bail!("不支持的检索来源：{other}"),
    }
}

// ---------------------------------------------------------------------------
// OpenAlex

fn resolve_work(query: &str) -> Result<Value> {
    let query = query.trim();
    if query.is_empty() {
        bail!("query 不能为空");
    }
    if let Some(id) = openalex_id(query) {
        let url = format!("https://api.openalex.org/works/{id}");
        return get_json(&url, 60);
    }
    let doi = normalize_doi(query);
    if !doi.is_empty() {
        let url = format!(
            "https://api.openalex.org/works/https://doi.org/{}",
            percent_encode(&doi)
        );
        if let Ok(work) = get_json(&url, 60) {
            return Ok(work);
        }
    }
    if let Some(arxiv) = arxiv_id(query) {
        let doi = format!("10.48550/arXiv.{arxiv}");
        let url = format!(
            "https://api.openalex.org/works/https://doi.org/{}",
            percent_encode(&doi)
        );
        if let Ok(work) = get_json(&url, 60) {
            return Ok(work);
        }
    }
    let url = format!(
        "https://api.openalex.org/works?search={}&per-page=1",
        percent_encode(query)
    );
    let value = get_json(&url, 60)?;
    value
        .get("results")
        .and_then(Value::as_array)
        .and_then(|results| results.first())
        .cloned()
        .ok_or_else(|| anyhow!("没有找到匹配的论文：{query}"))
}

fn openalex_id(query: &str) -> Option<String> {
    let trimmed = query.trim();
    let candidate = trimmed.trim_start_matches("https://openalex.org/").trim();
    let candidate = candidate.trim_start_matches("openalex:");
    if candidate.len() > 1
        && candidate.starts_with('W')
        && candidate[1..]
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn normalize_doi(raw: &str) -> String {
    let raw = raw.trim();
    if !raw.to_ascii_lowercase().contains("10.") {
        return String::new();
    }
    let doi = raw
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("doi:")
        .trim();
    if doi.starts_with("10.") && doi.contains('/') {
        doi.to_string()
    } else {
        String::new()
    }
}

fn arxiv_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some(id) = arxiv_id_from_url(raw) {
        return Some(id);
    }
    let candidate = raw
        .trim_start_matches("arXiv:")
        .trim_start_matches("arxiv:");
    let mut parts = candidate.split('v');
    let base = parts.next().unwrap_or_default();
    if base.len() >= 7
        && base
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
        && (base.matches('.').count() == 1 || base.contains('/'))
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn work_value(work: &Value) -> Value {
    let mut summary = openalex_summary(work);
    if let Some(object) = summary.as_object_mut() {
        object.insert(
            "openalex_id".into(),
            work.get("id").cloned().unwrap_or(Value::Null),
        );
        object.insert(
            "is_retracted".into(),
            work.get("is_retracted")
                .cloned()
                .unwrap_or(Value::Bool(false)),
        );
        object.insert(
            "referenced_works_count".into(),
            work.pointer("/referenced_works")
                .and_then(Value::as_array)
                .map(|works| works.len())
                .unwrap_or(0)
                .into(),
        );
        object.insert(
            "open_access".into(),
            work.pointer("/open_access").cloned().unwrap_or(Value::Null),
        );
        object.insert(
            "biblio".into(),
            work.get("biblio").cloned().unwrap_or(Value::Null),
        );
        if let Some(topic) = work.pointer("/primary_topic/display_name") {
            object.insert("topic".into(), topic.clone());
        }
    }
    summary
}

fn paper_lookup(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let work = resolve_work(query)?;
    let value = work_value(&work);
    Ok(ToolOutcome::ok(
        value,
        format!(
            "{}（{} 次引用{}）",
            work.get("display_name")
                .and_then(Value::as_str)
                .unwrap_or("论文"),
            work.get("cited_by_count")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            if work
                .get("is_retracted")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "，已撤稿"
            } else {
                ""
            }
        ),
    ))
}

fn paper_references(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(25)
        .clamp(1, 50) as usize;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let work = resolve_work(query)?;
    let ids: Vec<String> = work
        .get("referenced_works")
        .and_then(Value::as_array)
        .map(|works| {
            works
                .iter()
                .filter_map(Value::as_str)
                .map(|id| id.rsplit('/').next().unwrap_or(id).to_string())
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return Ok(ToolOutcome::ok(
            json!({"work": work_value(&work), "references": [], "total": 0}),
            "该论文没有可用的参考文献数据",
        ));
    }
    let selected: Vec<String> = ids.iter().skip(offset).take(limit).cloned().collect();
    let results = fetch_works(&selected)?;
    Ok(ToolOutcome::ok(
        json!({
            "work": work_value(&work),
            "references": results.iter().map(work_value).collect::<Vec<_>>(),
            "total": ids.len(),
            "returned": results.len(),
        }),
        format!("读取 {} 条参考文献", results.len()),
    ))
}

fn paper_citations(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(25)
        .clamp(1, 50) as usize;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let work = resolve_work(query)?;
    let id = work
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.rsplit('/').next())
        .ok_or_else(|| anyhow!("无法确定 OpenAlex id"))?;
    let mut filter = format!("cites:{id}");
    if let Some(year) = args.get("year_from").and_then(Value::as_u64) {
        filter.push_str(&format!(",from_publication_date:{year}-01-01"));
    }
    let sort = match args.get("sort").and_then(Value::as_str).unwrap_or("recent") {
        "cited" => "cited_by_count:desc",
        _ => "publication_date:desc",
    };
    let url = format!(
        "https://api.openalex.org/works?filter={}&per-page={limit}&page={}&sort={sort}",
        percent_encode(&filter),
        offset / limit + 1
    );
    let value = get_json(&url, 60)?;
    let total = value
        .pointer("/meta/count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let results: Vec<Value> = value
        .get("results")
        .and_then(Value::as_array)
        .map(|works| works.iter().map(work_value).collect())
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({"work": work_value(&work), "citations": results, "total": total}),
        format!("找到 {total} 篇施引文献"),
    ))
}

fn paper_related(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 50) as usize;
    let work = resolve_work(query)?;
    let ids: Vec<String> = work
        .get("related_works")
        .and_then(Value::as_array)
        .map(|works| {
            works
                .iter()
                .filter_map(Value::as_str)
                .take(limit)
                .map(|id| id.rsplit('/').next().unwrap_or(id).to_string())
                .collect()
        })
        .unwrap_or_default();
    let results = fetch_works(&ids)?;
    Ok(ToolOutcome::ok(
        json!({
            "work": work_value(&work),
            "related": results.iter().map(work_value).collect::<Vec<_>>(),
        }),
        format!("{} 篇相关工作", results.len()),
    ))
}

fn fetch_works(ids: &[String]) -> Result<Vec<Value>> {
    let mut results = Vec::new();
    for chunk in ids.chunks(40) {
        let filter = format!("openalex_id:{}", chunk.join("|"));
        let url = format!(
            "https://api.openalex.org/works?filter={}&per-page=50",
            percent_encode(&filter)
        );
        let value = get_json(&url, 60)?;
        if let Some(works) = value.get("results").and_then(Value::as_array) {
            results.extend(works.iter().cloned());
        }
    }
    Ok(results)
}

fn paper_versions(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(15)
        .clamp(1, 50) as usize;
    let work = resolve_work(query)?;
    let title = work
        .get("display_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let normalized = normalize_title(&title);
    let url = format!(
        "https://api.openalex.org/works?search={}&per-page={}",
        percent_encode(&title),
        limit.max(10)
    );
    let value = get_json(&url, 60)?;
    let mut candidates: Vec<Value> = value
        .get("results")
        .and_then(Value::as_array)
        .map(|works| {
            works
                .iter()
                .filter(|candidate| {
                    let candidate_title = candidate
                        .get("display_name")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    normalize_title(candidate_title) == normalized
                })
                .map(work_value)
                .collect()
        })
        .unwrap_or_default();
    candidates.sort_by(|a, b| {
        b["year"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["year"].as_i64().unwrap_or(0))
    });
    Ok(ToolOutcome::ok(
        json!({"query": work_value(&work), "versions": candidates}),
        format!("找到 {} 个版本候选", candidates.len()),
    ))
}

fn paper_status(root: &Path, selected: Option<i64>, args: &Value) -> Result<ToolOutcome> {
    let query = if let Some(query) = args.get("query").and_then(Value::as_str) {
        query.to_string()
    } else {
        let library = open_library(root)?;
        let item = item_by_args(&library, selected, args)?;
        if item.doi.trim().is_empty() {
            bail!("条目「{}」没有 DOI，无法检查撤稿状态", item.title);
        }
        item.doi.clone()
    };
    let work = resolve_work(&query)?;
    let doi = work
        .get("doi")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim_start_matches("https://doi.org/")
        .to_string();
    let mut crossref = Value::Null;
    let mut updates = Vec::new();
    if !doi.is_empty() {
        if let Ok(value) = get_json(
            &format!("https://api.crossref.org/works/{}", percent_encode(&doi)),
            60,
        ) {
            if let Some(message) = value.get("message") {
                crossref = message.clone();
                if let Some(list) = message.get("update-to").and_then(Value::as_array) {
                    for update in list {
                        updates.push(json!({
                            "type": update.get("type"),
                            "doi": update.get("DOI"),
                            "label": update.get("label"),
                        }));
                    }
                }
                if let Some(list) = message.get("relation").and_then(Value::as_object) {
                    for (kind, entries) in list {
                        if kind.contains("retract") || kind.contains("correct") {
                            updates.push(json!({"relation": kind, "entries": entries}));
                        }
                    }
                }
            }
        }
    }
    let retracted = work
        .get("is_retracted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let title = work
        .get("display_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({
            "title": title,
            "doi": doi,
            "is_retracted": retracted,
            "openalex_type": work.get("type"),
            "updates": updates,
            "crossref_status": crossref.pointer("/status"),
        }),
        if retracted {
            "论文已撤稿".to_string()
        } else if updates.is_empty() {
            "未发现撤稿或更正记录".to_string()
        } else {
            format!("发现 {} 条更新记录", updates.len())
        },
    ))
}

fn author_search(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 25) as usize;
    let url = format!(
        "https://api.openalex.org/authors?search={}&per-page={limit}",
        percent_encode(query)
    );
    let value = get_json(&url, 60)?;
    let authors: Vec<Value> = value
        .get("results")
        .and_then(Value::as_array)
        .map(|authors| {
            authors
                .iter()
                .map(|author| {
                    json!({
                        "id": author.get("id"),
                        "name": author.get("display_name"),
                        "works_count": author.get("works_count"),
                        "cited_by_count": author.get("cited_by_count"),
                        "orcid": author.get("orcid"),
                        "institutions": author.get("last_known_institutions").and_then(Value::as_array).map(|list| {
                            list.iter().filter_map(|institution| institution.get("display_name").and_then(Value::as_str)).collect::<Vec<_>>()
                        }).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({"authors": authors, "total": value.pointer("/meta/count")}),
        format!("{} 位作者", authors.len()),
    ))
}

fn venue_search(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 25) as usize;
    let url = format!(
        "https://api.openalex.org/sources?search={}&per-page={limit}",
        percent_encode(query)
    );
    let value = get_json(&url, 60)?;
    let venues: Vec<Value> = value
        .get("results")
        .and_then(Value::as_array)
        .map(|venues| {
            venues
                .iter()
                .map(|venue| {
                    json!({
                        "id": venue.get("id"),
                        "name": venue.get("display_name"),
                        "type": venue.get("type"),
                        "works_count": venue.get("works_count"),
                        "issn_l": venue.get("issn_l"),
                        "homepage_url": venue.get("homepage_url"),
                        "is_oa": venue.pointer("/is_oa"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({"venues": venues, "total": value.pointer("/meta/count")}),
        format!("{} 个 venue", venues.len()),
    ))
}

// ---------------------------------------------------------------------------
// Other databases

fn search_crossref(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 30) as usize;
    let mut url = format!(
        "https://api.crossref.org/works?query.bibliographic={}&rows={limit}&select=DOI,title,author,issued,container-title,volume,issue,page,type,is-referenced-by-count,URL,abstract",
        percent_encode(query)
    );
    if let Some(year) = args.get("year_from").and_then(Value::as_u64) {
        url.push_str(&format!("&filter=from-pub-date:{year}-01-01"));
    }
    let value = get_json(&url, 60)?;
    let total = value
        .pointer("/message/total-results")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let results: Vec<Value> = value
        .pointer("/message/items")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(crossref_summary).collect())
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({"results": results, "total": total}),
        format!("Crossref 找到 {total} 条"),
    ))
}

fn crossref_summary(item: &Value) -> Value {
    let title = item
        .get("title")
        .and_then(Value::as_array)
        .and_then(|titles| titles.first())
        .and_then(Value::as_str)
        .unwrap_or_default();
    let authors: Vec<String> = item
        .get("author")
        .and_then(Value::as_array)
        .map(|authors| {
            authors
                .iter()
                .filter_map(|author| {
                    let given = author
                        .get("given")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let family = author
                        .get("family")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if family.is_empty() {
                        author
                            .get("name")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                    } else {
                        Some(format!("{given} {family}").trim().to_string())
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let year = item
        .pointer("/issued/date-parts/0/0")
        .and_then(Value::as_u64);
    let venue = item
        .get("container-title")
        .and_then(Value::as_array)
        .and_then(|titles| titles.first())
        .and_then(Value::as_str)
        .unwrap_or_default();
    json!({
        "title": title,
        "authors": authors,
        "year": year,
        "venue": venue,
        "type": item.get("type"),
        "doi": item.get("DOI"),
        "volume": item.get("volume"),
        "issue": item.get("issue"),
        "pages": item.get("page"),
        "cited_by_count": item.get("is-referenced-by-count"),
        "url": item.get("URL"),
        "abstract": item.get("abstract").and_then(Value::as_str).map(strip_html).unwrap_or_default(),
    })
}

fn search_arxiv(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 30) as usize;
    let sort = match args
        .get("sort")
        .and_then(Value::as_str)
        .unwrap_or("relevance")
    {
        "submitted" => "submittedDate",
        _ => "relevance",
    };
    let url = format!(
        "https://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results={limit}&sortBy={sort}",
        percent_encode(query)
    );
    let (body, _) = get_text(&url, 60, 4 * 1024 * 1024)?;
    let document = roxmltree::Document::parse(&body).context("解析 arXiv Atom")?;
    let entries = document
        .descendants()
        .filter(|node| node.has_tag_name("entry"))
        .map(|entry| {
            let text = |name: &str| {
                entry
                    .children()
                    .find(|node| node.has_tag_name(name))
                    .and_then(|node| node.text())
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            let authors: Vec<String> = entry
                .children()
                .filter(|node| node.has_tag_name("author"))
                .filter_map(|author| {
                    author
                        .children()
                        .find(|node| node.has_tag_name("name"))
                        .and_then(|node| node.text())
                        .map(|name| name.trim().to_string())
                })
                .collect();
            let id = text("id");
            let arxiv_id = arxiv_id_from_url(&id).unwrap_or_else(|| id.clone());
            let pdf_url = entry
                .children()
                .filter(|node| node.has_tag_name("link"))
                .find(|node| node.attribute("title") == Some("pdf"))
                .and_then(|node| node.attribute("href"))
                .unwrap_or_default()
                .to_string();
            json!({
                "title": text("title").split_whitespace().collect::<Vec<_>>().join(" "),
                "authors": authors,
                "year": text("published").get(..4).and_then(|year| year.parse::<u32>().ok()),
                "arxiv_id": arxiv_id,
                "pdf_url": pdf_url,
                "landing_url": id,
                "doi": text("doi"),
                "abstract": text("summary").split_whitespace().collect::<Vec<_>>().join(" "),
            })
        })
        .collect::<Vec<_>>();
    Ok(ToolOutcome::ok(
        json!({"results": entries, "total": entries.len()}),
        format!("arXiv 找到 {} 条", entries.len()),
    ))
}

fn search_semantic_scholar(args: &Value) -> Result<ToolOutcome> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 query"))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 20) as usize;
    let mut url = format!(
        "https://api.semanticscholar.org/graph/v1/paper/search?query={}&limit={limit}&fields=title,authors,year,venue,externalIds,openAccessPdf,citationCount,abstract,publicationTypes",
        percent_encode(query)
    );
    if let Some(year) = args.get("year_from").and_then(Value::as_u64) {
        url.push_str(&format!("&year={year}-"));
    }
    let value = get_json(&url, 60)?;
    let results: Vec<Value> = value
        .get("data")
        .and_then(Value::as_array)
        .map(|papers| {
            papers
                .iter()
                .map(|paper| {
                    let authors: Vec<String> = paper
                        .get("authors")
                        .and_then(Value::as_array)
                        .map(|authors| {
                            authors
                                .iter()
                                .filter_map(|author| author.get("name").and_then(Value::as_str))
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({
                        "title": paper.get("title"),
                        "authors": authors,
                        "year": paper.get("year"),
                        "venue": paper.get("venue"),
                        "doi": paper.pointer("/externalIds/DOI"),
                        "arxiv_id": paper.pointer("/externalIds/ArXiv"),
                        "pdf_url": paper.pointer("/openAccessPdf/url"),
                        "cited_by_count": paper.get("citationCount"),
                        "abstract": paper.get("abstract"),
                        "types": paper.get("publicationTypes"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ToolOutcome::ok(
        json!({"results": results, "total": value.get("total")}),
        format!("Semantic Scholar 找到 {} 条", results.len()),
    ))
}

/// Resolve a venue name to an OpenAlex source id for search filters.
pub(super) fn resolve_venue_id(name: &str) -> Option<String> {
    let url = format!(
        "https://api.openalex.org/sources?search={}&per-page=1",
        percent_encode(name)
    );
    let value = get_json(&url, 30).ok()?;
    let id = value
        .pointer("/results/0/id")
        .and_then(Value::as_str)?
        .rsplit('/')
        .next()?;
    Some(id.to_string())
}

fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
