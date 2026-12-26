//! Provider and model configuration for the literature agent.
//!
//! Providers are stored in the portable workspace config, while API keys live
//! in a machine-local secret store next to the workspace locator. On first
//! launch we also import providers that ZCode keeps in
//! `~/.zcode/v2/provider_config.json`, which is how the `mavis` model route
//! becomes available without copying secrets into the source tree. Other agent
//! apps are imported on demand through [`super::platform_import`].

use std::{collections::BTreeMap, fs, hash::Hash, path::PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{
    agent::catalog::{self, AcpTemplate},
    i18n::tr,
};

/// Trim model IDs, drop empty entries and remove duplicates without reordering
/// the list. A provider can expose many models, so callers must never reduce an
/// edit to the single model that happens to be active.
pub fn normalize_model_ids(models: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut normalized = Vec::new();
    for model in models {
        let model = model.trim();
        if !model.is_empty() && seen.insert(model.to_string()) {
            normalized.push(model.to_string());
        }
    }
    normalized
}

/// Append a model if it is new. Returns whether the list changed.
pub fn push_model_id(models: &mut Vec<String>, model: &str) -> bool {
    let model = model.trim();
    if model.is_empty() || models.iter().any(|existing| existing == model) {
        return false;
    }
    models.push(model.to_string());
    true
}

/// Wire protocol used by a provider. Imports preserve the protocol the source
/// application was configured with instead of assuming every endpoint speaks
/// OpenAI chat completions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiFormat {
    #[default]
    Openai,
    Anthropic,
}

impl ApiFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Openai => "OpenAI compatible",
            Self::Anthropic => "Anthropic Messages",
        }
    }
}

/// Which agent runtime answers chats and automation prompts. The built-in loop
/// uses the providers configured below; the host variants delegate turns to a
/// CLI installed by the user while keeping this workspace's tools available
/// over MCP.
///
/// Claude Code and Codex have dedicated headless integrations (`claude -p`,
/// `codex exec`). Every other entry in the reference agent catalog is reached
/// through the Agent Client Protocol, so one client covers all of them.
#[derive(Clone, Copy, Debug, Default)]
pub enum AgentEngine {
    #[default]
    Builtin,
    ClaudeCode,
    Codex,
    Acp(&'static AcpTemplate),
}

impl PartialEq for AgentEngine {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for AgentEngine {}

impl Hash for AgentEngine {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl Serialize for AgentEngine {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for AgentEngine {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Ok(Self::from_key(&key))
    }
}

impl AgentEngine {
    /// Native headless integrations, listed before the ACP catalog.
    pub const NATIVE_HOSTS: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    pub fn native_hosts() -> impl Iterator<Item = Self> {
        Self::NATIVE_HOSTS.into_iter()
    }

    pub fn acp_hosts() -> impl Iterator<Item = Self> {
        catalog::TEMPLATES.iter().map(Self::Acp)
    }

    /// Every selectable engine: built-in, native CLIs, then the ACP catalog.
    pub fn all() -> Vec<Self> {
        std::iter::once(Self::Builtin)
            .chain(Self::native_hosts())
            .chain(Self::acp_hosts())
            .collect()
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Acp(template) => template.id,
        }
    }

    /// Parse a persisted key. Unknown values fall back to the built-in agent so
    /// a workspace written by a newer build never blocks older ones.
    pub fn from_key(key: &str) -> Self {
        match key {
            "builtin" => Self::Builtin,
            "claude-code" => Self::ClaudeCode,
            "codex" => Self::Codex,
            other => catalog::template(other)
                .map(Self::Acp)
                .unwrap_or(Self::Builtin),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => tr!("内置 Agent", "Built-in agent"),
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Acp(template) => template.name,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Builtin => tr!(
                "使用本应用配置的模型与内置工具循环，完全离线管理书库。",
                "Use this app's configured models and built-in tool loop."
            ),
            Self::ClaudeCode => tr!(
                "调用主机上已安装的 Claude Code，使用它自己的登录与模型。",
                "Call the Claude Code CLI installed on this machine with its own login and models."
            ),
            Self::Codex => tr!(
                "调用主机上已安装的官方 Codex CLI，使用它自己的登录与模型。",
                "Call the official Codex CLI installed on this machine with its own login and models."
            ),
            Self::Acp(template) => template.description(),
        }
    }

    /// ACP catalog entry, when this engine is launched over the Agent Client
    /// Protocol instead of a native headless integration.
    pub fn acp_template(self) -> Option<&'static AcpTemplate> {
        match self {
            Self::Acp(template) => Some(template),
            _ => None,
        }
    }

