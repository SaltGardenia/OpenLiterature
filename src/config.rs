//! Persisted application settings.
//!
//! A library is a portable workspace: its configuration, agent history,
//! templates and entries all live inside the folder the user selected. The
//! only files kept outside that folder are a tiny locator in the platform's
//! application-config directory and a machine-local provider secret store, so
//! the next launch knows which workspace to reopen and API keys never sync.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const CONFIG_DIR: &str = "OpenLiterature";
const CONFIG_FILE: &str = "config.json";
const WORKSPACE_CONFIG_DIR: &str = "config";
const WORKSPACE_CONFIG_FILE: &str = "config.json";
const CONVERSATIONS_FILE: &str = "agent_conversations.json";
const SECRETS_FILE: &str = "agent_secrets.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColumnPref {
    pub key: String,
    pub visible: bool,
    pub width: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Interface language code, for example `zh-CN`, `en`, `ja` or `de`.
    /// Older configs fall back to Simplified Chinese.
    pub language: String,
    /// Color theme id from `theme::THEMES`, for example `light`, `one-dark` or
    /// `gruvbox-dark`. Older configs fall back to the default light theme.
    pub theme: String,
    /// Interface and reading font family. `IBM Plex Sans` is bundled.
    pub font_family: String,
    /// Application UI base size. Mirrors ZCode's 14px default and 12–20px
    /// range; secondary text and captions derive from it.
    pub ui_font_size: f32,
    /// Reading text size in points/pixels.
    pub font_size: f32,
    /// Reading line-height multiplier.
    pub line_height: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            language: "zh-CN".to_string(),
            theme: "light".to_string(),
            font_family: crate::theme::SANS.to_string(),
            ui_font_size: crate::theme::UI_FONT_DEFAULT,
            font_size: 15.0,
            line_height: 1.7,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub enabled: bool,
    /// `git`, `webdav` or `s3`. Empty legacy configs mean Git.
    pub backend: String,
    /// HTTPS clone URL. Never contains a token.
    pub repository: String,
    /// Automatic sync interval while the app is open.
    pub interval_minutes: u32,
    /// WebDAV collection URL, for example `https://dav.example.com/library/`.
    pub webdav_url: String,
    pub webdav_username: String,
    /// S3-compatible endpoint, for example `https://s3.us-east-1.amazonaws.com`.
    pub s3_endpoint: String,
    pub s3_region: String,
    pub s3_bucket: String,
    /// Optional key prefix inside the bucket, shared by several libraries.
    pub s3_prefix: String,
    pub s3_access_key: String,
    /// Path-style requests (`endpoint/bucket/key`) for R2 / MinIO / most
    /// gateways. Disable for virtual-hosted bucket domains.
    pub s3_path_style: bool,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            backend: "git".into(),
            repository: String::new(),
            interval_minutes: 15,
            webdav_url: String::new(),
            webdav_username: String::new(),
            s3_endpoint: String::new(),
            s3_region: "us-east-1".into(),
            s3_bucket: String::new(),
            s3_prefix: String::new(),
            s3_access_key: String::new(),
            s3_path_style: true,
        }
    }
}

/// Keyboard shortcut overrides keyed by a stable action id. Values are
/// portable keystrokes such as `secondary-shift-p`, so the same setting maps
/// to Command on macOS and Control on Windows/Linux.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
}

impl ShortcutConfig {
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}

/// Better BibTeX-style export preferences. These live in the workspace config
/// so every library keeps its own citation-key formula and auto-export target.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BibtexConfig {
    pub formula: String,
    pub lowercase_keys: bool,
    pub biblatex: bool,
    pub escape_latex: bool,
    pub include_abstract: bool,
    pub include_notes: bool,
    pub include_files: bool,
    pub include_tags: bool,
    /// File name inside `<library>/exports`.
    pub filename: String,
    /// Rewrite the export whenever the library changes.
    pub auto_update: bool,
    /// Scope of the auto-export, e.g. `all` or `collection:12`.
    pub auto_scope: String,
}

impl Default for BibtexConfig {
    fn default() -> Self {
        Self {
            formula: "auth.lower + shorttitle(3, 3) + year".into(),
            lowercase_keys: true,
            biblatex: false,
            escape_latex: true,
            include_abstract: false,
            include_notes: false,
            include_files: false,
            include_tags: true,
            filename: "library.bib".into(),
            auto_update: false,
            auto_scope: "all".into(),
        }
    }
}

/// PDF selection translation preferences. The service is deliberately empty by
/// default: the page lists every configured agent model but never borrows the
/// agent's active route until the user explicitly picks one.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateConfig {
    /// Empty, `agent` or `google`.
    pub service: String,
    /// Explicit agent provider/model. Both stay empty until the user chooses.
    pub provider_id: String,
    pub model: String,
    /// BCP-47-ish target code such as `zh-CN`.
    pub target_lang: String,
    /// Translate as soon as a selection is released.
    pub auto_translate: bool,
    /// Show the selected source text above the translation.
    pub show_original: bool,
    /// Extra instruction for the agent prompt.
    pub custom_prompt: String,
}

impl Default for TranslateConfig {
    fn default() -> Self {
        Self {
            service: String::new(),
            provider_id: String::new(),
            model: String::new(),
            target_lang: "zh-CN".into(),
            auto_translate: false,
            show_original: true,
            custom_prompt: String::new(),
        }
    }
}

