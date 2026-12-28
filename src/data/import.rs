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
    online_sources::{self, OnlineResolver},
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
    /// Catalog id of the page the row came from (empty for pages imported
    /// before the catalog existed).
    pub source: String,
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
    let resolver = online_sources::source(request.source.trim())
        .map(|source| source.resolver)
        .unwrap_or(OnlineResolver::Generic);
    // A resolver-specific API usually knows the venue's own metadata better
    // than a generic Crossref record; fall back to DOI, the page itself and
    // finally a Crossref title search so list-only rows still import.
    let mut fetched = fetch_by_resolver(&agent, resolver, &paper);
    let mut prefer_authors = fetched.is_some();
    // A resolver API knows the paper's own title; the page may only expose the
    // site name (OpenReview forum pages do not carry citation tags).
    let prefer_title = fetched.is_some();
    // Chinese databases gate server-side requests, so their rows import from
    // the metadata the embedded page already collected. Refetching the URL can
    // return a login/CAPTCHA page and a Crossref title search may match a
    // different article.
    if resolver != OnlineResolver::Page {
        if fetched.is_none() && !paper.doi.is_empty() {
            fetched = fetch_crossref(&agent, &paper.doi).ok();
            prefer_authors = fetched.is_some();
        }
        if fetched.is_none() && is_http_url(&paper.url) && !looks_like_pdf(&paper.url) {
            fetched = fetch_text(&agent, &paper.url)
                .ok()
                .and_then(|html| parse_web_metadata(&html, &paper.url));
            prefer_authors = false;
        }
        if fetched.is_none() && paper.title.trim().len() >= 12 {
            fetched = fetch_crossref_search(&agent, &paper.title).ok();
            prefer_authors = fetched.is_some();
        }
    }
    if let Some(fetched) = fetched {
        if prefer_title && !fetched.title.trim().is_empty() {
            paper.title = fetched.title.clone();
        }
        merge_web_metadata(&mut paper, fetched, prefer_authors);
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
    if paper.pdf_url.is_empty() {
        if looks_like_pdf(&paper.url) {
            paper.pdf_url = paper.url.clone();
        } else {
            paper.pdf_url = known_pdf_url(&paper.url);
        }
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
    let mut doi = normalize_doi(&request.doi);
    if doi.is_empty() {
        doi = doi_from_url(&request.url);
    }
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

/// PubMed/Europe PMC often write names as "Zhang Y". Treat a short trailing
/// token as initials so creators stay first-last.
fn split_author_name(name: &str) -> (String, String) {
    let name = clean_meta_text(name);
    if !name.contains(',')
        && let Some((head, tail)) = name.rsplit_once(' ')
        && tail.len() <= 3
        && tail.chars().any(|ch| ch.is_ascii_uppercase())
        && tail.chars().all(|ch| ch.is_ascii_uppercase() || ch == '.')
    {
        return (
            tail.trim_end_matches('.').to_string(),
            head.trim().to_string(),
        );
    }
    split_web_author(&name)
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
    Ok(crossref_paper(message, doi))
}

/// Crossref returns the same work shape for DOI lookups and title searches,
/// so both paths share one parser.
fn crossref_paper(message: &Value, doi: &str) -> Paper {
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

    Paper {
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
    }
}

/// Percent-decodes a URL fragment just enough to recover identifiers such as
/// DOIs that Crossref-style links escape (`10.1000%2Fxyz`).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode_query(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else if byte == b' ' {
            encoded.push('+');
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split(['?', '#']).nth(1)?;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key.eq_ignore_ascii_case(name) && !value.is_empty() {
            return Some(percent_decode(value));
        }
    }
    None
}

/// Extract a DOI from a landing-page URL, including publisher paths such as
/// `/doi/10.1145/...` and query strings such as `?doi=10.1000%2Fxyz`.
fn doi_from_url(url: &str) -> String {
    let decoded = percent_decode(url);
    let Some(pos) = decoded.find("10.") else {
        return String::new();
    };
    let candidate = &decoded[pos..];
    let end = candidate
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '<' | '>' | '?' | '#' | '&'))
        .unwrap_or(candidate.len());
    let doi = candidate[..end].trim_end_matches(['.', ',', ';', ')', ']', '}']);
    if doi.contains('/') && doi.len() > 4 {
        doi.to_string()
    } else {
        String::new()
    }
}

fn pubmed_ids(url: &str) -> (String, String) {
    let decoded = percent_decode(url);
    let mut pmid = String::new();
    if let Some(rest) = decoded.split("pubmed.ncbi.nlm.nih.gov/").nth(1) {
        pmid = rest
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>();
    }
    if pmid.is_empty() {
        for marker in ["/article/MED/", "/abstract/MED/", "/MED/"] {
            if let Some(rest) = decoded.split(marker).nth(1) {
                let id: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
                if !id.is_empty() {
                    pmid = id;
                    break;
                }
            }
        }
    }
    let mut pmcid = String::new();
    let lower = decoded.to_ascii_lowercase();
    let mut offset = 0;
    while let Some(pos) = lower[offset..].find("pmc") {
        let start = offset + pos;
        let digits: String = decoded[start + 3..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            pmcid = format!("PMC{digits}");
            break;
        }
        offset = start + 3;
    }
    (pmid, pmcid)
}

