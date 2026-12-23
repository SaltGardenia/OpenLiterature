//! BibTeX, RIS and CSL-JSON parsing and serialization.
//!
//! The parsers are intentionally forgiving: real-world exports contain
//! comments, `@string` macros, nested braces and mixed field casing. Unknown
//! fields are preserved in `Record::metadata` so a round-trip does not silently
//! drop information the metadata editor can display.

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use anyhow::{Result, anyhow, bail};
use serde_json::Value;

use crate::data::model::Item;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bibtex,
    Ris,
    CslJson,
}

#[derive(Clone, Debug, Default)]
pub struct Record {
    pub key: Option<String>,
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
    pub isbn: String,
    pub issn: String,
    pub publisher: String,
    pub language: String,
    pub abstract_note: String,
    pub tags: Vec<String>,
    pub metadata: BTreeMap<String, String>,
}

pub fn detect_format(path: Option<&Path>, text: &str) -> Format {
    if let Some(extension) = path
        .and_then(Path::extension)
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
    {
        match extension.as_str() {
            "bib" => return Format::Bibtex,
            "ris" => return Format::Ris,
            "json" | "csl" => return Format::CslJson,
            _ => {}
        }
    }
    let trimmed = text.trim_start();
    if trimmed.starts_with('@') {
        Format::Bibtex
    } else if trimmed.starts_with('[') || trimmed.starts_with('{') {
        Format::CslJson
    } else if trimmed.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("TY  -") || line.starts_with("TY -") || line.starts_with("ER  -")
    }) {
        Format::Ris
    } else {
        Format::Bibtex
    }
}

pub fn parse(path: Option<&Path>, text: &str) -> Result<(Format, Vec<Record>)> {
    let format = detect_format(path, text);
    let records = match format {
        Format::Bibtex => parse_bibtex(text)?,
        Format::Ris => parse_ris(text)?,
        Format::CslJson => parse_csl_json(text)?,
    };
    if records.is_empty() {
        bail!("没有解析到任何文献记录");
    }
    Ok((format, records))
}

// ---------------------------------------------------------------------------
// BibTeX

pub fn parse_bibtex(text: &str) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    for (entry_type, body) in bibtex_entries(text) {
        let entry_type = entry_type.to_ascii_lowercase();
        if matches!(entry_type.as_str(), "comment" | "preamble" | "string") {
            continue;
        }
        let (key, fields) = split_key_and_fields(&body);
        let mut record = Record {
            key: key.clone(),
            item_type: bib_type_to_item(&entry_type, &fields),
            ..Record::default()
        };
        let get = |name: &str| {
            fields
                .get(name)
                .map(|value| clean_latex(value))
                .unwrap_or_default()
        };
        record.title = get("title");
        record.creators = parse_bib_names(&get("author"));
        if record.creators.is_empty() {
            record.creators = parse_bib_names(&get("editor"));
        }
        record.date = get("date");
        if record.date.is_empty() {
            record.date = get("year");
        }
        record.publication = first_non_empty(&[
            get("journal"),
            get("journaltitle"),
            get("booktitle"),
            get("series"),
            get("howpublished"),
        ]);
        record.volume = get("volume");
        record.issue = first_non_empty(&[get("number"), get("issue")]);
        record.pages = get("pages").replace("--", "-");
        record.doi = normalize_doi(&get("doi"));
        record.url = get("url");
        record.isbn = get("isbn");
        record.issn = get("issn");
        record.publisher = first_non_empty(&[get("publisher"), get("school"), get("institution")]);
        record.language = get("language");
        record.abstract_note = get("abstract");
        record.tags = split_keywords(&get("keywords"));
        for (name, value) in &fields {
            if is_known_bib_field(name) {
                continue;
            }
            let value = clean_latex(value);
            if !value.trim().is_empty() {
                record.metadata.insert(name.clone(), value);
            }
        }
        if record.title.trim().is_empty() {
            continue;
        }
        records.push(record);
    }
    Ok(records)
}

