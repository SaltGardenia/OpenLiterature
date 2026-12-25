//! Import real papers from arXiv or DOI metadata into a library folder.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use roxmltree::Document;
use serde_json::Value;

use crate::{
    data::{library_db, model::strip_html},
    pdf,
};

const USER_AGENT: &str = "OpenLiterature/0.1 (local literature manager)";

pub struct ImportSummary {
    pub key: String,
    pub title: String,
    pub folder: PathBuf,
    pub pdf_path: Option<PathBuf>,
    pub page_count: usize,
    /// Set when metadata was imported but the PDF could not be downloaded.
    pub pdf_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Identifier {
    Arxiv,
    Doi,
}

struct Paper {
    arxiv_id: Option<String>,
    title: String,
    authors: Vec<(String, String)>,
    date: String,
    publication: String,
    volume: String,
    issue: String,
    pages: String,
    doi: String,
    url: String,
    publisher: String,
    abstract_note: String,
    item_type: String,
    tags: Vec<String>,
    pdf_url: String,
    code_url: String,
    project_url: String,
}

/// Import one paper and return where it was stored.
pub fn import(root: &Path, raw_identifier: &str) -> Result<ImportSummary> {
    import_with_pdf(root, raw_identifier, None)
}

/// Import one paper, optionally overriding the PDF URL returned by the
/// metadata source (for example with an open-access link).
pub fn import_with_pdf(
    root: &Path,
    raw_identifier: &str,
    pdf_url_override: Option<&str>,
) -> Result<ImportSummary> {
    let (identifier, value) = parse_identifier(raw_identifier)?;
    let agent = http_agent();
    let mut paper = match identifier {
        Identifier::Arxiv => fetch_arxiv(&agent, &value)?,
        Identifier::Doi => fetch_crossref(&agent, &value)?,
    };
    if let Some(url) = pdf_url_override
        .map(str::trim)
        .filter(|url| !url.is_empty())
    {
        paper.pdf_url = url.to_string();
    }

    if let Some(title) = existing_title(root, &paper)? {
        bail!("这篇文献已在书库中：{title}");
    }
    let (pdf_bytes, pdf_error) = prepare_pdf(&agent, &paper.pdf_url);
    commit_paper(root, paper, pdf_bytes, pdf_error)
}

/// Result of importing one row from an embedded paper page.
pub enum PageImport {
    Imported(ImportSummary),
    AlreadyInLibrary { title: String },
}

/// Metadata scraped from an embedded online-library page. The upstream page is
/// still fetched when possible, but Scholar and Scopus often hide it behind a
/// challenge or an institutional login, so these values are the fallback.
#[derive(Default)]
pub struct WebImportRequest {
    pub url: String,
    pub pdf_url: String,
    pub doi: String,
    pub title: String,
    pub authors: Vec<String>,
    pub publication: String,
    pub year: String,
    pub abstract_note: String,
    pub code_url: String,
    pub project_url: String,
}

/// SQLite has a short busy timeout, so serialize papers.cool imports rather
/// than letting a burst of clicks race each other in the database.
static COOLPAPER_IMPORT_LOCK: Mutex<()> = Mutex::new(());

/// Import one row from an embedded paper page. arXiv rows (papers.cool and
/// Hugging Face daily papers) use the native arXiv metadata path; every other
/// branch is read from the row's own page, whose Highwire `citation_*` tags
/// carry the title, authors, abstract and PDF URL.
pub fn import_coolpaper(
    root: &Path,
    branch: &str,
    id: &str,
    upstream_url: &str,
    code_url: &str,
    project_url: &str,
) -> Result<PageImport> {
    let _guard = COOLPAPER_IMPORT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let branch = branch.trim();
    let id = id.trim();
    if id.is_empty() {
        bail!("papers.cool 条目缺少标识");
    }
    let valid_id = valid_page_import_id(branch, id);
    if !valid_id {
        bail!("无效的 papers.cool 标识");
    }

    let agent = http_agent();
    let mut paper = match branch {
        "arxiv" => fetch_arxiv(&agent, id)?,
        "venue" => fetch_coolpaper_page(&agent, id, upstream_url)?,
        _ => bail!("不支持的 papers.cool 分类：{branch}"),
    };
    if is_http_url(code_url) {
        paper.code_url = code_url.trim().to_string();
    }
    if is_http_url(project_url) {
        paper.project_url = project_url.trim().to_string();
    }
    if let Some(title) = existing_title(root, &paper)? {
        return Ok(PageImport::AlreadyInLibrary { title });
    }
    let (pdf_bytes, pdf_error) = prepare_pdf(&agent, &paper.pdf_url);
    let summary = commit_paper(root, paper, pdf_bytes, pdf_error)?;
    Ok(PageImport::Imported(summary))
}

/// Import one row from Google Scholar, Scopus or CVF Open Access. Prefer a DOI
/// when the row exposes one, then the row's own page metadata, and finally the
/// metadata scraped from the result list.
pub fn import_web_page(root: &Path, request: &WebImportRequest) -> Result<PageImport> {
    let _guard = COOLPAPER_IMPORT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let agent = http_agent();
    let mut paper = paper_from_web_request(request);
    let mut fetched = if paper.doi.is_empty() {
        None
    } else {
        fetch_crossref(&agent, &paper.doi).ok()
    };
    let mut from_doi = fetched.is_some();
    if fetched.is_none() && is_http_url(&paper.url) && !looks_like_pdf(&paper.url) {
        fetched = fetch_text(&agent, &paper.url)
            .ok()
            .and_then(|html| parse_web_metadata(&html, &paper.url));
        from_doi = false;
    }
    if let Some(fetched) = fetched {
        merge_web_metadata(&mut paper, fetched, from_doi);
    }
    if paper.title.trim().is_empty() {
        bail!("未能从该页面读取文献标题");
    }
    if is_http_url(&request.pdf_url) {
        paper.pdf_url = request.pdf_url.trim().to_string();
    }
    if is_http_url(&request.code_url) {
        paper.code_url = request.code_url.trim().to_string();
    }
    if is_http_url(&request.project_url) {
        paper.project_url = request.project_url.trim().to_string();
    }
    if paper.pdf_url.is_empty() && looks_like_pdf(&paper.url) {
        paper.pdf_url = paper.url.clone();
    }
    if let Some(title) = existing_title(root, &paper)? {
        return Ok(PageImport::AlreadyInLibrary { title });
    }
    let (pdf_bytes, pdf_error) = prepare_pdf(&agent, &paper.pdf_url);
    let summary = commit_paper(root, paper, pdf_bytes, pdf_error)?;
    Ok(PageImport::Imported(summary))
}

fn valid_page_import_id(branch: &str, id: &str) -> bool {
    id.chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '@' | '.' | '_' | '-'))
        || (branch == "arxiv"
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '@' | '.' | '_' | '-' | '/')))
}

