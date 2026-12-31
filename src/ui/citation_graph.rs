//! Local citation network built from library items and OpenAlex.
//!
//! The page follows the local citation network of Zotero Cita: seed items are
//! resolved to OpenAlex works, one step of references and one step of citing
//! works is loaded, and the result is shown as tables plus a year-laid-out
//! network. All graph drawing uses GPUI primitives; no graph dependency is
//! added.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::{
    AnyElement, ClickEvent, Context, Div, EventEmitter, PathBuilder, Render, TextAlign, Window,
    canvas, div, point, prelude::*, px, relative, rgb, rgba,
};
use serde_json::json;

use crate::{
    data::{
        citations::{self, OpenAlexWork, ResolvedSeed, SeedInput},
        model::{Item, Library, LibrarySource},
    },
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Debug)]
pub enum CitationGraphEvent {
    OpenItem(i64),
    OpenUrl(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SeedScope {
    Current,
    All,
}

impl SeedScope {
    fn label(self) -> &'static str {
        match self {
            Self::Current => tr!("当前条目", "Current paper"),
            Self::All => tr!("全部文献", "Whole library"),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GraphLayoutKind {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeColorMode {
    Year,
    Citations,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArticleTab {
    Seeds,
    Cited,
    Citing,
}

impl ArticleTab {
    fn label(self) -> &'static str {
        match self {
            Self::Seeds => tr!("种子文献", "Seed articles"),
            Self::Cited => tr!("被引文献", "Cited articles"),
            Self::Citing => tr!("施引文献", "Citing articles"),
        }
    }
}

#[derive(Clone, Debug)]
enum SyncState {
    Idle,
    Loading {
        message: String,
        done: usize,
        total: usize,
    },
    Ready {
        message: String,
    },
    Failed(String),
}

#[derive(Clone, Debug)]
struct CitationEdge {
    from: String,
    to: String,
}

#[derive(Clone, Debug, Default)]
struct Article {
    id: String,
    item_id: Option<i64>,
    title: String,
    authors: Vec<String>,
    year: Option<i32>,
    venue: String,
    doi: String,
    url: String,
    cited_by_count: u64,
    reference_count: usize,
    seed: bool,
    cited: bool,
    citing: bool,
    is_retracted: bool,
    abstract_note: String,
}

impl Article {
    fn glyph(&self) -> &'static str {
        if self.seed {
            if self.cited || self.citing {
                "◆"
            } else {
                "●"
            }
        } else if self.cited && self.citing {
            "◆"
        } else if self.cited {
            "▲"
        } else {
            "▼"
        }
    }

    fn role_label(&self) -> &'static str {
        if self.seed {
            tr!("种子", "Seed")
        } else if self.cited && self.citing {
            tr!("双引", "Both")
        } else if self.cited {
            tr!("被引", "Cited")
        } else {
            tr!("施引", "Citing")
        }
    }

    fn author_label(&self) -> String {
        let Some(first) = self.authors.first() else {
            return tr!("未知作者", "Unknown author").to_string();
        };
        let surname = first
            .split_whitespace()
            .last()
            .unwrap_or(first.as_str())
            .trim();
        let surname = if surname.is_empty() {
            first.trim()
        } else {
            surname
        };
        let mut output: String = surname.chars().take(14).collect();
        if surname.chars().count() > 14 {
            output.push('…');
        }
        output
    }

    fn node_label(&self) -> String {
        match self.year {
            Some(year) => format!("{} {}", self.author_label(), year),
            None => self.author_label(),
        }
    }

    fn author_line(&self) -> String {
        match self.authors.len() {
            0 => tr!("未知作者", "Unknown author").to_string(),
            1 => self.authors[0].clone(),
            2 => format!("{} · {}", self.authors[0], self.authors[1]),
            count => format!(
                "{} · {} · 等 {} 人",
                self.authors[0], self.authors[1], count
            ),
        }
    }

    fn search_text(&self) -> String {
        let mut text = format!(
            "{} {} {} {}",
            self.title,
            self.authors.join(" "),
            self.venue,
            self.year.map(|year| year.to_string()).unwrap_or_default()
        );
        text.push_str(&self.doi);
        text.to_lowercase()
    }

    fn merge_from(&mut self, other: &Article) {
        self.seed |= other.seed;
        self.cited |= other.cited;
        self.citing |= other.citing;
        if self.item_id.is_none() {
            self.item_id = other.item_id;
        }
        if self.doi.is_empty() {
            self.doi = other.doi.clone();
        }
        if self.url.is_empty() {
            self.url = other.url.clone();
        }
        if self.venue.is_empty() {
            self.venue = other.venue.clone();
        }
        if self.year.is_none() {
            self.year = other.year;
        }
        if self.authors.is_empty() {
            self.authors = other.authors.clone();
        }
        if self.abstract_note.is_empty() {
            self.abstract_note = other.abstract_note.clone();
        }
        self.cited_by_count = self.cited_by_count.max(other.cited_by_count);
        self.reference_count = self.reference_count.max(other.reference_count);
        self.is_retracted |= other.is_retracted;
    }
}

#[derive(Clone, Debug, Default)]
struct CitationData {
    seeds: Vec<Article>,
    cited: Vec<Article>,
    citing: Vec<Article>,
    edges: Vec<CitationEdge>,
    resolved_seeds: usize,
    reference_total: usize,
    reference_loaded: usize,
    citation_total: usize,
    citation_loaded: usize,
}

impl CitationData {
    fn find(&self, id: &str) -> Option<&Article> {
        self.seeds
            .iter()
            .find(|article| article.id == id)
            .or_else(|| self.cited.iter().find(|article| article.id == id))
            .or_else(|| self.citing.iter().find(|article| article.id == id))
    }

    fn counts(&self, id: &str) -> (usize, usize) {
        let outgoing = self.edges.iter().filter(|edge| edge.from == id).count();
        let incoming = self.edges.iter().filter(|edge| edge.to == id).count();
        (outgoing, incoming)
    }
}

#[derive(Clone, Debug, Default)]
struct SyncSnapshot {
    resolved: Vec<ResolvedSeed>,
    referenced: Vec<OpenAlexWork>,
    citing: Vec<OpenAlexWork>,
    reference_total: usize,
    citation_total: usize,
}

struct LibraryIndex {
    items: HashMap<i64, Item>,
    by_doi: HashMap<String, i64>,
    by_title: HashMap<String, i64>,
    by_arxiv: HashMap<String, i64>,
}

impl LibraryIndex {
    fn new(library: &Library) -> Self {
        let mut index = Self {
            items: library
                .items
                .iter()
                .map(|item| (item.id, item.clone()))
                .collect(),
            by_doi: HashMap::new(),
            by_title: HashMap::new(),
            by_arxiv: HashMap::new(),
        };
        for item in &library.items {
            if let Some(doi) = item_doi(item) {
                index.by_doi.entry(doi).or_insert(item.id);
            }
            let title = citations::normalize_title(&item.title);
            if title.len() >= 16 {
                index.by_title.entry(title).or_insert(item.id);
            }
            if let Some(arxiv) = citations::arxiv_id(&item.url) {
                index.by_arxiv.entry(arxiv).or_insert(item.id);
            }
        }
        index
    }

    fn match_work(&self, work: &OpenAlexWork) -> Option<&Item> {
        let doi = citations::normalize_doi(&work.doi);
        if !doi.is_empty()
            && let Some(id) = self.by_doi.get(&doi)
        {
            return self.items.get(id);
        }
        if let Some(arxiv) = arxiv_from_doi(&doi)
            && let Some(id) = self.by_arxiv.get(&arxiv)
        {
            return self.items.get(id);
        }
        let title = citations::normalize_title(&work.title);
        if title.len() >= 16 {
            return self.by_title.get(&title).and_then(|id| self.items.get(id));
        }
        None
    }
}

pub struct CitationGraphPage {
    library: Library,
    scope: SeedScope,
    current_item: Option<i64>,
    data: CitationData,
    snapshot: Option<SyncSnapshot>,
    sync: SyncState,
    generation: u64,
    selected: Option<String>,
    tab: ArticleTab,
    query: String,
    in_library_only: bool,
    layout: GraphLayoutKind,
    color_mode: NodeColorMode,
    max_side: usize,
    input: gpui::Entity<TextInput>,
    _input_subscription: gpui::Subscription,
    notice: Option<String>,
    sync_task: Option<gpui::Task<()>>,
}

impl CitationGraphPage {
    pub fn new(library: Library, current_item: Option<i64>, cx: &mut Context<Self>) -> Self {
        let current_item =
            current_item.filter(|id| library.items.iter().any(|item| item.id == *id));
        let scope = if current_item.is_some() {
            SeedScope::Current
        } else {
            SeedScope::All
        };
        let input = cx.new(|cx| {
            TextInput::new(
                tr!("筛选标题、作者、年份…", "Filter title, author, year…"),
                cx,
            )
        });
        let subscription = cx.observe(&input, |this: &mut Self, input, cx| {
            let query = input.read(cx).content().to_string();
            if this.query != query {
                this.query = query;
                cx.notify();
            }
        });
        let mut page = Self {
            library,
            scope,
            current_item,
            data: CitationData::default(),
            snapshot: None,
            sync: SyncState::Idle,
            generation: 0,
            selected: None,
            tab: ArticleTab::Seeds,
            query: String::new(),
            in_library_only: false,
            layout: GraphLayoutKind::Vertical,
            color_mode: NodeColorMode::Year,
            max_side: 12,
            input,
            _input_subscription: subscription,
            notice: None,
            sync_task: None,
        };
        page.rebuild();
        page
    }

    pub fn set_library(&mut self, library: Library, cx: &mut Context<Self>) {
        let previous_keys: Vec<String> = self
            .seed_items()
            .iter()
            .map(|item| item.key.clone())
            .collect();
        self.library = library;
        if self
            .current_item
            .is_some_and(|id| !self.library.items.iter().any(|item| item.id == id))
        {
            self.current_item = None;
            self.scope = SeedScope::All;
        }
        let next_keys: Vec<String> = self
            .seed_items()
            .iter()
            .map(|item| item.key.clone())
            .collect();
        if previous_keys != next_keys {
            self.snapshot = None;
            self.sync = SyncState::Idle;
            self.rebuild();
            self.start_sync(false, cx);
        } else {
            self.rebuild();
            cx.notify();
        }
    }

    fn seed_items(&self) -> Vec<&Item> {
        match self.scope {
            SeedScope::Current => self
                .current_item
                .and_then(|id| self.library.items.iter().find(|item| item.id == id))
                .into_iter()
                .collect(),
            SeedScope::All => self.library.items.iter().collect(),
        }
    }

    pub fn start_sync(&mut self, clear: bool, cx: &mut Context<Self>) {
        if matches!(self.sync, SyncState::Loading { .. }) {
            return;
        }
        let items: Vec<Item> = self.seed_items().into_iter().cloned().collect();
        if items.is_empty() {
            self.sync =
                SyncState::Failed(tr!("没有可同步的文献。", "No papers to sync.").to_string());
            self.rebuild();
            cx.notify();
            return;
        }
        if clear {
            self.snapshot = None;
            self.rebuild();
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let inputs: Vec<SeedInput> = items
            .iter()
            .map(|item| SeedInput {
                key: item.key.clone(),
                title: item.title.clone(),
                doi: item.doi.clone(),
                url: item.url.clone(),
            })
            .collect();
        let reference_budget = if self.scope == SeedScope::All {
            400
        } else {
            800
        };
        self.sync = SyncState::Loading {
            message: tr!("正在匹配 OpenAlex 记录…", "Resolving OpenAlex records…").to_string(),
            done: 0,
            total: 1,
        };
        self.notice = None;
        cx.notify();

        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let resolve_inputs = inputs.clone();
            let resolved = cx
                .background_executor()
                .spawn(async move { citations::resolve_seeds(&resolve_inputs) })
                .await;
            let resolved = match resolved {
                Ok(resolved) => resolved,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.generation == generation {
                            this.sync = SyncState::Failed(error);
                            this.rebuild();
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let seed_ids: Vec<String> = resolved
                .iter()
                .filter_map(|seed| seed.work.as_ref().map(|work| work.id.clone()))
                .collect();
            let reference_total: usize =
                resolved.iter().map(|seed| seed.reference_ids().len()).sum();
            if seed_ids.is_empty() {
                let snapshot = SyncSnapshot {
                    resolved,
                    referenced: Vec::new(),
                    citing: Vec::new(),
                    reference_total: 0,
                    citation_total: 0,
                };
                let _ = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.apply_snapshot(snapshot, cx);
                    }
                });
                return;
            }

            let reference_ids = pick_reference_ids(&resolved, reference_budget);
            let chunks: Vec<Vec<String>> = reference_ids
                .chunks(50)
                .map(|chunk| chunk.to_vec())
                .collect();
            let chunk_total = chunks.len().max(1);
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.sync = SyncState::Loading {
                        message: tr!(
                            format!("正在获取参考文献（{} 条）…", reference_ids.len()),
                            format!("Loading references ({} works)…", reference_ids.len())
                        )
                        .to_string(),
                        done: 0,
                        total: chunk_total,
                    };
                    cx.notify();
                }
            });

            let mut tasks = Vec::new();
            for chunk in chunks {
                tasks.push(
                    cx.background_executor()
                        .spawn(async move { citations::fetch_works_chunk(&chunk) }),
                );
            }
            let mut referenced = Vec::new();
            for (done, task) in tasks.into_iter().enumerate() {
                match task.await {
                    Ok(mut works) => {
                        referenced.append(&mut works);
                    }
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            if this.generation == generation {
                                this.sync = SyncState::Failed(error);
                                this.rebuild();
                                cx.notify();
                            }
                        });
                        return;
                    }
                }
                let done = done + 1;
                let _ = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.sync = SyncState::Loading {
                            message: tr!(
                                format!("正在获取参考文献（{done}/{chunk_total} 批）…"),
                                format!("Loading references ({done}/{chunk_total} batches)…")
                            )
                            .to_string(),
                            done,
                            total: chunk_total,
                        };
                        cx.notify();
                    }
                });
            }

            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.sync = SyncState::Loading {
                        message: tr!("正在获取施引文献…", "Loading citing works…").to_string(),
                        done: chunk_total,
                        total: chunk_total + 1,
                    };
                    cx.notify();
                }
            });
            let citation_seed_ids = seed_ids.clone();
            let citing = cx
                .background_executor()
                .spawn(async move { citations::fetch_citations(&citation_seed_ids, 100) })
                .await;
            let (citing, citation_total) = match citing {
                Ok((works, total)) => (works, total as usize),
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.generation == generation {
                            this.sync = SyncState::Failed(error);
                            this.rebuild();
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let snapshot = SyncSnapshot {
                resolved,
                referenced,
                citing,
                reference_total,
                citation_total,
            };
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.apply_snapshot(snapshot, cx);
                }
            });
        }));
    }

    fn apply_snapshot(&mut self, snapshot: SyncSnapshot, cx: &mut Context<Self>) {
        let message = tr!(
            format!(
                "已同步 {} 篇种子、{} 条参考文献、{} 篇施引文献",
                snapshot
                    .resolved
                    .iter()
                    .filter(|seed| seed.work.is_some())
                    .count(),
                snapshot.referenced.len(),
                snapshot.citing.len()
            ),
            format!(
                "Synced {} seeds, {} references, {} citing works",
                snapshot
                    .resolved
                    .iter()
                    .filter(|seed| seed.work.is_some())
                    .count(),
                snapshot.referenced.len(),
                snapshot.citing.len()
            )
        );
        self.snapshot = Some(snapshot);
        self.sync = SyncState::Ready { message };
        self.rebuild();
        if self
            .selected
            .as_ref()
            .is_some_and(|id| self.data.find(id).is_none())
        {
            self.selected = None;
        }
        cx.notify();
    }

    fn rebuild(&mut self) {
        let seed_items: Vec<Item> = self.seed_items().into_iter().cloned().collect();
        let index = LibraryIndex::new(&self.library);
        let mut data = CitationData::default();

        let resolved_by_key: HashMap<&str, &ResolvedSeed> = self
            .snapshot
            .as_ref()
            .map(|snapshot| {
                snapshot
                    .resolved
                    .iter()
                    .map(|seed| (seed.key.as_str(), seed))
                    .collect()
            })
            .unwrap_or_default();
        let mut seed_work_ids: HashMap<String, String> = HashMap::new();
        let mut seed_ids_by_key: HashMap<String, String> = HashMap::new();

        for item in &seed_items {
            let resolved = resolved_by_key.get(item.key.as_str()).copied();
            let mut article = article_from_item(item, resolved.and_then(|seed| seed.work.as_ref()));
            article.seed = true;
            seed_ids_by_key.insert(item.key.clone(), article.id.clone());
            if let Some(work) = resolved.and_then(|seed| seed.work.as_ref()) {
                seed_work_ids.insert(work.id.clone(), article.id.clone());
                data.resolved_seeds += 1;
            }
            data.seeds.push(article);
        }

        let mut reference_seeds: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(snapshot) = &self.snapshot {
            data.reference_total = snapshot.reference_total;
            data.citation_total = snapshot.citation_total;
            for seed in &snapshot.resolved {
                let Some(seed_id) = seed_ids_by_key.get(&seed.key) else {
                    continue;
                };
                for reference in seed.reference_ids() {
                    reference_seeds
                        .entry(reference.clone())
                        .or_default()
                        .push(seed_id.clone());
                }
            }
        }

        let mut edge_set: HashSet<(String, String)> = HashSet::new();
        if let Some(snapshot) = &self.snapshot {
            for work in &snapshot.referenced {
                let Some(mut article) = article_from_work(work, index.match_work(work)) else {
                    continue;
                };
                article.cited = true;
                let target_id = article.id.clone();
                let seeds = reference_seeds.get(&work.id).cloned().unwrap_or_default();
                upsert_article(&mut data.cited, article);
                for seed_id in seeds {
                    if seed_id != target_id {
                        edge_set.insert((seed_id, target_id.clone()));
                    }
                }
            }
            data.reference_loaded = snapshot.referenced.len();

            for work in &snapshot.citing {
                let Some(mut article) = article_from_work(work, index.match_work(work)) else {
                    continue;
                };
                article.citing = true;
                let source_id = article.id.clone();
                let targets: Vec<String> = work
                    .referenced_works
                    .iter()
                    .filter_map(|id| seed_work_ids.get(id).cloned())
                    .collect();
                upsert_article(&mut data.citing, article);
                for target_id in targets {
                    if source_id != target_id {
                        edge_set.insert((source_id.clone(), target_id));
                    }
                }
            }
            data.citation_loaded = snapshot.citing.len();
        }

        // Library relations recorded by the agent are part of the local
        // citation graph even before OpenAlex has been consulted.
        for item in &seed_items {
            let Some(seed_id) = seed_ids_by_key.get(&item.key).cloned() else {
                continue;
            };
            for relation in &item.relations {
                let target = if let Some(target) = index.items.get(&relation.target_id) {
                    target.clone()
                } else {
                    continue;
                };
                match relation.kind.as_str() {
                    "cites" => {
                        let mut article = article_from_item(&target, None);
                        article.cited = true;
                        if article.id != seed_id {
                            edge_set.insert((seed_id.clone(), article.id.clone()));
                            upsert_article(&mut data.cited, article);
                        }
                    }
                    "cited_by" => {
                        let mut article = article_from_item(&target, None);
                        article.citing = true;
                        if article.id != seed_id {
                            edge_set.insert((article.id.clone(), seed_id.clone()));
                            upsert_article(&mut data.citing, article);
                        }
                    }
                    _ => {}
                }
            }
        }

        data.edges = edge_set
            .into_iter()
            .map(|(from, to)| CitationEdge { from, to })
            .collect();
        data.edges.sort_by(|left, right| {
            left.from
                .cmp(&right.from)
                .then_with(|| left.to.cmp(&right.to))
        });
        let mut degree: HashMap<String, usize> = HashMap::new();
        for edge in &data.edges {
            *degree.entry(edge.from.clone()).or_default() += 1;
            *degree.entry(edge.to.clone()).or_default() += 1;
        }
        sort_articles(&mut data.seeds, ArticleSort::Seed, &degree);
        sort_articles(&mut data.cited, ArticleSort::Cited, &degree);
        sort_articles(&mut data.citing, ArticleSort::Citing, &degree);
        self.data = data;
    }

    fn set_scope(&mut self, scope: SeedScope, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.selected = None;
        self.snapshot = None;
        self.rebuild();
        self.start_sync(true, cx);
        cx.notify();
    }

    fn set_layout(&mut self, layout: GraphLayoutKind, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            cx.notify();
        }
    }

    fn set_color_mode(&mut self, mode: NodeColorMode, cx: &mut Context<Self>) {
        if self.color_mode != mode {
            self.color_mode = mode;
            cx.notify();
        }
    }

    fn adjust_max_side(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = (self.max_side as isize + delta).clamp(4, 40) as usize;
        if next != self.max_side {
            self.max_side = next;
            cx.notify();
        }
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&id) {
            return;
        }
        self.selected = Some(id);
        self.notice = None;
        cx.notify();
    }

    fn activate(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(article) = self.data.find(id).cloned() else {
            return;
        };
        if let Some(item_id) = article.item_id {
            cx.emit(CitationGraphEvent::OpenItem(item_id));
        } else if !article.url.is_empty() {
            cx.emit(CitationGraphEvent::OpenUrl(article.url.clone()));
        }
    }

    fn make_seed(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if self.library.items.iter().any(|item| item.id == item_id) {
            self.current_item = Some(item_id);
            self.scope = SeedScope::Current;
            self.selected = None;
            self.snapshot = None;
            self.rebuild();
            self.start_sync(true, cx);
            cx.notify();
        }
    }

    fn selected_article(&self) -> Option<&Article> {
        self.selected.as_deref().and_then(|id| self.data.find(id))
    }

    fn sync_error(&self) -> Option<&str> {
        match &self.sync {
            SyncState::Failed(error) => Some(error),
            _ => None,
        }
    }

    fn progress(&self) -> Option<(String, usize, usize)> {
        if let SyncState::Loading {
            message,
            done,
            total,
        } = &self.sync
        {
            Some((message.clone(), *done, *total))
        } else {
            None
        }
    }

    fn export_json(&mut self, cx: &mut Context<Self>) {
        let seed_items: Vec<&Item> = self.seed_items();
        let seed_keys: Vec<String> = seed_items.iter().map(|item| item.key.clone()).collect();
        let value = json!({
            "generator": "OpenLiterature",
            "format": "local-citation-network",
            "seeds": self.data.seeds.iter().map(article_json).collect::<Vec<_>>(),
            "cited": self.data.cited.iter().map(article_json).collect::<Vec<_>>(),
            "citing": self.data.citing.iter().map(article_json).collect::<Vec<_>>(),
            "edges": self.data.edges.iter().map(|edge| json!({"from": edge.from, "to": edge.to})).collect::<Vec<_>>(),
            "seedKeys": seed_keys,
            "counts": {
                "references": self.data.reference_total,
                "citing": self.data.citation_total,
            }
        });
        let data_dir = match &self.library.source {
            LibrarySource::Local { data_dir, .. } => data_dir.clone(),
        };
        let dir = data_dir.join("exports");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default();
        let path = dir.join(format!("citation-network-{stamp}.json"));
        let result = serde_json::to_string_pretty(&value)
            .map_err(|error| std::io::Error::other(error.to_string()))
            .and_then(|body| {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(&path, body)
            });
        match result {
            Ok(()) => {
                self.notice = Some(tr!(
                    format!("已导出 {}", path.display()),
                    format!("Exported to {}", path.display())
                ));
            }
            Err(error) => {
                self.notice = Some(tr!(
                    format!("导出失败：{error}"),
                    format!("Export failed: {error}")
                ));
            }
        }
        cx.notify();
    }
}