fn openreview_id(url: &str) -> Option<String> {
    if !url.to_ascii_lowercase().contains("openreview.net") {
        return None;
    }
    query_param(url, "id").or_else(|| {
        let path = url.split(['?', '#']).next().unwrap_or(url);
        path.rsplit('/')
            .next()
            .filter(|segment| segment.len() >= 6 && !segment.contains('.'))
            .map(ToOwned::to_owned)
    })
}

fn arxiv_id_from_doi(doi: &str) -> Option<String> {
    let lower = doi.to_ascii_lowercase();
    let rest = lower.strip_prefix("10.48550/arxiv.")?;
    (!rest.is_empty()).then(|| rest.to_string())
}

fn arxiv_id_from_url(url: &str) -> Option<String> {
    if let Ok((Identifier::Arxiv, id)) = parse_identifier(url) {
        Some(id)
    } else {
        None
    }
}

fn resolver_identifier(doi: &str, url: &str) -> Option<String> {
    arxiv_id_from_doi(doi).or_else(|| arxiv_id_from_url(url))
}

fn first_item(value: &Value) -> Option<&Value> {
    match value {
        Value::Array(items) => items.first(),
        Value::Object(_) => Some(value),
        _ => None,
    }
}

fn text_or_array(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items
            .iter()
            .flat_map(|item| match item {
                Value::String(text) => vec![text.clone()],
                Value::Object(_) => item
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|text| vec![text.to_string()])
                    .unwrap_or_default(),
                _ => Vec::new(),
            })
            .collect(),
        Value::Object(_) => value
            .get("text")
            .and_then(Value::as_str)
            .map(|text| vec![text.to_string()])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn fetch_by_resolver(
    agent: &ureq::Agent,
    resolver: OnlineResolver,
    paper: &Paper,
) -> Option<Paper> {
    match resolver {
        OnlineResolver::Arxiv => {
            resolver_identifier(&paper.doi, &paper.url).and_then(|id| fetch_arxiv(agent, &id).ok())
        }
        OnlineResolver::EuropePmc => {
            let (pmid, pmcid) = pubmed_ids(&paper.url);
            let query = if !paper.doi.is_empty() {
                format!("DOI:\"{}\"", paper.doi)
            } else if !pmcid.is_empty() {
                format!("PMCID:{pmcid}")
            } else if !pmid.is_empty() {
                format!("EXT_ID:{pmid} AND SRC:MED")
            } else if !paper.title.trim().is_empty() {
                format!("TITLE:\"{}\"", paper.title.trim())
            } else {
                return None;
            };
            fetch_europe_pmc(agent, &query).ok()
        }
        OnlineResolver::OpenReview => {
            openreview_id(&paper.url).and_then(|id| fetch_openreview(agent, &id).ok())
        }
        OnlineResolver::Dblp => {
            let title = paper.title.trim();
            (!title.is_empty())
                .then(|| fetch_dblp(agent, title).ok())
                .flatten()
        }
        OnlineResolver::SemanticScholar => fetch_semantic_scholar(agent, paper).ok(),
        OnlineResolver::OpenAlex => fetch_openalex(agent, paper).ok(),
        OnlineResolver::Inspire => fetch_inspire(agent, paper).ok(),
        OnlineResolver::Doi | OnlineResolver::Generic | OnlineResolver::Page => None,
    }
}