fn paper_from_web_request(request: &WebImportRequest) -> Paper {
    let doi = normalize_doi(&request.doi);
    let year = request.year.trim().to_string();
    Paper {
        arxiv_id: None,
        title: clean_meta_text(&request.title),
        authors: request
            .authors
            .iter()
            .filter_map(|name| {
                let (first, last) = split_web_author(name);
                if first.is_empty() && last.is_empty() {
                    None
                } else {
                    Some((first, last))
                }
            })
            .collect(),
        date: year,
        publication: clean_meta_text(&request.publication),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi,
        url: request.url.trim().to_string(),
        publisher: String::new(),
        abstract_note: clean_meta_text(&request.abstract_note),
        item_type: "journalArticle".to_string(),
        tags: Vec::new(),
        pdf_url: request.pdf_url.trim().to_string(),
        code_url: String::new(),
        project_url: String::new(),
    }
}

fn merge_web_metadata(paper: &mut Paper, fetched: Paper, prefer_authors: bool) {
    if paper.title.trim().is_empty() {
        paper.title = fetched.title;
    }
    if paper.authors.is_empty() || (prefer_authors && !fetched.authors.is_empty()) {
        paper.authors = fetched.authors;
    }
    if paper.date.is_empty() {
        paper.date = fetched.date;
    }
    if paper.publication.is_empty() {
        paper.publication = fetched.publication;
    }
    if paper.publisher.is_empty() {
        paper.publisher = fetched.publisher;
    }
    if paper.abstract_note.is_empty() {
        paper.abstract_note = fetched.abstract_note;
    }
    if paper.doi.is_empty() {
        paper.doi = fetched.doi;
    }
    if paper.volume.is_empty() {
        paper.volume = fetched.volume;
    }
    if paper.issue.is_empty() {
        paper.issue = fetched.issue;
    }
    if paper.pages.is_empty() {
        paper.pages = fetched.pages;
    }
    if paper.pdf_url.is_empty() {
        paper.pdf_url = fetched.pdf_url;
    }
    if fetched.item_type == "conferencePaper" {
        paper.item_type = fetched.item_type;
    }
}

fn parse_web_metadata(html: &str, page_url: &str) -> Option<Paper> {
    let title = first_meta(html, &["citation_title", "og:title", "twitter:title"])
        .or_else(|| html_title(html))?;
    let title = clean_meta_text(&title);
    if title.is_empty() {
        return None;
    }
    let authors = all_meta(html, &["citation_author", "citation_authors"])
        .into_iter()
        .flat_map(|value| {
            value
                .split([';', '|'])
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| split_web_author(name))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let date = first_meta(
        html,
        &[
            "citation_publication_date",
            "citation_date",
            "citation_year",
            "dc.date",
            "date",
        ],
    )
    .unwrap_or_default();
    let publication = first_meta(
        html,
        &[
            "citation_journal_title",
            "citation_conference_title",
            "citation_inbook_title",
            "citation_book_title",
            "og:site_name",
        ],
    )
    .unwrap_or_default();
    let publisher = first_meta(html, &["citation_publisher"]).unwrap_or_default();
    let doi = normalize_doi(&first_meta(html, &["citation_doi", "doi"]).unwrap_or_default());
    let pdf_url = first_meta(html, &["citation_pdf_url"])
        .map(|url| url.split("||").next().unwrap_or(&url).trim().to_string())
        .filter(|url| is_http_url(url))
        .unwrap_or_default();
    let abstract_note = first_meta(
        html,
        &["citation_abstract", "description", "og:description"],
    )
    .map(|text| clean_meta_text(&text))
    .or_else(|| element_text_by_id(html, "abstract"))
    .unwrap_or_default();
    let volume = first_meta(html, &["citation_volume"]).unwrap_or_default();
    let issue = first_meta(html, &["citation_issue"]).unwrap_or_default();
    let first_page = first_meta(html, &["citation_firstpage"]);
    let last_page = first_meta(html, &["citation_lastpage"]);
    let pages = match (first_page, last_page) {
        (Some(first), Some(last)) if first != last => format!("{first}-{last}"),
        (Some(first), _) => first,
        _ => String::new(),
    };
    let conference = first_meta(html, &["citation_conference_title"]).is_some();
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date: clean_meta_text(&date),
        publication: clean_meta_text(&publication),
        volume: clean_meta_text(&volume),
        issue: clean_meta_text(&issue),
        pages,
        doi,
        url: page_url.to_string(),
        publisher: clean_meta_text(&publisher),
        abstract_note,
        item_type: if conference {
            "conferencePaper".to_string()
        } else {
            "journalArticle".to_string()
        },
        tags: Vec::new(),
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn first_meta(html: &str, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| meta_content(html, name))
        .map(|text| clean_meta_text(&text))
}

fn all_meta(html: &str, names: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<meta") {
        let after = &rest[start + 5..];
        let Some(end) = after.find('>') else {
            break;
        };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let attributes = tag_attributes(tag);
        let matches_name = attributes.iter().any(|(key, value)| {
            (key.eq_ignore_ascii_case("name") || key.eq_ignore_ascii_case("property"))
                && names.iter().any(|name| value.eq_ignore_ascii_case(name))
        });
        if !matches_name {
            continue;
        }
        if let Some((_, content)) = attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("content"))
        {
            let content = content.trim();
            if !content.is_empty() {
                values.push(content.to_string());
            }
        }
    }
    values
}