fn bibtex_entries(text: &str) -> Vec<(String, String)> {
    let bytes = text.as_bytes();
    let mut entries = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'@' {
            index += 1;
            continue;
        }
        let start = index + 1;
        let mut cursor = start;
        while cursor < bytes.len()
            && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
        {
            cursor += 1;
        }
        let entry_type = text[start..cursor].trim().to_string();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || (bytes[cursor] != b'{' && bytes[cursor] != b'(') {
            index = cursor.max(index + 1);
            continue;
        }
        let open = bytes[cursor];
        let close = if open == b'{' { b'}' } else { b')' };
        let body_start = cursor + 1;
        let mut depth = 1usize;
        let mut quote = false;
        let mut escaped = false;
        cursor = body_start;
        while cursor < bytes.len() {
            let byte = bytes[cursor];
            if quote {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quote = false;
                }
            } else if byte == b'"' {
                quote = true;
            } else if byte == b'{' {
                depth += 1;
            } else if byte == close {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            cursor += 1;
        }
        if cursor < bytes.len() {
            entries.push((entry_type, text[body_start..cursor].to_string()));
        }
        index = cursor + 1;
    }
    entries
}

fn split_key_and_fields(body: &str) -> (Option<String>, BTreeMap<String, String>) {
    let mut fields = BTreeMap::new();
    let start = skip_space(body, 0);
    let mut cursor = start;
    while cursor < body.len() {
        let character = body[cursor..].chars().next().unwrap_or(',');
        if character == ',' {
            break;
        }
        cursor += character.len_utf8();
    }
    let key = body[start..cursor].trim();
    let key = if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    };
    if cursor < body.len() {
        cursor += 1;
    }
    while cursor < body.len() {
        cursor = skip_space_and_commas(body, cursor);
        if cursor >= body.len() {
            break;
        }
        let name_start = cursor;
        while cursor < body.len() {
            let character = body[cursor..].chars().next().unwrap_or('=');
            if character == '=' || character.is_whitespace() || character == ',' {
                break;
            }
            cursor += character.len_utf8();
        }
        let name = body[name_start..cursor].trim().to_ascii_lowercase();
        cursor = skip_space(body, cursor);
        if cursor >= body.len() || body.as_bytes()[cursor] != b'=' {
            cursor = skip_to_next_comma(body, cursor);
            continue;
        }
        cursor += 1;
        let mut value = String::new();
        loop {
            cursor = skip_space(body, cursor);
            let (part, next) = read_bib_value(body, cursor);
            value.push_str(&part);
            cursor = next;
            cursor = skip_space(body, cursor);
            if cursor < body.len() && body.as_bytes()[cursor] == b'#' {
                cursor += 1;
                continue;
            }
            break;
        }
        if !name.is_empty() && !value.trim().is_empty() {
            fields.insert(name, value);
        }
        cursor = skip_to_next_comma(body, cursor);
    }
    (key, fields)
}

fn read_bib_value(text: &str, start: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    if start >= bytes.len() {
        return (String::new(), start);
    }
    let mut cursor = start;
    match bytes[cursor] {
        b'{' => {
            cursor += 1;
            let mut depth = 1usize;
            let mut output = String::new();
            while cursor < bytes.len() {
                let byte = bytes[cursor];
                if byte == b'{' {
                    depth += 1;
                    output.push('{');
                } else if byte == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        cursor += 1;
                        break;
                    }
                    output.push('}');
                } else {
                    output.push(byte as char);
                }
                cursor += 1;
            }
            (output, cursor)
        }
        b'"' => {
            cursor += 1;
            let mut output = String::new();
            let mut escaped = false;
            while cursor < bytes.len() {
                let byte = bytes[cursor];
                if escaped {
                    output.push(byte as char);
                    escaped = false;
                } else if byte == b'\\' {
                    output.push('\\');
                    escaped = true;
                } else if byte == b'"' {
                    cursor += 1;
                    break;
                } else {
                    output.push(byte as char);
                }
                cursor += 1;
            }
            (output, cursor)
        }
        _ => {
            let mut output = String::new();
            while cursor < bytes.len() {
                let byte = bytes[cursor];
                if byte == b',' || byte == b'#' || byte == b'\n' {
                    break;
                }
                output.push(byte as char);
                cursor += 1;
            }
            (output.trim().to_string(), cursor)
        }
    }
}

fn skip_space(text: &str, mut index: usize) -> usize {
    while index < text.len() && text.as_bytes()[index].is_ascii_whitespace() {
        index += 1;
    }
    index
}

fn skip_space_and_commas(text: &str, mut index: usize) -> usize {
    while index < text.len()
        && (text.as_bytes()[index].is_ascii_whitespace() || text.as_bytes()[index] == b',')
    {
        index += 1;
    }
    index
}