    pub fn is_acp(self) -> bool {
        self.acp_template().is_some()
    }

    pub fn install_hint(self) -> &'static str {
        match self {
            Self::ClaudeCode => "https://claude.com/claude-code",
            Self::Codex => "npm i -g @openai/codex",
            Self::Acp(template) => template.install_hint,
            Self::Builtin => "",
        }
    }

    pub fn login_command(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("claude auth login"),
            Self::Codex => Some("codex login"),
            Self::Acp(template) => template.login_command,
            Self::Builtin => None,
        }
    }

    pub fn is_host(self) -> bool {
        !matches!(self, Self::Builtin)
    }
}

/// Machine-selection state for the host agent tier. The engine itself lives on
/// [`AgentConfig`] so it travels with the workspace; the one-click setup result
/// is also stored there so another machine can see what was verified.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HostAgentConfig {
    /// Expose the literature tool set to the host agent over MCP. Defaults to
    /// on: users choosing a host agent still want this library's tools.
    pub include_library_tools: bool,
    /// True after the one-click setup verified the CLI and the MCP tool list.
    pub configured: bool,
    /// Engine that was verified by the last one-click setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured_engine: Option<AgentEngine>,
    /// Unix seconds of the last successful setup.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub configured_at: u64,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

impl Default for HostAgentConfig {
    fn default() -> Self {
        Self {
            include_library_tools: true,
            configured: false,
            configured_engine: None,
            configured_at: 0,
        }
    }
}

impl HostAgentConfig {
    pub fn mark_configured(&mut self, engine: AgentEngine) {
        self.configured = true;
        self.configured_engine = Some(engine);
        self.configured_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
    }

    pub fn configured_for(&self, engine: AgentEngine) -> bool {
        self.configured && self.configured_engine == Some(engine)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    /// Wire protocol. Older workspace configs omit it and therefore default to
    /// OpenAI chat completions.
    #[serde(default)]
    pub api_format: ApiFormat,
    /// Loaded from the machine-local secret store, never serialized into the
    /// synced workspace config.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    pub models: Vec<String>,
    /// Models the user switched off. They stay in `models` so the settings page
    /// can show them with the switch off and test them, but routing never
    /// selects them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_models: Vec<String>,
    /// Optional per-model context window in tokens. Values below 1k are
    /// treated as unset so an accidental zero cannot disable compaction.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context_limits: BTreeMap<String, u64>,
    pub enabled: bool,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: String::new(),
            api_format: ApiFormat::Openai,
            api_key: String::new(),
            models: Vec::new(),
            disabled_models: Vec::new(),
            context_limits: BTreeMap::new(),
            enabled: true,
        }
    }
}

