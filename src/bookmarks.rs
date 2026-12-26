//! Browser-style bookmarks.
//!
//! Bookmarks are app-level data (not tied to one library) and live in
//! `bookmarks.json` next to the other app settings. The store mirrors the
//! bookmark-bar tree of a browser: folders may contain bookmarks and more
//! folders. Chromium-family browsers and Safari can be imported and merged
//! again later; the editor can also import and export Netscape bookmark HTML.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, anyhow};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::tr;

const IMPORT_ROOT_GUID: &str = "__openliterature_import_root__";
const VERSION: u32 = 1;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// One bookmark or folder. A folder has no URL and may contain children.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BookmarkNode {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<BookmarkNode>,
    /// Set on nodes imported from a browser so a later sync can merge by the
    /// browser's own id instead of duplicating everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<NodeSource>,
}

impl BookmarkNode {
    pub fn is_folder(&self) -> bool {
        self.url.is_none()
    }

    fn folder(title: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            url: None,
            children: Vec::new(),
            source: None,
        }
    }

    fn bookmark(url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            url: Some(url.into()),
            children: Vec::new(),
            source: None,
        }
    }

    fn imported(mut self, source: &ImportSource, guid: impl Into<String>) -> Self {
        self.source = Some(NodeSource {
            browser: source.browser.clone(),
            profile: source.profile.clone(),
            guid: guid.into(),
        });
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSource {
    pub browser: String,
    #[serde(default)]
    pub profile: String,
    pub guid: String,
}

/// A browser profile that was imported before. `sync` re-reads exactly these
/// profiles instead of silently pulling in every browser on the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSource {
    pub browser: String,
    pub label: String,
    #[serde(default)]
    pub profile: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BookmarkStore {
    pub version: u32,
    pub bar: Vec<BookmarkNode>,
    pub sources: Vec<ImportSource>,
    pub updated_at: u64,
}

impl Default for BookmarkStore {
    fn default() -> Self {
        Self {
            version: VERSION,
            bar: Vec::new(),
            sources: Vec::new(),
            updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub sources: Vec<String>,
    pub missing: Vec<String>,
}

impl ImportReport {
    pub fn total(&self) -> usize {
        self.added + self.updated
    }
}

#[derive(Clone, Debug)]
pub struct FolderOption {
    pub id: Option<String>,
    pub title: String,
    pub depth: usize,
}

#[derive(Clone, Debug)]
pub struct DetectedSource {
    pub source: ImportSource,
    pub nodes: Vec<BookmarkNode>,
}

pub fn store_path() -> PathBuf {
    crate::config::app_config_dir().join("bookmarks.json")
}

impl BookmarkStore {
    pub fn load() -> Self {
        Self::load_from(&store_path()).unwrap_or_else(|error| {
            eprintln!("could not read bookmarks: {error:#}");
            Self::default()
        })
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).with_context(|| format!("读取 {}", path.display()))?;
        let mut store: Self =
            serde_json::from_str(&text).with_context(|| format!("解析 {}", path.display()))?;
        store.version = VERSION;
        Ok(store)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&store_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        // `fs::rename` cannot replace an existing file on Windows, and the
        // store is small enough that a direct write is simpler and portable.
        fs::write(path, text)?;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.bar.is_empty()
    }

    #[allow(dead_code)]
    pub fn url_count(&self) -> usize {
        count_urls(&self.bar)
    }

    pub fn contains_url(&self, url: &str) -> bool {
        self.find_by_url(url).is_some()
    }

    pub fn find_by_url(&self, url: &str) -> Option<&BookmarkNode> {
        let wanted = normalize_url(url);
        find_node(&self.bar, &|node| {
            node.url
                .as_deref()
                .is_some_and(|candidate| normalize_url(candidate) == wanted)
        })
    }

    pub fn node(&self, id: &str) -> Option<&BookmarkNode> {
        find_node(&self.bar, &|node| node.id == id)
    }

    /// Immediate parent folder id, or `Some(None)` for a bar-level node.
    pub fn parent_of(&self, id: &str) -> Option<Option<String>> {
        self.location(id).map(|(parent, _)| parent)
    }

    pub fn folder_options(&self) -> Vec<FolderOption> {
        let mut options = vec![FolderOption {
            id: None,
            title: tr!("书签栏", "Bookmarks bar").to_string(),
            depth: 0,
        }];
        collect_folder_options(&self.bar, 1, &mut options);
        options
    }

    #[allow(dead_code)]
    pub fn folder_path(&self, id: &str) -> String {
        let mut path = Vec::new();
        if self.collect_path(&self.bar, id, &mut path) {
            path.reverse();
            path.join(" / ")
        } else {
            tr!("书签栏", "Bookmarks bar").to_string()
        }
    }

    fn collect_path(&self, nodes: &[BookmarkNode], id: &str, path: &mut Vec<String>) -> bool {
        for node in nodes {
            if node.id == id {
                path.push(node.title.clone());
                return true;
            }
            if node.is_folder() && self.collect_path(&node.children, id, path) {
                path.push(node.title.clone());
                return true;
            }
        }
        false
    }

    pub fn add_bookmark(&mut self, url: &str, title: &str, parent: Option<&str>) -> Option<String> {
        if !crate::ui::web_page::is_web_url(url) {
            return None;
        }
        let node = BookmarkNode::bookmark(url, if title.trim().is_empty() { url } else { title });
        let id = node.id.clone();
        self.insert(parent, usize::MAX, node).then_some(id)
    }

    pub fn add_folder(&mut self, title: &str, parent: Option<&str>) -> Option<String> {
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let node = BookmarkNode::folder(title);
        let id = node.id.clone();
        self.insert(parent, usize::MAX, node).then_some(id)
    }

    fn insert(&mut self, parent: Option<&str>, index: usize, node: BookmarkNode) -> bool {
        match parent {
            None => insert_at(&mut self.bar, index, node),
            Some(parent) => match find_node_mut(&mut self.bar, parent) {
                Some(parent) if parent.is_folder() => insert_at(&mut parent.children, index, node),
                _ => false,
            },
        }
    }

    pub fn rename(&mut self, id: &str, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        match find_node_mut(&mut self.bar, id) {
            Some(node) => {
                node.title = title.to_string();
                true
            }
            None => false,
        }
    }

    pub fn set_url(&mut self, id: &str, url: &str) -> bool {
        if !crate::ui::web_page::is_web_url(url) {
            return false;
        }
        match find_node_mut(&mut self.bar, id) {
            Some(node) if !node.is_folder() => {
                node.url = Some(url.to_string());
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<BookmarkNode> {
        take_node(&mut self.bar, id)
    }

    /// Move a node into `parent` (`None` is the bar itself) at `index`.
    pub fn move_node(&mut self, id: &str, parent: Option<&str>, index: usize) -> bool {
        let Some(node) = self.node(id).cloned() else {
            return false;
        };
        if parent == Some(id) {
            return false;
        }
        if let Some(parent) = parent {
            let Some(target) = self.node(parent) else {
                return false;
            };
            if !target.is_folder() || contains_id(&node.children, parent) {
                return false;
            }
        }
        let Some((old_parent, old_index)) = self.location(id) else {
            return false;
        };
        let mut index = index;
        if old_parent == parent.map(ToOwned::to_owned) && old_index < index {
            index = index.saturating_sub(1);
        }
        let Some(node) = take_node(&mut self.bar, id) else {
            return false;
        };
        self.insert(parent, index, node)
    }

    pub fn location(&self, id: &str) -> Option<(Option<String>, usize)> {
        fn walk(
            nodes: &[BookmarkNode],
            parent: Option<&str>,
            id: &str,
        ) -> Option<(Option<String>, usize)> {
            for (index, node) in nodes.iter().enumerate() {
                if node.id == id {
                    return Some((parent.map(ToOwned::to_owned), index));
                }
                if node.is_folder()
                    && let Some(found) = walk(&node.children, Some(&node.id), id)
                {
                    return Some(found);
                }
            }
            None
        }
        walk(&self.bar, None, id)
    }

    fn find_by_source(&self, source: &NodeSource) -> Option<&BookmarkNode> {
        find_node(&self.bar, &|node| {
            node.source.as_ref().is_some_and(|candidate| {
                candidate.browser == source.browser
                    && candidate.profile == source.profile
                    && candidate.guid == source.guid
            })
        })
    }

    fn ensure_import_root(&mut self, source: &ImportSource) -> String {
        let marker = NodeSource {
            browser: source.browser.clone(),
            profile: source.profile.clone(),
            guid: IMPORT_ROOT_GUID.to_string(),
        };
        if let Some(node) = self.find_by_source(&marker) {
            return node.id.clone();
        }
        let title = source_folder_title(source);
        let node = BookmarkNode::folder(title).imported(source, IMPORT_ROOT_GUID);
        let id = node.id.clone();
        self.bar.push(node);
        id
    }

    /// Merge one browser profile into the store. Existing nodes are matched by
    /// the browser's guid, so syncing updates titles and adds new bookmarks
    /// without duplicating ones that are already here. Returns (added, updated).
    pub fn merge_source(&mut self, detected: &DetectedSource) -> (usize, usize) {
        let root_id = self.ensure_import_root(&detected.source);
        if !self
            .sources
            .iter()
            .any(|source| same_source(source, &detected.source))
        {
            self.sources.push(detected.source.clone());
        }
        let mut counts = (0, 0);
        for node in &detected.nodes {
            self.merge_node(&root_id, node, &detected.source, &mut counts);
        }
        (counts.0, counts.1)
    }

    fn merge_node(
        &mut self,
        parent: &str,
        incoming: &BookmarkNode,
        source: &ImportSource,
        counts: &mut (usize, usize),
    ) {
        let marker = incoming.source.clone().unwrap_or(NodeSource {
            browser: source.browser.clone(),
            profile: source.profile.clone(),
            guid: incoming.id.clone(),
        });
        if let Some(existing_id) = self.find_by_source(&marker).map(|node| node.id.clone()) {
            if let Some(existing) = find_node_mut(&mut self.bar, &existing_id) {
                existing.title = incoming.title.clone();
                if incoming.is_folder() {
                    existing.url = None;
                } else {
                    existing.url = incoming.url.clone();
                }
            }
            counts.1 += 1;
            if incoming.is_folder() {
                for child in &incoming.children {
                    self.merge_node(&existing_id, child, source, counts);
                }
            }
            return;
        }
        let mut node = incoming.clone();
        node.id = new_id();
        let id = node.id.clone();
        let children = std::mem::take(&mut node.children);
        if !self.insert(Some(parent), usize::MAX, node) {
            return;
        }
        counts.0 += 1;
        for child in &children {
            self.merge_node(&id, child, source, counts);
        }
    }

    /// Merge already-scanned browsers on the UI thread. Discovery itself runs
    /// on the background executor because Safari bookmarks go through plutil.
    pub fn merge_detected(
        &mut self,
        detected: &[DetectedSource],
        only_stored: bool,
    ) -> Result<ImportReport> {
        if only_stored && self.sources.is_empty() {
            return Err(anyhow!(tr!(
                "还没有从浏览器导入过书签",
                "No browser bookmarks have been imported yet"
            )));
        }
        let mut report = ImportReport::default();
        if only_stored {
            let stored = self.sources.clone();
            for source in stored {
                match detected
                    .iter()
                    .find(|candidate| same_source(&candidate.source, &source))
                {
                    Some(candidate) => {
                        let (added, updated) = self.merge_source(candidate);
                        report.added += added;
                        report.updated += updated;
                        report.sources.push(source_folder_title(&source));
                    }
                    None => report.missing.push(source_folder_title(&source)),
                }
            }
        } else {
            for source in detected {
                let (added, updated) = self.merge_source(source);
                report.added += added;
                report.updated += updated;
                report.sources.push(source_folder_title(&source.source));
            }
        }
        self.updated_at = now_secs();
        Ok(report)
    }

    pub fn import_html(&mut self, html: &str, folder_title: &str) -> usize {
        let nodes = parse_bookmark_html(html);
        if nodes.is_empty() {
            return 0;
        }
        let count = count_urls(&nodes);
        let Some(folder) = self.add_folder(folder_title, None) else {
            return 0;
        };
        for node in nodes {
            self.insert(Some(&folder), usize::MAX, node);
        }
        self.updated_at = now_secs();
        count
    }

    pub fn export_html(&self) -> String {
        let mut html = String::from(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
             <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
             <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
        );
        write_nodes_html(&self.bar, 1, &mut html);
        html.push_str("</DL><p>\n");
        html
    }
}

fn same_source(a: &ImportSource, b: &ImportSource) -> bool {
    a.browser == b.browser && a.profile == b.profile
}

fn count_urls(nodes: &[BookmarkNode]) -> usize {
    nodes
        .iter()
        .map(|node| {
            if node.is_folder() {
                count_urls(&node.children)
            } else {
                1
            }
        })
        .sum()
}

fn normalize_url(url: &str) -> &str {
    url.trim_end_matches('/')
}

fn find_node<'a>(
    nodes: &'a [BookmarkNode],
    predicate: &impl Fn(&BookmarkNode) -> bool,
) -> Option<&'a BookmarkNode> {
    for node in nodes {
        if predicate(node) {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, predicate) {
            return Some(found);
        }
    }
    None
}

fn find_node_mut<'a>(nodes: &'a mut [BookmarkNode], id: &str) -> Option<&'a mut BookmarkNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if node.is_folder()
            && let Some(found) = find_node_mut(&mut node.children, id)
        {
            return Some(found);
        }
    }
    None
}