fn skip_to_next_comma(text: &str, mut index: usize) -> usize {
    while index < text.len() && text.as_bytes()[index] != b',' {
        index += 1;
    }
    index
}

fn is_known_bib_field(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "author"
            | "editor"
            | "date"
            | "year"
            | "journal"
            | "journaltitle"
            | "booktitle"
            | "series"
            | "howpublished"
            | "volume"
            | "number"
            | "issue"
            | "pages"
            | "doi"
            | "url"
            | "isbn"
            | "issn"
            | "publisher"
            | "school"
            | "institution"
            | "language"
            | "abstract"
            | "keywords"
    )
}

fn bib_type_to_item(entry_type: &str, fields: &BTreeMap<String, String>) -> String {
    match entry_type {
        "article" => "journalArticle",
        "inproceedings" | "conference" => "conferencePaper",
        "book" => "book",
        "inbook" | "incollection" => "bookSection",
        "phdthesis" | "mastersthesis" | "thesis" => "thesis",
        "techreport" => "report",
        "unpublished" => "manuscript",
        "online" | "electronic" | "www" => "webpage",
        "misc" => {
            if fields.contains_key("eprint") || fields.contains_key("archiveprefix") {
                "preprint"
            } else {
                "journalArticle"
            }
        }
        "preprint" => "preprint",
        _ => "journalArticle",
    }
    .to_string()
}

fn parse_bib_names(raw: &str) -> Vec<(String, String)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut depth = 0i32;
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if depth == 0
            && index + 5 <= chars.len()
            && chars[index..index + 5]
                .iter()
                .collect::<String>()
                .eq_ignore_ascii_case(" and ")
        {
            if !current.trim().is_empty() {
                names.push(current.trim().to_string());
            }
            current.clear();
            index += 5;
            continue;
        }
        if character == '{' {
            depth += 1;
        } else if character == '}' {
            depth -= 1;
        }
        current.push(character);
        index += 1;
    }
    if !current.trim().is_empty() {
        names.push(current.trim().to_string());
    }
    names
        .into_iter()
        .map(|name| clean_latex(&name))
        .filter(|name| !name.trim().is_empty() && !name.eq_ignore_ascii_case("others"))
        .map(|name| split_person_name(&name))
        .collect()
}

fn split_person_name(name: &str) -> (String, String) {
    let name = name.trim();
    if let Some((last, first)) = name.split_once(',') {
        let first = first.trim();
        let last = last.trim();
        if first.is_empty() {
            return (String::new(), last.to_string());
        }
        return (first.to_string(), last.to_string());
    }
    let parts: Vec<&str> = name.split_whitespace().collect();
    if parts.len() > 1 {
        let last = parts.last().copied().unwrap_or_default().to_string();
        (parts[..parts.len() - 1].join(" "), last)
    } else {
        (String::new(), name.to_string())
    }
}