impl ProviderConfig {
    pub fn endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        match self.api_format {
            ApiFormat::Openai => {
                if base.ends_with("/chat/completions") {
                    base.to_string()
                } else {
                    format!("{base}/chat/completions")
                }
            }
            ApiFormat::Anthropic => {
                if base.ends_with("/messages") {
                    base.to_string()
                } else if base.ends_with("/v1") {
                    format!("{base}/messages")
                } else {
                    format!("{base}/v1/messages")
                }
            }
        }
    }

    pub fn context_limit_for(&self, model: &str) -> Option<u64> {
        self.context_limits
            .get(model)
            .copied()
            .filter(|limit| *limit >= 1_000)
    }

    pub fn set_context_limit(&mut self, model: &str, limit: u64) {
        if limit >= 1_000 {
            self.context_limits.insert(model.to_string(), limit);
        }
    }

    pub fn clear_context_limit(&mut self, model: &str) {
        self.context_limits.remove(model);
    }

    /// Add one model to this provider without touching the models it already
    /// has. Returns false for blank or duplicate IDs.
    pub fn add_model(&mut self, model: &str) -> bool {
        push_model_id(&mut self.models, model)
    }

    pub fn model_enabled(&self, model: &str) -> bool {
        !self
            .disabled_models
            .iter()
            .any(|disabled| disabled == model)
    }

    /// Switch one model on or off. Blank and unknown model IDs are ignored so
    /// a stale UI event cannot introduce a model that is not in the list.
    pub fn set_model_enabled(&mut self, model: &str, enabled: bool) {
        let model = model.trim();
        if model.is_empty() || !self.models.iter().any(|current| current == model) {
            return;
        }
        if enabled {
            self.disabled_models.retain(|current| current != model);
        } else if self.model_enabled(model) {
            self.disabled_models.push(model.to_string());
        }
    }

    /// Models offered for routing, in the configured order.
    pub fn enabled_models(&self) -> impl Iterator<Item = &String> {
        self.models.iter().filter(|model| self.model_enabled(model))
    }

    /// Remove a single model and its context override. Other models stay.
    pub fn remove_model(&mut self, model: &str) {
        self.models.retain(|existing| existing != model);
        self.disabled_models.retain(|existing| existing != model);
        self.context_limits.remove(model);
    }

    /// Drop per-model state for models that are no longer offered.
    pub fn prune_model_state(&mut self) {
        self.disabled_models
            .retain(|model| self.models.iter().any(|current| current == model));
        self.context_limits
            .retain(|model, _| self.models.iter().any(|current| current == model));
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    pub providers: Vec<ProviderConfig>,
    pub active_provider: Option<String>,
    pub active_model: Option<String>,
    /// Runtime that answers chat turns. New workspaces keep the built-in loop.
    #[serde(default)]
    pub engine: AgentEngine,
    /// Host-agent setup state, including whether the literature tool set is
    /// injected over MCP.
    #[serde(default)]
    pub host_agent: HostAgentConfig,
    /// Set after the one-time ZCode import so deleting every provider does not
    /// silently bring them back on the next launch.
    pub zcode_import_done: bool,
    /// Safety cap on tool-calling rounds in one user turn.
    pub max_steps: u32,
    /// Extra directories the file tools may read and write. The library root is
    /// always allowed; anything else must be listed here explicitly.
    pub allowed_roots: Vec<PathBuf>,
    /// Additional files or directories that contain skills. A path may point
    /// at a SKILL.md file, a skill directory, or a parent directory of skills.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_paths: Vec<PathBuf>,
    /// Additional MCP configuration files or directories containing them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_paths: Vec<PathBuf>,
    /// MCP servers exposed to the agent over stdio or streamable HTTP.
    pub mcp_servers: Vec<McpServerConfig>,
    /// Recurring prompts executed while the application is open.
    pub schedules: Vec<Schedule>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    /// Executable to launch, e.g. `npx` or an absolute path.
    pub command: String,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    /// Optional working directory, commonly set by project-local MCP configs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// Remote streamable-HTTP endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Extra HTTP headers for a remote server.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
    /// Transport hint from the source config (`stdio`, `sse`, `http`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// Run every N minutes. Values below 5 are clamped by the scheduler.
    pub every_minutes: u32,
    pub enabled: bool,
    pub last_run: u64,
    pub next_run: u64,
    pub created: u64,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active_provider: None,
            active_model: None,
            engine: AgentEngine::Builtin,
            host_agent: HostAgentConfig::default(),
            zcode_import_done: false,
            max_steps: 40,
            allowed_roots: Vec::new(),
            skill_paths: Vec::new(),
            mcp_paths: Vec::new(),
            mcp_servers: Vec::new(),
            schedules: Vec::new(),
        }
    }
}