fn html_title(html: &str) -> Option<String> {
    let start = html.find("<title")?;
    let after = &html[start..];
    let open_end = after.find('>')?;
    let body = &after[open_end + 1..];
    let close = body.find("</title>")?;
    Some(clean_meta_text(&body[..close]))
}

fn element_text_by_id(html: &str, id: &str) -> Option<String> {
    let needle = format!("id=\"{id}\"");
    let start = html.find(&needle)?;
    let after = &html[start..];
    let open_end = after.find('>')?;
    let body = &after[open_end + 1..];
    let close = body.find("</div>")?;
    let text = clean_meta_text(&body[..close]);
    if text.is_empty() { None } else { Some(text) }
}

fn split_web_author(name: &str) -> (String, String) {
    let name = clean_meta_text(name);
    if let Some((last, first)) = name.split_once(',') {
        return (first.trim().to_string(), last.trim().to_string());
    }
    split_name(&name)
}

fn normalize_doi(raw: &str) -> String {
    let raw = raw.trim().trim_end_matches(['.', ',', ';', ')', ']', '}']);
    let raw = raw
        .strip_prefix("https://doi.org/")
        .or_else(|| raw.strip_prefix("http://doi.org/"))
        .or_else(|| raw.strip_prefix("https://dx.doi.org/"))
        .or_else(|| raw.strip_prefix("http://dx.doi.org/"))
        .or_else(|| raw.strip_prefix("doi:"))
        .unwrap_or(raw);
    raw.trim().to_string()
}

fn looks_like_pdf(url: &str) -> bool {
    url.to_ascii_lowercase()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .ends_with(".pdf")
}

fn fetch_coolpaper_page(agent: &ureq::Agent, id: &str, upstream_url: &str) -> Result<Paper> {
    let url = format!("https://papers.cool/venue/{id}");
    let html = fetch_text(agent, &url)?;
    parse_coolpaper_page(&html, id, upstream_url)
}