/// Whole-document PDF translation preferences. The service is independent from
/// selection translation and is also empty until the user explicitly chooses a
/// provider/model or the free Google endpoint.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FullTranslateConfig {
    /// Empty, `agent` or `google`.
    pub service: String,
    pub provider_id: String,
    pub model: String,
    pub target_lang: String,
    /// `side` (original and translation side by side) or `alternate`
    /// (original page followed by translated page).
    pub layout: String,
    /// `both`, `bilingual` or `mono`.
    pub output: String,
    /// Keep reference pages in the original language.
    pub skip_references: bool,
    /// Open the bilingual result after a successful run.
    pub auto_open: bool,
    pub custom_prompt: String,
    /// One `source=target` pair per line.
    pub glossary: String,
    /// CocoTranslate account-independent settings. The account session itself
    /// lives in the machine-local secret store.
    pub coco_target_lang: String,
    pub coco_model: String,
    /// `both`, `dual` or `mono`.
    pub coco_output: String,
    pub coco_auto_open: bool,
}

impl Default for FullTranslateConfig {
    fn default() -> Self {
        Self {
            service: String::new(),
            provider_id: String::new(),
            model: String::new(),
            target_lang: "zh-CN".into(),
            layout: "side".into(),
            output: "both".into(),
            skip_references: true,
            auto_open: false,
            custom_prompt: String::new(),
            glossary: String::new(),
            coco_target_lang: "zh-CN".into(),
            coco_model: String::new(),
            coco_output: "both".into(),
            coco_auto_open: false,
        }
    }
}

/// One local paper folder connected to an Overleaf project through Overleaf's
/// Git integration. The token is deliberately absent; it lives in the
/// machine-local secret store.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OverleafBinding {
    pub project_id: String,
    pub project_url: String,
    pub git_url: String,
    /// Branch used by the Overleaf Git bridge, normally `main` or `master`.
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync: Option<u64>,
}

/// Workspace-relative Overleaf bindings, keyed by the folder path below
/// `papers/`. Keeping this in the workspace config makes the association
/// portable while credentials stay local.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OverleafConfig {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, OverleafBinding>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Absolute library path used by the pre-workspace layout. New workspace
    /// configs leave this empty; the path is kept in the machine-local locator.
    pub library_root: Option<PathBuf>,
    /// Stable identity for this workspace. Machine-local API keys are stored
    /// under this id outside the synced folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub workspace_id: String,
    pub overview_columns: Vec<ColumnPref>,
    pub agent: crate::agent::config::AgentConfig,
    pub sync: SyncConfig,
    pub overleaf: OverleafConfig,
    pub ui: UiConfig,
    /// Workspace-relative path of the Markdown template copied verbatim into
    /// the note of every newly created item. Empty keeps the built-in
    /// skeleton.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_note_template: String,
    #[serde(default, skip_serializing_if = "ShortcutConfig::is_empty")]
    pub shortcuts: ShortcutConfig,
    pub bibtex: BibtexConfig,
    pub translate: TranslateConfig,
    pub full_translate: FullTranslateConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Locator {
    library_root: PathBuf,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SecretStore {
    version: u32,
    keys: BTreeMap<String, String>,
    #[serde(default)]
    sync_tokens: BTreeMap<String, String>,
}

static ACTIVE_ROOT: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();

fn active_root_slot() -> &'static RwLock<Option<PathBuf>> {
    ACTIVE_ROOT.get_or_init(|| RwLock::new(None))
}

pub fn active_root() -> Option<PathBuf> {
    active_root_slot()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

fn set_active_root(root: &Path) {
    *active_root_slot()
        .write()
        .unwrap_or_else(|error| error.into_inner()) = Some(root.to_path_buf());
}

/// The machine-local locator. This file contains only the last workspace path;
/// all settings and content live inside the workspace itself.
pub fn app_config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENLITERATURE_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    // Tests prepare throwaway workspaces, and doing so here would rewrite the
    // real locator and re-key the provider secrets, orphaning the keys the
    // installed app is using. Keep the suite inside a scratch directory.
    if cfg!(test) {
        return std::env::temp_dir()
            .join("openliterature-test-config")
            .join(std::process::id().to_string());
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(CONFIG_DIR)
}

pub fn locator_path() -> PathBuf {
    app_config_dir().join(CONFIG_FILE)
}

/// Turn a user-entered folder into an absolute path. Relative paths and `~`
/// are resolved against the current process, so the locator always stores a
/// stable location that other launches and sync clients can understand.
pub fn normalize_library_root(path: &Path) -> PathBuf {
    let expanded = if let Ok(rest) = path.strip_prefix("~") {
        dirs::home_dir()
            .map(|home| home.join(rest))
            .unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&expanded))
            .unwrap_or(expanded)
    }
}

/// Machine-local provider secrets. This file lives next to the locator, never
/// inside the synced workspace.
pub fn secrets_path() -> PathBuf {
    locator_path().with_file_name(SECRETS_FILE)
}

fn secrets_path_for(locator: &Path) -> PathBuf {
    locator.with_file_name(SECRETS_FILE)
}

pub fn workspace_config_dir(root: &Path) -> PathBuf {
    root.join(WORKSPACE_CONFIG_DIR)
}

pub fn workspace_config_path(root: &Path) -> PathBuf {
    workspace_config_dir(root).join(WORKSPACE_CONFIG_FILE)
}

