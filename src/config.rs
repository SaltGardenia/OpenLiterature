//! Persisted application settings.
//!
//! A library is a portable workspace: its configuration, agent history,
//! templates and entries all live inside the folder the user selected. The
//! only file kept outside that folder is a tiny locator in the platform's
//! application-config directory, so the next launch knows which workspace to
//! reopen.

use std::{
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColumnPref {
    pub key: String,
    pub visible: bool,
    pub width: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Interface and reading font family. `IBM Plex Sans` is bundled.
    pub font_family: String,
    /// Reading text size in points/pixels.
    pub font_size: f32,
    /// Reading line-height multiplier.
    pub line_height: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            font_family: crate::theme::SANS.to_string(),
            font_size: 15.0,
            line_height: 1.7,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Absolute library path used by the pre-workspace layout. New workspace
    /// configs leave this empty; the path is kept in the machine-local locator.
    pub library_root: Option<PathBuf>,
    pub overview_columns: Vec<ColumnPref>,
    pub agent: crate::agent::config::AgentConfig,
    pub ui: UiConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Locator {
    library_root: PathBuf,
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
pub fn locator_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(CONFIG_DIR)
        .join(CONFIG_FILE)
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

pub fn workspace_config_dir(root: &Path) -> PathBuf {
    root.join(WORKSPACE_CONFIG_DIR)
}

pub fn workspace_config_path(root: &Path) -> PathBuf {
    workspace_config_dir(root).join(WORKSPACE_CONFIG_FILE)
}

pub fn workspace_conversations_path(root: &Path) -> PathBuf {
    workspace_config_dir(root).join(CONVERSATIONS_FILE)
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
    config.agent = agent.clone();
    save(&config)
}

pub fn save_ui(ui: &UiConfig) -> Result<()> {
    let mut config = load();
    config.ui = ui.clone();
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
    // Windows refuses to rename over an existing file. Remove the destination
    // first so settings and locator writes work identically on every platform.
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(path).with_context(|| format!("replacing {}", path.display()))?;
    }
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