fn parse_coolpaper_page(html: &str, id: &str, upstream_url: &str) -> Result<Paper> {
    let title = meta_content(html, "citation_title")
        .map(|text| clean_meta_text(&text))
        .unwrap_or_default();
    if title.is_empty() {
        bail!("papers.cool 页面没有文献元数据");
    }
    let authors = meta_content(html, "citation_authors")
        .map(|raw| {
            raw.split(';')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(split_name)
                .collect()
        })
        .unwrap_or_default();
    let abstract_note = meta_content(html, "citation_abstract")
        .map(|text| clean_meta_text(&text))
        .unwrap_or_default();
    let pdf_url = meta_content(html, "citation_pdf_url")
        .map(|url| url.split("||").next().unwrap_or(&url).trim().to_string())
        .filter(|url| is_http_url(url))
        .unwrap_or_default();
    let public_url = meta_content(html, "citation_public_url").filter(|url| is_http_url(url));
    let publisher = meta_content(html, "citation_publisher");
    let doi = meta_content(html, "citation_doi").unwrap_or_default();
    let date = meta_content(html, "citation_date")
        .or_else(|| meta_content(html, "citation_year"))
        .map(|date| date.trim().to_string())
        .unwrap_or_default();
    let url = {
        let upstream = upstream_url.trim();
        if is_http_url(upstream) {
            upstream.to_string()
        } else {
            public_url.unwrap_or_else(|| format!("https://papers.cool/venue/{id}"))
        }
    };

    Ok(Paper {
        arxiv_id: None,
        title,
        authors,
        date,
        publication: publisher.clone().unwrap_or_default(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi,
        url,
        publisher: publisher.unwrap_or_default(),
        abstract_note,
        item_type: "conferencePaper".to_string(),
        tags: Vec::new(),
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn meta_content(html: &str, name: &str) -> Option<String> {
    let mut rest = html;
    while let Some(start) = rest.find("<meta") {
        let after = &rest[start + 5..];
        let end = after.find('>')?;
        let tag = &after[..end];
        rest = &after[end + 1..];
        let attributes = tag_attributes(tag);
        let matches_name = attributes.iter().any(|(key, value)| {
            (key.eq_ignore_ascii_case("name") || key.eq_ignore_ascii_case("property"))
                && value.eq_ignore_ascii_case(name)
        });
        if !matches_name {
            continue;
        }
        if let Some((_, content)) = attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("content"))
        {
            let content = content.trim();
            if !content.is_empty() {
                return Some(content.to_string());
            }
        }
    }
    None
}

fn tag_attributes(tag: &str) -> Vec<(String, String)> {
    let bytes = tag.as_bytes();
    let mut attributes = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        while index < bytes.len() && (bytes[index].is_ascii_whitespace() || bytes[index] == b'/') {
            index += 1;
        }
        let key_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'/'
        {
            index += 1;
        }
        if key_start == index {
            index += 1;
            continue;
        }
        let key = tag[key_start..index].to_string();
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            attributes.push((key, String::new()));
            continue;
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let quote = bytes[index];
        if quote == b'"' || quote == b'\'' {
            index += 1;
            let value_start = index;
            while index < bytes.len() && bytes[index] != quote {
                index += 1;
            }
            attributes.push((key, tag[value_start..index].to_string()));
            if index < bytes.len() {
                index += 1;
            }
        } else {
            let value_start = index;
            while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            attributes.push((key, tag[value_start..index].to_string()));
        }
    }
    attributes
}

fn clean_meta_text(text: &str) -> String {
    normalize_ws(&decode_entities(&strip_html(text)))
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

fn is_http_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.starts_with("https://") || url.starts_with("http://")
}

fn existing_title(root: &Path, paper: &Paper) -> Result<Option<String>> {
    let existing = library_db::load(&config_db_path(root))?;
    Ok(existing
        .items
        .iter()
        .find(|item| {
            (!paper.doi.is_empty() && item.doi.eq_ignore_ascii_case(&paper.doi))
                || (!paper.url.is_empty() && item.url.eq_ignore_ascii_case(&paper.url))
        })
        .map(|item| item.title.clone()))
}

fn prepare_pdf(agent: &ureq::Agent, pdf_url: &str) -> (Option<Vec<u8>>, Option<String>) {
    if pdf_url.is_empty() || pdf_url.contains("doi.org/") {
        return (None, None);
    }
    match download(agent, pdf_url) {
        Ok(bytes) if bytes.starts_with(b"%PDF") => (Some(bytes), None),
        Ok(_) => (None, Some(format!("下载到的文件不是 PDF：{pdf_url}"))),
        Err(error) => (None, Some(format!("{error:#}"))),
    }
}

fn commit_paper(
    root: &Path,
    paper: Paper,
    pdf_bytes: Option<Vec<u8>>,
    pdf_error: Option<String>,
) -> Result<ImportSummary> {
    let key = unique_key(root, &paper)?;
    let folder = root.join("items").join(&key);
    let images = folder.join("images");
    fs::create_dir_all(&images).with_context(|| format!("creating {}", folder.display()))?;

    let mut pdf_path = None;
    if let Some(bytes) = &pdf_bytes {
        let path = folder.join("paper.pdf");
        fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        pdf_path = Some(path);
    }

    let mut cover = None;
    let mut pdf_page_count = 0;
    if let Some(path) = &pdf_path {
        if let Ok((image, page_count)) = pdf::render_cover(path, &images) {
            cover = Some(image);
            pdf_page_count = page_count;
        }
    }

    let note = notes_template(&paper, cover.as_deref());
    let note_path = folder.join("notes.md");
    fs::write(&note_path, note).with_context(|| format!("writing {}", note_path.display()))?;
    let pdf_link = paper.pdf_url.trim();
    let paper_url = if pdf_link.to_ascii_lowercase().contains(".pdf") || pdf_link.contains("/pdf/")
    {
        pdf_link.to_string()
    } else {
        paper.url.clone()
    };
    let mut fields = serde_json::Map::new();
    fields.insert(
        "paperUrl".to_string(),
        serde_json::Value::String(paper_url.clone()),
    );
    if !paper.code_url.is_empty() {
        fields.insert(
            "codeUrl".to_string(),
            serde_json::Value::String(paper.code_url.clone()),
        );
    }
    if !paper.project_url.is_empty() {
        fields.insert(
            "projectUrl".to_string(),
            serde_json::Value::String(paper.project_url.clone()),
        );
    }
    let metadata = serde_json::json!({
        "key": key,
        "type": paper.item_type,
        "title": paper.title,
        "creators": paper.authors.iter().map(|(first, last)| serde_json::json!({
            "first": first,
            "last": last,
        })).collect::<Vec<_>>(),
        "date": paper.date,
        "publication": paper.publication,
        "volume": paper.volume,
        "issue": paper.issue,
        "pages": paper.pages,
        "doi": paper.doi,
        "url": paper.url,
        "publisher": paper.publisher,
        "abstract_note": paper.abstract_note,
        "tags": paper.tags,
        "pdf": "paper.pdf",
        "notes": "notes.md",
        "fields": fields,
    });
    fs::write(
        folder.join("metadata.json"),
        serde_json::to_string_pretty(&metadata)?,
    )
    .with_context(|| format!("writing metadata for {key}"))?;

    library_db::ensure_library(root)?;
    let relative_pdf = pdf_path.as_ref().map(|_| format!("items/{key}/paper.pdf"));
    let mut link_metadata = std::collections::BTreeMap::from([("paperUrl".to_string(), paper_url)]);
    if !paper.code_url.is_empty() {
        link_metadata.insert("codeUrl".to_string(), paper.code_url.clone());
    }
    if !paper.project_url.is_empty() {
        link_metadata.insert("projectUrl".to_string(), paper.project_url.clone());
    }
    let record = library_db::NewItemRecord {
        key: key.clone(),
        item_type: paper.item_type.clone(),
        title: paper.title.clone(),
        creators: paper.authors.clone(),
        date: paper.date.clone(),
        publication: paper.publication.clone(),
        volume: paper.volume.clone(),
        issue: paper.issue.clone(),
        pages: paper.pages.clone(),
        doi: paper.doi.clone(),
        url: paper.url.clone(),
        isbn: String::new(),
        issn: String::new(),
        publisher: paper.publisher.clone(),
        language: String::new(),
        abstract_note: paper.abstract_note.clone(),
        tags: paper.tags.clone(),
        metadata: link_metadata,
        pdf_relative_path: relative_pdf,
    };
    library_db::add_item(root, &record)?;

    Ok(ImportSummary {
        key,
        title: paper.title,
        folder,
        pdf_path,
        page_count: pdf_page_count,
        pdf_error,
    })
}

/// Metadata fetched for an existing item without downloading a PDF.
#[derive(Clone, Debug, Default)]
pub struct FetchedMetadata {
    pub item_type: String,
    pub title: String,
    pub creators: Vec<(String, String)>,
    pub date: String,
    pub publication: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub doi: String,
    pub url: String,
    pub publisher: String,
    pub abstract_note: String,
    pub tags: Vec<String>,
}

/// Fetch metadata for an arXiv ID, DOI or URL.
pub fn fetch_metadata(raw_identifier: &str) -> Result<FetchedMetadata> {
    let (identifier, value) = parse_identifier(raw_identifier)?;
    let agent = http_agent();
    let paper = match identifier {
        Identifier::Arxiv => fetch_arxiv(&agent, &value)?,
        Identifier::Doi => fetch_crossref(&agent, &value)?,
    };
    Ok(FetchedMetadata {
        item_type: paper.item_type,
        title: paper.title,
        creators: paper.authors,
        date: paper.date,
        publication: paper.publication,
        volume: paper.volume,
        issue: paper.issue,
        pages: paper.pages,
        doi: paper.doi,
        url: paper.url,
        publisher: paper.publisher,
        abstract_note: paper.abstract_note,
        tags: paper.tags,
    })
}

/// Create a new library item from a local PDF file.
pub fn import_local_pdf(root: &Path, source: &Path) -> Result<ImportSummary> {
    let data = fs::read(source).with_context(|| format!("reading {}", source.display()))?;
    if !data.starts_with(b"%PDF") {
        bail!("该文件不是 PDF：{}", source.display());
    }
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("paper")
        .trim()
        .to_string();
    let fallback = if stem.is_empty() {
        "未命名文献".to_string()
    } else {
        stem.replace(['_', '-'], " ")
    };
    let title = pdf::document_title(source).unwrap_or(fallback);
    import_pdf_data(root, &data, &title)
}

/// Create a new library item from PDF bytes with an explicit title. Used by
/// the agent when it downloads an open-access PDF from a direct URL.
pub fn import_pdf_data(root: &Path, data: &[u8], title: &str) -> Result<ImportSummary> {
    if !data.starts_with(b"%PDF") {
        bail!("下载到的文件不是 PDF");
    }
    let title = if title.trim().is_empty() {
        "未命名文献".to_string()
    } else {
        title.trim().to_string()
    };

    library_db::ensure_library(root)?;
    let base = {
        let slug = slugify(&title);
        if slug.is_empty() {
            "local-pdf".to_string()
        } else {
            truncate(&slug, 64)
        }
    };
    let mut key = base.clone();
    let mut counter = 2;
    while root.join("items").join(&key).exists() {
        key = format!("{base}-{counter}");
        counter += 1;
    }

    let folder = root.join("items").join(&key);
    let images = folder.join("images");
    fs::create_dir_all(&images).with_context(|| format!("creating {}", folder.display()))?;
    let pdf_path = folder.join("paper.pdf");
    fs::write(&pdf_path, data).with_context(|| format!("writing {}", pdf_path.display()))?;

    let mut cover = None;
    let mut pdf_page_count = 0;
    if let Ok((image, page_count)) = pdf::render_cover(&pdf_path, &images) {
        cover = Some(image);
        pdf_page_count = page_count;
    }

    let date = library_db::current_date_string();
    let paper = Paper {
        arxiv_id: None,
        title: title.clone(),
        authors: Vec::new(),
        date: date.clone(),
        publication: String::new(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: String::new(),
        url: String::new(),
        publisher: String::new(),
        abstract_note: String::new(),
        item_type: "manuscript".to_string(),
        tags: Vec::new(),
        pdf_url: String::new(),
        code_url: String::new(),
        project_url: String::new(),
    };

    let note = notes_template(&paper, cover.as_deref());
    let note_path = folder.join("notes.md");
    fs::write(&note_path, note).with_context(|| format!("writing {}", note_path.display()))?;
    let metadata = serde_json::json!({
        "key": key,
        "type": "manuscript",
        "title": title,
        "creators": [],
        "date": date,
        "publication": "",
        "volume": "",
        "issue": "",
        "pages": "",
        "doi": "",
        "url": "",
        "publisher": "",
        "abstract_note": "",
        "tags": [],
        "pdf": "paper.pdf",
        "notes": "notes.md",
    });
    fs::write(
        folder.join("metadata.json"),
        serde_json::to_string_pretty(&metadata)?,
    )
    .with_context(|| format!("writing metadata for {key}"))?;

    let record = library_db::NewItemRecord {
        key: key.clone(),
        item_type: "manuscript".to_string(),
        title: title.clone(),
        creators: Vec::new(),
        date,
        publication: String::new(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: String::new(),
        url: String::new(),
        isbn: String::new(),
        issn: String::new(),
        publisher: String::new(),
        language: String::new(),
        abstract_note: String::new(),
        tags: Vec::new(),
        metadata: std::collections::BTreeMap::new(),
        pdf_relative_path: Some(format!("items/{key}/paper.pdf")),
    };
    library_db::add_item(root, &record)?;

    Ok(ImportSummary {
        key,
        title,
        folder,
        pdf_path: Some(pdf_path),
        page_count: pdf_page_count,
        pdf_error: None,
    })
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .proxy(crate::net::app_proxy())
        .user_agent(USER_AGENT)
        .build();
    ureq::Agent::new_with_config(config)
}

fn fetch_text(agent: &ureq::Agent, url: &str) -> Result<String> {
    let mut response = agent
        .get(url)
        .header(
            "Accept",
            "application/xml, application/json;q=0.9, text/plain;q=0.5",
        )
        .call()
        .with_context(|| format!("requesting {url}"))?;
    response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("reading {url}"))
}

fn download(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let mut response = agent
        .get(url)
        .header("Accept", "application/pdf")
        .call()
        .with_context(|| format!("downloading {url}"))?;
    response
        .body_mut()
        .with_config()
        .limit(80 * 1024 * 1024)
        .read_to_vec()
        .with_context(|| format!("reading {url}"))
}

fn parse_identifier(input: &str) -> Result<(Identifier, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("请输入 arXiv ID、DOI 或链接");
    }
    let lower = trimmed.to_lowercase();

    if lower.contains("arxiv.org/abs/") || lower.contains("arxiv.org/pdf/") {
        let marker = if lower.contains("arxiv.org/abs/") {
            "arxiv.org/abs/"
        } else {
            "arxiv.org/pdf/"
        };
        let start = lower.find(marker).unwrap_or_default() + marker.len();
        let id = trimmed[start..]
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .trim_end_matches(".pdf");
        return Ok((Identifier::Arxiv, id.to_string()));
    }
    if let Some(rest) = lower.strip_prefix("arxiv:") {
        return Ok((Identifier::Arxiv, rest.trim().to_string()));
    }
    if lower.contains("doi.org/") {
        let doi = trimmed
            .split("doi.org/")
            .nth(1)
            .unwrap_or_default()
            .split(['?', '#'])
            .next()
            .unwrap_or_default();
        return Ok((Identifier::Doi, doi.to_string()));
    }
    if lower.starts_with("10.") {
        return Ok((Identifier::Doi, trimmed.to_string()));
    }
    if is_arxiv_id(trimmed) {
        return Ok((Identifier::Arxiv, trimmed.to_string()));
    }
    bail!("无法识别该标识，请输入 arXiv ID（如 1706.03762）或 DOI")
}

fn is_arxiv_id(value: &str) -> bool {
    let base = match value.rsplit_once('v') {
        Some((base, version))
            if !version.is_empty() && version.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            base
        }
        _ => value,
    };
    if let Some((archive, number)) = base.split_once('/') {
        return !archive.is_empty()
            && archive
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.'))
            && number.len() == 7
            && number.chars().all(|ch| ch.is_ascii_digit());
    }
    let mut parts = base.split('.');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(left), Some(right), None)
            if left.len() == 4 && left.chars().all(|c| c.is_ascii_digit())
                && (right.len() == 4 || right.len() == 5)
                && right.chars().all(|c| c.is_ascii_digit())
    )
}

