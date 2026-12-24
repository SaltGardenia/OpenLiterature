//! OpenAlex citation lookups used by the citation graph page.
//!
//! The page resolves each seed item to an OpenAlex work, then walks one step
//! backwards (references) and one step forwards (citing works). The functions
//! here are blocking so the UI can run them on the background executor and
//! keep the frame loop responsive.

use std::time::Duration;

use serde_json::Value;

const API: &str = "https://api.openalex.org/works";
const USER_AGENT: &str = concat!(
    "OpenLiterature/",
    env!("CARGO_PKG_VERSION"),
    " citation-graph"
);
const SELECT: &str = "id,doi,display_name,publication_year,authorships,primary_location,cited_by_count,referenced_works,is_retracted";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeedInput {
    pub key: String,
    pub title: String,
    pub doi: String,
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct OpenAlexWork {
    /// OpenAlex work id without the URL prefix, e.g. `W2626778328`.
    pub id: String,
    pub doi: String,
    pub title: String,
    pub year: Option<i32>,
    pub authors: Vec<String>,
    pub venue: String,
    pub cited_by_count: u64,
    /// OpenAlex ids of works this work cites.
    pub referenced_works: Vec<String>,
    pub landing_url: String,
    pub is_retracted: bool,
}

#[derive(Clone, Debug)]
pub struct ResolvedSeed {
    pub key: String,
    pub work: Option<OpenAlexWork>,
}

impl ResolvedSeed {
    pub fn reference_ids(&self) -> &[String] {
        self.work
            .as_ref()
            .map(|work| work.referenced_works.as_slice())
            .unwrap_or(&[])
    }
}

/// Resolve library seeds to OpenAlex works. Seeds with a DOI (or an arXiv URL
/// mapped to its DataCite DOI) are resolved in batches; title search is only a
/// bounded fallback so a large library cannot turn into hundreds of requests.
pub fn resolve_seeds(seeds: &[SeedInput]) -> Result<Vec<ResolvedSeed>, String> {
    let agent = http_agent();
    let mut resolved: Vec<Option<OpenAlexWork>> = vec![None; seeds.len()];
    let mut doi_groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut doi_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for (index, seed) in seeds.iter().enumerate() {
        if let Some(doi) = seed_doi(seed) {
            let slot = *doi_index.entry(doi.clone()).or_insert_with(|| {
                doi_groups.push((doi, Vec::new()));
                doi_groups.len() - 1
            });
            doi_groups[slot].1.push(index);
        }
    }

    for chunk in doi_groups.chunks(40) {
        let filter = format!(
            "doi:{}",
            chunk
                .iter()
                .map(|(doi, _)| doi.as_str())
                .collect::<Vec<_>>()
                .join("|")
        );
        let url = format!(
            "{API}?filter={}&per-page=50&select={SELECT}",
            percent_encode(&filter)
        );
        let works = fetch_works_url(&agent, &url)?;
        let mut by_doi = std::collections::HashMap::new();
        for work in works {
            by_doi.insert(normalize_doi(&work.doi), work);
        }
        for (doi, indices) in chunk {
            if let Some(work) = by_doi.get(&normalize_doi(doi)) {
                for index in indices {
                    resolved[*index] = Some(work.clone());
                }
            }
        }
    }

    let mut title_budget = 16;
    for (index, seed) in seeds.iter().enumerate() {
        if resolved[index].is_some() || title_budget == 0 {
            continue;
        }
        let title = seed.title.trim();
        if title.is_empty() {
            continue;
        }
        title_budget -= 1;
        let url = format!(
            "{API}?search={}&per-page=3&select={SELECT}",
            percent_encode(title)
        );
        let works = fetch_works_url(&agent, &url).unwrap_or_default();
        let wanted = normalize_title(title);
        resolved[index] = works.into_iter().find(|work| {
            let candidate = normalize_title(&work.title);
            !candidate.is_empty()
                && (candidate == wanted
                    || candidate.contains(&wanted)
                    || wanted.contains(&candidate))
        });
    }

    Ok(seeds
        .iter()
        .enumerate()
        .map(|(index, seed)| ResolvedSeed {
            key: seed.key.clone(),
            work: resolved[index].take(),
        })
        .collect())
}

/// Fetch one chunk of works by OpenAlex id (up to 50 ids per request).
pub fn fetch_works_chunk(ids: &[String]) -> Result<Vec<OpenAlexWork>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let agent = http_agent();
    let filter = format!("openalex_id:{}", ids.join("|"));
    let url = format!(
        "{API}?filter={}&per-page=50&select={SELECT}",
        percent_encode(&filter)
    );
    fetch_works_url(&agent, &url)
}