impl EventEmitter<CitationGraphEvent> for CitationGraphPage {}

#[derive(Clone, Copy)]
enum ArticleSort {
    Seed,
    Cited,
    Citing,
}

fn sort_articles(list: &mut [Article], sort: ArticleSort, degree: &HashMap<String, usize>) {
    list.sort_by(|left, right| {
        let degree_left = degree.get(&left.id).copied().unwrap_or(0);
        let degree_right = degree.get(&right.id).copied().unwrap_or(0);
        degree_right
            .cmp(&degree_left)
            .then_with(|| match sort {
                ArticleSort::Seed => right.year.cmp(&left.year),
                ArticleSort::Cited | ArticleSort::Citing => right
                    .cited_by_count
                    .cmp(&left.cited_by_count)
                    .then_with(|| right.year.cmp(&left.year)),
            })
            .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
    });
}

fn upsert_article(list: &mut Vec<Article>, article: Article) {
    if let Some(existing) = list.iter_mut().find(|entry| entry.id == article.id) {
        existing.merge_from(&article);
    } else {
        list.push(article);
    }
}

fn article_from_item(item: &Item, work: Option<&OpenAlexWork>) -> Article {
    let authors = item
        .authors()
        .into_iter()
        .map(|creator| creator.display_name())
        .collect();
    Article {
        id: format!("item:{}", item.id),
        item_id: Some(item.id),
        title: item.title.clone(),
        authors,
        year: item.year.or_else(|| work.and_then(|work| work.year)),
        venue: {
            let venue = item.venue();
            if venue.is_empty() {
                work.map(|work| work.venue.clone()).unwrap_or_default()
            } else {
                venue
            }
        },
        doi: work
            .map(|work| work.doi.clone())
            .filter(|doi| !doi.is_empty())
            .unwrap_or_else(|| item.doi.clone()),
        url: if item.url.is_empty() {
            work.map(|work| work.landing_url.clone())
                .unwrap_or_default()
        } else {
            item.url.clone()
        },
        cited_by_count: work.map(|work| work.cited_by_count).unwrap_or(0),
        reference_count: work.map(|work| work.referenced_works.len()).unwrap_or(0),
        seed: false,
        cited: false,
        citing: false,
        is_retracted: work.is_some_and(|work| work.is_retracted),
        abstract_note: item.abstract_note.clone(),
    }
}