fn first_non_empty<const N: usize>(values: &[String; N]) -> String {
    values
        .iter()
        .find(|value| !value.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

fn normalize_doi(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("doi:")
        .to_string()
}

fn split_keywords(raw: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for part in raw.split([';', ',', '|']) {
        let part = part.trim();
        if !part.is_empty() && !tags.iter().any(|tag| tag == part) {
            tags.push(part.to_string());
        }
    }
    tags
}

/// Turn common LaTeX escapes into plain text and drop grouping braces.
pub fn clean_latex(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\\' {
            match chars.peek().copied() {
                Some('&') | Some('%') | Some('$') | Some('#') | Some('_') | Some('{')
                | Some('}') => {
                    output.push(chars.next().unwrap_or_default());
                }
                Some('\'') | Some('"') | Some('`') | Some('^') | Some('~') | Some('=') => {
                    chars.next();
                    // Accent command: keep the letter, drop the accent.
                    if chars.peek() == Some(&'{') {
                        chars.next();
                    }
                    if let Some(letter) = chars.next() {
                        if letter != '}' && letter != '\\' {
                            output.push(letter);
                        }
                    }
                }
                Some('s') => {
                    chars.next();
                    if chars.peek() == Some(&'s') {
                        chars.next();
                    }
                    output.push('ß');
                }
                Some('o') => {
                    chars.next();
                    output.push('ø');
                }
                Some('a') => {
                    chars.next();
                    output.push('å');
                }
                Some('l') => {
                    chars.next();
                    output.push('ł');
                }
                Some('O') => {
                    chars.next();
                    output.push('Ø');
                }
                _ => output.push(' '),
            }
            continue;
        }
        if character == '{' || character == '}' {
            continue;
        }
        if character == '~' {
            output.push(' ');
            continue;
        }
        output.push(character);
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------
// RIS

pub fn parse_ris(text: &str) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    let mut current: Option<Record> = None;
    let mut creators: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.len() < 2 {
            continue;
        }
        let (tag, value) = match line.split_once("  - ") {
            Some(parts) => parts,
            None => continue,
        };
        let tag = tag.trim();
        let value = value.trim();
        match tag {
            "TY" => {
                if let Some(mut record) = current.take() {
                    record.creators = std::mem::take(&mut creators);
                    records.push(record);
                }
                current = Some(Record {
                    item_type: ris_type(value).to_string(),
                    ..Record::default()
                });
            }
            "ER" => {
                if let Some(mut record) = current.take() {
                    record.creators = std::mem::take(&mut creators);
                    records.push(record);
                }
            }
            "ID" => {
                if let Some(record) = current.as_mut() {
                    record.key = Some(value.to_string());
                }
            }
            "TI" | "T1" | "CT" => set_if_empty(&mut current, |record| &mut record.title, value),
            "AU" | "A1" => creators.push(split_ris_name(value)),
            "A2" | "ED" => creators.push(split_ris_name(value)),
            "PY" | "Y1" | "DA" => {
                if let Some(record) = current.as_mut() {
                    record.date = value.to_string();
                }
            }
            "JO" | "JF" | "T2" | "JA" | "BT" => {
                set_if_empty(&mut current, |record| &mut record.publication, value)
            }
            "VL" => set_if_empty(&mut current, |record| &mut record.volume, value),
            "IS" => set_if_empty(&mut current, |record| &mut record.issue, value),
            "SP" => {
                if let Some(record) = current.as_mut() {
                    record.pages = value.to_string();
                }
            }
            "EP" => {
                if let Some(record) = current.as_mut() {
                    if record.pages.is_empty() {
                        record.pages = value.to_string();
                    } else {
                        record.pages = format!("{}-{}", record.pages, value);
                    }
                }
            }
            "DO" => {
                if let Some(record) = current.as_mut() {
                    record.doi = normalize_doi(value);
                }
            }
            "UR" => set_if_empty(&mut current, |record| &mut record.url, value),
            "SN" => {
                if let Some(record) = current.as_mut() {
                    if value
                        .chars()
                        .any(|character| character.is_ascii_alphabetic())
                    {
                        record.isbn = value.to_string();
                    } else {
                        record.issn = value.to_string();
                    }
                }
            }
            "PB" => set_if_empty(&mut current, |record| &mut record.publisher, value),
            "LA" => set_if_empty(&mut current, |record| &mut record.language, value),
            "AB" | "N2" => set_if_empty(&mut current, |record| &mut record.abstract_note, value),
            "KW" => {
                if let Some(record) = current.as_mut() {
                    record.tags.extend(split_keywords(&value.replace(';', ",")));
                }
            }
            _ => {}
        }
    }
    if let Some(mut record) = current.take() {
        record.creators = creators;
        records.push(record);
    }
    records.retain(|record| !record.title.trim().is_empty());
    Ok(records)
}

fn set_if_empty(
    current: &mut Option<Record>,
    field: impl FnOnce(&mut Record) -> &mut String,
    value: &str,
) {
    if let Some(record) = current.as_mut() {
        let slot = field(record);
        if slot.trim().is_empty() {
            *slot = value.to_string();
        }
    }
}

fn ris_type(value: &str) -> &'static str {
    match value.trim().to_ascii_uppercase().as_str() {
        "JOUR" | "JFULL" | "MGZN" => "journalArticle",
        "CONF" | "CPAPER" => "conferencePaper",
        "BOOK" => "book",
        "CHAP" => "bookSection",
        "THES" | "DISS" => "thesis",
        "RPRT" => "report",
        "UNPB" => "manuscript",
        "ELEC" | "WEB" => "webpage",
        "GEN" => "preprint",
        _ => "journalArticle",
    }
}

fn split_ris_name(name: &str) -> (String, String) {
    split_person_name(&clean_latex(name))
}

// ---------------------------------------------------------------------------
// CSL JSON