/// Fetch the most cited works that cite any of the seed works.
pub fn fetch_citations(
    seed_ids: &[String],
    limit: usize,
) -> Result<(Vec<OpenAlexWork>, u64), String> {
    if seed_ids.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let agent = http_agent();
    let filter = format!("cites:{}", seed_ids.join("|"));
    let url = format!(
        "{API}?filter={}&per-page={}&sort=cited_by_count:desc&select={SELECT}",
        percent_encode(&filter),
        limit.clamp(1, 200)
    );
    let (value, works) = fetch_works_value(&agent, &url)?;
    let total = value
        .pointer("/meta/count")
        .and_then(Value::as_u64)
        .unwrap_or(works.len() as u64);
    Ok((works, total))
}

/// Build the DOI to use for a seed, including the arXiv DataCite DOI.
pub fn seed_doi(seed: &SeedInput) -> Option<String> {
    let doi = normalize_doi(&seed.doi);
    if !doi.is_empty() && doi.starts_with("10.") {
        return Some(doi);
    }
    if let Some(arxiv) = arxiv_id(&seed.url).or_else(|| arxiv_id(&seed.doi)) {
        return Some(format!("10.48550/arxiv.{}", arxiv.to_lowercase()));
    }
    let normalized = normalize_doi(&seed.url);
    if normalized.starts_with("10.") {
        return Some(normalized);
    }
    None
}

/// Extract an arXiv id from a URL or bare id, stripping the version suffix.
pub fn arxiv_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = if let Some(index) = raw.find("arxiv.org/abs/") {
        &raw[index + "arxiv.org/abs/".len()..]
    } else if let Some(index) = raw.find("arxiv.org/pdf/") {
        &raw[index + "arxiv.org/pdf/".len()..]
    } else if let Some(stripped) = raw.strip_prefix("arXiv:") {
        stripped
    } else if raw
        .split_once('.')
        .map(|(before, _)| before.len() >= 4 && before.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
    {
        raw
    } else {
        return None;
    };
    let candidate = candidate
        .split(['?', '#'])
        .next()
        .unwrap_or(candidate)
        .trim_end_matches(".pdf");
    let candidate = strip_arxiv_version(candidate);
    if candidate.len() >= 7
        && candidate
            .chars()
            .all(|character| character.is_ascii_digit() || character == '.' || character == '/')
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn strip_arxiv_version(id: &str) -> &str {
    // Old-style ids (math.GT/0309136) contain a slash but no version letter.
    if let Some(position) = id.rfind('v')
        && position > 0
        && id[position + 1..]
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return &id[..position];
    }
    id
}

pub fn normalize_doi(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("doi:")
        .trim()
        .to_lowercase()
}

pub fn normalize_title(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut space = false;
    for character in raw.chars() {
        if character.is_alphanumeric() {
            for lower in character.to_lowercase() {
                output.push(lower);
            }
            space = false;
        } else if !space && !output.is_empty() {
            output.push(' ');
            space = true;
        }
    }
    output.trim().to_string()
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(40)))
            .timeout_connect(Some(Duration::from_secs(12)))
            .http_status_as_error(false)
            .proxy(crate::net::app_proxy())
            .user_agent(USER_AGENT)
            .build(),
    )
}

fn fetch_works_url(agent: &ureq::Agent, url: &str) -> Result<Vec<OpenAlexWork>, String> {
    Ok(fetch_works_value(agent, url)?.1)
}

fn fetch_works_value(agent: &ureq::Agent, url: &str) -> Result<(Value, Vec<OpenAlexWork>), String> {
    let mut response = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|error| format!("连接 OpenAlex 失败：{error}"))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("读取 OpenAlex 响应失败：{error}"))?;
    if status != 200 {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .or_else(|| value.get("error"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| body.chars().take(180).collect());
        return Err(format!("OpenAlex 返回 HTTP {status}：{detail}"));
    }
    let value: Value =
        serde_json::from_str(&body).map_err(|error| format!("解析 OpenAlex JSON 失败：{error}"))?;
    let works = value
        .get("results")
        .and_then(Value::as_array)
        .map(|results| results.iter().filter_map(parse_work).collect())
        .unwrap_or_default();
    Ok((value, works))
}