fn article_from_work(work: &OpenAlexWork, item: Option<&Item>) -> Option<Article> {
    if let Some(item) = item {
        return Some(article_from_item(item, Some(work)));
    }
    Some(Article {
        id: format!("work:{}", work.id),
        item_id: None,
        title: work.title.clone(),
        authors: work.authors.clone(),
        year: work.year,
        venue: work.venue.clone(),
        doi: work.doi.clone(),
        url: if work.landing_url.is_empty() {
            if work.doi.is_empty() {
                format!("https://openalex.org/{}", work.id)
            } else {
                format!("https://doi.org/{}", work.doi)
            }
        } else {
            work.landing_url.clone()
        },
        cited_by_count: work.cited_by_count,
        reference_count: work.referenced_works.len(),
        seed: false,
        cited: false,
        citing: false,
        is_retracted: work.is_retracted,
        abstract_note: String::new(),
    })
}

fn item_doi(item: &Item) -> Option<String> {
    let doi = citations::normalize_doi(&item.doi);
    if doi.starts_with("10.") {
        return Some(doi);
    }
    if let Some(arxiv) = citations::arxiv_id(&item.url) {
        return Some(format!("10.48550/arxiv.{}", arxiv.to_lowercase()));
    }
    let from_url = citations::normalize_doi(&item.url);
    if from_url.starts_with("10.") {
        return Some(from_url);
    }
    for value in item.metadata.values() {
        let doi = citations::normalize_doi(value);
        if doi.starts_with("10.") {
            return Some(doi);
        }
        if let Some(arxiv) = citations::arxiv_id(value) {
            return Some(format!("10.48550/arxiv.{}", arxiv.to_lowercase()));
        }
    }
    None
}