pub fn workspace_conversations_path(root: &Path) -> PathBuf {
    workspace_config_dir(root).join(CONVERSATIONS_FILE)
}

/// Scheduled automations and their run history live with the workspace so a
/// synced library carries its plans to another machine.
pub fn workspace_automations_path(root: &Path) -> PathBuf {
    workspace_config_dir(root).join("automations.json")
}

/// `config_path` resolves against the active workspace. Before a workspace has
/// been selected it falls back to the locator path, which is also the legacy
/// pre-workspace config location on existing installations.
pub fn config_path() -> PathBuf {
    active_root()
        .map(|root| workspace_config_path(&root))
        .unwrap_or_else(locator_path)
}

pub fn load() -> Config {
    load_from(&config_path())
}

pub fn load_from(path: &Path) -> Config {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Resolve the workspace to reopen. Returns `None` on a fresh machine so the
/// UI can show its folder chooser.
pub fn locate_library_root() -> Option<PathBuf> {
    let path = locator_path();
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(locator) = serde_json::from_str::<Locator>(&text) {
            return Some(locator.library_root);
        }
        // Pre-workspace builds stored the full settings (and library path) in
        // the same file. Keep those installations launchable while the
        // workspace is migrated.
        if let Ok(config) = serde_json::from_str::<Config>(&text)
            && let Some(root) = config.library_root
        {
            return Some(root);
        }
    }
    None
}

/// Make `root` the active portable workspace. This is idempotent and is also
/// the migration entry point for libraries created by older versions.
pub fn prepare_workspace(root: &Path) -> Result<()> {
    prepare_workspace_at(root, &locator_path(), true)
}

/// Prepare a folder for the first-run screen without remembering it as the
/// selected workspace. Closing the app from onboarding must not make the
/// suggested folder look like a library the user has chosen.
pub fn prepare_draft_workspace(root: &Path) -> Result<()> {
    prepare_workspace_at(root, &locator_path(), false)
}

fn prepare_workspace_at(root: &Path, locator: &Path, persist_locator: bool) -> Result<()> {
    fs::create_dir_all(root).with_context(|| format!("creating workspace {}", root.display()))?;
    // If this machine still has a pre-workspace config for another library,
    // migrate that library first. Selecting a different folder must not strand
    // its settings and transcripts in the machine-local config directory.
    migrate_legacy_owner(locator, root)?;

    let config_dir = workspace_config_dir(root);
    fs::create_dir_all(&config_dir)
        .with_context(|| format!("creating {}", config_dir.display()))?;

    migrate_workspace(root, &config_dir, locator)?;
    set_active_root(root);
    if persist_locator {
        save_locator(locator, root)?;
    }
    Ok(())
}

fn migrate_legacy_owner(locator: &Path, selected: &Path) -> Result<()> {
    let Some(owner) = legacy_owner(locator) else {
        return Ok(());
    };
    let owner = normalize_library_root(&owner);
    if owner == selected || !owner.is_dir() {
        return Ok(());
    }
    let config_dir = workspace_config_dir(&owner);
    fs::create_dir_all(&config_dir)
        .with_context(|| format!("creating {}", config_dir.display()))?;
    migrate_workspace(&owner, &config_dir, locator)
}

fn migrate_workspace(root: &Path, config_dir: &Path, locator: &Path) -> Result<()> {
    let destination = config_dir.join(WORKSPACE_CONFIG_FILE);

    if !destination.is_file() {
        let legacy_in_root = root.join(CONFIG_FILE);
        let legacy = load_legacy(locator, root, &legacy_in_root);
        let mut config = legacy.unwrap_or_default();
        // The path now lives in the locator, not in the synced workspace.
        config.library_root = None;
        save_to(&destination, &config)?;
    } else {
        // Older portable attempts may have stored an absolute path here. It is
        // machine-specific and must not create sync conflicts.
        let mut config = load_from(&destination);
        if config.library_root.is_some() {
            config.library_root = None;
            save_to(&destination, &config)?;
        }
    }

    if let Err(error) = strip_workspace_secrets(&destination, &secrets_path_for(locator)) {
        eprintln!("could not move provider API keys to local secrets: {error:#}");
    }

    // State in the machine-local config directory belongs to the workspace
    // named by the legacy locator. Never move it into a different library.
    let owns_legacy_state = legacy_owner(locator).as_deref() == Some(root);
    migrate_conversations(root, config_dir, locator, owns_legacy_state)?;
    migrate_skills(root, config_dir, locator, owns_legacy_state)?;
    Ok(())
}

fn legacy_config_at(path: &Path) -> Option<Config> {
    let text = fs::read_to_string(path).ok()?;
    // A locator also has a `library_root`, and `Config` is default-tolerant, so
    // a plain locator would otherwise deserialize as an empty legacy config.
    if serde_json::from_str::<Locator>(&text).is_ok() {
        return None;
    }
    serde_json::from_str(&text).ok()
}

fn legacy_owner(locator: &Path) -> Option<PathBuf> {
    legacy_config_at(locator)?
        .library_root
        .map(|root| normalize_library_root(&root))
}