fn fetch_europe_pmc(agent: &ureq::Agent, query: &str) -> Result<Paper> {
    let url = format!(
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&format=json&resultType=core&pageSize=1",
        encode_query(query)
    );
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing Europe PMC metadata")?;
    let result = json
        .get("resultList")
        .and_then(|value| value.get("result"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| anyhow!("Europe PMC 未返回这篇文献的元数据"))?;
    europe_pmc_paper(result).ok_or_else(|| anyhow!("Europe PMC 元数据缺少标题"))
}

fn europe_pmc_paper(value: &Value) -> Option<Paper> {
    let title = string_at(value, &["title"])?;
    let title = clean_meta_text(&title);
    if title.is_empty() {
        return None;
    }
    let authors = value
        .get("authorList")
        .and_then(|list| list.get("author"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|author| {
                    if let Some(name) = string_at(author, &["collectiveName"]) {
                        return Some((String::new(), name));
                    }
                    let full = string_at(author, &["fullName"])
                        .or_else(|| string_at(author, &["lastName"]))
                        .map(|name| split_author_name(&name));
                    let given = string_at(author, &["firstName"]).unwrap_or_default();
                    let last = string_at(author, &["lastName"]).unwrap_or_default();
                    if !last.is_empty() {
                        Some((given, last))
                    } else {
                        full
                    }
                })
                .filter(|(first, last)| !first.is_empty() || !last.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let pmid = string_at(value, &["pmid"]).unwrap_or_default();
    let pmcid = string_at(value, &["pmcid"]).unwrap_or_default();
    let source = string_at(value, &["source"]).unwrap_or_else(|| "MED".to_string());
    let url = if !pmid.is_empty() {
        format!("https://europepmc.org/article/{source}/{pmid}")
    } else {
        String::new()
    };
    // Unpaywall PDF entries often point at a repository landing page. The
    // Europe PMC render endpoint is the reliable direct PDF for a PMCID.
    let pdf_url = if !pmcid.is_empty() {
        format!("https://europepmc.org/articles/{pmcid}?pdf=render")
    } else {
        value
            .get("fullTextUrlList")
            .and_then(|list| list.get("fullTextUrl"))
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find_map(|item| {
                    let style = string_at(item, &["documentStyle"])
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if style != "pdf" {
                        return None;
                    }
                    string_at(item, &["url"]).filter(|url| is_http_url(url) && looks_like_pdf(url))
                })
            })
            .unwrap_or_default()
    };
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date: string_at(value, &["pubYear"])
            .or_else(|| string_at(value, &["journalInfo", "yearOfPublication"]))
            .unwrap_or_default(),
        publication: string_at(value, &["journalTitle"])
            .or_else(|| string_at(value, &["journalInfo", "journal", "title"]))
            .or_else(|| string_at(value, &["journalInfo", "journal", "medlineAbbreviation"]))
            .unwrap_or_default(),
        volume: string_at(value, &["journalVolume"])
            .or_else(|| string_at(value, &["journalInfo", "volume"]))
            .unwrap_or_default(),
        issue: string_at(value, &["issue"])
            .or_else(|| string_at(value, &["journalInfo", "issue"]))
            .unwrap_or_default(),
        pages: string_at(value, &["pageInfo"]).unwrap_or_default(),
        doi: normalize_doi(&string_at(value, &["doi"]).unwrap_or_default()),
        url,
        publisher: String::new(),
        abstract_note: clean_meta_text(&string_at(value, &["abstractText"]).unwrap_or_default()),
        item_type: "journalArticle".to_string(),
        tags: Vec::new(),
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_openreview(agent: &ureq::Agent, id: &str) -> Result<Paper> {
    let url = format!(
        "https://api2.openreview.net/notes?forum={}",
        encode_query(id)
    );
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing OpenReview metadata")?;
    let note = json
        .get("notes")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| anyhow!("OpenReview 未返回这篇文献的元数据"))?;
    openreview_paper(note, id).ok_or_else(|| anyhow!("OpenReview 元数据缺少标题"))
}

fn openreview_field(content: &Value, key: &str) -> Option<String> {
    let value = content.get(key)?;
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    if let Some(items) = value.as_array() {
        let text = items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("; ");
        return (!text.is_empty()).then_some(text);
    }
    let inner = value.get("value")?;
    if let Some(text) = inner.as_str() {
        return Some(text.to_string());
    }
    let text = inner
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("; ");
    (!text.is_empty()).then_some(text)
}

fn openreview_paper(note: &Value, id: &str) -> Option<Paper> {
    let content = note.get("content")?;
    let title = clean_meta_text(&openreview_field(content, "title")?);
    if title.is_empty() {
        return None;
    }
    let authors = openreview_field(content, "authors")
        .map(|raw| {
            raw.split([';', ','])
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(split_web_author)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let date = note
        .get("pdate")
        .or_else(|| note.get("cdate"))
        .and_then(Value::as_i64)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|time| time.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date,
        publication: openreview_field(content, "venue")
            .map(|venue| clean_meta_text(&venue))
            .unwrap_or_else(|| "OpenReview".to_string()),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: String::new(),
        url: format!("https://openreview.net/forum?id={id}"),
        publisher: "OpenReview".to_string(),
        abstract_note: openreview_field(content, "abstract")
            .map(|text| clean_meta_text(&text))
            .unwrap_or_default(),
        item_type: "conferencePaper".to_string(),
        tags: Vec::new(),
        pdf_url: format!("https://openreview.net/pdf?id={id}"),
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_dblp(agent: &ureq::Agent, title: &str) -> Result<Paper> {
    let url = format!(
        "https://dblp.org/search/publ/api?q={}&format=json&h=1",
        encode_query(title)
    );
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing DBLP metadata")?;
    let hit = json
        .get("result")
        .and_then(|value| value.get("hits"))
        .and_then(|value| value.get("hit"))
        .and_then(first_item)
        .ok_or_else(|| anyhow!("DBLP 未返回这篇文献的元数据"))?;
    dblp_paper(hit).ok_or_else(|| anyhow!("DBLP 元数据缺少标题"))
}

fn dblp_paper(hit: &Value) -> Option<Paper> {
    let info = hit.get("info")?;
    let title = clean_meta_text(&string_at(info, &["title"])?);
    if title.is_empty() {
        return None;
    }
    let authors = info
        .get("authors")
        .and_then(|value| value.get("author"))
        .map(|value| {
            text_or_array(value)
                .into_iter()
                .map(|name| split_web_author(&clean_meta_text(&name)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let kind = string_at(info, &["type"]).unwrap_or_default();
    let item_type = if kind.to_ascii_lowercase().contains("conference") {
        "conferencePaper"
    } else if kind.to_ascii_lowercase().contains("thesis") {
        "thesis"
    } else if kind.to_ascii_lowercase().contains("book") {
        "book"
    } else {
        "journalArticle"
    }
    .to_string();
    let doi = normalize_doi(&string_at(info, &["doi"]).unwrap_or_default());
    let url = string_at(info, &["url"])
        .or_else(|| string_at(info, &["ee"]))
        .unwrap_or_default();
    let pdf_url = string_at(info, &["ee"])
        .filter(|url| looks_like_pdf(url))
        .unwrap_or_default();
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date: string_at(info, &["year"]).unwrap_or_default(),
        publication: string_at(info, &["venue"]).unwrap_or_default(),
        volume: string_at(info, &["volume"]).unwrap_or_default(),
        issue: string_at(info, &["number"]).unwrap_or_default(),
        pages: string_at(info, &["pages"]).unwrap_or_default(),
        doi,
        url,
        publisher: String::new(),
        abstract_note: String::new(),
        item_type,
        tags: Vec::new(),
        pdf_url,
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn semantic_scholar_paper(value: &Value) -> Option<Paper> {
    let title = clean_meta_text(&string_at(value, &["title"])?);
    if title.is_empty() {
        return None;
    }
    let authors = value
        .get("authors")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|author| string_at(author, &["name"]))
                .map(|name| split_web_author(&name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let publication_types = value
        .get("publicationTypes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let item_type = if publication_types.contains("conference") {
        "conferencePaper"
    } else if publication_types.contains("book") {
        "book"
    } else {
        "journalArticle"
    }
    .to_string();
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date: string_at(value, &["year"]).unwrap_or_default(),
        publication: string_at(value, &["venue"]).unwrap_or_default(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: normalize_doi(
            &value
                .get("externalIds")
                .and_then(|ids| string_at(ids, &["DOI"]))
                .unwrap_or_default(),
        ),
        url: string_at(value, &["url"]).unwrap_or_default(),
        publisher: String::new(),
        abstract_note: string_at(value, &["abstract"])
            .map(|text| clean_meta_text(&text))
            .unwrap_or_default(),
        item_type,
        tags: Vec::new(),
        pdf_url: value
            .get("openAccessPdf")
            .and_then(|pdf| string_at(pdf, &["url"]))
            .unwrap_or_default(),
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_semantic_scholar(agent: &ureq::Agent, paper: &Paper) -> Result<Paper> {
    let fields = "title,authors,year,venue,abstract,openAccessPdf,externalIds,publicationTypes,url";
    let url = if !paper.doi.is_empty() {
        format!(
            "https://api.semanticscholar.org/graph/v1/paper/DOI:{}?fields={fields}",
            encode_query(&paper.doi)
        )
    } else if !paper.title.trim().is_empty() {
        format!(
            "https://api.semanticscholar.org/graph/v1/paper/search?query={}&limit=1&fields={fields}",
            encode_query(paper.title.trim())
        )
    } else {
        bail!("Semantic Scholar 导入缺少标题或 DOI");
    };
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing Semantic Scholar metadata")?;
    let value = json
        .get("data")
        .and_then(|data| data.as_array())
        .and_then(|items| items.first())
        .or_else(|| json.get("title").map(|_| &json))
        .ok_or_else(|| anyhow!("Semantic Scholar 未返回这篇文献的元数据"))?;
    semantic_scholar_paper(value).ok_or_else(|| anyhow!("Semantic Scholar 元数据缺少标题"))
}

fn openalex_abstract(value: &Value) -> String {
    let Some(index) = value.as_object() else {
        return String::new();
    };
    let mut words: Vec<(u64, String)> = Vec::new();
    for (word, positions) in index {
        let Some(positions) = positions.as_array() else {
            continue;
        };
        for position in positions.iter().filter_map(Value::as_u64) {
            words.push((position, word.clone()));
        }
    }
    words.sort_by_key(|(position, _)| *position);
    words
        .into_iter()
        .map(|(_, word)| word)
        .collect::<Vec<_>>()
        .join(" ")
}

fn openalex_paper(value: &Value) -> Option<Paper> {
    let title = clean_meta_text(&string_at(value, &["title"])?);
    if title.is_empty() {
        return None;
    }
    let authors = value
        .get("authorships")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|authorship| {
                    authorship
                        .get("author")
                        .and_then(|author| string_at(author, &["display_name"]))
                })
                .map(|name| split_web_author(&name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let location = value.get("primary_location");
    let publication = location
        .and_then(|location| location.get("source"))
        .and_then(|source| string_at(source, &["display_name"]))
        .unwrap_or_default();
    let publisher = location
        .and_then(|location| location.get("source"))
        .and_then(|source| string_at(source, &["host_organization_name"]))
        .unwrap_or_default();
    let kind = string_at(value, &["type"]).unwrap_or_default();
    let item_type = if kind.contains("conference") || kind.contains("proceedings") {
        "conferencePaper"
    } else if kind == "book" || kind == "book-chapter" {
        "book"
    } else if kind == "dissertation" {
        "thesis"
    } else {
        "journalArticle"
    }
    .to_string();
    Some(Paper {
        arxiv_id: None,
        title,
        authors,
        date: string_at(value, &["publication_year"]).unwrap_or_default(),
        publication,
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: normalize_doi(&string_at(value, &["doi"]).unwrap_or_default()),
        url: string_at(value, &["id"]).unwrap_or_default(),
        publisher,
        abstract_note: openalex_abstract(
            &value
                .get("abstract_inverted_index")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        item_type,
        tags: Vec::new(),
        pdf_url: value
            .get("open_access")
            .and_then(|access| string_at(access, &["oa_url"]))
            .unwrap_or_default(),
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_openalex(agent: &ureq::Agent, paper: &Paper) -> Result<Paper> {
    let url = if !paper.doi.is_empty() {
        format!(
            "https://api.openalex.org/works/doi:{}",
            encode_query(&paper.doi)
        )
    } else if !paper.title.trim().is_empty() {
        format!(
            "https://api.openalex.org/works?search={}&per-page=1",
            encode_query(paper.title.trim())
        )
    } else {
        bail!("OpenAlex 导入缺少标题或 DOI");
    };
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing OpenAlex metadata")?;
    let value = json
        .get("results")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .or_else(|| json.get("title").map(|_| &json))
        .ok_or_else(|| anyhow!("OpenAlex 未返回这篇文献的元数据"))?;
    openalex_paper(value).ok_or_else(|| anyhow!("OpenAlex 元数据缺少标题"))
}

fn inspire_paper(metadata: &Value) -> Option<Paper> {
    let title = clean_meta_text(
        &metadata
            .get("titles")
            .and_then(Value::as_array)
            .and_then(|titles| titles.first())
            .and_then(|title| string_at(title, &["title"]))?,
    );
    if title.is_empty() {
        return None;
    }
    let authors = metadata
        .get("authors")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|author| string_at(author, &["full_name"]))
                .map(|name| split_web_author(&name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let publication = metadata
        .get("publication_info")
        .and_then(Value::as_array)
        .and_then(|items| items.first());
    let date = publication
        .and_then(|info| string_at(info, &["pubyear"]))
        .unwrap_or_default();
    let venue = publication
        .and_then(|info| string_at(info, &["journal_title"]))
        .unwrap_or_default();
    let arxiv_id = metadata
        .get("arxiv_eprints")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|entry| string_at(entry, &["value"]));
    let doi = metadata
        .get("dois")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|entry| string_at(entry, &["value"]))
        .unwrap_or_default();
    let control = string_at(metadata, &["control_number"]).unwrap_or_default();
    Some(Paper {
        arxiv_id: arxiv_id.clone(),
        title,
        authors,
        date,
        publication: venue,
        volume: publication
            .and_then(|info| string_at(info, &["journal_volume"]))
            .unwrap_or_default(),
        issue: publication
            .and_then(|info| string_at(info, &["journal_issue"]))
            .unwrap_or_default(),
        pages: publication
            .and_then(|info| string_at(info, &["page_start"]))
            .unwrap_or_default(),
        doi: normalize_doi(&doi),
        url: if control.is_empty() {
            String::new()
        } else {
            format!("https://inspirehep.net/literature/{control}")
        },
        publisher: String::new(),
        abstract_note: metadata
            .get("abstracts")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|entry| string_at(entry, &["value"]))
            .map(|text| clean_meta_text(&text))
            .unwrap_or_default(),
        item_type: "journalArticle".to_string(),
        tags: Vec::new(),
        pdf_url: arxiv_id
            .map(|id| format!("https://arxiv.org/pdf/{id}"))
            .unwrap_or_default(),
        code_url: String::new(),
        project_url: String::new(),
    })
}

fn fetch_inspire(agent: &ureq::Agent, paper: &Paper) -> Result<Paper> {
    let query = if !paper.doi.is_empty() {
        format!("doi:\"{}\"", paper.doi)
    } else if let Some(id) = resolver_identifier(&paper.doi, &paper.url) {
        format!("arxiv:{id}")
    } else if !paper.title.trim().is_empty() {
        format!("title:\"{}\"", paper.title.trim())
    } else {
        bail!("INSPIRE 导入缺少标题、DOI 或 arXiv 标识");
    };
    let url = format!(
        "https://inspirehep.net/api/literature?q={}&size=1&fields=titles,authors.full_name,publication_info,dois,arxiv_eprints,abstracts,control_number",
        encode_query(&query)
    );
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing INSPIRE metadata")?;
    let metadata = json
        .get("hits")
        .and_then(|hits| hits.get("hits"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|hit| hit.get("metadata"))
        .ok_or_else(|| anyhow!("INSPIRE 未返回这篇文献的元数据"))?;
    inspire_paper(metadata).ok_or_else(|| anyhow!("INSPIRE 元数据缺少标题"))
}

fn fetch_crossref_search(agent: &ureq::Agent, title: &str) -> Result<Paper> {
    let url = format!(
        "https://api.crossref.org/works?query.bibliographic={}&rows=1",
        encode_query(title)
    );
    let text = fetch_text(agent, &url)?;
    let json: Value = serde_json::from_str(&text).context("parsing Crossref search")?;
    let item = json
        .get("message")
        .and_then(|message| message.get("items"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| anyhow!("Crossref 未找到这篇文献"))?;
    let doi = string_at(item, &["DOI"]).unwrap_or_default();
    if doi.is_empty() {
        bail!("Crossref 搜索结果缺少 DOI");
    }
    Ok(crossref_paper(item, &doi))
}

/// Common landing-page URL shapes that expose a downloadable PDF next to the
/// HTML page. Only used when the page metadata did not provide a PDF link.
fn known_pdf_url(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if let Some(id) = arxiv_id_from_url(url) {
        return format!("https://arxiv.org/pdf/{id}");
    }
    if lower.contains("openreview.net/")
        && let Some(id) = openreview_id(url)
    {
        return format!("https://openreview.net/pdf?id={id}");
    }
    if lower.contains("biorxiv.org/content/") || lower.contains("medrxiv.org/content/") {
        let trimmed = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .trim_end_matches('/');
        if !trimmed.to_ascii_lowercase().ends_with(".pdf")
            && !trimmed.to_ascii_lowercase().ends_with(".full")
        {
            return format!("{trimmed}.full.pdf");
        }
    }
    if lower.contains("nber.org/papers/")
        && let Some(id) = url.rsplit('/').next()
        && id.starts_with('w')
        && id[1..].chars().all(|ch| ch.is_ascii_digit())
    {
        return format!("https://www.nber.org/system/files/working_papers/{id}/{id}.pdf");
    }
    if lower.contains("dl.acm.org/doi/")
        && let Some(pos) = lower.find("/doi/")
    {
        let rest = &url[pos + 5..];
        let rest = rest
            .strip_prefix("abs/")
            .or_else(|| rest.strip_prefix("full/"))
            .or_else(|| rest.strip_prefix("pdf/"))
            .unwrap_or(rest);
        if !rest.is_empty() {
            return format!("https://dl.acm.org/doi/pdf/{rest}");
        }
    }
    if lower.contains("link.springer.com/") {
        for marker in ["/article/", "/chapter/"] {
            if let Some(pos) = lower.find(marker) {
                let doi = &url[pos + marker.len()..];
                let doi = doi.split(['?', '#']).next().unwrap_or(doi);
                if !doi.is_empty() {
                    return format!("https://link.springer.com/content/pdf/{doi}.pdf");
                }
            }
        }
    }
    if lower.contains("sciencedirect.com/science/article/pii/")
        && let Some(pos) = lower.find("/pii/")
    {
        let pii = &url[pos + 5..];
        let pii = pii.split(['?', '#', '/']).next().unwrap_or(pii);
        if !pii.is_empty() {
            return format!(
                "https://www.sciencedirect.com/science/article/pii/{pii}/pdfft?isDTMRedir=true&download=true"
            );
        }
    }
    if lower.contains("europepmc.org/") {
        let (_, pmcid) = pubmed_ids(url);
        if !pmcid.is_empty() {
            return format!("https://europepmc.org/articles/{pmcid}?pdf=render");
        }
    }
    String::new()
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
    #[test]
    fn extracts_identifiers_from_catalog_urls() {
        assert_eq!(
            doi_from_url("https://dl.acm.org/doi/10.1145/3292500.3330701"),
            "10.1145/3292500.3330701"
        );
        assert_eq!(
            doi_from_url("https://example.org/x?doi=10.1000%2Fabc"),
            "10.1000/abc"
        );
        assert_eq!(doi_from_url("https://example.org/no-doi"), "");
        assert_eq!(
            pubmed_ids("https://pubmed.ncbi.nlm.nih.gov/26544944/"),
            ("26544944".to_string(), String::new())
        );
        assert_eq!(
            pubmed_ids("https://europepmc.org/article/PMC/PMC3353536"),
            (String::new(), "PMC3353536".to_string())
        );
        assert_eq!(
            openreview_id("https://openreview.net/forum?id=abcDEF123").as_deref(),
            Some("abcDEF123")
        );
        assert_eq!(
            arxiv_id_from_url("https://arxiv.org/abs/2501.12345"),
            Some("2501.12345".to_string())
        );
    }

    const EUROPE_PMC_RESULT: &str = r#"{
      "resultList": {"result": [{
        "id": "26544944", "source": "MED", "pmid": "26544944",
        "pmcid": "PMC4591471", "doi": "10.1038/nature14956",
        "title": "A biomedical paper",
        "authorString": "Doe J",
        "authorList": {"author": [
          {"fullName": "Jane Doe", "firstName": "Jane", "lastName": "Doe"},
          {"fullName": "Alan Turing", "firstName": "Alan", "lastName": "Turing"},
          {"fullName": "Zhang Y", "firstName": "Y", "lastName": "Zhang"}
        ]},
        "journalTitle": "Nature", "pubYear": "2015",
        "journalVolume": "526", "issue": "7571", "pageInfo": "112-117",
        "abstractText": "An abstract.",
        "fullTextUrlList": {"fullTextUrl": [
          {"availability": "Open access", "documentStyle": "pdf",
           "url": "https://europepmc.org/articles/PMC4591471?pdf=render"}
        ]}
      }]}
    }"#;

    #[test]
    fn parses_europe_pmc_metadata() {
        let json: Value = serde_json::from_str(EUROPE_PMC_RESULT).unwrap();
        let result = &json["resultList"]["result"][0];
        let paper = europe_pmc_paper(result).unwrap();
        assert_eq!(paper.title, "A biomedical paper");
        assert_eq!(
            paper.authors,
            vec![
                ("Jane".to_string(), "Doe".to_string()),
                ("Alan".to_string(), "Turing".to_string()),
                ("Y".to_string(), "Zhang".to_string()),
            ]
        );
        assert_eq!(paper.date, "2015");
        assert_eq!(paper.publication, "Nature");
        assert_eq!(paper.doi, "10.1038/nature14956");
        assert_eq!(paper.pages, "112-117");
        assert_eq!(
            paper.pdf_url,
            "https://europepmc.org/articles/PMC4591471?pdf=render"
        );
        assert_eq!(paper.url, "https://europepmc.org/article/MED/26544944");
    }

    #[test]
    fn europe_pmc_falls_back_to_journal_info() {
        let value = serde_json::json!({
            "pmid": "38189543",
            "pmcid": "PMC10772984",
            "source": "MED",
            "title": "A nested journal record.",
            "pubYear": "2023",
            "journalInfo": {
                "volume": "25",
                "issue": "1",
                "journal": {"title": "Briefings in bioinformatics"}
            },
            "pageInfo": "bbad467"
        });
        let paper = europe_pmc_paper(&value).unwrap();
        assert_eq!(paper.publication, "Briefings in bioinformatics");
        assert_eq!(paper.volume, "25");
        assert_eq!(paper.issue, "1");
        assert_eq!(
            paper.pdf_url,
            "https://europepmc.org/articles/PMC10772984?pdf=render"
        );
    }

    const OPENREVIEW_NOTE: &str = r#"{"notes": [{
      "id": "abc", "forum": "abc",
      "content": {
        "title": {"value": "An OpenReview paper"},
        "authors": {"value": ["Ada Lovelace", "Alan Turing"]},
        "abstract": {"value": "Review abstract."},
        "venue": {"value": "ICLR 2025"}
      },
      "pdate": 1735689600000
    }]}"#;

    #[test]
    fn parses_openreview_metadata() {
        let json: Value = serde_json::from_str(OPENREVIEW_NOTE).unwrap();
        let paper = openreview_paper(&json["notes"][0], "abc").unwrap();
        assert_eq!(paper.title, "An OpenReview paper");
        assert_eq!(paper.publication, "ICLR 2025");
        assert_eq!(paper.item_type, "conferencePaper");
        assert_eq!(paper.pdf_url, "https://openreview.net/pdf?id=abc");
        assert!(paper.date.starts_with("2025"), "{}", paper.date);
    }

    const DBLP_HIT: &str = r#"{"result": {"hits": {"hit": [{"info": {
      "title": "A DBLP paper.",
      "authors": {"author": [
        {"@pid": "1", "text": "Ada Lovelace"},
        {"text": "Alan Turing"}
      ]},
      "venue": "ICML", "year": "2024",
      "type": "Conference and Workshop Papers",
      "doi": "10.1000/xyz", "ee": "https://doi.org/10.1000/xyz",
      "url": "https://dblp.org/rec/conf/icml/xyz"
    }}]}}}"#;

    #[test]
    fn parses_dblp_metadata() {
        let json: Value = serde_json::from_str(DBLP_HIT).unwrap();
        let paper = dblp_paper(&json["result"]["hits"]["hit"][0]).unwrap();
        assert_eq!(paper.title, "A DBLP paper.");
        assert_eq!(
            paper.authors,
            vec![
                ("Ada".to_string(), "Lovelace".to_string()),
                ("Alan".to_string(), "Turing".to_string()),
            ]
        );
        assert_eq!(paper.date, "2024");
        assert_eq!(paper.item_type, "conferencePaper");
        assert_eq!(paper.doi, "10.1000/xyz");
    }

    const SEMANTIC_SCHOLAR_PAPER: &str = r#"{"data": [{
      "title": "A Semantic Scholar paper",
      "authors": [{"name": "Ada Lovelace"}, {"name": "Alan Turing"}],
      "year": 2024, "venue": "NeurIPS", "abstract": "Semantic abstract.",
      "openAccessPdf": {"url": "https://example.org/s2.pdf"},
      "externalIds": {"DOI": "10.1000/s2"},
      "publicationTypes": ["Conference"],
      "url": "https://www.semanticscholar.org/paper/xyz"
    }]}"#;

    #[test]
    fn parses_semantic_scholar_metadata() {
        let json: Value = serde_json::from_str(SEMANTIC_SCHOLAR_PAPER).unwrap();
        let paper = semantic_scholar_paper(&json["data"][0]).unwrap();
        assert_eq!(paper.title, "A Semantic Scholar paper");
        assert_eq!(paper.doi, "10.1000/s2");
        assert_eq!(paper.item_type, "conferencePaper");
        assert_eq!(paper.pdf_url, "https://example.org/s2.pdf");
        assert_eq!(paper.abstract_note, "Semantic abstract.");
    }

    const OPENALEX_WORK: &str = r#"{"results": [{
      "title": "An OpenAlex paper",
      "publication_year": 2024,
      "doi": "https://doi.org/10.1000/openalex",
      "type": "article",
      "authorships": [{"author": {"display_name": "Ada Lovelace"}}],
      "primary_location": {"source": {
        "display_name": "Journal of Tests",
        "host_organization_name": "Test Press"
      }},
      "open_access": {"oa_url": "https://example.org/oa.pdf"},
      "abstract_inverted_index": {"Hello": [0], "world": [1]}
    }]}"#;

    #[test]
    fn parses_openalex_metadata_and_rebuilds_abstract() {
        let json: Value = serde_json::from_str(OPENALEX_WORK).unwrap();
        let paper = openalex_paper(&json["results"][0]).unwrap();
        assert_eq!(paper.title, "An OpenAlex paper");
        assert_eq!(paper.doi, "10.1000/openalex");
        assert_eq!(paper.publication, "Journal of Tests");
        assert_eq!(paper.publisher, "Test Press");
        assert_eq!(paper.date, "2024");
        assert_eq!(paper.abstract_note, "Hello world");
        assert_eq!(paper.pdf_url, "https://example.org/oa.pdf");
    }

    const INSPIRE_HIT: &str = r#"{"hits": {"hits": [{"metadata": {
      "titles": [{"title": "An INSPIRE paper"}],
      "authors": [{"full_name": "Ada Lovelace"}],
      "publication_info": [{
        "journal_title": "JHEP", "pubyear": "2023",
        "journal_volume": "1", "page_start": "1"
      }],
      "dois": [{"value": "10.1000/inspire"}],
      "arxiv_eprints": [{"value": "2301.00001"}],
      "abstracts": [{"value": "Inspire abstract."}],
      "control_number": 123
    }}]}}"#;

    #[test]
    fn parses_inspire_metadata() {
        let json: Value = serde_json::from_str(INSPIRE_HIT).unwrap();
        let paper = inspire_paper(&json["hits"]["hits"][0]["metadata"]).unwrap();
        assert_eq!(paper.title, "An INSPIRE paper");
        assert_eq!(paper.doi, "10.1000/inspire");
        assert_eq!(paper.publication, "JHEP");
        assert_eq!(paper.date, "2023");
        assert_eq!(paper.url, "https://inspirehep.net/literature/123");
        assert_eq!(paper.pdf_url, "https://arxiv.org/pdf/2301.00001");
    }

    #[test]
    fn derives_pdf_links_for_catalog_landing_pages() {
        assert_eq!(
            known_pdf_url("https://arxiv.org/abs/2501.12345"),
            "https://arxiv.org/pdf/2501.12345"
        );
        assert_eq!(
            known_pdf_url("https://openreview.net/forum?id=abcDEF123"),
            "https://openreview.net/pdf?id=abcDEF123"
        );
        assert_eq!(
            known_pdf_url("https://www.biorxiv.org/content/10.1101/2024.01.01.123456v1"),
            "https://www.biorxiv.org/content/10.1101/2024.01.01.123456v1.full.pdf"
        );
        assert_eq!(
            known_pdf_url("https://www.nber.org/papers/w31415"),
            "https://www.nber.org/system/files/working_papers/w31415/w31415.pdf"
        );
        assert_eq!(
            known_pdf_url("https://dl.acm.org/doi/abs/10.1145/123"),
            "https://dl.acm.org/doi/pdf/10.1145/123"
        );
        assert_eq!(
            known_pdf_url("https://link.springer.com/article/10.1007/s00134-024-0001-2"),
            "https://link.springer.com/content/pdf/10.1007/s00134-024-0001-2.pdf"
        );
        assert_eq!(known_pdf_url("https://example.org/plain"), "");
    }

    #[test]
    fn web_request_uses_doi_embedded_in_the_page_url() {
        let paper = paper_from_web_request(&WebImportRequest {
            url: "https://link.springer.com/article/10.1007/s00134-024-0001-2".to_string(),
            ..Default::default()
        });
        assert_eq!(paper.doi, "10.1007/s00134-024-0001-2");
    }
}