fn arxiv_from_doi(doi: &str) -> Option<String> {
    doi.strip_prefix("10.48550/arxiv.")
        .or_else(|| doi.strip_prefix("10.48550/arxiv/"))
        .map(ToOwned::to_owned)
}

fn pick_reference_ids(seeds: &[ResolvedSeed], budget: usize) -> Vec<String> {
    let lists: Vec<&[String]> = seeds.iter().map(|seed| seed.reference_ids()).collect();
    let longest = lists.iter().map(|list| list.len()).max().unwrap_or(0);
    let mut seen = HashSet::new();
    let mut output = Vec::new();
    for index in 0..longest {
        for list in &lists {
            let Some(id) = list.get(index) else {
                continue;
            };
            if seen.insert(id.clone()) {
                output.push(id.clone());
                if output.len() >= budget {
                    return output;
                }
            }
        }
    }
    output
}

fn article_json(article: &Article) -> serde_json::Value {
    json!({
        "id": article.id,
        "itemId": article.item_id,
        "title": article.title,
        "authors": article.authors,
        "year": article.year,
        "venue": article.venue,
        "doi": article.doi,
        "url": article.url,
        "citedByCount": article.cited_by_count,
        "isSeed": article.seed,
        "isCited": article.cited,
        "isCiting": article.citing,
        "isRetracted": article.is_retracted,
    })
}

#[derive(Clone)]
struct PlacedNode {
    article: Article,
    x: f32,
    y: f32,
    size: f32,
    color: u32,
}

#[derive(Default)]
struct GraphLayout {
    direction: GraphLayoutKind,
    nodes: Vec<PlacedNode>,
    edges: Vec<(usize, usize)>,
    year_ticks: Vec<(f32, String)>,
}

impl CitationGraphPage {
    fn visible_articles(&self) -> Vec<Article> {
        let mut map: BTreeMap<String, Article> = BTreeMap::new();
        let mut insert = |article: &Article| {
            if article.year.is_none() {
                return;
            }
            if let Some(existing) = map.get_mut(&article.id) {
                existing.merge_from(article);
            } else {
                map.insert(article.id.clone(), article.clone());
            }
        };
        for article in &self.data.seeds {
            insert(article);
        }
        for article in self.data.cited.iter().take(self.max_side) {
            insert(article);
        }
        for article in self.data.citing.iter().take(self.max_side) {
            insert(article);
        }
        map.into_values().collect()
    }

    fn graph_layout(&self, visible: &[Article], edges: &[(usize, usize)]) -> GraphLayout {
        if visible.is_empty() {
            return GraphLayout {
                direction: self.layout,
                ..Default::default()
            };
        }
        let years: Vec<i32> = visible.iter().filter_map(|article| article.year).collect();
        let min_year = years.iter().copied().min().unwrap_or(0);
        let max_year = years.iter().copied().max().unwrap_or(min_year);
        let max_citations = visible
            .iter()
            .map(|article| article.cited_by_count)
            .max()
            .unwrap_or(0);

        let mut buckets: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for (index, article) in visible.iter().enumerate() {
            buckets
                .entry(article.year.unwrap_or(min_year))
                .or_default()
                .push(index);
        }
        for bucket in buckets.values_mut() {
            bucket.sort_by(|left, right| {
                let left = &visible[*left];
                let right = &visible[*right];
                right
                    .seed
                    .cmp(&left.seed)
                    .then_with(|| right.cited_by_count.cmp(&left.cited_by_count))
                    .then_with(|| left.title.cmp(&right.title))
            });
        }

        let mut nodes: Vec<Option<PlacedNode>> = vec![None; visible.len()];
        let mut year_ticks = Vec::new();
        let bucket_count = buckets.len().max(1);
        match self.layout {
            GraphLayoutKind::Vertical => {
                let mut year_list: Vec<i32> = buckets.keys().copied().collect();
                year_list.sort_by(|left, right| right.cmp(left));
                for (slot, year) in year_list.iter().enumerate() {
                    let y = if year_list.len() == 1 {
                        0.5
                    } else {
                        0.10 + slot as f32 * 0.80 / (year_list.len() - 1) as f32
                    };
                    year_ticks.push((y, year.to_string()));
                    let bucket = &buckets[year];
                    let step = if bucket.len() <= 1 {
                        0.0
                    } else {
                        (0.82 / (bucket.len() - 1) as f32).min(0.11)
                    };
                    for (position, index) in bucket.iter().enumerate() {
                        let offset = position as f32 - (bucket.len() - 1) as f32 / 2.0;
                        let x = (0.5 + offset * step).clamp(0.08, 0.92);
                        nodes[*index] = Some(self.placed_node(
                            &visible[*index],
                            x,
                            y,
                            min_year,
                            max_year,
                            max_citations,
                        ));
                    }
                }
            }
            GraphLayoutKind::Horizontal => {
                let year_list: Vec<i32> = buckets.keys().copied().collect();
                for (slot, year) in year_list.iter().enumerate() {
                    let x = if bucket_count == 1 {
                        0.5
                    } else {
                        0.10 + slot as f32 * 0.80 / (bucket_count - 1) as f32
                    };
                    year_ticks.push((x, year.to_string()));
                    let bucket = &buckets[year];
                    let step = if bucket.len() <= 1 {
                        0.0
                    } else {
                        (0.82 / (bucket.len() - 1) as f32).min(0.10)
                    };
                    for (position, index) in bucket.iter().enumerate() {
                        let offset = position as f32 - (bucket.len() - 1) as f32 / 2.0;
                        let y = (0.5 + offset * step).clamp(0.08, 0.92);
                        nodes[*index] = Some(self.placed_node(
                            &visible[*index],
                            x,
                            y,
                            min_year,
                            max_year,
                            max_citations,
                        ));
                    }
                }
            }
        }

        let mut index_map = HashMap::new();
        let mut placed = Vec::with_capacity(visible.len());
        for (index, node) in nodes.into_iter().enumerate() {
            if let Some(node) = node {
                index_map.insert(visible[index].id.clone(), placed.len());
                placed.push(node);
            }
        }
        let edges = edges
            .iter()
            .filter_map(|(from, to)| {
                let from = index_map.get(&visible[*from].id).copied()?;
                let to = index_map.get(&visible[*to].id).copied()?;
                (from != to).then_some((from, to))
            })
            .collect();
        GraphLayout {
            direction: self.layout,
            nodes: placed,
            edges,
            year_ticks,
        }
    }