impl AgentConfig {
    pub fn max_steps(&self) -> u32 {
        if self.max_steps == 0 {
            40
        } else {
            self.max_steps.clamp(1, 80)
        }
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The provider and model a request should use. Disabled providers and
    /// disabled models are never routed; a stale selection falls back to the
    /// first enabled model of the active provider, then to any other enabled
    /// provider.
    pub fn active_route(&self) -> Option<(&ProviderConfig, String)> {
        let provider = self
            .active_provider
            .as_deref()
            .and_then(|id| self.provider(id))
            .filter(|provider| provider.enabled && provider.enabled_models().next().is_some())
            .or_else(|| {
                self.providers
                    .iter()
                    .find(|provider| provider.enabled && provider.enabled_models().next().is_some())
            })?;
        let model = self
            .active_model
            .clone()
            .filter(|model| {
                provider.models.iter().any(|candidate| candidate == model)
                    && provider.model_enabled(model)
            })
            .or_else(|| provider.enabled_models().next().cloned())?;
        Some((provider, model))
    }

    pub fn active_context_limit(&self) -> Option<u64> {
        let (provider, model) = self.active_route()?;
        provider.context_limit_for(&model)
    }

    pub fn ensure_active(&mut self) {
        if let Some((provider, model)) = self.active_route() {
            self.active_provider = Some(provider.id.clone());
            self.active_model = Some(model);
            return;
        }
        self.active_provider = None;
        self.active_model = None;
    }

    pub fn set_active(&mut self, provider_id: &str, model: &str) {
        if self.provider(provider_id).is_some_and(|provider| {
            provider.enabled
                && provider.models.iter().any(|candidate| candidate == model)
                && provider.model_enabled(model)
        }) {
            self.active_provider = Some(provider_id.to_string());
            self.active_model = Some(model.to_string());
        }
    }

    pub fn remove_provider(&mut self, id: &str) {
        self.providers.retain(|provider| provider.id != id);
        if self.active_provider.as_deref() == Some(id) {
            self.active_provider = None;
            self.active_model = None;
        }
        self.ensure_active();
    }

    pub fn upsert_imported(&mut self, mut incoming: ProviderConfig) -> bool {
        let normalized = normalize_url(&incoming.base_url);
        if let Some(existing) = self.providers.iter_mut().find(|provider| {
            normalize_url(&provider.base_url) == normalized && provider.name == incoming.name
        }) {
            if !incoming.api_key.trim().is_empty() {
                existing.api_key = std::mem::take(&mut incoming.api_key);
            }
            // The source application is authoritative for how its endpoint is
            // spoken to; keeping an old protocol after a re-import would break
            // the provider.
            existing.api_format = incoming.api_format;
            let incoming_disabled = incoming.disabled_models.clone();
            for model in incoming.models.drain(..) {
                if !existing.models.iter().any(|current| current == &model) {
                    if incoming_disabled.iter().any(|disabled| disabled == &model) {
                        existing.disabled_models.push(model.clone());
                    }
                    existing.models.push(model);
                }
            }
            // Existing providers keep their own on/off choice: an explicit
            // import must not silently re-enable a provider the user disabled.
            existing.prune_model_state();
            return false;
        }
        incoming.id = self.unique_provider_id(&incoming.id, &incoming.name);
        incoming.prune_model_state();
        self.providers.push(incoming);
        true
    }

    pub fn new_provider_id(&self, name: &str) -> String {
        self.unique_provider_id("", name)
    }

    fn unique_provider_id(&self, preferred: &str, name: &str) -> String {
        let base = {
            let candidate = preferred.trim();
            if candidate.is_empty() {
                slug(name)
            } else {
                slug(candidate)
            }
        };
        let base = if base.is_empty() {
            "provider".to_string()
        } else {
            base
        };
        if !self.providers.iter().any(|provider| provider.id == base) {
            return base;
        }
        let mut counter = 2;
        loop {
            let candidate = format!("{base}-{counter}");
            if !self
                .providers
                .iter()
                .any(|provider| provider.id == candidate)
            {
                return candidate;
            }
            counter += 1;
        }
    }
}

pub fn slug(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut last_dash = true;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            output.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            output.push('-');
            last_dash = true;
        }
    }
    output.trim_matches('-').to_string()
}

fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_ascii_lowercase()
}

pub fn zcode_config_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".zcode").join("v2").join("provider_config.json"))
}

/// Result of inspecting one platform's local configuration. The settings page
/// caches these so opening the import panel does not read files on every frame.
#[derive(Clone, Debug, Default)]
pub struct ZCodeScan {
    pub path: Option<PathBuf>,
    pub providers: Vec<ProviderConfig>,
    pub skipped: Vec<String>,
    pub error: Option<String>,
}

pub fn scan_zcode() -> ZCodeScan {
    let path = zcode_config_path();
    let mut scan = ZCodeScan {
        path: path.clone(),
        ..ZCodeScan::default()
    };
    let Some(path) = path else {
        return scan;
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return scan,
        Err(error) => {
            scan.error = Some(format!("读取 {} 失败：{error}", path.display()));
            return scan;
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            scan.error = Some(format!("解析 ZCode 配置失败：{error}"));
            return scan;
        }
    };
    let (providers, skipped) = parse_zcode_providers_with_skips(&value);
    scan.providers = providers;
    scan.skipped = skipped;
    scan
}

/// Read providers from ZCode's provider configuration. Returns an empty list
/// when ZCode is not installed.
pub fn read_zcode_providers() -> Result<Vec<ProviderConfig>, String> {
    let scan = scan_zcode();
    if let Some(error) = scan.error {
        return Err(error);
    }
    Ok(scan.providers)
}

#[cfg(test)]
fn parse_zcode_providers(value: &Value) -> Vec<ProviderConfig> {
    parse_zcode_providers_with_skips(value).0
}