fn contains_id(nodes: &[BookmarkNode], id: &str) -> bool {
    nodes
        .iter()
        .any(|node| node.id == id || contains_id(&node.children, id))
}

fn insert_at(nodes: &mut Vec<BookmarkNode>, index: usize, node: BookmarkNode) -> bool {
    if index >= nodes.len() {
        nodes.push(node);
    } else {
        nodes.insert(index, node);
    }
    true
}

fn take_node(nodes: &mut Vec<BookmarkNode>, id: &str) -> Option<BookmarkNode> {
    if let Some(index) = nodes.iter().position(|node| node.id == id) {
        return Some(nodes.remove(index));
    }
    for node in nodes {
        if let Some(found) = take_node(&mut node.children, id) {
            return Some(found);
        }
    }
    None
}

fn collect_folder_options(nodes: &[BookmarkNode], depth: usize, options: &mut Vec<FolderOption>) {
    for node in nodes {
        if node.is_folder() {
            options.push(FolderOption {
                id: Some(node.id.clone()),
                title: node.title.clone(),
                depth,
            });
            collect_folder_options(&node.children, depth + 1, options);
        }
    }
}

fn source_folder_title(source: &ImportSource) -> String {
    if source.profile.is_empty() || source.profile == "Default" {
        source.label.clone()
    } else {
        format!("{} · {}", source.label, source.profile)
    }
}