fn parse_work(value: &Value) -> Option<OpenAlexWork> {
    let id = work_id(value.get("id")?.as_str()?);
    if id.is_empty() {
        return None;
    }
    let authors = value
        .get("authorships")
        .and_then(Value::as_array)
        .map(|authors| {
            authors
                .iter()
                .filter_map(|authorship| {
                    authorship
                        .pointer("/author/display_name")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .take(12)
                .collect()
        })
        .unwrap_or_default();
    let venue = value
        .pointer("/primary_location/source/display_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let doi = value
        .get("doi")
        .and_then(Value::as_str)
        .map(normalize_doi)
        .unwrap_or_default();
    let landing_url = value
        .pointer("/primary_location/landing_page_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(OpenAlexWork {
        id: id.to_string(),
        doi,
        title: value
            .get("display_name")
            .and_then(Value::as_str)
            .unwrap_or("Untitled")
            .to_string(),
        year: value
            .get("publication_year")
            .and_then(Value::as_i64)
            .map(|year| year as i32),
        authors,
        venue,
        cited_by_count: value
            .get("cited_by_count")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        referenced_works: value
            .get("referenced_works")
            .and_then(Value::as_array)
            .map(|works| {
                works
                    .iter()
                    .filter_map(Value::as_str)
                    .map(work_id)
                    .filter(|id| !id.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        landing_url,
        is_retracted: value
            .get("is_retracted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn work_id(raw: &str) -> &str {
    raw.rsplit('/').next().unwrap_or(raw)
}

fn percent_encode(text: &str) -> String {
    let mut output = String::with_capacity(text.len() * 3);
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'|' => {
                output.push(*byte as char)
            }
            b' ' => output.push_str("%20"),
            other => output.push_str(&format!("%{other:02X}")),
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arxiv_ids_cover_urls_and_versions() {
        assert_eq!(
            arxiv_id("https://arxiv.org/abs/1706.03762"),
            Some("1706.03762".into())
        );
        assert_eq!(
            arxiv_id("https://arxiv.org/pdf/1706.03762v7.pdf"),
            Some("1706.03762".into())
        );
        assert_eq!(arxiv_id("arXiv:1810.04805"), Some("1810.04805".into()));
        assert_eq!(arxiv_id("math.GT/0309136"), None);
    }

    #[test]
    fn seed_doi_uses_arxiv_datacite() {
        let seed = SeedInput {
            key: "attention".into(),
            title: "Attention Is All You Need".into(),
            doi: String::new(),
            url: "https://arxiv.org/abs/1706.03762v7".into(),
        };
        assert_eq!(seed_doi(&seed), Some("10.48550/arxiv.1706.03762".into()));
    }

    #[test]
    fn titles_normalize_for_matching() {
        assert_eq!(
            normalize_title("BERT: Pre-training of Deep Bidirectional Transformers!"),
            "bert pre training of deep bidirectional transformers"
        );
    }

    #[test]
    fn parses_openalex_works() {
        let value: Value = serde_json::from_str(
            r#"{
                "id": "https://openalex.org/W2626778328",
                "doi": "https://doi.org/10.48550/arXiv.1706.03762",
                "display_name": "Attention Is All You Need",
                "publication_year": 2017,
                "cited_by_count": 137305,
                "is_retracted": false,
                "referenced_works": ["https://openalex.org/W1", "https://openalex.org/W2"],
                "authorships": [{"author": {"display_name": "Ashish Vaswani"}}],
                "primary_location": {
                    "landing_page_url": "https://arxiv.org/abs/1706.03762",
                    "source": {"display_name": "arXiv"}
                }
            }"#,
        )
        .unwrap();
        let work = parse_work(&value).unwrap();
        assert_eq!(work.id, "W2626778328");
        assert_eq!(work.doi, "10.48550/arxiv.1706.03762");
        assert_eq!(work.year, Some(2017));
        assert_eq!(work.authors, vec!["Ashish Vaswani"]);
        assert_eq!(work.referenced_works, vec!["W1", "W2"]);
        assert_eq!(work.venue, "arXiv");
    }
}