pub fn parse_csl_json(text: &str) -> Result<Vec<Record>> {
    let value: Value = serde_json::from_str(text)?;
    let entries = match value {
        Value::Array(entries) => entries,
        Value::Object(mut object) => {
            if let Some(Value::Array(entries)) = object.remove("items") {
                entries
            } else {
                vec![Value::Object(object)]
            }
        }
        _ => return Err(anyhow!("CSL JSON 顶层必须是数组或对象")),
    };
    let mut records = Vec::new();
    for entry in entries {
        let Some(object) = entry.as_object() else {
            continue;
        };
        let text = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let mut record = Record {
            key: object
                .get("id")
                .map(value_to_text)
                .filter(|value| !value.is_empty()),
            item_type: csl_type(&text("type")),
            title: text("title"),
            date: csl_date(object.get("issued")),
            publication: text("container-title"),
            volume: text("volume"),
            issue: text("issue"),
            pages: text("page"),
            doi: normalize_doi(&text("DOI")),
            url: text("URL"),
            isbn: text("ISBN"),
            issn: text("ISSN"),
            publisher: text("publisher"),
            language: text("language"),
            abstract_note: text("abstract"),
            ..Record::default()
        };
        if record.date.is_empty() {
            record.date = csl_date(object.get("issued"));
        }
        record.creators = object
            .get("author")
            .or_else(|| object.get("editor"))
            .and_then(Value::as_array)
            .map(|authors| {
                authors
                    .iter()
                    .filter_map(|author| {
                        let object = author.as_object()?;
                        let family = object
                            .get("family")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let given = object
                            .get("given")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if family.is_empty() && given.is_empty() {
                            let literal = object
                                .get("literal")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            if literal.is_empty() {
                                None
                            } else {
                                Some((String::new(), literal.to_string()))
                            }
                        } else {
                            Some((given.to_string(), family.to_string()))
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(keywords) = object.get("keyword") {
            match keywords {
                Value::String(text) => record.tags = split_keywords(text),
                Value::Array(items) => {
                    record.tags = items
                        .iter()
                        .map(value_to_text)
                        .filter(|v| !v.is_empty())
                        .collect()
                }
                _ => {}
            }
        }
        if let Some(genre) = object.get("genre").and_then(Value::as_str) {
            if record.item_type == "preprint" || record.item_type == "journalArticle" {
                record.metadata.insert("genre".into(), genre.to_string());
            }
        }
        if !record.title.trim().is_empty() {
            records.push(record);
        }
    }
    Ok(records)
}

fn csl_type(raw: &str) -> String {
    match raw {
        "article-journal" | "article-magazine" | "article-newspaper" => "journalArticle",
        "paper-conference" | "speech" => "conferencePaper",
        "book" => "book",
        "chapter" => "bookSection",
        "thesis" => "thesis",
        "report" => "report",
        "manuscript" => "manuscript",
        "webpage" | "post-weblog" | "post" => "webpage",
        "article" => "preprint",
        _ => "journalArticle",
    }
    .to_string()
}

fn csl_date(value: Option<&Value>) -> String {
    let Some(object) = value.and_then(Value::as_object) else {
        return String::new();
    };
    let parts = object
        .get("date-parts")
        .and_then(Value::as_array)
        .and_then(|parts| parts.first())
        .and_then(Value::as_array);
    let Some(parts) = parts else {
        return object
            .get("raw")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
    };
    let numbers: Vec<String> = parts.iter().map(value_to_text).collect();
    match numbers.len() {
        0 => String::new(),
        1 => numbers[0].clone(),
        2 => format!("{}-{:02}", numbers[0], parse_number(&numbers[1])),
        _ => format!(
            "{}-{:02}-{:02}",
            numbers[0],
            parse_number(&numbers[1]),
            parse_number(&numbers[2])
        ),
    }
}

fn parse_number(raw: &str) -> u32 {
    raw.parse().unwrap_or(1)
}

fn value_to_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Serialization

pub fn to_bibtex(items: &[Item]) -> String {
    let mut output = String::new();
    for item in items {
        let entry_type = item_to_bib_type(&item.item_type);
        output.push_str(&format!("@{}{{{},\n", entry_type, item.key));
        push_bib_field(&mut output, "title", &item.title);
        if !item.creators.is_empty() {
            let names: Vec<String> = item
                .creators
                .iter()
                .map(|creator| {
                    if creator.last_name.is_empty() {
                        creator.first_name.clone()
                    } else if creator.first_name.is_empty() {
                        creator.last_name.clone()
                    } else {
                        format!("{}, {}", creator.last_name, creator.first_name)
                    }
                })
                .collect();
            push_bib_field(&mut output, "author", &names.join(" and "));
        }
        let year = item
            .year
            .map(|year| year.to_string())
            .unwrap_or_else(|| item.date.chars().take(4).collect());
        push_bib_field(&mut output, "year", &year);
        push_bib_field(&mut output, "journal", &item.publication);
        push_bib_field(&mut output, "volume", &item.volume);
        push_bib_field(&mut output, "number", &item.issue);
        push_bib_field(&mut output, "pages", &item.pages);
        push_bib_field(&mut output, "doi", &item.doi);
        push_bib_field(&mut output, "url", &item.url);
        push_bib_field(&mut output, "isbn", &item.isbn);
        push_bib_field(&mut output, "issn", &item.issn);
        push_bib_field(&mut output, "publisher", &item.publisher);
        push_bib_field(&mut output, "language", &item.language);
        push_bib_field(&mut output, "abstract", &item.abstract_note);
        if !item.tags.is_empty() {
            push_bib_field(&mut output, "keywords", &item.tags.join(", "));
        }
        for (key, value) in &item.metadata {
            if matches!(key.as_str(), "paperUrl" | "genre") {
                continue;
            }
            push_bib_field(&mut output, &bib_field_name(key), value);
        }
        output.push_str("}\n\n");
    }
    output
}

fn push_bib_field(output: &mut String, name: &str, value: &str) {
    if value.trim().is_empty() {
        return;
    }
    output.push_str(&format!("  {} = {{{}}},\n", name, escape_bib(value)));
}

fn escape_bib(value: &str) -> String {
    let mut output = String::new();
    for character in value.chars() {
        match character {
            '{' => output.push_str("\\{"),
            '}' => output.push_str("\\}"),
            '\\' => output.push_str("\\textbackslash{}"),
            '&' => output.push_str("\\&"),
            '%' => output.push_str("\\%"),
            '$' => output.push_str("\\$"),
            '#' => output.push_str("\\#"),
            '_' => output.push_str("\\_"),
            '~' => output.push_str("\\textasciitilde{}"),
            '^' => output.push_str("\\textasciicircum{}"),
            _ => output.push(character),
        }
    }
    output
}

fn item_to_bib_type(item_type: &str) -> &'static str {
    match item_type {
        "journalArticle" => "article",
        "conferencePaper" => "inproceedings",
        "book" => "book",
        "bookSection" => "incollection",
        "thesis" => "phdthesis",
        "report" => "techreport",
        "manuscript" => "unpublished",
        "webpage" => "online",
        "preprint" => "misc",
        _ => "article",
    }
}

fn bib_field_name(name: &str) -> String {
    match name {
        "shortTitle" => "shorttitle".into(),
        "journalAbbreviation" => "shortjournal".into(),
        "conferenceName" => "booktitle".into(),
        "series" | "seriesTitle" => "series".into(),
        "place" => "address".into(),
        other => other.to_string(),
    }
}

pub fn records_to_bibtex(records: &[Record]) -> String {
    let mut output = String::new();
    for record in records {
        let key = record.key.clone().unwrap_or_else(|| "entry".to_string());
        let entry_type = item_to_bib_type(&record.item_type);
        output.push_str(&format!("@{}{{{},\n", entry_type, key));
        push_bib_field(&mut output, "title", &record.title);
        if !record.creators.is_empty() {
            let names: Vec<String> = record
                .creators
                .iter()
                .map(|(first, last)| {
                    if last.is_empty() {
                        first.clone()
                    } else if first.is_empty() {
                        last.clone()
                    } else {
                        format!("{last}, {first}")
                    }
                })
                .collect();
            push_bib_field(&mut output, "author", &names.join(" and "));
        }
        let year = record.date.get(..4).unwrap_or(&record.date);
        push_bib_field(&mut output, "year", year);
        push_bib_field(&mut output, "journal", &record.publication);
        push_bib_field(&mut output, "volume", &record.volume);
        push_bib_field(&mut output, "number", &record.issue);
        push_bib_field(&mut output, "pages", &record.pages);
        push_bib_field(&mut output, "doi", &record.doi);
        push_bib_field(&mut output, "url", &record.url);
        push_bib_field(&mut output, "isbn", &record.isbn);
        push_bib_field(&mut output, "issn", &record.issn);
        push_bib_field(&mut output, "publisher", &record.publisher);
        push_bib_field(&mut output, "language", &record.language);
        push_bib_field(&mut output, "abstract", &record.abstract_note);
        if !record.tags.is_empty() {
            push_bib_field(&mut output, "keywords", &record.tags.join(", "));
        }
        for (name, value) in &record.metadata {
            push_bib_field(&mut output, &bib_field_name(name), value);
        }
        output.push_str("}\n\n");
    }
    output
}

pub fn to_ris(items: &[Item]) -> String {
    let mut output = String::new();
    for item in items {
        output.push_str(&format!("TY  - {}\n", item_to_ris_type(&item.item_type)));
        output.push_str(&format!("ID  - {}\n", item.key));
        if !item.title.is_empty() {
            output.push_str(&format!("TI  - {}\n", item.title));
        }
        for creator in &item.creators {
            let name = if !creator.first_name.is_empty() && !creator.last_name.is_empty() {
                format!("{}, {}", creator.last_name, creator.first_name)
            } else {
                creator.display_name()
            };
            output.push_str(&format!("AU  - {name}\n"));
        }
        if !item.date.is_empty() {
            output.push_str(&format!("PY  - {}\n", item.date));
        }
        if !item.publication.is_empty() {
            output.push_str(&format!("JO  - {}\n", item.publication));
        }
        if !item.volume.is_empty() {
            output.push_str(&format!("VL  - {}\n", item.volume));
        }
        if !item.issue.is_empty() {
            output.push_str(&format!("IS  - {}\n", item.issue));
        }
        if let Some((start, end)) = item.pages.split_once('-') {
            output.push_str(&format!("SP  - {start}\nEP  - {end}\n"));
        } else if !item.pages.is_empty() {
            output.push_str(&format!("SP  - {}\n", item.pages));
        }
        if !item.doi.is_empty() {
            output.push_str(&format!("DO  - {}\n", item.doi));
        }
        if !item.url.is_empty() {
            output.push_str(&format!("UR  - {}\n", item.url));
        }
        if !item.isbn.is_empty() {
            output.push_str(&format!("SN  - {}\n", item.isbn));
        } else if !item.issn.is_empty() {
            output.push_str(&format!("SN  - {}\n", item.issn));
        }
        if !item.publisher.is_empty() {
            output.push_str(&format!("PB  - {}\n", item.publisher));
        }
        if !item.language.is_empty() {
            output.push_str(&format!("LA  - {}\n", item.language));
        }
        if !item.abstract_note.is_empty() {
            output.push_str(&format!("AB  - {}\n", item.abstract_note));
        }
        for tag in &item.tags {
            output.push_str(&format!("KW  - {tag}\n"));
        }
        output.push_str("ER  - \n\n");
    }
    output
}

fn item_to_ris_type(item_type: &str) -> &'static str {
    match item_type {
        "journalArticle" => "JOUR",
        "conferencePaper" => "CONF",
        "book" => "BOOK",
        "bookSection" => "CHAP",
        "thesis" => "THES",
        "report" => "RPRT",
        "manuscript" => "UNPB",
        "webpage" => "ELEC",
        "preprint" => "GEN",
        _ => "JOUR",
    }
}

pub fn to_csl_json(items: &[Item]) -> String {
    let values: Vec<Value> = items
        .iter()
        .map(|item| {
            let authors: Vec<Value> = item
                .creators
                .iter()
                .map(|creator| {
                    if creator.last_name.is_empty() {
                        serde_json::json!({"literal": creator.first_name})
                    } else {
                        serde_json::json!({"given": creator.first_name, "family": creator.last_name})
                    }
                })
                .collect();
            let date_parts = item
                .date
                .split(['-', '/'])
                .filter_map(|part| part.parse::<u32>().ok())
                .collect::<Vec<_>>();
            serde_json::json!({
                "id": item.key,
                "type": item_to_csl_type(&item.item_type),
                "title": item.title,
                "author": authors,
                "issued": if date_parts.is_empty() { Value::Null } else { serde_json::json!({"date-parts": [date_parts]}) },
                "container-title": item.publication,
                "volume": item.volume,
                "issue": item.issue,
                "page": item.pages,
                "DOI": item.doi,
                "URL": item.url,
                "ISBN": item.isbn,
                "ISSN": item.issn,
                "publisher": item.publisher,
                "language": item.language,
                "abstract": item.abstract_note,
                "keyword": item.tags.join(", "),
            })
        })
        .collect();
    serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string())
}

fn item_to_csl_type(item_type: &str) -> &'static str {
    match item_type {
        "journalArticle" => "article-journal",
        "conferencePaper" => "paper-conference",
        "book" => "book",
        "bookSection" => "chapter",
        "thesis" => "thesis",
        "report" => "report",
        "manuscript" => "manuscript",
        "webpage" => "webpage",
        "preprint" => "article",
        _ => "article-journal",
    }
}

// ---------------------------------------------------------------------------
// Citation-key helpers used by the LaTeX checker.

pub fn bibtex_keys(text: &str) -> HashSet<String> {
    let mut keys = HashSet::new();
    for (entry_type, body) in bibtex_entries(text) {
        let entry_type = entry_type.to_ascii_lowercase();
        if matches!(entry_type.as_str(), "comment" | "preamble" | "string") {
            continue;
        }
        let (key, _) = split_key_and_fields(&body);
        if let Some(key) = key {
            keys.insert(key);
        }
    }
    keys
}

#[cfg(test)]
pub fn bibtex_entry_count(text: &str) -> usize {
    bibtex_entries(text)
        .into_iter()
        .filter(|(entry_type, _)| {
            !matches!(
                entry_type.to_ascii_lowercase().as_str(),
                "comment" | "preamble" | "string"
            )
        })
        .count()
}

pub fn from_record(record: &Record) -> crate::data::library_db::NewItemRecord {
    crate::data::library_db::NewItemRecord {
        key: record.key.clone().unwrap_or_default(),
        item_type: record.item_type.clone(),
        title: record.title.clone(),
        creators: record.creators.clone(),
        date: record.date.clone(),
        publication: record.publication.clone(),
        volume: record.volume.clone(),
        issue: record.issue.clone(),
        pages: record.pages.clone(),
        doi: record.doi.clone(),
        url: record.url.clone(),
        isbn: record.isbn.clone(),
        issn: record.issn.clone(),
        publisher: record.publisher.clone(),
        language: record.language.clone(),
        abstract_note: record.abstract_note.clone(),
        tags: record.tags.clone(),
        metadata: record.metadata.clone(),
        pdf_relative_path: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bibtex_with_nested_braces_and_names() {
        let text = r#"
@article{vaswani2017,
  title = {Attention Is All You Need},
  author = {Vaswani, Ashish and Shazeer, Noam and {Others}},
  journal = {NeurIPS},
  year = {2017},
  volume = {30},
  pages = {5998--6008},
  doi = {10.48550/arXiv.1706.03762},
  keywords = {transformers, attention}
}
"#;
        let records = parse_bibtex(text).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].key.as_deref(), Some("vaswani2017"));
        assert_eq!(records[0].title, "Attention Is All You Need");
        assert_eq!(records[0].creators.len(), 2);
        assert_eq!(records[0].pages, "5998-6008");
        assert_eq!(records[0].item_type, "journalArticle");
        assert_eq!(records[0].tags, ["transformers", "attention"]);
    }

    #[test]
    fn parses_ris_records() {
        let text =
            "TY  - JOUR\nTI  - Test paper\nAU  - Smith, Jane\nPY  - 2020\nDO  - 10.1/x\nER  - \n";
        let records = parse_ris(text).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].title, "Test paper");
        assert_eq!(records[0].creators[0], ("Jane".into(), "Smith".into()));
    }

    #[test]
    fn parses_csl_json() {
        let text = r#"[{"id":"x","type":"article-journal","title":"T","author":[{"given":"A","family":"B"}],"issued":{"date-parts":[[2021,3]]}}]"#;
        let records = parse_csl_json(text).unwrap();
        assert_eq!(records[0].date, "2021-03");
        assert_eq!(records[0].creators[0], ("A".into(), "B".into()));
    }

    #[test]
    fn extracts_bibtex_keys() {
        let text = "@article{a1, title={A}}\n@book{b2, title={B}}\n@string{x=\"y\"}";
        let keys = bibtex_keys(text);
        assert!(keys.contains("a1"));
        assert!(keys.contains("b2"));
        assert_eq!(bibtex_entry_count(text), 2);
    }
}