// ---------------------------------------------------------------------------
// Browser discovery

struct BrowserDir {
    key: &'static str,
    label: &'static str,
    root: PathBuf,
}

fn chromium_dirs() -> Vec<BrowserDir> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(base) = dirs::data_dir() {
        for (key, label, path) in [
            ("chrome", "Chrome", "Google/Chrome"),
            ("edge", "Edge", "Microsoft Edge"),
            ("brave", "Brave", "BraveSoftware/Brave-Browser"),
            ("vivaldi", "Vivaldi", "Vivaldi"),
            ("chromium", "Chromium", "Chromium"),
            ("arc", "Arc", "Arc/User Data"),
            ("opera", "Opera", "com.operasoftware.Opera"),
        ] {
            dirs.push(BrowserDir {
                key,
                label,
                root: base.join(path),
            });
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(base) = dirs::data_local_dir() {
        for (key, label, path) in [
            ("chrome", "Chrome", "Google/Chrome/User Data"),
            ("edge", "Edge", "Microsoft/Edge/User Data"),
            ("brave", "Brave", "BraveSoftware/Brave-Browser/User Data"),
            ("vivaldi", "Vivaldi", "Vivaldi/User Data"),
            ("chromium", "Chromium", "Chromium/User Data"),
        ] {
            dirs.push(BrowserDir {
                key,
                label,
                root: base.join(path),
            });
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(base) = dirs::data_dir() {
        dirs.push(BrowserDir {
            key: "opera",
            label: "Opera",
            root: base.join("Opera Software/Opera Stable"),
        });
    }
    #[cfg(target_os = "linux")]
    if let Some(base) = dirs::config_dir() {
        for (key, label, path) in [
            ("chrome", "Chrome", "google-chrome"),
            ("edge", "Edge", "microsoft-edge"),
            ("brave", "Brave", "BraveSoftware/Brave-Browser"),
            ("vivaldi", "Vivaldi", "vivaldi"),
            ("chromium", "Chromium", "chromium"),
        ] {
            dirs.push(BrowserDir {
                key,
                label,
                root: base.join(path),
            });
        }
    }
    dirs
}

/// Detect every readable Chromium profile and Safari. Returning no sources is
/// normal on a machine without browsers, so callers show a friendly notice.
pub fn scan_browsers() -> Vec<DetectedSource> {
    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for browser in chromium_dirs() {
        if !browser.root.is_dir() {
            continue;
        }
        // Opera keeps `Bookmarks` at the profile root instead of `Default/`.
        if browser.root.join("Bookmarks").is_file()
            && let Some(source) = scan_chromium_profile(&browser, &browser.root, "Default")
        {
            let key = (source.source.browser.clone(), source.source.profile.clone());
            if seen.insert(key) {
                sources.push(source);
            }
        }
        let Ok(entries) = fs::read_dir(&browser.root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !(name == "Default" || name.starts_with("Profile ") || name == "Guest Profile") {
                continue;
            }
            if let Some(source) = scan_chromium_profile(&browser, &path, name) {
                let key = (source.source.browser.clone(), source.source.profile.clone());
                if seen.insert(key) {
                    sources.push(source);
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(source) = scan_safari() {
        let key = (source.source.browser.clone(), source.source.profile.clone());
        if seen.insert(key) {
            sources.push(source);
        }
    }
    sources
}

fn scan_chromium_profile(
    browser: &BrowserDir,
    profile_dir: &Path,
    profile: &str,
) -> Option<DetectedSource> {
    let path = profile_dir.join("Bookmarks");
    let text = fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let source = ImportSource {
        browser: browser.key.to_string(),
        label: browser.label.to_string(),
        profile: profile.to_string(),
    };
    let roots = value.get("roots")?.as_object()?;
    let mut nodes = Vec::new();
    if let Some(bar) = roots.get("bookmark_bar")
        && let Some(children) = bar.get("children").and_then(Value::as_array)
    {
        nodes.extend(convert_chrome_children(children, &source));
    }
    if let Some(other) = roots.get("other")
        && let Some(children) = other.get("children").and_then(Value::as_array)
    {
        let converted = convert_chrome_children(children, &source);
        if !converted.is_empty() {
            nodes.push(
                BookmarkNode::folder(tr!("其他书签", "Other bookmarks"))
                    .imported(&source, "other-root")
                    .with_children(converted),
            );
        }
    }
    if count_urls(&nodes) == 0 {
        return None;
    }
    Some(DetectedSource { source, nodes })
}

trait WithChildren {
    fn with_children(self, children: Vec<BookmarkNode>) -> Self;
}

impl WithChildren for BookmarkNode {
    fn with_children(mut self, children: Vec<BookmarkNode>) -> Self {
        self.children = children;
        self
    }
}

fn convert_chrome_children(values: &[Value], source: &ImportSource) -> Vec<BookmarkNode> {
    values
        .iter()
        .filter_map(|value| convert_chrome_node(value, source))
        .collect()
}

fn convert_chrome_node(value: &Value, source: &ImportSource) -> Option<BookmarkNode> {
    let kind = value.get("type").and_then(Value::as_str)?;
    let title = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let guid = value
        .get("guid")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    match kind {
        "url" => {
            let url = value.get("url").and_then(Value::as_str)?;
            if !crate::ui::web_page::is_web_url(url) {
                return None;
            }
            let node = BookmarkNode::bookmark(url, if title.is_empty() { url } else { title });
            Some(node.imported(source, guid.unwrap_or_else(|| format!("url:{url}"))))
        }
        "folder" => {
            let children = value
                .get("children")
                .and_then(Value::as_array)
                .map(|values| convert_chrome_children(values, source))
                .unwrap_or_default();
            let node = BookmarkNode::folder(if title.is_empty() {
                tr!("未命名文件夹", "Untitled folder")
            } else {
                title
            });
            let guid = guid.unwrap_or_else(|| format!("folder:{title}"));
            Some(node.imported(source, guid).with_children(children))
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn scan_safari() -> Option<DetectedSource> {
    let path = dirs::home_dir()?.join("Library/Safari/Bookmarks.plist");
    if !path.is_file() {
        return None;
    }
    let output = std::process::Command::new("plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(&path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: Value = serde_json::from_slice(&output.stdout).ok()?;
    let source = ImportSource {
        browser: "safari".to_string(),
        label: "Safari".to_string(),
        profile: "Default".to_string(),
    };
    let children = value.get("Children").and_then(Value::as_array)?;
    let bar = children
        .iter()
        .find(|node| {
            node.get("Title")
                .and_then(Value::as_str)
                .is_some_and(|title| {
                    matches!(
                        title,
                        "BookmarksBar" | "Bookmarks Bar" | "书签栏" | "个人收藏"
                    )
                })
        })
        .or_else(|| {
            children.iter().find(|node| {
                !node
                    .get("Title")
                    .and_then(Value::as_str)
                    .is_some_and(|title| matches!(title, "History" | "ReadingList"))
            })
        })?;
    let nodes = convert_safari_children(bar.get("Children").and_then(Value::as_array)?, &source);
    if count_urls(&nodes) == 0 {
        return None;
    }
    Some(DetectedSource { source, nodes })
}

#[cfg(target_os = "macos")]
fn convert_safari_children(values: &[Value], source: &ImportSource) -> Vec<BookmarkNode> {
    values
        .iter()
        .filter_map(|value| convert_safari_node(value, source))
        .collect()
}

#[cfg(target_os = "macos")]
fn convert_safari_node(value: &Value, source: &ImportSource) -> Option<BookmarkNode> {
    let title = value
        .get("Title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let guid = value
        .get("WebBookmarkUUID")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    if let Some(url) = value.get("URLString").and_then(Value::as_str) {
        if !crate::ui::web_page::is_web_url(url) {
            return None;
        }
        let node = BookmarkNode::bookmark(url, if title.is_empty() { url } else { title });
        return Some(node.imported(source, guid.unwrap_or_else(|| format!("url:{url}"))));
    }
    let children = value.get("Children").and_then(Value::as_array);
    children.map(|children| {
        let node = BookmarkNode::folder(if title.is_empty() {
            tr!("未命名文件夹", "Untitled folder")
        } else {
            title
        });
        node.imported(
            source,
            guid.unwrap_or_else(|| format!("safari-folder:{title}")),
        )
        .with_children(convert_safari_children(children, source))
    })
}

// ---------------------------------------------------------------------------
// Netscape bookmark HTML

fn re_html_tokens() -> (
    &'static Regex,
    &'static Regex,
    &'static Regex,
    &'static Regex,
) {
    static CELL: OnceLock<(Regex, Regex, Regex, Regex)> = OnceLock::new();
    let value = CELL.get_or_init(|| {
        (
            Regex::new(r"(?is)<\s*h3\b[^>]*>(.*?)</\s*h3\s*>").unwrap(),
            Regex::new(r#"(?is)<\s*a\b([^>]*)>(.*?)</\s*a\s*>"#).unwrap(),
            Regex::new(r"(?is)<\s*(/\s*)?dl\b[^>]*>").unwrap(),
            Regex::new(r#"(?is)href\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap(),
        )
    });
    (&value.0, &value.1, &value.2, &value.3)
}

fn parse_bookmark_html(html: &str) -> Vec<BookmarkNode> {
    let (h3, a, dl, href) = re_html_tokens();
    let mut root: Vec<BookmarkNode> = Vec::new();
    let mut stack: Vec<Vec<BookmarkNode>> = Vec::new();
    let mut pending_folder: Option<BookmarkNode> = None;
    let mut offset = 0;
    while offset < html.len() {
        let remaining = &html[offset..];
        let h3_match = h3.captures(remaining);
        let a_match = a.captures(remaining);
        let dl_match = dl.captures(remaining);
        let h3_start = h3_match
            .as_ref()
            .and_then(|captures| captures.get(0))
            .map(|matched| matched.start())
            .unwrap_or(usize::MAX);
        let a_start = a_match
            .as_ref()
            .and_then(|captures| captures.get(0))
            .map(|matched| matched.start())
            .unwrap_or(usize::MAX);
        let dl_start = dl_match
            .as_ref()
            .and_then(|captures| captures.get(0))
            .map(|matched| matched.start())
            .unwrap_or(usize::MAX);
        let (kind, end) = if h3_start <= a_start && h3_start <= dl_start {
            (
                0,
                h3_match
                    .as_ref()
                    .and_then(|captures| captures.get(0))
                    .map(|matched| matched.end()),
            )
        } else if a_start <= dl_start {
            (
                1,
                a_match
                    .as_ref()
                    .and_then(|captures| captures.get(0))
                    .map(|matched| matched.end()),
            )
        } else {
            (
                2,
                dl_match
                    .as_ref()
                    .and_then(|captures| captures.get(0))
                    .map(|matched| matched.end()),
            )
        };
        let Some(end) = end else {
            break;
        };
        offset += end;
        match kind {
            0 => {
                let title = strip_tags(
                    h3_match
                        .as_ref()
                        .and_then(|captures| captures.get(1))
                        .map(|value| value.as_str())
                        .unwrap_or_default(),
                );
                if let Some(folder) = pending_folder.take() {
                    current(&mut root, &mut stack).push(folder);
                }
                pending_folder = Some(BookmarkNode::folder(if title.trim().is_empty() {
                    tr!("未命名文件夹", "Untitled folder")
                } else {
                    title.trim()
                }));
            }
            1 => {
                let attrs = a_match
                    .as_ref()
                    .and_then(|captures| captures.get(1))
                    .map(|value| value.as_str())
                    .unwrap_or_default();
                let Some(url) = href.captures(attrs).and_then(|captures| {
                    captures
                        .get(1)
                        .or_else(|| captures.get(2))
                        .or_else(|| captures.get(3))
                        .map(|value| value.as_str().to_string())
                }) else {
                    continue;
                };
                let url = unescape_html(&url);
                if !crate::ui::web_page::is_web_url(&url) {
                    continue;
                }
                let title = strip_tags(
                    a_match
                        .as_ref()
                        .and_then(|captures| captures.get(2))
                        .map(|value| value.as_str())
                        .unwrap_or_default(),
                );
                if let Some(folder) = pending_folder.take() {
                    current(&mut root, &mut stack).push(folder);
                }
                current(&mut root, &mut stack).push(BookmarkNode::bookmark(
                    &url,
                    if title.trim().is_empty() {
                        &url
                    } else {
                        title.trim()
                    },
                ));
            }
            _ => {
                let closing = dl_match
                    .as_ref()
                    .and_then(|captures| captures.get(1))
                    .is_some_and(|value| !value.as_str().trim().is_empty());
                if closing {
                    if let Some(children) = stack.pop() {
                        if let Some(parent) = stack.last_mut() {
                            if let Some(folder) = parent.last_mut()
                                && folder.is_folder()
                            {
                                folder.children = children;
                            }
                        } else {
                            root.extend(children);
                        }
                    }
                } else {
                    if let Some(folder) = pending_folder.take() {
                        current(&mut root, &mut stack).push(folder);
                    }
                    stack.push(Vec::new());
                }
            }
        }
    }
    if let Some(folder) = pending_folder.take() {
        current(&mut root, &mut stack).push(folder);
    }
    while let Some(mut children) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            if let Some(folder) = parent.last_mut() {
                folder.children.append(&mut children);
            } else {
                parent.append(&mut children);
            }
        } else if let Some(folder) = root.last_mut() {
            folder.children.append(&mut children);
        } else {
            root.append(&mut children);
        }
    }
    root
}

fn current<'a>(
    root: &'a mut Vec<BookmarkNode>,
    stack: &'a mut [Vec<BookmarkNode>],
) -> &'a mut Vec<BookmarkNode> {
    if let Some(last) = stack.last_mut() {
        last
    } else {
        root
    }
}

fn strip_tags(value: &str) -> String {
    static CELL: OnceLock<Regex> = OnceLock::new();
    let regex = CELL.get_or_init(|| Regex::new(r"(?is)<[^>]*>").unwrap());
    unescape_html(&regex.replace_all(value, ""))
        .trim()
        .to_string()
}

fn unescape_html(value: &str) -> String {
    let mut output = value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    static CELL: OnceLock<Regex> = OnceLock::new();
    let regex = CELL.get_or_init(|| Regex::new(r"&#(\d+);").unwrap());
    output = regex
        .replace_all(&output, |captures: &regex::Captures<'_>| {
            captures
                .get(1)
                .and_then(|value| value.as_str().parse::<u32>().ok())
                .and_then(char::from_u32)
                .map(|ch| ch.to_string())
                .unwrap_or_default()
        })
        .to_string();
    output
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_nodes_html(nodes: &[BookmarkNode], depth: usize, html: &mut String) {
    let indent = "    ".repeat(depth);
    for node in nodes {
        if node.is_folder() {
            html.push_str(&format!(
                "{indent}<DT><H3>{}</H3>\n{indent}<DL><p>\n",
                escape_html(&node.title)
            ));
            write_nodes_html(&node.children, depth + 1, html);
            html.push_str(&format!("{indent}</DL><p>\n"));
        } else if let Some(url) = &node.url {
            html.push_str(&format!(
                "{indent}<DT><A HREF=\"{}\">{}</A>\n",
                escape_html(url),
                escape_html(&node.title)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chrome_source() -> DetectedSource {
        let source = ImportSource {
            browser: "chrome".into(),
            label: "Chrome".into(),
            profile: "Default".into(),
        };
        let value = json!({
            "roots": {
                "bookmark_bar": {"children": [
                    {"type": "url", "name": "Rust", "url": "https://www.rust-lang.org/", "guid": "u1"},
                    {"type": "folder", "name": "Papers", "guid": "f1", "children": [
                        {"type": "url", "name": "arXiv", "url": "https://arxiv.org/", "guid": "u2"}
                    ]}
                ]},
                "other": {"children": [
                    {"type": "url", "name": "Example", "url": "https://example.com/", "guid": "u3"}
                ]}
            }
        });
        let roots = value["roots"].as_object().unwrap();
        let mut nodes = convert_chrome_children(
            roots["bookmark_bar"]["children"].as_array().unwrap(),
            &source,
        );
        nodes.push(
            BookmarkNode::folder("Other")
                .imported(&source, "other-root")
                .with_children(convert_chrome_children(
                    roots["other"]["children"].as_array().unwrap(),
                    &source,
                )),
        );
        DetectedSource { source, nodes }
    }

    #[test]
    fn imports_and_syncs_chromium_bookmarks_without_duplicates() {
        let mut store = BookmarkStore::default();
        let mut detected = chrome_source();
        let (added, updated) = store.merge_source(&detected);
        assert_eq!((added, updated), (5, 0));
        assert!(store.contains_url("https://arxiv.org/"));
        assert!(
            store
                .sources
                .iter()
                .any(|source| source.browser == "chrome")
        );

        detected.nodes[0].title = "Rust Language".into();
        let (added, updated) = store.merge_source(&detected);
        assert_eq!((added, updated), (0, 5));
        assert_eq!(store.url_count(), 3);
        let rust = store.find_by_url("https://www.rust-lang.org/").unwrap();
        assert_eq!(rust.title, "Rust Language");
    }

    #[test]
    fn manual_folders_and_moves_are_root_confined() {
        let mut store = BookmarkStore::default();
        let a = store.add_folder("A", None).unwrap();
        let b = store.add_folder("B", Some(&a)).unwrap();
        let bookmark = store
            .add_bookmark("https://example.com/", "Example", Some(&a))
            .unwrap();
        assert!(!store.move_node(&a, Some(&b), usize::MAX));
        assert!(store.move_node(&bookmark, Some(&b), usize::MAX));
        assert_eq!(store.node(&b).unwrap().children.len(), 1);
        assert!(store.folder_path(&b).contains('A'));
        assert_eq!(store.folder_options().len(), 3);
    }

    #[test]
    fn html_export_import_round_trips_nested_folders() {
        let mut store = BookmarkStore::default();
        let folder = store.add_folder("Papers & notes", None).unwrap();
        store.add_bookmark("https://arxiv.org/", "arXiv", Some(&folder));
        store.add_bookmark("https://example.com/?a=1&b=2", "Example", None);
        let html = store.export_html();
        assert!(html.contains("Papers &amp; notes"));
        let mut restored = BookmarkStore::default();
        assert_eq!(restored.import_html(&html, "Imported"), 2);
        assert!(restored.contains_url("https://arxiv.org/"));
        assert!(restored.contains_url("https://example.com/?a=1&b=2"));
    }

    #[test]
    fn sync_merges_only_previously_imported_browsers() {
        let mut store = BookmarkStore::default();
        let first = chrome_source();
        let report = store
            .merge_detected(std::slice::from_ref(&first), false)
            .unwrap();
        assert_eq!(report.added, 5);

        let mut changed = first;
        changed.nodes.push(BookmarkNode::bookmark(
            "https://doc.rust-lang.org/",
            "Rust docs",
        ));
        let report = store.merge_detected(&[changed], true).unwrap();
        assert_eq!(report.added, 1);
        assert_eq!(report.updated, 5);
        assert!(store.contains_url("https://doc.rust-lang.org/"));

        let mut empty = BookmarkStore::default();
        assert!(empty.merge_detected(&[], true).is_err());
    }

    #[test]
    fn missing_fields_default_to_an_empty_store() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("bookmarks.json");
        std::fs::write(&path, "{\"version\":1}").unwrap();
        let store = BookmarkStore::load_from(&path).unwrap();
        assert!(store.is_empty());
    }
}