fn fetch_arxiv(agent: &ureq::Agent, id: &str) -> Result<Paper> {
    let url = format!("https://export.arxiv.org/api/query?id_list={id}");
    let xml = fetch_text(agent, &url)?;
    let document = Document::parse(&xml).context("parsing arXiv metadata")?;
    let entry = document
        .descendants()
        .find(|node| node.has_tag_name("entry"))
        .ok_or_else(|| anyhow!("arXiv 未返回这篇文献的元数据"))?;

    let title = child_text(entry, "title").unwrap_or_else(|| id.to_string());
    let abstract_note = child_text(entry, "summary").unwrap_or_default();
    let published = child_text(entry, "published").unwrap_or_default();
    let date = published.get(0..10).unwrap_or_default().to_string();
    let authors: Vec<(String, String)> = entry
        .children()
        .filter(|node| node.has_tag_name("author"))
        .filter_map(|node| child_text(node, "name"))
        .map(|name| split_name(&name))
        .collect();
    let doi = entry
        .descendants()
        .find(|node| node.tag_name().name() == "doi")
        .and_then(|node| node.text())
        .unwrap_or_default()
        .trim()
        .to_string();
    let journal_ref = entry
        .descendants()
        .find(|node| node.tag_name().name() == "journal_ref")
        .and_then(|node| node.text())
        .unwrap_or_default()
        .trim()
        .to_string();
    let tags: Vec<String> = entry
        .children()
        .filter(|node| node.has_tag_name("category"))
        .filter_map(|node| node.attribute("term"))
        .map(ToOwned::to_owned)
        .collect();
    let pdf_url = entry
        .children()
        .filter(|node| node.has_tag_name("link"))
        .find(|node| node.attribute("title") == Some("pdf"))
        .and_then(|node| node.attribute("href"))
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("https://arxiv.org/pdf/{id}"));

    Ok(Paper {
        arxiv_id: Some(id.to_string()),
        title: normalize_ws(&title),
        authors,
        date,
        publication: if journal_ref.is_empty() {
            "arXiv".to_string()
        } else {
            journal_ref
        },
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi,
        url: format!("https://arxiv.org/abs/{id}"),
        publisher: "arXiv".to_string(),
        abstract_note: normalize_ws(&abstract_note),
        item_type: "preprint".to_string(),
        tags,
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_crossref(agent: &ureq::Agent, doi: &str) -> Result<Paper> {
    let url = format!("https://api.crossref.org/works/{doi}");
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing Crossref metadata")?;
    let message = json
        .get("message")
        .ok_or_else(|| anyhow!("Crossref 未返回这篇文献的元数据"))?;

    let title = string_at(message, &["title", "0"]).unwrap_or_else(|| doi.to_string());
    let authors: Vec<(String, String)> = message
        .get("author")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|author| {
                    let given = author
                        .get("given")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let family = author
                        .get("family")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if given.is_empty() && family.is_empty() {
                        split_name(
                            author
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                        )
                    } else {
                        (given.to_string(), family.to_string())
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let date = message
        .get("issued")
        .or_else(|| message.get("published"))
        .and_then(|value| value.get("date-parts"))
        .and_then(Value::as_array)
        .and_then(|parts| parts.first())
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(Value::as_u64)
                .map(|part| part.to_string())
                .collect::<Vec<_>>()
                .join("-")
        })
        .unwrap_or_default();
    let publication = string_at(message, &["container-title", "0"]).unwrap_or_default();
    let abstract_note = strip_html(
        message
            .get("abstract")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    let tags: Vec<String> = message
        .get("subject")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let pdf_url = message
        .get("link")
        .and_then(Value::as_array)
        .and_then(|links| {
            links.iter().find_map(|link| {
                let content_type = link
                    .get("content-type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if content_type.contains("pdf") {
                    link.get("URL")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                } else {
                    None
                }
            })
        })
        .unwrap_or_else(|| format!("https://doi.org/{doi}"));
    let item_type = match message
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "proceedings-article" => "conferencePaper",
        "book" | "monograph" | "edited-book" => "book",
        "dissertation" => "thesis",
        "posted-content" => "preprint",
        _ => "journalArticle",
    }
    .to_string();

    Ok(Paper {
        arxiv_id: None,
        title: normalize_ws(&title),
        authors,
        date,
        publication,
        volume: string_at(message, &["volume"]).unwrap_or_default(),
        issue: string_at(message, &["issue"]).unwrap_or_default(),
        pages: string_at(message, &["page"]).unwrap_or_default(),
        doi: doi.to_string(),
        url: string_at(message, &["URL"]).unwrap_or_else(|| format!("https://doi.org/{doi}")),
        publisher: string_at(message, &["publisher"]).unwrap_or_default(),
        abstract_note,
        item_type,
        tags,
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn string_at(value: &Value, path: &[&str]) -> Option<String> {
    let mut current = value;
    for segment in path {
        current = if let Ok(index) = segment.parse::<usize>() {
            current.get(index)?
        } else {
            current.get(*segment)?
        };
    }
    match current {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.has_tag_name(name))
        .and_then(|child| child.text())
        .map(ToOwned::to_owned)
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn split_name(name: &str) -> (String, String) {
    let name = normalize_ws(name);
    if name.is_empty() {
        return ("".to_string(), "".to_string());
    }
    match name.rsplit_once(' ') {
        Some((first, last)) => (first.to_string(), last.to_string()),
        None => ("".to_string(), name),
    }
}

fn unique_key(root: &Path, paper: &Paper) -> Result<String> {
    let first = paper
        .authors
        .first()
        .map(|(_, last)| slugify(last))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "paper".to_string());
    let year = paper.date.get(0..4).unwrap_or("0000");
    let title = slugify(&paper.title);
    let base = if title.is_empty() {
        paper
            .arxiv_id
            .as_deref()
            .map(|id| id.replace('.', "-"))
            .unwrap_or_else(|| "paper".to_string())
    } else {
        format!("{first}-{year}-{title}")
    };
    let base = truncate(&base, 64);
    let mut key = base.clone();
    let mut counter = 2;
    while root.join("items").join(&key).exists() {
        key = format!("{base}-{counter}");
        counter += 1;
    }
    Ok(key)
}

fn slugify(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let mut last_dash = true;
    for ch in text.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_matches('-').to_string()
}

fn truncate(text: &str, max: usize) -> String {
    let text = text.trim_matches('-');
    if text.len() <= max {
        return text.to_string();
    }
    let mut cut = max;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].trim_end_matches('-').to_string()
}

fn notes_template(paper: &Paper, cover: Option<&Path>) -> String {
    let authors = paper
        .authors
        .iter()
        .map(|(first, last)| {
            if first.is_empty() {
                last.clone()
            } else {
                format!("{first} {last}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut note = format!(
        "# {}\n\n> [!info] 文献信息\n> **作者**：{}\n> **年份**：{}\n> **来源**：{}\n",
        paper.title,
        if authors.is_empty() {
            "未知"
        } else {
            &authors
        },
        paper.date.get(0..4).unwrap_or("—"),
        if paper.publication.is_empty() {
            paper.publisher.as_str()
        } else {
            paper.publication.as_str()
        }
    );
    if !paper.doi.is_empty() {
        note.push_str(&format!(
            "> **DOI**：[{}](https://doi.org/{})\n",
            paper.doi, paper.doi
        ));
    }
    if !paper.url.is_empty() {
        note.push_str(&format!("> **链接**：{}\n", paper.url));
    }
    note.push('\n');
    if cover.is_some() {
        note.push_str("![首页](images/first-page.png)\n\n");
    }
    note.push_str("## 摘要\n\n");
    note.push_str(if paper.abstract_note.is_empty() {
        "（暂无摘要）"
    } else {
        paper.abstract_note.as_str()
    });
    note.push_str(
        "\n\n## 研究问题\n\n- \n\n## 方法\n\n- \n\n## 关键结论\n\n- \n\n## 我的思考\n\n- \n\n## 关联\n\n- \n\n---\n\n#论文 #待读\n",
    );
    note
}

fn config_db_path(root: &Path) -> PathBuf {
    crate::config::database_path(root)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_arxiv_ids_and_dois() {
        assert_eq!(
            parse_identifier("1706.03762").unwrap(),
            (Identifier::Arxiv, "1706.03762".to_string())
        );
        assert_eq!(
            parse_identifier("https://arxiv.org/abs/1810.04805").unwrap(),
            (Identifier::Arxiv, "1810.04805".to_string())
        );
        assert_eq!(
            parse_identifier("https://arxiv.org/abs/hep-th/9901001").unwrap(),
            (Identifier::Arxiv, "hep-th/9901001".to_string())
        );
        assert_eq!(
            parse_identifier("https://arxiv.org/pdf/math.GT/0309136v2.pdf").unwrap(),
            (Identifier::Arxiv, "math.GT/0309136v2".to_string())
        );
        assert!(is_arxiv_id("1706.03762v5"));
        assert!(is_arxiv_id("hep-th/9901001"));
        assert!(!is_arxiv_id("not a paper"));
        assert_eq!(
            parse_identifier("https://doi.org/10.1145/3292500.3330701").unwrap(),
            (Identifier::Doi, "10.1145/3292500.3330701".to_string())
        );
        assert!(parse_identifier("not a paper").is_err());
    }

    #[test]
    fn accepts_old_style_arxiv_ids_only_for_arxiv() {
        assert!(valid_page_import_id("arxiv", "hep-th/9901001"));
        assert!(valid_page_import_id("arxiv", "2501.12345"));
        assert!(!valid_page_import_id("venue", "hep-th/9901001"));
        assert!(!valid_page_import_id("arxiv", "bad id"));
    }

    #[test]
    fn builds_safe_folder_keys() {
        assert_eq!(
            slugify("Attention Is All You Need!"),
            "attention-is-all-you-need"
        );
        assert_eq!(slugify("中文标题"), "");
        assert_eq!(truncate("a-b-c-d", 4), "a-b");
    }

    const WEB_PAPER_PAGE: &str = r#"<!DOCTYPE html><html><head>
<meta name="citation_title" content="Deterministic Image-to-Image Translation">
<meta name="citation_author" content="Xiao, Bohan">
<meta name="citation_author" content="Wang, Peiyong">
<meta name="citation_publication_date" content="2025">
<meta name="citation_conference_title" content="Proceedings of CVPR">
<meta name="citation_firstpage" content="28232">
<meta name="citation_lastpage" content="28241">
<meta name="citation_pdf_url" content="https://openaccess.thecvf.com/paper.pdf">
</head><body><div id="abstract">A deterministic bridge model &amp; experiments.</div></body></html>"#;

    #[test]
    fn parses_online_library_highwire_metadata() {
        let paper =
            parse_web_metadata(WEB_PAPER_PAGE, "https://openaccess.thecvf.com/paper.html").unwrap();
        assert_eq!(paper.title, "Deterministic Image-to-Image Translation");
        assert_eq!(
            paper.authors,
            vec![
                ("Bohan".to_string(), "Xiao".to_string()),
                ("Peiyong".to_string(), "Wang".to_string()),
            ]
        );
        assert_eq!(paper.date, "2025");
        assert_eq!(paper.publication, "Proceedings of CVPR");
        assert_eq!(paper.pages, "28232-28241");
        assert_eq!(
            paper.abstract_note,
            "A deterministic bridge model & experiments."
        );
        assert_eq!(paper.pdf_url, "https://openaccess.thecvf.com/paper.pdf");
        assert_eq!(paper.item_type, "conferencePaper");
    }

    #[test]
    fn falls_back_to_scraped_result_metadata() {
        let paper = paper_from_web_request(&WebImportRequest {
            title: "A result card title".to_string(),
            authors: vec!["Ada Lovelace".to_string()],
            publication: "Journal of Tests".to_string(),
            year: "2024".to_string(),
            doi: "https://doi.org/10.1000/example.".to_string(),
            ..Default::default()
        });
        assert_eq!(paper.title, "A result card title");
        assert_eq!(
            paper.authors,
            vec![("Ada".to_string(), "Lovelace".to_string())]
        );
        assert_eq!(paper.doi, "10.1000/example");
        assert_eq!(paper.date, "2024");
    }

    #[test]
    fn prefers_crossref_authors_when_doi_resolves() {
        let mut paper = paper_from_web_request(&WebImportRequest {
            title: "Attention Is All You Need".to_string(),
            authors: vec!["A Vaswani".to_string()],
            ..Default::default()
        });
        let fetched = paper_from_web_request(&WebImportRequest {
            title: "Attention Is All You Need".to_string(),
            authors: vec!["Ashish Vaswani".to_string()],
            ..Default::default()
        });
        merge_web_metadata(&mut paper, fetched, true);
        assert_eq!(
            paper.authors,
            vec![("Ashish".to_string(), "Vaswani".to_string())]
        );

        let mut scraped_page = paper_from_web_request(&WebImportRequest {
            title: "Attention Is All You Need".to_string(),
            authors: vec!["A Vaswani".to_string()],
            ..Default::default()
        });
        let page_metadata = paper_from_web_request(&WebImportRequest {
            title: "Attention Is All You Need".to_string(),
            authors: vec!["Ashish Vaswani".to_string()],
            ..Default::default()
        });
        merge_web_metadata(&mut scraped_page, page_metadata, false);
        assert_eq!(
            scraped_page.authors,
            vec![("A".to_string(), "Vaswani".to_string())]
        );
    }

    #[test]
    fn normalizes_doi_from_page_links() {
        assert_eq!(
            normalize_doi("https://doi.org/10.1000/example."),
            "10.1000/example"
        );
        assert_eq!(
            normalize_doi("https://dx.doi.org/10.1000/example)."),
            "10.1000/example"
        );
        assert_eq!(normalize_doi("doi:10.1000/example"), "10.1000/example");
    }

    const COOLPAPER_PAGE: &str = r#"<!DOCTYPE html><html><head>
<meta name="citation_title" content="Learning &amp; Storing&#039; Representations">
<meta name='citation_authors' content='Ben Cao; Plato'>
<meta name="citation_abstract" content="Students&#039; care &amp; rigor.">
<meta name="citation_pdf_url" content="https://example.org/paper.pdf||md5=abc">
<meta name="citation_public_url" content="https://papers.cool/venue/1@AAAI">
<meta name="citation_publisher" content="AAAI.2026">
<meta name="citation_year" content="2026">
</head><body id="venue"></body></html>"#;

    #[test]
    fn parses_coolpaper_highwire_metadata() {
        let paper =
            parse_coolpaper_page(COOLPAPER_PAGE, "1@AAAI", "https://ojs.example.org/view/1")
                .unwrap();
        assert_eq!(paper.title, "Learning & Storing' Representations");
        assert_eq!(
            paper.authors,
            vec![
                ("Ben".to_string(), "Cao".to_string()),
                (String::new(), "Plato".to_string()),
            ]
        );
        assert_eq!(paper.abstract_note, "Students' care & rigor.");
        assert_eq!(paper.pdf_url, "https://example.org/paper.pdf");
        assert_eq!(paper.publication, "AAAI.2026");
        assert_eq!(paper.date, "2026");
        assert_eq!(paper.url, "https://ojs.example.org/view/1");
        assert_eq!(paper.item_type, "conferencePaper");
    }

    #[test]
    fn coolpaper_url_falls_back_to_the_public_page() {
        let paper = parse_coolpaper_page(COOLPAPER_PAGE, "1@AAAI", "").unwrap();
        assert_eq!(paper.url, "https://papers.cool/venue/1@AAAI");
    }

    #[test]
    fn rejects_pages_without_citation_metadata() {
        assert!(parse_coolpaper_page("<html></html>", "1@AAAI", "").is_err());
    }

    #[test]
    fn stores_code_and_project_links_in_metadata() {
        let dir = tempfile::tempdir().unwrap();
        library_db::ensure_library(dir.path()).unwrap();
        let paper = Paper {
            arxiv_id: None,
            title: "Linked paper".to_string(),
            authors: vec![("Ada".to_string(), "Lovelace".to_string())],
            date: "2026".to_string(),
            publication: "Test".to_string(),
            volume: String::new(),
            issue: String::new(),
            pages: String::new(),
            doi: String::new(),
            url: "https://example.org/paper".to_string(),
            publisher: String::new(),
            abstract_note: String::new(),
            item_type: "preprint".to_string(),
            tags: Vec::new(),
            pdf_url: String::new(),
            code_url: "https://github.com/example/repo".to_string(),
            project_url: "https://example.org/project".to_string(),
        };
        let summary = commit_paper(dir.path(), paper, None, None).unwrap();
        let metadata = fs::read_to_string(summary.folder.join("metadata.json")).unwrap();
        assert!(metadata.contains("\"codeUrl\": \"https://github.com/example/repo\""));
        assert!(metadata.contains("\"projectUrl\": \"https://example.org/project\""));

        let library = library_db::load(&config_db_path(dir.path())).unwrap();
        let item = library
            .items
            .iter()
            .find(|item| item.key == summary.key)
            .unwrap();
        assert_eq!(
            item.metadata.get("codeUrl").map(String::as_str),
            Some("https://github.com/example/repo")
        );
        assert_eq!(
            item.metadata.get("projectUrl").map(String::as_str),
            Some("https://example.org/project")
        );
    }
}
