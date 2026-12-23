use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Debug)]
pub enum LibrarySource {
    Local {
        data_dir: PathBuf,
        database: PathBuf,
    },
}

impl LibrarySource {
    pub fn label(&self) -> &'static str {
        crate::i18n::source_label()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub items: usize,
    pub collections: usize,
    pub tags: usize,
    pub with_pdf: usize,
    pub unfiled: usize,
    pub projects: usize,
}

#[derive(Clone, Debug)]
pub struct Library {
    pub items: Vec<Item>,
    pub collections: Vec<Collection>,
    pub tags: Vec<TagCount>,
    pub projects: Vec<Project>,
    pub source: LibrarySource,
    pub stats: Stats,
}

/// A research project that groups library items independently of collections.
#[derive(Clone, Debug, Default)]
pub struct Project {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub created: String,
}

/// A directed, typed relation between two library items. `kind` is free-form
/// but the UI and agent use `version_of`, `preprint_of`, `cites`, `cited_by`,
/// `related`, `code`, `dataset` and `project`.
#[derive(Clone, Debug, Default)]
pub struct ItemRelation {
    pub kind: String,
    pub target_id: i64,
    pub target_key: String,
    pub target_title: String,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct TagCount {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
    #[allow(dead_code)]
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionRow {
    pub id: i64,
    pub depth: usize,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct Creator {
    pub first_name: String,
    pub last_name: String,
    pub creator_type: String,
    pub field_mode: i64,
}

impl Creator {
    pub fn is_author(&self) -> bool {
        self.creator_type == "author"
    }

    pub fn is_editor(&self) -> bool {
        self.creator_type == "editor"
    }

    pub fn display_name(&self) -> String {
        if self.field_mode == 1 || self.first_name.is_empty() {
            self.last_name.clone()
        } else if self.last_name.is_empty() {
            self.first_name.clone()
        } else {
            format!("{} {}", self.first_name, self.last_name)
        }
    }

    pub fn inline_name(&self) -> String {
        self.display_name()
    }

    pub fn sort_name(&self) -> String {
        if self.last_name.is_empty() {
            self.first_name.clone()
        } else {
            self.last_name.clone()
        }
    }

    pub fn citation_name(&self) -> String {
        if self.field_mode == 1 || self.first_name.is_empty() || self.last_name.is_empty() {
            return self.display_name();
        }
        let initial = self.first_name.chars().next().unwrap_or(' ');
        format!("{}, {}.,", self.last_name, initial)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: i64,
    pub key: String,
    pub item_type: String,
    pub title: String,
    pub creators: Vec<Creator>,
    pub date: String,
    pub year: Option<i32>,
    pub publication: String,
    pub abstract_note: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub doi: String,
    pub url: String,
    pub isbn: String,
    pub issn: String,
    pub publisher: String,
    pub language: String,
    /// Additional Zotero fields (place, edition, series, ...) keyed by field name.
    pub metadata: BTreeMap<String, String>,
    pub extra: Vec<(String, String)>,
    pub tags: Vec<String>,
    pub collection_ids: Vec<i64>,
    pub project_ids: Vec<i64>,
    pub relations: Vec<ItemRelation>,
    /// Reading workflow state: `to_read`, `reading`, `read`, `important` or
    /// `archived`. Empty means unset.
    pub status: String,
    pub attachments: Vec<Attachment>,
    pub notes: Vec<Note>,
    pub date_added: String,
    pub date_modified: String,
    pub search_blob: String,
    /// Folder that owns this item's PDF, notes and attachments.
    pub folder: PathBuf,
    /// Markdown note rendered and edited by the notes workspace.
    pub note_path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Attachment {
    pub id: i64,
    pub title: String,
    pub path: Option<PathBuf>,
    pub content_type: String,
    pub link_mode: i64,
}

impl Attachment {
    pub fn kind_label(&self) -> String {
        if self.content_type.contains("pdf") {
            "PDF".to_string()
        } else if let Some(ext) = self
            .path
            .as_ref()
            .and_then(|path| path.extension())
            .and_then(|ext| ext.to_str())
        {
            ext.to_uppercase()
        } else if !self.content_type.is_empty() {
            self.content_type
                .split('/')
                .next_back()
                .unwrap_or("FILE")
                .to_uppercase()
        } else {
            "FILE".to_string()
        }
    }

    pub fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.title.clone())
    }
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub text: String,
    #[allow(dead_code)]
    pub html: String,
    /// File-backed Markdown notes keep their path so the editor can save them.
    pub path: Option<PathBuf>,
}

impl Item {
    /// Read a metadata value by its Zotero-style field key.
    pub fn metadata_value(&self, key: &str) -> String {
        match key {
            "title" => self.title.clone(),
            "creators" => self
                .creators
                .iter()
                .map(Creator::display_name)
                .collect::<Vec<_>>()
                .join(", "),
            "itemType" => self.item_type.clone(),
            "date" => self.date.clone(),
            "year" => self.year_label(),
            "publication" => self.publication.clone(),
            "volume" => self.volume.clone(),
            "issue" => self.issue.clone(),
            "pages" => self.pages.clone(),
            "doi" | "DOI" => self.doi.clone(),
            "url" | "URL" => self.url.clone(),
            "isbn" | "ISBN" => self.isbn.clone(),
            "issn" | "ISSN" => self.issn.clone(),
            "publisher" => self.publisher.clone(),
            "language" => self.language.clone(),
            "abstractNote" => self.abstract_note.clone(),
            "tags" => self.tags.join(", "),
            "key" => self.key.clone(),
            _ => self.metadata.get(key).cloned().unwrap_or_default(),
        }
    }

    pub fn finish(mut self) -> Self {
        if self.title.trim().is_empty() {
            self.title = self
                .attachments
                .first()
                .map(Attachment::file_name)
                .unwrap_or_else(|| "[Untitled]".to_string());
        }
        self.year = year_from_date(&self.date);
        self.search_blob = self.build_search_blob();
        self
    }

    fn build_search_blob(&self) -> String {
        let mut blob = String::with_capacity(self.title.len() + self.abstract_note.len() + 64);
        blob.push_str(&self.title);
        blob.push(' ');
        for creator in &self.creators {
            blob.push_str(&creator.display_name());
            blob.push(' ');
        }
        blob.push_str(&self.publication);
        blob.push(' ');
        blob.push_str(&self.publisher);
        blob.push(' ');
        if let Some(year) = self.year {
            blob.push_str(&year.to_string());
            blob.push(' ');
        }
        for tag in &self.tags {
            blob.push_str(tag);
            blob.push(' ');
        }
        blob.push_str(&self.abstract_note);
        blob.push(' ');
        blob.push_str(&self.doi);
        blob.push(' ');
        blob.push_str(&self.url);
        blob.to_lowercase()
    }

    pub fn authors(&self) -> Vec<&Creator> {
        let authors: Vec<&Creator> = self.creators.iter().filter(|c| c.is_author()).collect();
        if authors.is_empty() {
            self.creators.iter().collect()
        } else {
            authors
        }
    }

    pub fn editors(&self) -> Vec<&Creator> {
        self.creators.iter().filter(|c| c.is_editor()).collect()
    }

    pub fn creator_summary(&self, max: usize) -> String {
        let authors = self.authors();
        if authors.is_empty() {
            return crate::i18n::unknown_author().to_string();
        }
        let mut names: Vec<String> = authors
            .iter()
            .take(max)
            .map(|creator| creator.inline_name())
            .collect();
        if authors.len() > max {
            names.push(crate::i18n::et_al().to_string());
        }
        names.join(", ")
    }

    pub fn authors_line(&self) -> String {
        let authors = self.authors();
        if authors.is_empty() {
            return crate::i18n::unknown_author().to_string();
        }
        authors
            .iter()
            .map(|creator| creator.display_name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn venue(&self) -> String {
        if !self.publication.is_empty() {
            self.publication.clone()
        } else if !self.publisher.is_empty() {
            self.publisher.clone()
        } else if !self.extra.is_empty() {
            self.extra
                .iter()
                .find(|(key, _)| key == "University" || key == "Institution")
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        } else {
            String::new()
        }
    }

    pub fn publication_line(&self) -> String {
        let mut parts = Vec::new();
        let venue = self.venue();
        if !venue.is_empty() {
            parts.push(venue);
        }
        if let Some(year) = self.year {
            parts.push(year.to_string());
        }
        if !self.volume.is_empty() {
            let volume = if self.issue.is_empty() {
                format!("Vol. {}", self.volume)
            } else {
                format!("Vol. {}, No. {}", self.volume, self.issue)
            };
            parts.push(volume);
        }
        if !self.pages.is_empty() {
            parts.push(format!("pp. {}", self.pages.replace('-', "–")));
        }
        parts.join("  ·  ")
    }

    pub fn year_label(&self) -> String {
        self.year
            .map(|year| year.to_string())
            .unwrap_or_else(|| "—".to_string())
    }

    pub fn type_label(&self) -> &'static str {
        crate::i18n::item_type_label(&self.item_type)
    }

    pub fn has_pdf(&self) -> bool {
        self.attachments.iter().any(|attachment| {
            attachment.content_type.contains("pdf") || attachment.kind_label() == "PDF"
        })
    }

    pub fn citation(&self) -> String {
        let names = if self.creators.is_empty() {
            crate::i18n::unknown_author().to_string()
        } else {
            let mut names: Vec<String> = self
                .creators
                .iter()
                .take(3)
                .map(Creator::citation_name)
                .collect();
            if self.creators.len() > 3 {
                names.push(crate::i18n::et_al().to_string());
            }
            names.join(" ")
        };
        let year = self
            .year
            .map(|year| format!("({year})"))
            .unwrap_or_else(|| "(n.d.)".to_string());
        let mut citation = format!("{} {}. {}.", names, year, self.title.trim_end_matches('.'));
        let venue = self.venue();
        if !venue.is_empty() {
            citation.push(' ');
            citation.push_str(&venue);
            if !self.volume.is_empty() {
                citation.push_str(&format!(", {}", self.volume));
                if !self.issue.is_empty() {
                    citation.push_str(&format!("({})", self.issue));
                }
            }
            if !self.pages.is_empty() {
                citation.push_str(&format!(", {}", self.pages));
            }
            citation.push('.');
        }
        if !self.doi.is_empty() {
            citation.push_str(&format!(" https://doi.org/{}", self.doi));
        } else if !self.url.is_empty() {
            citation.push_str(&format!(" {}", self.url));
        }
        citation
    }

    pub fn matches_tokens(&self, tokens: &[String]) -> bool {
        tokens.iter().all(|token| self.search_blob.contains(token))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMode {
    Added,
    Title,
    Year,
    Author,
}

impl SortMode {
    pub fn next(self) -> Self {
        match self {
            SortMode::Added => SortMode::Title,
            SortMode::Title => SortMode::Year,
            SortMode::Year => SortMode::Author,
            SortMode::Author => SortMode::Added,
        }
    }

    pub fn short_label(self) -> &'static str {
        crate::i18n::sort_label(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewFilter {
    All,
    Recent,
    WithPdf,
    Unfiled,
    Collection(i64),
    Tag(String),
}

impl ViewFilter {
    pub fn title(&self, library: &Library) -> String {
        crate::i18n::filter_title(self, library)
    }
}

impl Library {
    pub fn finish(mut self) -> Self {
        let mut tag_counts: HashMap<String, usize> = HashMap::new();
        for item in &self.items {
            for tag in &item.tags {
                *tag_counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        let mut tags: Vec<TagCount> = tag_counts
            .into_iter()
            .map(|(name, count)| TagCount { name, count })
            .collect();
        tags.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let stats = Stats {
            items: self.items.len(),
            collections: self.collections.len(),
            tags: tags.len(),
            with_pdf: self.items.iter().filter(|item| item.has_pdf()).count(),
            unfiled: self
                .items
                .iter()
                .filter(|item| item.collection_ids.is_empty())
                .count(),
            projects: self.projects.len(),
        };
        self.tags = tags;
        self.stats = stats;
        self
    }

    pub fn collection(&self, id: i64) -> Option<&Collection> {
        self.collections
            .iter()
            .find(|collection| collection.id == id)
    }

    pub fn collection_path(&self, id: i64) -> Vec<&Collection> {
        let mut path = Vec::new();
        let mut current = self.collection(id);
        let mut guard = 0;
        while let Some(collection) = current {
            path.push(collection);
            guard += 1;
            if guard > 32 {
                break;
            }
            current = collection.parent.and_then(|parent| self.collection(parent));
        }
        path.reverse();
        path
    }

    pub fn collection_rows(&self) -> Vec<CollectionRow> {
        let mut children: HashMap<Option<i64>, Vec<&Collection>> = HashMap::new();
        for collection in &self.collections {
            children
                .entry(collection.parent)
                .or_default()
                .push(collection);
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        }

        let mut rows = Vec::with_capacity(self.collections.len());
        let mut stack: Vec<(i64, usize)> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|collection| (collection.id, 0))
            .collect();
        let mut seen = HashSet::new();
        while let Some((id, depth)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let descendants = self.descendant_collection_ids(id);
            let count = self
                .items
                .iter()
                .filter(|item| {
                    item.collection_ids
                        .iter()
                        .any(|collection_id| descendants.contains(collection_id))
                })
                .count();
            rows.push(CollectionRow { id, depth, count });
            if let Some(list) = children.get(&Some(id)) {
                for child in list.iter().rev() {
                    stack.push((child.id, depth + 1));
                }
            }
        }
        rows
    }

    fn descendant_collection_ids(&self, id: i64) -> HashSet<i64> {
        let mut result = HashSet::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if !result.insert(current) {
                continue;
            }
            for collection in &self.collections {
                if collection.parent == Some(current) {
                    stack.push(collection.id);
                }
            }
        }
        result
    }

    pub fn filtered_indices(&self, filter: &ViewFilter, query: &str, sort: SortMode) -> Vec<usize> {
        let tokens: Vec<String> = query
            .split_whitespace()
            .map(|token| token.to_lowercase())
            .filter(|token| !token.is_empty())
            .collect();

        let collection_filter = match filter {
            ViewFilter::Collection(id) => Some(self.descendant_collection_ids(*id)),
            _ => None,
        };

        let recent_filter: Option<HashSet<i64>> = if matches!(filter, ViewFilter::Recent) {
            let mut ordered: Vec<&Item> = self.items.iter().collect();
            ordered.sort_by(|a, b| b.date_added.cmp(&a.date_added));
            Some(ordered.into_iter().take(50).map(|item| item.id).collect())
        } else {
            None
        };

        let mut indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let view_matches = match filter {
                    ViewFilter::All => true,
                    ViewFilter::Recent => recent_filter
                        .as_ref()
                        .is_some_and(|ids| ids.contains(&item.id)),
                    ViewFilter::WithPdf => item.has_pdf(),
                    ViewFilter::Unfiled => item.collection_ids.is_empty(),
                    ViewFilter::Collection(_) => collection_filter
                        .as_ref()
                        .is_some_and(|ids| item.collection_ids.iter().any(|id| ids.contains(id))),
                    ViewFilter::Tag(tag) => item
                        .tags
                        .iter()
                        .any(|item_tag| item_tag.eq_ignore_ascii_case(tag)),
                };
                view_matches && item.matches_tokens(&tokens)
            })
            .map(|(index, _)| index)
            .collect();

        match sort {
            SortMode::Added => indices.sort_by(|a, b| {
                self.items[*b]
                    .date_added
                    .cmp(&self.items[*a].date_added)
                    .then_with(|| {
                        self.items[*a]
                            .title
                            .to_lowercase()
                            .cmp(&self.items[*b].title.to_lowercase())
                    })
            }),
            SortMode::Title => indices.sort_by(|a, b| {
                self.items[*a]
                    .title
                    .to_lowercase()
                    .cmp(&self.items[*b].title.to_lowercase())
            }),
            SortMode::Year => indices.sort_by(|a, b| {
                self.items[*b].year.cmp(&self.items[*a].year).then_with(|| {
                    self.items[*a]
                        .title
                        .to_lowercase()
                        .cmp(&self.items[*b].title.to_lowercase())
                })
            }),
            SortMode::Author => indices.sort_by(|a, b| {
                let a_name = self.items[*a]
                    .authors()
                    .first()
                    .map(|creator| creator.sort_name().to_lowercase())
                    .unwrap_or_default();
                let b_name = self.items[*b]
                    .authors()
                    .first()
                    .map(|creator| creator.sort_name().to_lowercase())
                    .unwrap_or_default();
                a_name.cmp(&b_name).then_with(|| {
                    self.items[*a]
                        .title
                        .to_lowercase()
                        .cmp(&self.items[*b].title.to_lowercase())
                })
            }),
        }
        indices
    }
}

pub fn year_from_date(date: &str) -> Option<i32> {
    let bytes = date.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if bytes[index..index + 4].iter().all(u8::is_ascii_digit) {
            let year = date[index..index + 4].parse::<i32>().ok()?;
            if (1000..=2100).contains(&year) {
                return Some(year);
            }
        }
        index += 1;
    }
    None
}

pub fn friendly_date(raw: &str) -> String {
    crate::i18n::format_date(raw)
}

pub fn humanize_field(field: &str) -> String {
    let mut output = String::with_capacity(field.len() + 4);
    for (index, ch) in field.chars().enumerate() {
        if index > 0 && ch.is_uppercase() {
            output.push(' ');
        }
        if index == 0 {
            output.extend(ch.to_uppercase());
        } else {
            output.push(ch);
        }
    }
    output
}

/// Notes are stored as HTML fragments. Convert them to readable plain text while
/// keeping paragraph boundaries, which is enough for the preview pane.
pub fn strip_html(input: &str) -> String {
    let mut text = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag
                    .trim()
                    .trim_start_matches('/')
                    .split(|ch: char| ch.is_whitespace() || ch == '/')
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                if matches!(
                    name.as_str(),
                    "p" | "div"
                        | "br"
                        | "li"
                        | "tr"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "blockquote"
                ) {
                    text.push('\n');
                }
            }
            _ if in_tag => tag.push(ch),
            _ => text.push(ch),
        }
    }
    let decoded = decode_entities(&text);
    let mut lines: Vec<&str> = decoded
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut output = String::new();
    for (index, line) in lines.drain(..).enumerate() {
        if index > 0 {
            output.push('\n');
        }
        output.push_str(line);
    }
    output
}

fn decode_entities(input: &str) -> String {
    let mut output = input.to_string();
    for (entity, value) in [
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&mdash;", "—"),
        ("&ndash;", "–"),
        ("&hellip;", "…"),
        ("&rsquo;", "’"),
        ("&lsquo;", "‘"),
        ("&ldquo;", "“"),
        ("&rdquo;", "”"),
    ] {
        output = output.replace(entity, value);
    }
    output
}

pub fn truncate_chars(input: &str, max: usize) -> String {
    let count = input.chars().count();
    if count <= max {
        return input.to_string();
    }
    let mut output: String = input.chars().take(max.saturating_sub(1)).collect();
    output.push('…');
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_years_from_dates() {
        assert_eq!(year_from_date("2017-06-12"), Some(2017));
        assert_eq!(year_from_date("2023-05-01 2023-05-01"), Some(2023));
        assert_eq!(year_from_date("n.d."), None);
        assert_eq!(year_from_date("Spring 2021"), Some(2021));
    }

    #[test]
    fn strips_html_and_entities() {
        assert_eq!(
            strip_html("<div>Hello <b>world</b> &amp; friends</div><p>Second line</p>"),
            "Hello world & friends\nSecond line"
        );
    }

    fn test_item(id: i64, title: &str, tags: &[&str], collection_ids: &[i64]) -> Item {
        Item {
            id,
            key: format!("item-{id}"),
            item_type: "journalArticle".to_string(),
            title: title.to_string(),
            creators: Vec::new(),
            date: String::new(),
            year: None,
            publication: String::new(),
            abstract_note: String::new(),
            volume: String::new(),
            issue: String::new(),
            pages: String::new(),
            doi: String::new(),
            url: String::new(),
            isbn: String::new(),
            issn: String::new(),
            publisher: String::new(),
            language: String::new(),
            metadata: BTreeMap::new(),
            extra: Vec::new(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            collection_ids: collection_ids.to_vec(),
            project_ids: Vec::new(),
            relations: Vec::new(),
            status: String::new(),
            attachments: Vec::new(),
            notes: Vec::new(),
            date_added: String::new(),
            date_modified: String::new(),
            search_blob: title.to_lowercase(),
            folder: PathBuf::new(),
            note_path: None,
        }
    }

    fn test_library(items: Vec<Item>, collections: Vec<Collection>) -> Library {
        Library {
            items,
            collections,
            tags: Vec::new(),
            projects: Vec::new(),
            source: LibrarySource::Local {
                data_dir: PathBuf::new(),
                database: PathBuf::new(),
            },
            stats: Stats::default(),
        }
    }

    #[test]
    fn library_search_finds_lora() {
        let library = test_library(
            vec![
                test_item(
                    1,
                    "LoRA: Low-Rank Adaptation of Large Language Models",
                    &[],
                    &[],
                ),
                test_item(2, "Attention Is All You Need", &[], &[]),
            ],
            Vec::new(),
        );
        let matches = library.filtered_indices(&ViewFilter::All, "lora", SortMode::Title);
        let titles: Vec<&str> = matches
            .iter()
            .map(|index| library.items[*index].title.as_str())
            .collect();
        assert_eq!(matches.len(), 1, "unexpected matches: {titles:?}");
        assert!(titles[0].contains("LoRA"));
    }

    #[test]
    fn library_filters_by_collection_and_tag() {
        let library = test_library(
            vec![
                test_item(1, "Paper One", &["to-read"], &[1]),
                test_item(2, "Paper Two", &[], &[2]),
                test_item(3, "Paper Three", &["to-read"], &[2]),
            ],
            vec![
                Collection {
                    id: 1,
                    name: "Attention & Transformers".to_string(),
                    parent: None,
                    key: String::new(),
                },
                Collection {
                    id: 2,
                    name: "Other".to_string(),
                    parent: None,
                    key: String::new(),
                },
            ],
        );
        let matches = library.filtered_indices(&ViewFilter::Collection(1), "", SortMode::Title);
        assert_eq!(matches.len(), 1);

        let tagged =
            library.filtered_indices(&ViewFilter::Tag("to-read".to_string()), "", SortMode::Title);
        assert_eq!(tagged.len(), 2);
    }
}