fn load_legacy(locator: &Path, root: &Path, legacy_in_root: &Path) -> Option<Config> {
    let same_workspace = |config: &Config| match &config.library_root {
        Some(configured) => normalize_library_root(configured).as_path() == root,
        None => true,
    };

    if let Some(config) = legacy_config_at(locator)
        && same_workspace(&config)
    {
        return Some(config);
    }
    if let Some(config) = legacy_config_at(legacy_in_root)
        && same_workspace(&config)
    {
        return Some(config);
    }
    None
}

fn migrate_conversations(
    root: &Path,
    config_dir: &Path,
    locator: &Path,
    owns_legacy_state: bool,
) -> Result<()> {
    let destination = config_dir.join(CONVERSATIONS_FILE);
    if destination.exists() {
        return Ok(());
    }
    let mut sources = Vec::new();
    if owns_legacy_state && let Some(parent) = locator.parent() {
        sources.push(parent.join(CONVERSATIONS_FILE));
    }
    // Transcripts already stored in the library folder always belong to it.
    sources.push(root.join(CONVERSATIONS_FILE));
    for source in sources {
        if source.is_file() && move_file(&source, &destination).is_ok() {
            break;
        }
    }
    Ok(())
}

fn migrate_skills(
    root: &Path,
    config_dir: &Path,
    locator: &Path,
    owns_legacy_state: bool,
) -> Result<()> {
    let destination = config_dir.join("skills");
    if destination.is_dir() {
        return Ok(());
    }
    let mut sources = Vec::new();
    if owns_legacy_state && let Some(parent) = locator.parent() {
        sources.push(parent.join("skills"));
    }
    // Skills stored in the library folder always belong to it.
    sources.push(root.join("skills"));
    for source in sources {
        if source.is_dir() && move_dir(&source, &destination).is_ok() {
            break;
        }
    }
    Ok(())
}

fn move_file(source: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        return Ok(());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)
        .with_context(|| format!("copying {} to {}", source.display(), destination.display()))?;
    let _ = fs::remove_file(source);
    Ok(())
}

fn move_dir(source: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        return Ok(());
    }
    copy_dir(source, destination)?;
    let _ = fs::remove_dir_all(source);
    Ok(())
}

fn copy_dir(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)
        .with_context(|| format!("reading {}", source.display()))?
        .flatten()
    {
        let path = entry.path();
        let target = destination.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target)?;
        } else {
            fs::copy(&path, &target)
                .with_context(|| format!("copying {} to {}", path.display(), target.display()))?;
        }
    }
    Ok(())
}

fn save_locator(path: &Path, root: &Path) -> Result<()> {
    let locator = Locator {
        library_root: root.to_path_buf(),
    };
    write_json_atomic(path, &locator)
}

fn provider_secret_id(provider: &crate::agent::config::ProviderConfig) -> String {
    provider.id.trim().to_string()
}

fn secret_key(workspace_id: &str, provider_id: &str) -> String {
    format!("{workspace_id}/{provider_id}")
}

fn generate_workspace_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!(
        "ws-{nanos:x}-{:x}-{:x}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn generate_provider_id() -> String {
    format!("provider-{}", generate_workspace_id())
}

fn ensure_workspace_id(config: &mut Config) -> String {
    if config.workspace_id.is_empty() {
        config.workspace_id = generate_workspace_id();
    }
    config.workspace_id.clone()
}