    fn placed_node(
        &self,
        article: &Article,
        x: f32,
        y: f32,
        min_year: i32,
        max_year: i32,
        max_citations: u64,
    ) -> PlacedNode {
        let mut size = if article.seed { 12.0 } else { 9.0 };
        if max_citations > 0 {
            let ratio =
                (article.cited_by_count as f32 + 1.0).ln() / (max_citations as f32 + 1.0).ln();
            size += ratio * 3.0;
        }
        let color = if article.is_retracted {
            theme::colors().red
        } else {
            match self.color_mode {
                NodeColorMode::Year => {
                    let span = (max_year - min_year).max(1) as f32;
                    let t = (article.year.unwrap_or(min_year) - min_year) as f32 / span;
                    gradient_color(t)
                }
                NodeColorMode::Citations => {
                    let t = if max_citations == 0 {
                        0.0
                    } else {
                        ((article.cited_by_count as f32 + 1.0).ln()
                            / (max_citations as f32 + 1.0).ln())
                        .clamp(0.0, 1.0)
                    };
                    gradient_color(t)
                }
            }
        };
        if self.selected.as_deref() == Some(article.id.as_str()) {
            size += 2.0;
        }
        PlacedNode {
            article: article.clone(),
            x,
            y,
            size,
            color,
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let current_title = self
            .current_item
            .and_then(|id| self.library.items.iter().find(|item| item.id == id))
            .map(|item| item.title.clone());
        let mut scopes = div().flex().items_center().gap_1().flex_wrap();
        for scope in [SeedScope::Current, SeedScope::All] {
            if scope == SeedScope::Current && self.current_item.is_none() {
                continue;
            }
            let active = self.scope == scope;
            let label = match scope {
                SeedScope::Current => scope.label().to_string(),
                SeedScope::All => tr!(
                    format!("全部文献 · {}", self.library.items.len()),
                    format!("Whole library · {}", self.library.items.len())
                ),
            };
            scopes = scopes.child(
                div()
                    .id(format!("citation-scope-{scope:?}"))
                    .h(px(27.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(if active {
                                theme::semibold()
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }

        let subtitle = current_title
            .filter(|_| self.scope == SeedScope::Current)
            .unwrap_or_else(|| {
                tr!(
                    "以种子文献为起点，向前追溯参考文献、向后追踪施引文献，并按年份排布引用网络。",
                    "Start from seed papers, walk references backwards and citing works forwards, then lay the network out by year."
                )
                .to_string()
            });

        div()
            .flex()
            .items_end()
            .gap_4()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("LOCAL CITATION NETWORK"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(30.))
                            .line_height(theme::ui_text(34.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("引用关系图", "Citation graph")),
                    )
                    .child(
                        div()
                            .max_w(px(720.))
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(subtitle),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_2()
                    .child(self.status_badge())
                    .child(scopes)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("citation-export")
                                    .h(px(26.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| this.export_json(cx)))
                                    .child(ui::icon("download", 10., theme::colors().muted))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("导出 JSON", "Export JSON")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("citation-sync")
                                    .h(px(26.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(5.))
                                    .bg(rgb(theme::colors().accent))
                                    .cursor_pointer()
                                    .hover(|style| style.opacity(0.86))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_sync(false, cx);
                                    }))
                                    .child(ui::icon("refresh", 10., theme::colors().bg))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().bg))
                                            .child(match &self.sync {
                                                SyncState::Loading { .. } => {
                                                    tr!("同步中…", "Syncing…")
                                                }
                                                SyncState::Ready { .. } => {
                                                    tr!("重新同步", "Resync")
                                                }
                                                _ => tr!("同步 OpenAlex", "Sync OpenAlex"),
                                            }),
                                    ),
                            ),
                    ),
            )
    }

    fn status_badge(&self) -> Div {
        let (color, label) = match &self.sync {
            SyncState::Idle => (theme::colors().faint, tr!("本地关系", "Local relations")),
            SyncState::Loading { .. } => (
                theme::colors().accent,
                tr!("OpenAlex 同步中", "Syncing OpenAlex"),
            ),
            SyncState::Ready { .. } => (
                theme::colors().green,
                tr!("OpenAlex 已连接", "OpenAlex linked"),
            ),
            SyncState::Failed(_) => (
                theme::colors().red,
                tr!("OpenAlex 同步失败", "OpenAlex sync failed"),
            ),
        };
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_1()
            .rounded_full()
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().muted))
                    .child(label),
            )
    }

    fn status_strip(&self, cx: &mut Context<Self>) -> Div {
        if let Some((message, done, total)) = self.progress() {
            let ratio = if total == 0 {
                0.0
            } else {
                done as f32 / total as f32
            };
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .p(px(10.))
                .rounded(px(7.))
                .bg(rgb(theme::colors().panel))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_basis(px(200.))
                                .flex_grow(1.)
                                .flex_shrink(1.)
                                .min_w(px(0.))
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().muted))
                                .child(message),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("{done}/{total}")),
                        ),
                )
                .child(
                    div()
                        .h(px(3.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(theme::colors().panel_alt))
                        .child(
                            div()
                                .h_full()
                                .w(relative(ratio))
                                .rounded_full()
                                .bg(rgb(theme::colors().accent)),
                        ),
                );
        }
        if let Some(notice) = &self.notice {
            return div()
                .flex()
                .items_center()
                .gap_2()
                .p(px(9.))
                .rounded(px(7.))
                .bg(rgb(theme::colors().panel))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .child(ui::icon("check", 11., theme::colors().green))
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(notice.clone()),
                );
        }
        if let Some(error) = self.sync_error() {
            return div()
                .flex()
                .items_center()
                .gap_3()
                .p(px(10.))
                .rounded(px(7.))
                .bg(rgb(theme::colors().warning_bg))
                .border_1()
                .border_color(rgb(theme::colors().warning_border))
                .child(ui::icon("info", 12., theme::colors().orange))
                .child(
                    div()
                        .flex_1()
                        .text_size(theme::ui_text(9.5))
                        .text_color(rgb(theme::colors().text))
                        .child(tr!(
                            format!("OpenAlex 同步失败：{error}"),
                            format!("OpenAlex sync failed: {error}")
                        )),
                )
                .child(
                    div()
                        .id("citation-retry")
                        .h(px(24.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| this.start_sync(false, cx)))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("重试", "Retry")),
                        ),
                );
        }
        if let SyncState::Ready { message } = &self.sync {
            return div()
                .flex()
                .items_center()
                .gap_2()
                .p(px(8.))
                .rounded(px(7.))
                .bg(rgb(theme::colors().panel))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .child(ui::icon("check", 10., theme::colors().green))
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().muted))
                        .child(message.clone()),
                );
        }
        div()
    }

    fn graph_card(&self, cx: &mut Context<Self>) -> Div {
        let visible = self.visible_articles();
        let index_by_id: HashMap<&str, usize> = visible
            .iter()
            .enumerate()
            .map(|(index, article)| (article.id.as_str(), index))
            .collect();
        let edge_indices: Vec<(usize, usize)> = self
            .data
            .edges
            .iter()
            .filter_map(|edge| {
                Some((
                    *index_by_id.get(edge.from.as_str())?,
                    *index_by_id.get(edge.to.as_str())?,
                ))
            })
            .collect();
        let layout = self.graph_layout(&visible, &edge_indices);
        let selected = self.selected.clone();

        let paint_edges: Vec<(f32, f32, f32, f32, bool)> = layout
            .edges
            .iter()
            .map(|(from, to)| {
                let from = &layout.nodes[*from];
                let to = &layout.nodes[*to];
                let highlight = selected.as_deref() == Some(from.article.id.as_str())
                    || selected.as_deref() == Some(to.article.id.as_str());
                (from.x, from.y, to.x, to.y, highlight)
            })
            .collect();
        let grid_color = theme::colors().border;
        let edge_color = theme::colors().faint;
        let highlight_color = theme::colors().accent;
        let grid_ticks = layout.year_ticks.clone();
        let direction = layout.direction;
        let mut body = div()
            .id("citation-graph-body")
            .relative()
            .h(px(440.))
            .w_full()
            .rounded(px(7.))
            .bg(rgb(theme::colors().bg))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.selected.take().is_some() {
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        if width <= 1.0 || height <= 1.0 {
                            return;
                        }
                        for (tick, _) in grid_ticks.iter() {
                            let mut line = PathBuilder::stroke(px(0.6));
                            if matches!(direction, GraphLayoutKind::Vertical) {
                                let y = bounds.origin.y + px(tick * height);
                                line.move_to(point(bounds.origin.x, y));
                                line.line_to(point(bounds.origin.x + px(width), y));
                            } else {
                                let x = bounds.origin.x + px(tick * width);
                                line.move_to(point(x, bounds.origin.y));
                                line.line_to(point(x, bounds.origin.y + px(height)));
                            }
                            if let Ok(path) = line.build() {
                                window.paint_path(path, rgba((grid_color << 8) | 0x26));
                            }
                        }
                        for (from_x, from_y, to_x, to_y, highlight) in &paint_edges {
                            let x1 = from_x * width;
                            let y1 = from_y * height;
                            let x2 = to_x * width;
                            let y2 = to_y * height;
                            let dx = x2 - x1;
                            let dy = y2 - y1;
                            let length = (dx * dx + dy * dy).sqrt();
                            if length < 2.0 {
                                continue;
                            }
                            let unit_x = dx / length;
                            let unit_y = dy / length;
                            let start_x = x1 + unit_x * 4.0;
                            let start_y = y1 + unit_y * 4.0;
                            let tip_x = x2 - unit_x * 7.0;
                            let tip_y = y2 - unit_y * 7.0;
                            let color = if *highlight {
                                (highlight_color << 8) | 0xd0
                            } else {
                                (edge_color << 8) | 0xa0
                            };
                            let mut line =
                                PathBuilder::stroke(px(if *highlight { 1.6 } else { 1.0 }));
                            line.move_to(point(
                                bounds.origin.x + px(start_x),
                                bounds.origin.y + px(start_y),
                            ));
                            line.line_to(point(
                                bounds.origin.x + px(tip_x),
                                bounds.origin.y + px(tip_y),
                            ));
                            if let Ok(path) = line.build() {
                                window.paint_path(path, rgba(color));
                            }
                            let angle = dy.atan2(dx);
                            for offset in [-0.5_f32, 0.5] {
                                let wing = angle + std::f32::consts::PI + offset;
                                let wing_x = tip_x + wing.cos() * 6.0;
                                let wing_y = tip_y + wing.sin() * 6.0;
                                let mut arrow =
                                    PathBuilder::stroke(px(if *highlight { 1.3 } else { 0.9 }));
                                arrow.move_to(point(
                                    bounds.origin.x + px(tip_x),
                                    bounds.origin.y + px(tip_y),
                                ));
                                arrow.line_to(point(
                                    bounds.origin.x + px(wing_x),
                                    bounds.origin.y + px(wing_y),
                                ));
                                if let Ok(path) = arrow.build() {
                                    window.paint_path(path, rgba(color));
                                }
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );

        match self.layout {
            GraphLayoutKind::Horizontal => {
                for (tick, label) in &layout.year_ticks {
                    body = body.child(
                        div()
                            .absolute()
                            .left(relative(*tick))
                            .bottom(px(4.))
                            .ml(px(-18.))
                            .w(px(36.))
                            .text_align(TextAlign::Center)
                            .text_size(theme::ui_text(7.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(label.clone()),
                    );
                }
                body = body.child(
                    div()
                        .absolute()
                        .right_3()
                        .top_2()
                        .text_size(theme::ui_text(8.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("较早 ← 年份 → 较新", "OLDER ← YEAR → NEWER")),
                );
            }
            GraphLayoutKind::Vertical => {
                for (tick, label) in &layout.year_ticks {
                    body = body.child(
                        div()
                            .absolute()
                            .top(relative(*tick))
                            .left_2()
                            .mt(px(-6.))
                            .w(px(34.))
                            .text_size(theme::ui_text(7.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(label.clone()),
                    );
                }
                body = body.child(
                    div()
                        .absolute()
                        .right_3()
                        .top_2()
                        .text_size(theme::ui_text(8.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("较新 ↑ / 较早 ↓", "NEWER ↑ / OLDER ↓")),
                );
            }
        }

        if visible.is_empty() {
            body = body.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "当前范围没有带年份的文献，无法排布引用网络。",
                                "No dated papers in this scope, so the network cannot be laid out."
                            )),
                    ),
            );
        } else {
            for node in &layout.nodes {
                body = body.child(self.node_element(node, &selected, cx));
            }
            if layout.edges.is_empty() {
                body = body.child(
                    div()
                        .absolute()
                        .left_3()
                        .bottom_3()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!(
                            "尚未取得引用关系，点击「同步 OpenAlex」补全。",
                            "No citation edges yet. Click “Sync OpenAlex” to fill the network."
                        )),
                );
            }
        }

        let mut legend = div().flex().items_center().gap_3().flex_wrap().pt(px(2.));
        for (glyph, label, color) in [
            ("●", tr!("种子", "Seed"), theme::colors().muted),
            ("▲", tr!("被引", "Cited"), theme::colors().muted),
            ("▼", tr!("施引", "Citing"), theme::colors().muted),
            ("◆", tr!("双向", "Both"), theme::colors().muted),
        ] {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(color))
                            .child(glyph),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(label),
                    ),
            );
        }
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("颜色", "Color")),
                )
                .child(
                    div()
                        .w(px(54.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(rgb(theme::colors().accent)),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(8.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(match self.color_mode {
                            NodeColorMode::Year => tr!("年份 早→晚", "YEAR OLD→NEW"),
                            NodeColorMode::Citations => tr!("引用量 少→多", "CITATIONS LOW→HIGH"),
                        }),
                ),
        );
        legend = legend.child(
            div()
                .text_size(theme::ui_text(8.5))
                .text_color(rgb(theme::colors().faint))
                .child(tr!(
                    "箭头由施引文献指向被引文献 · 点击查看 · 双击打开",
                    "Arrows point from citing to cited · click to inspect · double-click to open"
                )),
        );

        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(
                self.card_title(
                    "network",
                    tr!("引用网络", "Citation network"),
                    tr!(
                        "节点按年份排布，形状表示种子、被引与施引角色",
                        "Nodes are laid out by year; shapes mark seed, cited and citing roles"
                    ),
                    Some(
                        ui::chip(
                            &format!("{} · {}", visible.len(), layout.edges.len()),
                            theme::colors().accent,
                        )
                        .into_any_element(),
                    ),
                ),
            )
            .child(self.graph_controls(cx))
            .child(body)
            .child(legend)
    }

    fn node_element(
        &self,
        node: &PlacedNode,
        selected: &Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_selected = selected.as_deref() == Some(node.article.id.as_str());
        let article = node.article.clone();
        let tooltip = if article.authors.is_empty() {
            format!(
                "{}\n{} · 被引 {}",
                article.title,
                article
                    .year
                    .map(|year| year.to_string())
                    .unwrap_or_default(),
                article.cited_by_count
            )
        } else {
            format!(
                "{}\n{} · {} · 被引 {}",
                article.title,
                article.author_line(),
                article
                    .year
                    .map(|year| year.to_string())
                    .unwrap_or_default(),
                article.cited_by_count
            )
        };
        let id = article.id.clone();
        let label_color = if article.seed || is_selected {
            theme::colors().text_strong
        } else {
            theme::colors().muted
        };
        div()
            .id(format!("citation-node-{}", article.id))
            .absolute()
            .left(relative(node.x))
            .top(relative(node.y))
            .ml(px(-34.))
            .mt(px(-10.))
            .w(px(68.))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .hover(|style| style.opacity(0.72))
            .tooltip(ui::tooltip(tooltip))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.select(id.clone(), cx);
                if event.click_count() == 2 {
                    this.activate(&id, cx);
                }
            }))
            .child(
                div()
                    .p(px(2.))
                    .rounded_full()
                    .when(is_selected, |style| {
                        style.border_2().border_color(rgb(theme::colors().accent))
                    })
                    .child(
                        div()
                            .text_size(px(node.size))
                            .line_height(px(node.size))
                            .text_color(rgb(node.color))
                            .child(article.glyph()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_align(TextAlign::Center)
                    .text_size(theme::ui_text(7.5))
                    .line_height(theme::ui_text(10.))
                    .text_color(rgb(label_color))
                    .child(article.node_label()),
            )
            .into_any_element()
    }

    fn graph_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut layout_pills = div().flex().items_center().gap_1();
        for (layout, label) in [
            (GraphLayoutKind::Vertical, tr!("纵向", "Vertical")),
            (GraphLayoutKind::Horizontal, tr!("横向", "Horizontal")),
        ] {
            let active = self.layout == layout;
            layout_pills = layout_pills.child(
                div()
                    .id(format!("citation-layout-{layout:?}"))
                    .h(px(22.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layout(layout, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(label),
                    ),
            );
        }
        let mut color_pills = div().flex().items_center().gap_1();
        for (mode, label) in [
            (NodeColorMode::Year, tr!("年份", "Year")),
            (NodeColorMode::Citations, tr!("引用量", "Citations")),
        ] {
            let active = self.color_mode == mode;
            color_pills = color_pills.child(
                div()
                    .id(format!("citation-color-{mode:?}"))
                    .h(px(22.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_color_mode(mode, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(label),
                    ),
            );
        }

        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("排布", "LAYOUT")))
                    .child(layout_pills),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("着色", "COLOR")))
                    .child(color_pills),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(ui::section_label(tr!("外部节点", "EXTERNAL")))
                    .child(
                        div()
                            .id("citation-minus")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.adjust_max_side(-4, cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child("−"),
                            ),
                    )
                    .child(
                        div()
                            .w(px(22.))
                            .text_align(TextAlign::Center)
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().text))
                            .child(self.max_side.to_string()),
                    )
                    .child(
                        div()
                            .id("citation-plus")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.adjust_max_side(4, cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child("+"),
                            ),
                    ),
            )
    }

    fn details_card(&self, cx: &mut Context<Self>) -> Div {
        let article = self.selected_article().cloned();
        let mut card = self.card().flex_1().min_w(px(280.)).max_w(px(360.));
        let Some(article) = article else {
            return card
                .child(self.card_title(
                    "info",
                    tr!("文献详情", "Paper details"),
                    tr!("点击网络中的节点或下方表格行", "Select a node or table row"),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .py(px(12.))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .line_height(theme::ui_text(16.))
                                .text_color(rgb(theme::colors().muted))
                                .child(tr!(
                                    "引用关系图会在打开时自动从 OpenAlex 同步种子文献的参考文献与施引文献。节点按年份排布，形状区分种子、被引和施引角色。",
                                    "The citation graph resolves seed papers against OpenAlex on open, then loads their references and citing works. Nodes are laid out by year; shapes distinguish seed, cited and citing roles."
                                )),
                        )
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .line_height(theme::ui_text(14.))
                                .text_color(rgb(theme::colors().faint))
                                .child(tr!(
                                    "提示：双击节点可打开库内条目或浏览器链接；在详情里可以把库内文献切换为新的种子。",
                                    "Tip: double-click a node to open a library item or browser link; use the details panel to make a library paper the new seed."
                                )),
                        ),
                );
        };

        let open_item_id = article.item_id;
        let seed_item_id = article.item_id;
        let glyph_color = if article.is_retracted {
            theme::colors().red
        } else {
            match article.glyph() {
                "●" => theme::colors().accent,
                "▲" => theme::colors().green,
                "▼" => theme::colors().orange,
                _ => theme::colors().purple,
            }
        };
        card = card
            .child(self.card_title(
                "info",
                tr!("文献详情", "Paper details"),
                tr!("来自引用网络当前选中的节点", "Currently selected node"),
                None,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(13.))
                            .text_color(rgb(glyph_color))
                            .child(article.glyph()),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().muted))
                            .child(article.role_label()),
                    )
                    .child(div().flex_1())
                    .when(article.is_retracted, |style| {
                        style.child(ui::chip(tr!("已撤稿", "RETRACTED"), theme::colors().red))
                    })
                    .when(article.item_id.is_some(), |style| {
                        style.child(ui::chip(tr!("库内", "IN LIBRARY"), theme::colors().green))
                    }),
            )
            .child(
                div()
                    .text_size(theme::ui_text(14.))
                    .line_height(theme::ui_text(19.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(article.title.clone()),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().muted))
                    .child(article.author_line()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(article.year.map(|year| year.to_string()).unwrap_or_else(|| "—".into()))
                    .when(!article.venue.is_empty(), |style| style.child("·").child(article.venue.clone()))
                    .child("·")
                    .child(tr!(
                        format!("被引 {}", article.cited_by_count),
                        format!("{} citations", article.cited_by_count)
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .when(article.item_id.is_some(), |style| {
                        style.child(
                            div()
                                .id("citation-open-item")
                                .h(px(26.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(5.))
                                .bg(rgb(theme::colors().accent))
                                .cursor_pointer()
                                .hover(|style| style.opacity(0.86))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    if let Some(item_id) = open_item_id {
                                        cx.emit(CitationGraphEvent::OpenItem(item_id));
                                    }
                                }))
                                .child(ui::icon("book-open", 11., theme::colors().bg))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.))
                                        .text_color(rgb(theme::colors().bg))
                                        .child(tr!("打开条目", "Open item")),
                                ),
                        )
                    })
                    .when(!article.url.is_empty(), |style| {
                        let url = article.url.clone();
                        style.child(
                            div()
                                .id("citation-open-url")
                                .h(px(26.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(5.))
                                .border_1()
                                .border_color(rgb(theme::colors().border))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(CitationGraphEvent::OpenUrl(url.clone()));
                                }))
                                .child(ui::icon("external-link", 10., theme::colors().text))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.))
                                        .text_color(rgb(theme::colors().text))
                                        .child(tr!("打开链接", "Open link")),
                                ),
                        )
                    })
                    .when(
                        seed_item_id.is_some() && seed_item_id != self.current_item,
                        |style| {
                            let item_id = seed_item_id.unwrap();
                            style.child(
                                div()
                                    .id("citation-make-seed")
                                    .h(px(26.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.make_seed(item_id, cx);
                                    }))
                                    .child(ui::icon("network", 10., theme::colors().text))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("设为种子", "Use as seed")),
                                    ),
                            )
                        },
                    ),
            )
            .when(article.item_id.is_none(), |style| {
                style.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .line_height(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!(
                            "外部文献，摘要未随 OpenAlex 摘要字段加载；可打开链接查看原文。",
                            "External work. Its abstract is not loaded from OpenAlex; open the link to read it."
                        )),
                )
            })
            .when(!article.abstract_note.is_empty(), |style| {
                style.child(
                    div()
                        .max_h(px(116.))
                        .overflow_hidden()
                        .text_size(theme::ui_text(9.5))
                        .line_height(theme::ui_text(15.))
                        .text_color(rgb(theme::colors().muted))
                        .child(article.abstract_note.clone()),
                )
            })
            .when(!article.doi.is_empty(), |style| {
                style.child(
                    div()
                        .text_size(theme::ui_text(8.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format!("DOI {}", article.doi)),
                )
            });
        card
    }

    fn table_card(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs = div().flex().items_center().gap_1();
        for tab in [ArticleTab::Seeds, ArticleTab::Cited, ArticleTab::Citing] {
            let count = match tab {
                ArticleTab::Seeds => self.data.seeds.len(),
                ArticleTab::Cited => self.data.cited.len(),
                ArticleTab::Citing => self.data.citing.len(),
            };
            let active = self.tab == tab;
            tabs = tabs.child(
                div()
                    .id(format!("citation-tab-{tab:?}"))
                    .h(px(26.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(4.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.tab != tab {
                            this.tab = tab;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(if active {
                                theme::semibold()
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(tab.label()),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(count.to_string()),
                    ),
            );
        }

        let terms: Vec<String> = self
            .query
            .split_whitespace()
            .map(|term| term.to_lowercase())
            .collect();
        let source = match self.tab {
            ArticleTab::Seeds => &self.data.seeds,
            ArticleTab::Cited => &self.data.cited,
            ArticleTab::Citing => &self.data.citing,
        };
        let mut rows: Vec<&Article> = source
            .iter()
            .filter(|article| {
                (!self.in_library_only || article.item_id.is_some())
                    && (terms.is_empty() || {
                        let text = article.search_text();
                        terms.iter().all(|term| text.contains(term))
                    })
            })
            .collect();
        let total = rows.len();
        rows.truncate(200);

        let mut search = div()
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .child(ui::icon("search", 11., theme::colors().faint))
            .child(div().flex_1().child(self.input.clone()));
        if !self.query.is_empty() {
            search = search.child(
                div()
                    .id("citation-search-clear")
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let input = this.input.clone();
                        input.update(cx, |input, cx| input.clear(window, cx));
                        this.query.clear();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().faint))
                            .child("×"),
                    ),
            );
        }

        let metric_label = match self.tab {
            ArticleTab::Seeds => tr!("参考 / 施引", "REF / CITE"),
            ArticleTab::Cited | ArticleTab::Citing => tr!("被引 / 关联", "CITED / LINKS"),
        };
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px(px(6.))
            .py(px(4.))
            .text_size(theme::ui_text(7.5))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().faint))
            .child(div().w(px(24.)).child("#"))
            .child(div().flex_1().child(tr!("论文 / 作者", "PAPER / AUTHORS")))
            .child(
                div()
                    .w(px(36.))
                    .text_align(TextAlign::Right)
                    .child(tr!("年份", "YEAR")),
            )
            .child(
                div()
                    .w(px(72.))
                    .text_align(TextAlign::Right)
                    .child(metric_label),
            )
            .child(
                div()
                    .w(px(46.))
                    .text_align(TextAlign::Right)
                    .child(tr!("角色", "ROLE")),
            );

        let mut list = div().flex().flex_col().gap_1().py(px(2.));
        if rows.is_empty() {
            list = list.child(
                div()
                    .py(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "没有匹配的文献。同步 OpenAlex 或调整筛选条件后再试。",
                        "No matching papers. Sync OpenAlex or adjust the filters."
                    )),
            );
        }
        for (index, article) in rows.iter().enumerate() {
            let id = article.id.clone();
            let selected = self.selected.as_deref() == Some(article.id.as_str());
            let (outgoing, incoming) = self.data.counts(&article.id);
            let metric = match self.tab {
                ArticleTab::Seeds => format!("{outgoing} / {incoming}"),
                ArticleTab::Cited | ArticleTab::Citing => {
                    format!("{} / {}", article.cited_by_count, outgoing + incoming)
                }
            };
            let role_color = if article.seed {
                theme::colors().accent
            } else if article.cited && article.citing {
                theme::colors().purple
            } else if article.cited {
                theme::colors().green
            } else {
                theme::colors().orange
            };
            let row_id = format!("citation-row-{}", article.id);
            let activate_id = article.id.clone();
            list = list.child(
                div()
                    .id(row_id)
                    .px(px(6.))
                    .py(px(5.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(4.))
                    .bg(if selected {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .when(selected, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!selected, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.select(id.clone(), cx);
                        if event.click_count() == 2 {
                            this.activate(&activate_id, cx);
                        }
                    }))
                    .child(
                        div()
                            .w(px(24.))
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{:02}", index + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(article.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(format!(
                                        "{} · {}",
                                        article.author_line(),
                                        if article.venue.is_empty() {
                                            article
                                                .year
                                                .map(|year| year.to_string())
                                                .unwrap_or_default()
                                        } else {
                                            article.venue.clone()
                                        }
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w(px(36.))
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(
                                article
                                    .year
                                    .map(|year| year.to_string())
                                    .unwrap_or_else(|| "—".into()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(metric),
                    )
                    .child(
                        div()
                            .w(px(46.))
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(8.))
                            .text_color(rgb(role_color))
                            .child(article.role_label()),
                    ),
            );
        }

        let mut toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(tabs)
            .child(div().w(px(200.)).child(search));
        toolbar = toolbar
            .child(
                div()
                    .id("citation-in-library")
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(if self.in_library_only {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .bg(rgb(if self.in_library_only {
                        theme::colors().selection
                    } else {
                        theme::colors().panel
                    }))
                    .cursor_pointer()
                    .when(self.in_library_only, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!self.in_library_only, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.in_library_only = !this.in_library_only;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if self.in_library_only {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(tr!("仅库内", "In library")),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(if total > rows.len() {
                        tr!(
                            format!("显示 {}/{}", rows.len(), total),
                            format!("{} / {} shown", rows.len(), total)
                        )
                    } else {
                        format!("{total}")
                    }),
            );

        self.card()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(self.card_title(
                        "table",
                        tr!("文献列表", "Article lists"),
                        tr!(
                            "查看种子、被引与施引文献；点击行在图中定位，双击打开",
                            "Browse seed, cited and citing works; click to locate in the graph, double-click to open"
                        ),
                        None,
                    ))
                    .child(div().flex_1())
                    .child(self.sync_summary()),
            )
            .child(toolbar)
            .child(header)
            .child(
                div()
                    .id("citation-table-scroll")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(list),
            )
    }

    fn sync_summary(&self) -> Div {
        let matched = format!("{}/{}", self.data.resolved_seeds, self.data.seeds.len());
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_wrap()
            .text_size(theme::ui_text(8.))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().faint))
            .child(format!("{} {}", tr!("种子匹配", "SEEDS"), matched))
            .child(format!(
                "{} {}/{}",
                tr!("参考文献", "REFS"),
                self.data.reference_loaded,
                self.data.reference_total
            ))
            .child(format!(
                "{} {}/{}",
                tr!("施引", "CITING"),
                self.data.citation_loaded,
                self.data.citation_total
            ))
    }

    fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(16.))
            .rounded(px(10.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
    }

    fn card_title(
        &self,
        icon: &'static str,
        title: &'static str,
        detail: &'static str,
        right: Option<AnyElement>,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .mt(px(1.))
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().panel_alt))
                    .child(ui::icon(icon, 11., theme::colors().accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            )
            .child(div().flex_1())
            .when_some(right, |style, right| style.child(right))
    }
}

fn gradient_color(t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let hue = 215.0 - t * 190.0;
    let (red, green, blue) =
        hsv_to_rgb(hue, 0.55, if theme::is_light_mode() { 0.74 } else { 0.86 });
    ((red as u32) << 16) | ((green as u32) << 8) | blue as u32
}

fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> (u8, u8, u8) {
    let hue = hue.rem_euclid(360.0);
    let chroma = value * saturation;
    let x = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 / 60 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    (
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

impl Render for CitationGraphPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .id("citation-graph-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .w_full()
                    .max_w(px(1440.))
                    .flex_shrink_0()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.header(cx))
                    .child(self.status_strip(cx))
                    .child(
                        div()
                            .flex()
                            .items_stretch()
                            .gap_3()
                            .flex_wrap()
                            .child(self.graph_card(cx))
                            .child(self.details_card(cx)),
                    )
                    .child(self.table_card(cx)),
            )
    }
}