fn parse_zcode_providers_with_skips(value: &Value) -> (Vec<ProviderConfig>, Vec<String>) {
    let mut output = Vec::new();
    let mut skipped = Vec::new();
    let Some(rules) = value
        .pointer("/config/providerConfigRules/providerRules")
        .and_then(Value::as_array)
    else {
        return (output, skipped);
    };
    let model_rules = value
        .pointer("/config/modelConfigRules/providerModelRules")
        .and_then(Value::as_array);

    for rule in rules {
        let provider_id = rule
            .get("providerId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = rule
            .get("providerName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let enabled = rule.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        if name.is_empty() || provider_id.is_empty() {
            skipped.push("一个 ZCode 供应商缺少名称或 ID".to_string());
            continue;
        }
        let config = rule.get("config").unwrap_or(&Value::Null);
        let api_type = config
            .pointer("/api/type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        // ZCode treats a missing api type as Anthropic Messages.
        let api_format = match api_type {
            "" | "anthropic" | "anthropic-messages" => ApiFormat::Anthropic,
            "openai-chat-completions" => ApiFormat::Openai,
            other => {
                skipped.push(format!("{name} 使用 {other} 协议，暂不支持"));
                continue;
            }
        };
        let access_type = config
            .pointer("/access/type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let api_key = config
            .pointer("/access/apiKey")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if access_type != "api-key" && api_key.is_empty() {
            skipped.push(format!("{name} 使用账号登录或缺少 API Key"));
            continue;
        }
        let base_url = config
            .pointer("/api/baseUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if base_url.is_empty() {
            skipped.push(format!("{name} 缺少 Base URL"));
            continue;
        }

        let mut models = Vec::new();
        let mut disabled_models = Vec::new();
        if let Some(model_rules) = model_rules {
            for model in model_rules {
                if model.get("providerId").and_then(Value::as_str) != Some(provider_id) {
                    continue;
                }
                let model_id = model
                    .get("modelId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if model_id.is_empty() {
                    continue;
                }
                if !models.iter().any(|current| current == model_id) {
                    models.push(model_id.to_string());
                }
                if model.pointer("/config/enabled").and_then(Value::as_bool) == Some(false)
                    && !disabled_models.iter().any(|current| current == model_id)
                {
                    disabled_models.push(model_id.to_string());
                }
            }
        }

        output.push(ProviderConfig {
            id: provider_id.to_string(),
            name: name.to_string(),
            base_url,
            api_format,
            api_key,
            models,
            disabled_models,
            context_limits: BTreeMap::new(),
            enabled,
        });
    }
    (output, skipped)
}

/// Merge ZCode's providers into the agent config. Existing providers keep
/// their identity; their keys and model lists are refreshed.
pub fn import_zcode_into(config: &mut AgentConfig) -> Result<usize, String> {
    let providers = read_zcode_providers()?;
    let mut imported = 0;
    for provider in providers {
        let name = provider.name.clone();
        config.upsert_imported(provider);
        if name.to_ascii_lowercase().contains("marvis") && config.active_provider.is_none() {
            if let Some(provider) = config
                .providers
                .iter()
                .find(|provider| provider.name.to_ascii_lowercase().contains("marvis"))
            {
                if let Some(model) = provider
                    .models
                    .iter()
                    .rev()
                    .find(|model| provider.model_enabled(model))
                {
                    config.active_provider = Some(provider.id.clone());
                    config.active_model = Some(model.clone());
                }
            }
        }
        imported += 1;
    }
    config.zcode_import_done = true;
    config.ensure_active();
    Ok(imported)
}

pub fn load_agent() -> AgentConfig {
    let mut config = crate::config::load();
    let workspace_id = config.workspace_id.clone();
    let mut agent = config.agent;
    // Hydrate before any save path (including the one-time ZCode import), so a
    // keyless workspace config does not erase keys that already live locally.
    crate::config::hydrate_agent_keys(&workspace_id, &mut agent);
    if !agent.zcode_import_done {
        let _ = import_zcode_into(&mut agent);
        let _ = crate::config::save_agent(&agent);
    }
    agent.ensure_active();
    agent
}

pub fn save_agent(agent: &AgentConfig) -> anyhow::Result<()> {
    crate::config::save_agent(agent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn host_engine_defaults_and_round_trips() {
        let config: AgentConfig = serde_json::from_value(json!({})).unwrap();
        assert_eq!(config.engine, AgentEngine::Builtin);
        assert!(config.host_agent.include_library_tools);
        assert!(!config.host_agent.configured);

        let config: AgentConfig = serde_json::from_value(json!({
            "engine": "claude-code",
            "host_agent": {"include_library_tools": false}
        }))
        .unwrap();
        assert_eq!(config.engine, AgentEngine::ClaudeCode);
        assert!(!config.host_agent.include_library_tools);

        let config: AgentConfig = serde_json::from_value(json!({
            "engine": "codex",
            "host_agent": {
                "include_library_tools": true,
                "configured": true,
                "configured_engine": "codex",
                "configured_at": 123
            }
        }))
        .unwrap();
        assert_eq!(config.engine, AgentEngine::Codex);
        assert!(config.host_agent.configured_for(AgentEngine::Codex));
        assert!(!config.host_agent.configured_for(AgentEngine::ClaudeCode));
        let text = serde_json::to_string(&config).unwrap();
        let restored: AgentConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(restored.engine, AgentEngine::Codex);
        assert_eq!(restored.host_agent.configured_at, 123);
    }

    #[test]
    fn every_catalog_engine_round_trips_through_its_key() {
        // Built-in + two native CLIs + the 15 ACP platforms from the reference
        // catalog.
        assert_eq!(AgentEngine::all().len(), 18);
        assert_eq!(AgentEngine::native_hosts().count(), 2);
        assert_eq!(AgentEngine::acp_hosts().count(), 15);
        for engine in AgentEngine::all() {
            let key = engine.key();
            assert_eq!(AgentEngine::from_key(key), engine);
            let text = serde_json::to_string(&engine).unwrap();
            assert_eq!(text, format!("\"{key}\""));
            let restored: AgentEngine = serde_json::from_str(&text).unwrap();
            assert_eq!(restored, engine);
            assert_eq!(restored.label(), engine.label());
        }
        assert_eq!(AgentEngine::from_key("opencode").key(), "opencode");
        assert_eq!(AgentEngine::from_key("qodercli").key(), "qodercli");
        assert_eq!(AgentEngine::from_key("stepcode").key(), "stepcode");
        // Unknown and future ids fall back to the built-in loop.
        assert_eq!(
            AgentEngine::from_key("does-not-exist"),
            AgentEngine::Builtin
        );
        let config: AgentConfig = serde_json::from_value(json!({"engine": "kimi-code"})).unwrap();
        assert_eq!(config.engine.key(), "kimi-code");
        assert!(config.engine.is_acp());
        assert!(config.engine.install_hint().contains("moonshot"));
    }

    #[test]
    fn parses_zcode_openai_providers_and_models() {
        let value = json!({
            "config": {
                "providerConfigRules": {
                    "providerRules": [
                        {
                            "providerId": "new-provider-3",
                            "providerName": "marvis",
                            "enabled": true,
                            "config": {
                                "access": {"type": "api-key", "apiKey": "secret"},
                                "api": {
                                    "type": "openai-chat-completions",
                                    "baseUrl": "http://127.0.0.1:4605/v1"
                                }
                            }
                        },
                        {
                            "providerId": "claude",
                            "providerName": "Anthropic",
                            "enabled": true,
                            "config": {
                                "access": {"type": "api-key", "apiKey": "secret"},
                                "api": {"type": "anthropic", "baseUrl": "https://example.com"}
                            }
                        },
                        {
                            "providerId": "wb",
                            "providerName": "wb",
                            "enabled": false,
                            "config": {
                                "access": {"type": "api-key", "apiKey": "123456"},
                                "api": {
                                    "type": "openai-chat-completions",
                                    "baseUrl": "http://127.0.0.1:7863/v1"
                                }
                            }
                        }
                    ]
                },
                "modelConfigRules": {
                    "providerModelRules": [
                        {
                            "providerId": "new-provider-3",
                            "modelId": "deepseek-v4-1-flash-261017",
                            "config": {"enabled": true}
                        },
                        {
                            "providerId": "new-provider-3",
                            "modelId": "deepseek-reasoner",
                            "config": {"enabled": false}
                        },
                        {
                            "providerId": "wb",
                            "modelId": "hy4flash-free",
                            "config": {"enabled": false}
                        }
                    ]
                }
            }
        });
        let providers = parse_zcode_providers(&value);
        assert_eq!(providers.len(), 3);
        assert_eq!(providers[0].name, "marvis");
        assert_eq!(providers[0].api_format, ApiFormat::Openai);
        assert!(providers[0].enabled);
        assert_eq!(providers[0].base_url, "http://127.0.0.1:4605/v1");
        assert_eq!(
            providers[0].models,
            ["deepseek-v4-1-flash-261017", "deepseek-reasoner"]
        );
        assert_eq!(providers[0].disabled_models, ["deepseek-reasoner"]);
        assert_eq!(
            providers[0].endpoint(),
            "http://127.0.0.1:4605/v1/chat/completions"
        );
        assert_eq!(providers[1].name, "Anthropic");
        assert_eq!(providers[1].api_format, ApiFormat::Anthropic);
        assert_eq!(providers[1].endpoint(), "https://example.com/v1/messages");
        assert_eq!(providers[2].name, "wb");
        assert!(!providers[2].enabled);
        assert_eq!(providers[2].models, ["hy4flash-free"]);
        assert_eq!(providers[2].disabled_models, ["hy4flash-free"]);
    }

    #[test]
    fn active_route_falls_back_to_first_model() {
        let mut config = AgentConfig {
            providers: vec![ProviderConfig {
                id: "p".into(),
                name: "P".into(),
                base_url: "https://example.com/v1".into(),
                api_key: String::new(),
                models: vec!["a".into(), "b".into()],
                disabled_models: Vec::new(),
                api_format: ApiFormat::Openai,
                context_limits: BTreeMap::new(),
                enabled: true,
            }],
            active_provider: Some("p".into()),
            active_model: Some("missing".into()),
            ..AgentConfig::default()
        };
        config.ensure_active();
        let (provider, model) = config.active_route().unwrap();
        assert_eq!(provider.id, "p");
        assert_eq!(model, "a");
    }

    #[test]
    fn active_route_skips_disabled_models_and_uses_the_next_enabled_one() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into(), "b".into()],
            disabled_models: vec!["a".into()],
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        provider.set_context_limit("a", 32_000);
        let mut config = AgentConfig {
            providers: vec![provider],
            active_provider: Some("p".into()),
            active_model: Some("a".into()),
            ..AgentConfig::default()
        };
        config.ensure_active();
        assert_eq!(config.active_model.as_deref(), Some("b"));
        let (_, model) = config.active_route().unwrap();
        assert_eq!(model, "b");
        assert_eq!(config.active_context_limit(), None);

        config.set_active("p", "a");
        assert_eq!(config.active_model.as_deref(), Some("b"));
    }

    #[test]
    fn disabling_a_provider_moves_the_route_to_another_enabled_provider() {
        let provider = |id: &str, models: &[&str], enabled: bool| ProviderConfig {
            id: id.into(),
            name: id.into(),
            base_url: format!("https://{id}.example/v1"),
            api_key: String::new(),
            models: models.iter().map(|model| (*model).into()).collect(),
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled,
        };
        let mut config = AgentConfig {
            providers: vec![
                provider("first", &["a"], false),
                provider("second", &["b"], true),
            ],
            active_provider: Some("first".into()),
            active_model: Some("a".into()),
            ..AgentConfig::default()
        };
        let (active, model) = config.active_route().unwrap();
        assert_eq!(active.id, "second");
        assert_eq!(model, "b");
        config.ensure_active();
        assert_eq!(config.active_provider.as_deref(), Some("second"));
        assert_eq!(config.active_model.as_deref(), Some("b"));

        config.providers[1].enabled = false;
        assert!(config.active_route().is_none());
        config.ensure_active();
        assert!(config.active_provider.is_none());
        assert!(config.active_model.is_none());
    }

    #[test]
    fn model_switches_round_trip_and_removal_clears_their_state() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into(), "b".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        provider.set_model_enabled("b", false);
        assert!(provider.model_enabled("a"));
        assert!(!provider.model_enabled("b"));
        assert_eq!(
            provider.enabled_models().cloned().collect::<Vec<_>>(),
            vec!["a".to_string()]
        );
        provider.set_model_enabled("b", true);
        assert!(provider.model_enabled("b"));
        provider.set_model_enabled("missing", false);
        assert_eq!(provider.disabled_models.len(), 0);
        provider.set_model_enabled("a", false);
        provider.set_context_limit("a", 64_000);
        provider.remove_model("a");
        assert_eq!(provider.models, ["b"]);
        assert!(provider.disabled_models.is_empty());
        assert_eq!(provider.context_limit_for("a"), None);
    }

    #[test]
    fn disabled_models_serialize_only_when_configured() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        let empty = serde_json::to_value(&provider).unwrap();
        assert!(empty.get("disabled_models").is_none());
        provider.set_model_enabled("a", false);
        let saved = serde_json::to_value(&provider).unwrap();
        assert_eq!(saved["disabled_models"][0], "a");
        let older: ProviderConfig = serde_json::from_value(json!({
            "id": "p",
            "name": "P",
            "base_url": "https://example.com/v1",
            "api_key": "",
            "models": ["a"],
            "enabled": true
        }))
        .unwrap();
        assert!(older.disabled_models.is_empty());
    }

    #[test]
    fn context_limits_are_per_model_and_ignore_invalid_values() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into(), "b".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        provider.set_context_limit("a", 128_000);
        assert_eq!(provider.context_limit_for("a"), Some(128_000));
        assert_eq!(provider.context_limit_for("b"), None);
        provider.context_limits.insert("b".into(), 500);
        assert_eq!(provider.context_limit_for("b"), None);
        provider.clear_context_limit("a");
        assert_eq!(provider.context_limit_for("a"), None);
    }

    #[test]
    fn older_provider_json_without_context_limits_still_loads() {
        let provider: ProviderConfig = serde_json::from_value(json!({
            "id": "p",
            "name": "P",
            "base_url": "https://example.com/v1",
            "api_key": "",
            "models": ["a"],
            "enabled": true
        }))
        .unwrap();
        assert!(provider.context_limits.is_empty());
        assert_eq!(provider.context_limit_for("a"), None);
    }

    #[test]
    fn context_limits_serialize_only_when_configured() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        let empty = serde_json::to_value(&provider).unwrap();
        assert!(empty.get("context_limits").is_none());
        provider.set_context_limit("a", 128_000);
        let saved = serde_json::to_value(&provider).unwrap();
        assert_eq!(saved["context_limits"]["a"], 128_000);
    }

    #[test]
    fn active_context_limit_follows_the_selected_model() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["a".into(), "b".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        provider.set_context_limit("a", 32_000);
        provider.set_context_limit("b", 128_000);
        let mut config = AgentConfig {
            providers: vec![provider],
            active_provider: Some("p".into()),
            active_model: Some("b".into()),
            ..AgentConfig::default()
        };
        assert_eq!(config.active_context_limit(), Some(128_000));
        config.set_active("p", "a");
        assert_eq!(config.active_context_limit(), Some(32_000));
    }

    #[test]
    fn importing_twice_updates_instead_of_duplicating() {
        let incoming = ProviderConfig {
            id: "zcode-new-provider-3".into(),
            name: "marvis".into(),
            base_url: "http://127.0.0.1:4605/v1/".into(),
            api_key: "secret".into(),
            models: vec!["deepseek-v4-1-flash-261017".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        let mut config = AgentConfig::default();
        assert!(config.upsert_imported(incoming.clone()));
        let mut refreshed = incoming;
        refreshed.models.push("second".into());
        assert!(!config.upsert_imported(refreshed));
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.providers[0].models.len(), 2);
    }

    #[test]
    fn normalize_model_ids_preserves_order_and_drops_duplicates() {
        let models = normalize_model_ids([
            " alpha ".to_string(),
            String::new(),
            "beta".to_string(),
            "alpha".to_string(),
            "beta".to_string(),
            "gamma".to_string(),
        ]);
        assert_eq!(models, ["alpha", "beta", "gamma"]);
    }

    #[test]
    fn adding_a_model_keeps_the_existing_models() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["alpha".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        assert!(provider.add_model(" beta "));
        assert!(!provider.add_model("alpha"));
        assert!(!provider.add_model("   "));
        assert_eq!(provider.models, ["alpha", "beta"]);
    }

    #[test]
    fn removing_a_model_keeps_the_others_and_clears_its_context_limit() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://example.com/v1".into(),
            api_key: String::new(),
            models: vec!["alpha".into(), "beta".into()],
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        };
        provider.set_context_limit("alpha", 64_000);
        provider.remove_model("alpha");
        assert_eq!(provider.models, ["beta"]);
        assert_eq!(provider.context_limit_for("alpha"), None);
        assert_eq!(provider.context_limit_for("beta"), None);
    }
    #[test]
    fn builds_endpoints_for_both_supported_protocols() {
        let mut provider = ProviderConfig {
            id: "p".into(),
            name: "P".into(),
            base_url: "https://api.example.com/v1".into(),
            ..ProviderConfig::default()
        };
        assert_eq!(
            provider.endpoint(),
            "https://api.example.com/v1/chat/completions"
        );
        provider.api_format = ApiFormat::Anthropic;
        assert_eq!(provider.endpoint(), "https://api.example.com/v1/messages");
        provider.base_url = "https://api.example.com".into();
        assert_eq!(provider.endpoint(), "https://api.example.com/v1/messages");
        provider.base_url = "https://api.example.com/v1/messages".into();
        assert_eq!(provider.endpoint(), "https://api.example.com/v1/messages");
    }
}
