//! Persisted application settings.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const CONFIG_DIR: &str = "OpenLiterature";
const CONFIG_FILE: &str = "config.json";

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
    pub library_root: Option<PathBuf>,
    pub overview_columns: Vec<ColumnPref>,
    pub agent: crate::agent::config::AgentConfig,
    pub ui: UiConfig,
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(CONFIG_DIR)
        .join(CONFIG_FILE)
}

pub fn load() -> Config {
    let path = config_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_library_root(root: &Path) -> Result<()> {
    let mut config = load();
    config.library_root = Some(root.to_path_buf());
    save(&config)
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
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(config)?;
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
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