fn load_secret_store(path: &Path) -> Result<SecretStore> {
    if !path.is_file() {
        return Ok(SecretStore {
            version: 1,
            keys: BTreeMap::new(),
            sync_tokens: BTreeMap::new(),
        });
    }
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn save_secret_store(path: &Path, store: &SecretStore) -> Result<()> {
    write_json_atomic(path, store)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn store_agent_keys(
    path: &Path,
    workspace_id: &str,
    agent: &crate::agent::config::AgentConfig,
) -> Result<()> {
    let mut store = load_secret_store(path)?;
    let before = store.keys.clone();
    let prefix = format!("{workspace_id}/");
    let ids: HashSet<String> = agent
        .providers
        .iter()
        .map(provider_secret_id)
        .filter(|id| !id.is_empty())
        .collect();
    store.keys.retain(|key, _| {
        !key.starts_with(&prefix)
            || key
                .strip_prefix(&prefix)
                .is_some_and(|provider| ids.contains(provider))
    });
    for provider in &agent.providers {
        let id = provider_secret_id(provider);
        if id.is_empty() {
            continue;
        }
        let key = secret_key(workspace_id, &id);
        if provider.api_key.trim().is_empty() {
            store.keys.remove(&key);
        } else {
            store.keys.insert(key, provider.api_key.trim().to_string());
        }
    }
    if store.keys != before {
        if store.version == 0 {
            store.version = 1;
        }
        save_secret_store(path, &store)?;
    }
    Ok(())
}

fn hydrate_agent_keys_from(
    path: &Path,
    workspace_id: &str,
    agent: &mut crate::agent::config::AgentConfig,
) -> Result<()> {
    if workspace_id.is_empty() {
        return Ok(());
    }
    let store = load_secret_store(path)?;
    if store.keys.is_empty() {
        return Ok(());
    }
    let prefix = format!("{workspace_id}/");
    for provider in &mut agent.providers {
        if !provider.api_key.trim().is_empty() {
            continue;
        }
        let id = provider_secret_id(provider);
        if id.is_empty() {
            continue;
        }
        if let Some(key) = store.keys.get(&secret_key(workspace_id, &id)) {
            provider.api_key = key.clone();
        }
    }
    Ok(())
}

/// Fill in provider API keys from the machine-local secret store. The synced
/// workspace config only keeps provider ids and endpoints.
pub fn hydrate_agent_keys(workspace_id: &str, agent: &mut crate::agent::config::AgentConfig) {
    if let Err(error) = hydrate_agent_keys_from(&secrets_path(), workspace_id, agent) {
        eprintln!("could not load local provider API keys: {error:#}");
    }
}

fn strip_workspace_secrets(config_path: &Path, secret_path: &Path) -> Result<()> {
    let mut config = load_from(config_path);
    let mut changed = false;
    if config.workspace_id.is_empty() {
        config.workspace_id = generate_workspace_id();
        changed = true;
    }
    let has_keys = config
        .agent
        .providers
        .iter()
        .any(|provider| !provider.api_key.is_empty());
    if has_keys {
        let mut store = load_secret_store(secret_path)?;
        let mut store_changed = false;
        for provider in &mut config.agent.providers {
            if provider.api_key.is_empty() {
                continue;
            }
            if provider.api_key.trim().is_empty() {
                provider.api_key.clear();
                changed = true;
                continue;
            }
            if provider.id.trim().is_empty() {
                provider.id = generate_provider_id();
                changed = true;
            }
            let id = provider_secret_id(provider);
            if id.is_empty() {
                continue;
            }
            store.keys.insert(
                secret_key(&config.workspace_id, &id),
                provider.api_key.trim().to_string(),
            );
            provider.api_key.clear();
            store_changed = true;
            changed = true;
        }
        if store_changed {
            if store.version == 0 {
                store.version = 1;
            }
            save_secret_store(secret_path, &store)?;
        }
    }
    if changed {
        save_to(config_path, &config)?;
    }
    Ok(())
}

pub fn save_sync(sync: &SyncConfig) -> Result<()> {
    let mut config = load();
    config.sync = sync.clone();
    save(&config)
}

fn set_sync_token_at(path: &Path, identity: &str, secret: &str) -> Result<()> {
    let identity = identity.trim();
    if identity.is_empty() {
        return Err(anyhow::anyhow!("选择同步目标后才能保存凭据"));
    }
    let secret = secret.trim();
    if secret.is_empty() {
        return Err(anyhow::anyhow!("同步凭据不能为空"));
    }
    let mut store = load_secret_store(path)?;
    store
        .sync_tokens
        .insert(identity.to_string(), secret.to_string());
    if store.version == 0 {
        store.version = 1;
    }
    save_secret_store(path, &store)
}

fn get_sync_token_at(path: &Path, identity: &str) -> Result<Option<String>> {
    let identity = identity.trim();
    if identity.is_empty() {
        return Ok(None);
    }
    let store = load_secret_store(path)?;
    Ok(store.sync_tokens.get(identity).cloned())
}

fn clear_sync_token_at(path: &Path, identity: &str) -> Result<()> {
    let mut store = load_secret_store(path)?;
    store.sync_tokens.remove(identity.trim());
    save_secret_store(path, &store)
}

/// Machine-local secret for a sync target. Git uses its repository URL as the
/// key; WebDAV and S3 use a backend-specific identity. Secrets never enter the
/// workspace config or the synced library.
pub fn save_sync_secret(identity: &str, secret: &str) -> Result<()> {
    set_sync_token_at(&secrets_path(), identity, secret)
}

pub fn sync_secret(identity: &str) -> Result<Option<String>> {
    get_sync_token_at(&secrets_path(), identity)
}

pub fn has_sync_secret(identity: &str) -> bool {
    sync_secret(identity).ok().flatten().is_some()
}

pub fn clear_sync_secret(identity: &str) -> Result<()> {
    clear_sync_token_at(&secrets_path(), identity)
}

const COCO_SESSION_KEY: &str = "coco/session";

/// CocoTranslate access/refresh tokens. Like provider keys, they stay in the
/// machine-local secret file and never enter the workspace.
pub fn save_coco_session(session: &str) -> Result<()> {
    let path = secrets_path();
    let mut store = load_secret_store(&path)?;
    store
        .keys
        .insert(COCO_SESSION_KEY.to_string(), session.to_string());
    save_secret_store(&path, &store)
}

pub fn coco_session() -> Result<Option<String>> {
    let store = load_secret_store(&secrets_path())?;
    Ok(store.keys.get(COCO_SESSION_KEY).cloned())
}

pub fn clear_coco_session() -> Result<()> {
    let path = secrets_path();
    let mut store = load_secret_store(&path)?;
    store.keys.remove(COCO_SESSION_KEY);
    save_secret_store(&path, &store)
}

pub fn save_library_root(root: &Path) -> Result<()> {
    prepare_workspace(root)
}

pub fn save_overview_columns(columns: Vec<ColumnPref>) -> Result<()> {
    let mut config = load();
    config.overview_columns = columns;
    save(&config)
}

pub fn save_agent(agent: &crate::agent::config::AgentConfig) -> Result<()> {
    let mut config = load();
    let workspace_id = ensure_workspace_id(&mut config);
    let mut stored = agent.clone();
    for provider in &mut stored.providers {
        if provider.id.trim().is_empty() {
            provider.id = generate_provider_id();
        }
    }
    store_agent_keys(&secrets_path(), &workspace_id, &stored)?;
    for provider in &mut stored.providers {
        provider.api_key.clear();
    }
    config.agent = stored;
    save(&config)
}

pub fn save_ui(ui: &UiConfig) -> Result<()> {
    let mut config = load();
    config.ui = ui.clone();
    save(&config)
}

/// Load the config that belongs to an explicit workspace folder. Used for
/// workspace-scoped choices that must not depend on the currently active root.
pub fn load_workspace(root: &Path) -> Config {
    load_from(&workspace_config_path(root))
}

/// Persist the Overleaf project bindings without touching unrelated settings.
pub fn save_overleaf(root: &Path, overleaf: &OverleafConfig) -> Result<()> {
    let path = workspace_config_path(root);
    let mut config = load_from(&path);
    config.overleaf = overleaf.clone();
    write_json_atomic(&path, &config)
}

/// Remember which template new items copy into their notes. `None` clears the
/// choice and restores the built-in skeleton.
pub fn save_default_note_template(root: &Path, template: Option<&str>) -> Result<()> {
    let path = workspace_config_path(root);
    let mut config = load_from(&path);
    config.default_note_template = template.unwrap_or("").trim().to_string();
    write_json_atomic(&path, &config)
}

pub fn save_shortcuts(shortcuts: &ShortcutConfig) -> Result<()> {
    let mut config = load();
    config.shortcuts = shortcuts.clone();
    save(&config)
}

pub fn save_bibtex(bibtex: &BibtexConfig) -> Result<()> {
    let mut config = load();
    config.bibtex = bibtex.clone();
    save(&config)
}

pub fn save_translate(translate: &TranslateConfig) -> Result<()> {
    let mut config = load();
    config.translate = translate.clone();
    save(&config)
}

pub fn save_full_translate(translate: &FullTranslateConfig) -> Result<()> {
    let mut config = load();
    config.full_translate = translate.clone();
    save(&config)
}

fn save(config: &Config) -> Result<()> {
    save_to(&config_path(), config)
}

fn save_to(path: &Path, config: &Config) -> Result<()> {
    write_json_atomic(path, config)
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text).with_context(|| format!("writing {}", temporary.display()))?;
    // `rename` replaces an existing file on every platform we support, so the
    // destination is never absent: emptying the config directory in between
    // would leave a failed write with no settings file at all.
    fs::rename(&temporary, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// The folder suggested on first launch.
pub fn default_library_root() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(CONFIG_DIR)
}

pub fn database_path(root: &Path) -> PathBuf {
    root.join("library.sqlite")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_paths_live_inside_the_selected_folder() {
        let root = PathBuf::from("/tmp/portable-library");
        assert_eq!(
            workspace_config_path(&root),
            root.join("config").join("config.json")
        );
        assert_eq!(
            workspace_conversations_path(&root),
            root.join("config").join("agent_conversations.json")
        );
    }

    #[test]
    fn shortcut_overrides_round_trip_in_the_workspace_config() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("config.json");
        let shortcuts = ShortcutConfig {
            bindings: BTreeMap::from([("focus_search".to_string(), "secondary-j".to_string())]),
        };
        let config = Config {
            shortcuts: shortcuts.clone(),
            ..Default::default()
        };
        save_to(&path, &config).unwrap();
        let loaded = load_from(&path);
        assert_eq!(
            loaded
                .shortcuts
                .bindings
                .get("focus_search")
                .map(String::as_str),
            Some("secondary-j")
        );

        let default_path = sandbox.path().join("default.json");
        save_to(
            &default_path,
            &Config {
                shortcuts: ShortcutConfig::default(),
                ..Default::default()
            },
        )
        .unwrap();
        let stored = fs::read_to_string(&default_path).unwrap();
        assert!(!stored.contains("shortcuts"));
    }

    #[test]
    fn default_note_template_round_trips_in_the_workspace_config() {
        let sandbox = tempfile::tempdir().unwrap();
        save_default_note_template(sandbox.path(), Some("templates/Paper.md")).unwrap();
        assert_eq!(
            load_workspace(sandbox.path()).default_note_template,
            "templates/Paper.md"
        );

        save_default_note_template(sandbox.path(), None).unwrap();
        assert!(
            load_workspace(sandbox.path())
                .default_note_template
                .is_empty()
        );
    }

    #[test]
    fn locator_is_outside_the_workspace_and_tiny() {
        let root = PathBuf::from("/tmp/portable-library");
        let locator = locator_path();
        assert!(!locator.starts_with(&root));
        let value = serde_json::to_value(Locator {
            library_root: root.clone(),
        })
        .unwrap();
        assert_eq!(value.as_object().unwrap().len(), 1);
    }

    #[test]
    fn older_workspace_configs_get_default_coco_settings() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        let full = value["full_translate"].as_object_mut().unwrap();
        for key in [
            "coco_target_lang",
            "coco_model",
            "coco_output",
            "coco_auto_open",
        ] {
            full.remove(key);
        }
        let config: Config = serde_json::from_value(value).unwrap();
        assert_eq!(config.full_translate.coco_target_lang, "zh-CN");
        assert!(config.full_translate.coco_model.is_empty());
        assert_eq!(config.full_translate.coco_output, "both");
        assert!(!config.full_translate.coco_auto_open);
    }

    #[test]
    fn older_workspace_configs_get_default_ui_settings() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value["ui"].as_object_mut().unwrap().remove("ui_font_size");
        value["ui"].as_object_mut().unwrap().remove("theme");
        value["ui"].as_object_mut().unwrap().remove("language");
        let config: Config = serde_json::from_value(value).unwrap();
        assert_eq!(config.ui.ui_font_size, 14.0);
        assert_eq!(config.ui.theme, "light");
        assert_eq!(config.ui.language, "zh-CN");
    }

    fn provider_with_key(id: &str, api_key: &str) -> crate::agent::config::ProviderConfig {
        crate::agent::config::ProviderConfig {
            id: id.to_string(),
            name: "Test".to_string(),
            base_url: "https://example.com/v1".to_string(),
            api_key: api_key.to_string(),
            models: vec!["model".to_string()],
            ..Default::default()
        }
    }

    #[test]
    fn provider_keys_are_stored_outside_the_workspace_config() {
        let sandbox = tempfile::tempdir().unwrap();
        let config_path = sandbox.path().join("config.json");
        let secrets_path = sandbox.path().join(SECRETS_FILE);
        let agent = crate::agent::config::AgentConfig {
            providers: vec![provider_with_key("provider-1", "sk-secret-value")],
            ..Default::default()
        };
        let config = Config {
            workspace_id: "ws-test".to_string(),
            agent: agent.clone(),
            ..Default::default()
        };
        save_to(&config_path, &config).unwrap();

        strip_workspace_secrets(&config_path, &secrets_path).unwrap();

        let stored = fs::read_to_string(&config_path).unwrap();
        assert!(!stored.contains("sk-secret-value"));
        assert!(!stored.contains("api_key"));
        let config = load_from(&config_path);
        assert!(config.agent.providers[0].api_key.is_empty());
        let store = load_secret_store(&secrets_path).unwrap();
        assert_eq!(
            store.keys.get("ws-test/provider-1").map(String::as_str),
            Some("sk-secret-value")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&secrets_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let mut hydrated = config.agent;
        hydrate_agent_keys_from(&secrets_path, "ws-test", &mut hydrated).unwrap();
        assert_eq!(hydrated.providers[0].api_key, "sk-secret-value");
    }

    #[test]
    fn saving_agent_keys_removes_cleared_or_deleted_providers() {
        let sandbox = tempfile::tempdir().unwrap();
        let secrets_path = sandbox.path().join(SECRETS_FILE);
        let workspace_id = "ws-test";
        let mut agent = crate::agent::config::AgentConfig {
            providers: vec![
                provider_with_key("provider-1", "key-1"),
                provider_with_key("provider-2", "key-2"),
            ],
            ..Default::default()
        };
        store_agent_keys(&secrets_path, workspace_id, &agent).unwrap();

        agent.providers[0].api_key.clear();
        agent.providers.remove(1);
        store_agent_keys(&secrets_path, workspace_id, &agent).unwrap();

        let store = load_secret_store(&secrets_path).unwrap();
        assert!(store.keys.is_empty());
    }

    #[test]
    fn api_keys_are_omitted_when_provider_json_is_written() {
        let provider = provider_with_key("provider-1", "");
        let value = serde_json::to_value(&provider).unwrap();
        assert!(value.get("api_key").is_none());
    }

    #[test]
    fn sync_tokens_live_in_the_local_secret_store() {
        let sandbox = tempfile::tempdir().unwrap();
        let config_path = sandbox.path().join("config.json");
        let secrets_path = sandbox.path().join(SECRETS_FILE);
        let repository = "https://github.com/example/library.git";
        let config = Config {
            sync: SyncConfig {
                enabled: true,
                repository: repository.to_string(),
                interval_minutes: 5,
                ..Default::default()
            },
            ..Default::default()
        };
        save_to(&config_path, &config).unwrap();
        set_sync_token_at(&secrets_path, repository, "ghp-local-only").unwrap();

        let stored = fs::read_to_string(&config_path).unwrap();
        assert!(!stored.contains("ghp-local-only"));
        assert!(!stored.contains("sync_tokens"));
        assert_eq!(
            get_sync_token_at(&secrets_path, repository)
                .unwrap()
                .as_deref(),
            Some("ghp-local-only")
        );

        clear_sync_token_at(&secrets_path, repository).unwrap();
        assert!(
            get_sync_token_at(&secrets_path, repository)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sync_tokens_are_keyed_by_repository() {
        let sandbox = tempfile::tempdir().unwrap();
        let secrets_path = sandbox.path().join(SECRETS_FILE);
        let first = "https://github.com/example/first.git";
        let second = "https://github.com/example/second.git";
        set_sync_token_at(&secrets_path, first, "token-first").unwrap();
        set_sync_token_at(&secrets_path, second, "token-second").unwrap();

        assert_eq!(
            get_sync_token_at(&secrets_path, first).unwrap().as_deref(),
            Some("token-first")
        );
        clear_sync_token_at(&secrets_path, first).unwrap();
        assert!(get_sync_token_at(&secrets_path, first).unwrap().is_none());
        assert_eq!(
            get_sync_token_at(&secrets_path, second).unwrap().as_deref(),
            Some("token-second")
        );
    }

    #[test]
    fn migrates_legacy_settings_and_state_into_the_workspace() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let config_dir = workspace_config_dir(&root);
        fs::create_dir_all(&config_dir).unwrap();

        let locator = sandbox.path().join("app").join("config.json");
        fs::create_dir_all(locator.parent().unwrap()).unwrap();
        let legacy = Config {
            library_root: Some(root.clone()),
            ui: UiConfig {
                font_size: 18.0,
                ..UiConfig::default()
            },
            ..Config::default()
        };
        write_json_atomic(&locator, &legacy).unwrap();
        let old_conversations = locator.parent().unwrap().join(CONVERSATIONS_FILE);
        fs::write(&old_conversations, r#"{"conversations":[]}"#).unwrap();
        let old_skills = locator.parent().unwrap().join("skills").join("demo");
        fs::create_dir_all(&old_skills).unwrap();
        fs::write(
            old_skills.join("SKILL.md"),
            "---\nname: demo\ndescription: migrated\n---\nbody",
        )
        .unwrap();

        migrate_workspace(&root, &config_dir, &locator).unwrap();

        let migrated = load_from(&workspace_config_path(&root));
        assert_eq!(migrated.ui.font_size, 18.0);
        assert!(migrated.library_root.is_none());
        assert!(workspace_conversations_path(&root).is_file());
        assert!(
            config_dir
                .join("skills")
                .join("demo")
                .join("SKILL.md")
                .is_file()
        );
        assert!(!old_conversations.exists());
        assert!(!old_skills.exists());
    }

    #[test]
    fn does_not_move_legacy_state_into_a_different_workspace() {
        let sandbox = tempfile::tempdir().unwrap();
        let old_root = sandbox.path().join("old-library");
        let new_root = sandbox.path().join("new-library");
        let new_config_dir = workspace_config_dir(&new_root);
        fs::create_dir_all(&new_config_dir).unwrap();

        let locator = sandbox.path().join("app").join("config.json");
        fs::create_dir_all(locator.parent().unwrap()).unwrap();
        let legacy = Config {
            library_root: Some(old_root.clone()),
            ..Config::default()
        };
        write_json_atomic(&locator, &legacy).unwrap();
        let old_conversations = locator.parent().unwrap().join(CONVERSATIONS_FILE);
        fs::write(&old_conversations, r#"{"conversations":[]}"#).unwrap();

        migrate_workspace(&new_root, &new_config_dir, &locator).unwrap();

        assert!(!workspace_conversations_path(&new_root).exists());
        assert!(old_conversations.exists());
    }

    #[test]
    fn switching_workspaces_migrates_the_previous_owner_first() {
        let sandbox = tempfile::tempdir().unwrap();
        let old_root = sandbox.path().join("old-library");
        let new_root = sandbox.path().join("new-library");
        fs::create_dir_all(&old_root).unwrap();
        fs::create_dir_all(workspace_config_dir(&new_root)).unwrap();

        let locator = sandbox.path().join("app").join("config.json");
        fs::create_dir_all(locator.parent().unwrap()).unwrap();
        let legacy = Config {
            library_root: Some(old_root.clone()),
            ..Config::default()
        };
        write_json_atomic(&locator, &legacy).unwrap();
        let old_conversations = locator.parent().unwrap().join(CONVERSATIONS_FILE);
        fs::write(&old_conversations, r#"{"conversations":[]}"#).unwrap();

        migrate_legacy_owner(&locator, &new_root).unwrap();
        migrate_workspace(&new_root, &workspace_config_dir(&new_root), &locator).unwrap();

        assert!(workspace_config_path(&old_root).is_file());
        assert!(workspace_conversations_path(&old_root).is_file());
        assert!(!workspace_conversations_path(&new_root).exists());
        assert!(!old_conversations.exists());
    }

    #[test]
    fn a_plain_locator_is_not_treated_as_a_legacy_config() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("config.json");
        fs::write(&path, r#"{"library_root":"/tmp/library"}"#).unwrap();
        assert!(legacy_config_at(&path).is_none());
    }

    #[test]
    fn active_workspace_drives_config_paths() {
        let sandbox = tempfile::tempdir().unwrap();
        let first = sandbox.path().join("first");
        let second = sandbox.path().join("second");
        let locator = sandbox.path().join("app").join("config.json");

        prepare_workspace_at(&first, &locator, false).unwrap();
        let mut first_config = load();
        first_config.ui.font_size = 21.0;
        save_to(&workspace_config_path(&first), &first_config).unwrap();

        prepare_workspace_at(&second, &locator, false).unwrap();
        let mut second_config = load();
        second_config.ui.font_size = 12.0;
        save_to(&workspace_config_path(&second), &second_config).unwrap();
        assert_eq!(load().ui.font_size, 12.0);

        prepare_workspace_at(&first, &locator, false).unwrap();
        assert_eq!(load().ui.font_size, 21.0);
    }

    #[test]
    fn repeated_preparation_keeps_settings_and_clears_absolute_roots() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let config_dir = workspace_config_dir(&root);
        fs::create_dir_all(&config_dir).unwrap();
        let locator = sandbox.path().join("app").join("config.json");

        migrate_workspace(&root, &config_dir, &locator).unwrap();
        let mut config = load_from(&workspace_config_path(&root));
        config.ui.font_size = 20.0;
        config.library_root = Some(root.clone());
        save_to(&workspace_config_path(&root), &config).unwrap();

        migrate_workspace(&root, &config_dir, &locator).unwrap();

        let config = load_from(&workspace_config_path(&root));
        assert_eq!(config.ui.font_size, 20.0);
        assert!(config.library_root.is_none());
    }
}
