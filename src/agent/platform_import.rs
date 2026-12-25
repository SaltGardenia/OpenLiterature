//! Import provider and model configuration from other local agent tools.
//!
//! Each platform stores credentials differently. This module only reads the
//! files the user already configured; it never copies keys into the synced
//! workspace config (the normal agent config save path moves them into the
//! machine-local secret store). Unsupported wire protocols are reported in
//! [`PlatformScan::notes`] instead of being imported as broken providers.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::config::{self, AgentConfig, ApiFormat, ProviderConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    ZCode,
    ClaudeCode,
    Codex,
    Antigravity,
    Qoder,
    WorkBuddy,
    Trae,
}

impl Platform {
    pub const ALL: [Self; 7] = [
        Self::ZCode,
        Self::ClaudeCode,
        Self::Codex,
        Self::Antigravity,
        Self::Qoder,
        Self::WorkBuddy,
        Self::Trae,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::ZCode => "zcode",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Qoder => "qoder",
            Self::WorkBuddy => "workbuddy",
            Self::Trae => "trae",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::ZCode => "ZCode",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "反重力 Antigravity",
            Self::Qoder => "Qoder / Q Code",
            Self::WorkBuddy => "WorkBuddy",
            Self::Trae => "Trae",
        }
    }

    pub fn name_en(self) -> &'static str {
        match self {
            Self::ZCode => "ZCode",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Qoder => "Qoder / Q Code",
            Self::WorkBuddy => "WorkBuddy",
            Self::Trae => "Trae",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlatformScan {
    pub platform: Platform,
    /// Primary file or directory shown in the import panel.
    pub path: Option<PathBuf>,
    pub providers: Vec<ProviderConfig>,
    /// Human-readable reasons for entries that could not be imported.
    pub notes: Vec<String>,
    /// Platform only exposes account login on this machine.
    pub account_only: bool,
    pub detected: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub notes: Vec<String>,
}

impl ImportReport {
    pub fn total(&self) -> usize {
        self.added + self.updated
    }
}

pub fn scan_all() -> Vec<PlatformScan> {
    Platform::ALL.into_iter().map(scan).collect()
}

pub fn scan(platform: Platform) -> PlatformScan {
    match platform {
        Platform::ZCode => scan_zcode(),
        Platform::ClaudeCode => scan_claude_code(),
        Platform::Codex => scan_codex(),
        Platform::Antigravity => scan_antigravity(),
        Platform::Qoder => scan_qoder(),
        Platform::WorkBuddy => scan_workbuddy(),
        Platform::Trae => scan_trae(),
    }
}

/// Merge one scan into the agent config. Returns how many providers were
/// added or refreshed; the caller persists the config once afterwards.
pub fn import_scan_into(config: &mut AgentConfig, scan: &PlatformScan) -> ImportReport {
    let mut report = ImportReport {
        notes: scan.notes.clone(),
        ..ImportReport::default()
    };
    for provider in &scan.providers {
        if config.upsert_imported(provider.clone()) {
            report.added += 1;
        } else {
            report.updated += 1;
        }
    }
    config.ensure_active();
    report
}

fn scan_zcode() -> PlatformScan {
    let scan = config::scan_zcode();
    PlatformScan {
        platform: Platform::ZCode,
        detected: scan.path.as_ref().is_some_and(|path| path.exists()),
        path: scan.path,
        providers: scan.providers,
        notes: scan.skipped,
        account_only: false,
        error: scan.error,
    }
}

fn scan_claude_code() -> PlatformScan {
    let Some(dir) =
        env_path("CLAUDE_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".claude")))
    else {
        return empty_scan(Platform::ClaudeCode);
    };
    let global_path = dir.join("settings.json");
    let local_path = dir.join("settings.local.json");
    let global = match read_json_file(&global_path) {
        Ok(value) => value,
        Err(error) => return scan_error(Platform::ClaudeCode, Some(global_path), error),
    };
    let local = match read_json_file(&local_path) {
        Ok(value) => value,
        Err(error) => {
            return scan_error(
                Platform::ClaudeCode,
                Some(if global.is_some() {
                    global_path.clone()
                } else {
                    local_path.clone()
                }),
                error,
            );
        }
    };
    let detected = global.is_some() || local.is_some() || dir.exists();
    let Some(global) = global else {
        if local.is_none() {
            return PlatformScan {
                platform: Platform::ClaudeCode,
                path: Some(dir),
                providers: Vec::new(),
                notes: Vec::new(),
                account_only: false,
                detected,
                error: None,
            };
        }
        return scan_claude_settings(
            Platform::ClaudeCode,
            if local_path.exists() { local_path } else { dir },
            None,
            local,
            detected,
        );
    };
    scan_claude_settings(
        Platform::ClaudeCode,
        if local.is_some() && local_path.exists() {
            local_path
        } else {
            global_path
        },
        Some(global),
        local,
        detected,
    )
}

fn scan_claude_settings(
    platform: Platform,
    path: PathBuf,
    global: Option<Value>,
    local: Option<Value>,
    detected: bool,
) -> PlatformScan {
    let mut env_map = serde_json::Map::new();
    let mut notes = Vec::new();
    for value in [global.as_ref(), local.as_ref()].into_iter().flatten() {
        if let Some(env) = value.get("env").and_then(Value::as_object) {
            for (key, value) in env {
                if let Some(text) = value.as_str() {
                    env_map.insert(key.clone(), Value::String(text.to_string()));
                }
            }
        }
    }
    if env_map.is_empty() {
        let mut note =
            "Claude Code 的 settings.json 中没有 env 配置（可能使用账号登录）".to_string();
        if global
            .as_ref()
            .or(local.as_ref())
            .and_then(|value| value.get("apiKeyHelper"))
            .is_some()
        {
            note.push_str("；apiKeyHelper 命令不会执行");
        }
        return PlatformScan {
            platform,
            path: Some(path),
            providers: Vec::new(),
            notes: vec![note],
            account_only: true,
            detected,
            error: None,
        };
    }
    let base_url = env_map
        .get("ANTHROPIC_BASE_URL")
        .and_then(Value::as_str)
        .map(expand_env)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://api.anthropic.com".to_string());
    let (api_key, key_source) = ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"]
        .into_iter()
        .find_map(|key| {
            env_map
                .get(key)
                .and_then(Value::as_str)
                .map(expand_env)
                .filter(|value| !value.trim().is_empty())
                .map(|value| (value, key))
        })
        .unwrap_or_else(|| (String::new(), ""));
    if api_key.is_empty() {
        let mut note =
            "Claude Code 未在 settings.json 中保存 API Key（可能使用账号登录）".to_string();
        if global
            .as_ref()
            .or(local.as_ref())
            .and_then(|value| value.get("apiKeyHelper"))
            .is_some()
        {
            note.push_str("；apiKeyHelper 命令不会执行");
        }
        return PlatformScan {
            platform,
            path: Some(path),
            providers: Vec::new(),
            notes: vec![note],
            account_only: true,
            detected,
            error: None,
        };
    }
    let mut models = Vec::new();
    for key in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_SMALL_FAST_MODEL",
    ] {
        if let Some(value) = env_map.get(key).and_then(Value::as_str) {
            let value = expand_env(value);
            let value = value.trim();
            if !value.is_empty() && !models.iter().any(|model| model == value) {
                models.push(value.to_string());
            }
        }
    }
    if models.is_empty() {
        notes.push("Claude Code 未指定模型；导入后可手动添加模型".to_string());
    }
    if key_source == "ANTHROPIC_AUTH_TOKEN" {
        notes
            .push("凭证来自 ANTHROPIC_AUTH_TOKEN，将同时使用 Bearer 与 x-api-key 认证".to_string());
    }
    PlatformScan {
        platform,
        path: Some(path),
        providers: vec![ProviderConfig {
            id: "claude-code".to_string(),
            name: "Claude Code".to_string(),
            base_url,
            api_format: ApiFormat::Anthropic,
            api_key,
            models,
            disabled_models: Vec::new(),
            context_limits: BTreeMap::new(),
            enabled: true,
        }],
        notes,
        account_only: false,
        detected,
        error: None,
    }
}

fn scan_codex() -> PlatformScan {
    let Some(dir) = env_path("CODEX_HOME").or_else(|| home_dir().map(|home| home.join(".codex")))
    else {
        return empty_scan(Platform::Codex);
    };
    let config_path = dir.join("config.toml");
    let text = match read_optional_text(&config_path) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return PlatformScan {
                platform: Platform::Codex,
                path: Some(config_path),
                providers: Vec::new(),
                notes: Vec::new(),
                account_only: dir.exists(),
                detected: dir.exists(),
                error: None,
            };
        }
        Err(error) => return scan_error(Platform::Codex, Some(config_path), error),
    };
    let value: toml::Value = match toml::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            return scan_error(
                Platform::Codex,
                Some(config_path),
                format!("解析 Codex config.toml 失败：{error}"),
            );
        }
    };
    let auth = read_json_file(&dir.join("auth.json"))
        .ok()
        .flatten()
        .unwrap_or(Value::Null);
    let auth_key = auth
        .get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .map(expand_env)
        .unwrap_or_default();
    parse_codex_config(&value, &auth_key, config_path)
}

fn parse_codex_config(value: &toml::Value, auth_key: &str, path: PathBuf) -> PlatformScan {
    let active_provider = value
        .get("model_provider")
        .and_then(toml::Value::as_str)
        .unwrap_or("openai");
    let top_model = value
        .get("model")
        .and_then(toml::Value::as_str)
        .map(str::to_string);

    let mut models_by_provider: std::collections::BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(model) = top_model.as_deref() {
        push_model(
            models_by_provider
                .entry(active_provider.to_string())
                .or_default(),
            model,
        );
    }
    if let Some(profiles) = value.get("profiles").and_then(toml::Value::as_table) {
        for profile in profiles.values().filter_map(toml::Value::as_table) {
            let Some(model) = profile.get("model").and_then(toml::Value::as_str) else {
                continue;
            };
            let provider = profile
                .get("model_provider")
                .and_then(toml::Value::as_str)
                .unwrap_or(active_provider);
            push_model(
                models_by_provider.entry(provider.to_string()).or_default(),
                model,
            );
        }
    }

    let mut providers = Vec::new();
    let mut notes = Vec::new();
    let mut account_only = false;
    if let Some(table) = value.get("model_providers").and_then(toml::Value::as_table) {
        for (id, provider) in table {
            let Some(provider) = provider.as_table() else {
                continue;
            };
            let name = provider
                .get("name")
                .and_then(toml::Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(id);
            let wire_api = provider
                .get("wire_api")
                .and_then(toml::Value::as_str)
                .unwrap_or("chat");
            let api_format = match wire_api.to_ascii_lowercase().as_str() {
                "chat"
                | "chat_completions"
                | "chat-completions"
                | "openai_chat"
                | "openai-chat"
                | "openai_chat_completions" => ApiFormat::Openai,
                "anthropic" | "anthropic_messages" | "anthropic-messages" | "messages"
                | "claude" => ApiFormat::Anthropic,
                "responses" => {
                    notes.push(format!("{name} 使用 Responses 协议，暂不支持"));
                    continue;
                }
                "gemini" | "gemini_native" | "gemini-native" => {
                    notes.push(format!("{name} 使用 Gemini 原生协议，暂不支持"));
                    continue;
                }
                other => {
                    notes.push(format!("{name} 使用未知协议 {other}，暂不支持"));
                    continue;
                }
            };
            let base_url = provider
                .get("base_url")
                .and_then(toml::Value::as_str)
                .map(expand_env)
                .unwrap_or_default();
            if base_url.trim().is_empty() {
                notes.push(format!("{name} 缺少 base_url"));
                continue;
            }
            let env_key = provider
                .get("env_key")
                .and_then(toml::Value::as_str)
                .unwrap_or_default();
            let env_key_value = if env_key.trim().is_empty() {
                String::new()
            } else {
                env::var(env_key).unwrap_or_default()
            };
            let key = provider
                .get("experimental_bearer_token")
                .and_then(toml::Value::as_str)
                .map(expand_env)
                .filter(|value| !value.trim().is_empty())
                .or_else(|| (!env_key_value.trim().is_empty()).then_some(env_key_value.clone()))
                .or_else(|| (id == "openai").then(|| auth_key.to_string()))
                .unwrap_or_default();
            if key.is_empty()
                && provider
                    .get("requires_openai_auth")
                    .and_then(toml::Value::as_bool)
                    == Some(true)
            {
                account_only = true;
                notes.push(format!("{name} 使用账号登录，未找到可导入的 API Key"));
                continue;
            }
            if key.is_empty() && !is_local_endpoint(&base_url) {
                notes.push(format!(
                    "{name} 未找到 API Key（环境变量 {env_key} 未设置）"
                ));
            }
            let models = models_by_provider.remove(id).unwrap_or_default();
            if models.is_empty() {
                notes.push(format!("{name} 未配置模型；导入后可手动添加模型"));
            }
            providers.push(ProviderConfig {
                id: format!("codex-{id}"),
                name: name.to_string(),
                base_url,
                api_format,
                api_key: key,
                models,
                disabled_models: Vec::new(),
                context_limits: BTreeMap::new(),
                enabled: true,
            });
        }
    }
    PlatformScan {
        platform: Platform::Codex,
        path: Some(path),
        detected: true,
        providers,
        notes,
        account_only,
        error: None,
    }
}

fn scan_antigravity() -> PlatformScan {
    let Some(home) = home_dir() else {
        return empty_scan(Platform::Antigravity);
    };
    let path = env_path("ANTIGRAVITY_CONFIG_DIR")
        .map(|dir| dir.join("config.json"))
        .unwrap_or_else(|| home.join(".gemini").join("config").join("config.json"));
    let app_dir = home.join(".gemini").join("antigravity");
    let value = match read_json_file(&path) {
        Ok(Some(value)) => value,
        Ok(None) => {
            let detected = app_dir.exists();
            return PlatformScan {
                platform: Platform::Antigravity,
                path: Some(path),
                providers: Vec::new(),
                notes: if detected {
                    vec!["反重力只使用 Google 账号登录，未配置企业网关".to_string()]
                } else {
                    Vec::new()
                },
                account_only: detected,
                detected,
                error: None,
            };
        }
        Err(error) => return scan_error(Platform::Antigravity, Some(path), error),
    };
    parse_antigravity_config(&value, path)
}

fn parse_antigravity_config(value: &Value, path: PathBuf) -> PlatformScan {
    let mut notes = Vec::new();
    let Some(gateway) = value.get("gateway") else {
        return PlatformScan {
            platform: Platform::Antigravity,
            path: Some(path),
            providers: Vec::new(),
            notes: vec!["反重力只使用 Google 账号登录，未配置企业网关".to_string()],
            account_only: true,
            detected: true,
            error: None,
        };
    };
    let protocol = gateway
        .get("wireProtocol")
        .and_then(Value::as_str)
        .unwrap_or("genai");
    let api_format = match protocol.to_ascii_lowercase().as_str() {
        "openai" | "openai-chat-completions" => ApiFormat::Openai,
        "anthropic" | "anthropic-messages" => ApiFormat::Anthropic,
        "genai" | "gemini" | "google" => {
            notes.push("反重力网关使用 Gemini 原生协议，暂不支持".to_string());
            return PlatformScan {
                platform: Platform::Antigravity,
                path: Some(path),
                providers: Vec::new(),
                notes,
                account_only: false,
                detected: true,
                error: None,
            };
        }
        other => {
            notes.push(format!("反重力网关协议 {other} 暂不支持"));
            return PlatformScan {
                platform: Platform::Antigravity,
                path: Some(path),
                providers: Vec::new(),
                notes,
                account_only: false,
                detected: true,
                error: None,
            };
        }
    };
    let base_url = gateway
        .get("url")
        .and_then(Value::as_str)
        .map(expand_env)
        .unwrap_or_default();
    if base_url.trim().is_empty() {
        notes.push("反重力网关缺少 URL".to_string());
    }
    let key = gateway
        .get("apiKey")
        .and_then(Value::as_str)
        .map(expand_env)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            gateway
                .get("customHeaders")
                .and_then(Value::as_object)
                .and_then(|headers| {
                    ["x-goog-api-key", "x-api-key", "authorization"]
                        .into_iter()
                        .find_map(|name| {
                            headers
                                .iter()
                                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                                .and_then(|(_, value)| value.as_str())
                                .map(|value| {
                                    expand_env(value.strip_prefix("Bearer ").unwrap_or(value))
                                })
                        })
                })
        })
        .unwrap_or_default();
    if key.is_empty() && !is_local_endpoint(&base_url) {
        notes.push("反重力网关未提供 API Key".to_string());
    }
    if gateway.get("caCertPath").and_then(Value::as_str).is_some() {
        notes.push("反重力网关使用自定义 CA 证书，导入后可能无法完成 TLS 校验".to_string());
    }
    let mut models = Vec::new();
    if let Some(default) = value
        .pointer("/models/defaultModelId")
        .and_then(Value::as_str)
    {
        push_model(&mut models, default);
    }
    if let Some(list) = value.pointer("/models/list").and_then(Value::as_array) {
        for model in list {
            if let Some(id) = model.get("modelId").and_then(Value::as_str) {
                push_model(&mut models, id);
            }
        }
    }
    if let Some(list) = gateway.get("models").and_then(Value::as_array) {
        for model in list {
            if let Some(id) = model
                .as_str()
                .or_else(|| model.get("modelId").and_then(Value::as_str))
            {
                push_model(&mut models, id);
            }
        }
    }
    if models.is_empty() {
        notes.push("反重力网关未配置模型；导入后可手动添加模型".to_string());
    }
    let enabled = gateway
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    PlatformScan {
        platform: Platform::Antigravity,
        path: Some(path),
        providers: if base_url.trim().is_empty() {
            Vec::new()
        } else {
            vec![ProviderConfig {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                base_url,
                api_format,
                api_key: key,
                models,
                disabled_models: Vec::new(),
                context_limits: BTreeMap::new(),
                enabled,
            }]
        },
        notes,
        account_only: false,
        detected: true,
        error: None,
    }
}

fn scan_qoder() -> PlatformScan {
    let mut providers = Vec::new();
    let mut notes = Vec::new();
    let mut locations = Vec::new();
    let mut detected = false;
    let mut error = None;
    for (kind, variable, dir_name) in [
        ("global", "QODER_CONFIG_DIR", ".qoder"),
        ("cn", "QODERCN_CONFIG_DIR", ".qoder-cn"),
    ] {
        let Some(dir) = env_path(variable).or_else(|| home_dir().map(|home| home.join(dir_name)))
        else {
            continue;
        };
        let path = dir.join("settings.json");
        match read_optional_text(&path) {
            Ok(Some(text)) => {
                detected = true;
                locations.push(path.clone());
                match serde_json::from_str::<Value>(&strip_jsonc(
                    text.trim_start_matches('\u{feff}'),
                )) {
                    Ok(value) => parse_qoder_providers(&value, kind, &mut providers, &mut notes),
                    Err(parse_error) => {
                        error = Some(format!("解析 {} 失败：{parse_error}", path.display()));
                    }
                }
            }
            Ok(None) => {
                detected |= dir.exists();
            }
            Err(read_error) => {
                error = Some(read_error);
            }
        }
    }
    PlatformScan {
        platform: Platform::Qoder,
        path: locations.into_iter().next(),
        providers,
        notes,
        account_only: false,
        detected,
        error,
    }
}

fn parse_qoder_providers(
    value: &Value,
    kind: &str,
    output: &mut Vec<ProviderConfig>,
    notes: &mut Vec<String>,
) {
    let Some(providers) = value.get("providers").and_then(Value::as_object) else {
        return;
    };
    for (id, provider) in providers {
        let display_name = provider
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(id);
        let protocol = provider
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("openai");
        let api_format = match protocol.to_ascii_lowercase().as_str() {
            "openai" | "openai-chat-completions" => ApiFormat::Openai,
            "anthropic" | "anthropic-messages" => ApiFormat::Anthropic,
            "openai-responses" | "responses" => {
                notes.push(format!("{display_name} 使用 Responses 协议，暂不支持"));
                continue;
            }
            other => {
                notes.push(format!("{display_name} 使用 {other} 协议，暂不支持"));
                continue;
            }
        };
        let base_url = provider
            .get("baseUrl")
            .and_then(Value::as_str)
            .map(expand_env)
            .unwrap_or_default();
        if base_url.trim().is_empty() {
            notes.push(format!("{display_name} 缺少 baseUrl"));
            continue;
        }
        let key = provider
            .get("apiKey")
            .and_then(Value::as_str)
            .map(expand_env)
            .unwrap_or_default();
        if key.trim().is_empty() && !is_local_endpoint(&base_url) {
            notes.push(format!(
                "{display_name} 未找到 API Key（可能是环境变量引用）"
            ));
        }
        let mut models = Vec::new();
        if let Some(model) = provider.get("model").and_then(Value::as_str) {
            push_model(&mut models, model);
        }
        if let Some(list) = provider.get("models").and_then(Value::as_array) {
            for model in list {
                if let Some(id) = model.get("model").and_then(Value::as_str) {
                    push_model(&mut models, id);
                }
            }
        }
        if models.is_empty() {
            notes.push(format!("{display_name} 未配置模型；导入后可手动添加模型"));
        }
        let (prefix, suffix) = if kind == "cn" {
            ("qoder-cn", "（国内版）")
        } else {
            ("qoder", "")
        };
        output.push(ProviderConfig {
            id: format!("{prefix}-{id}"),
            name: format!("{display_name}{suffix}"),
            base_url,
            api_format,
            api_key: key,
            models,
            disabled_models: Vec::new(),
            context_limits: BTreeMap::new(),
            enabled: provider
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        });
    }
}

fn scan_workbuddy() -> PlatformScan {
    let mut providers = Vec::new();
    let mut notes = Vec::new();
    let mut locations = Vec::new();
    let mut detected = false;
    let mut error = None;
    let mut editions = Vec::new();
    if let Some(dir) = env_path("WORKBUDDY_CONFIG_DIR") {
        editions.push(("cn", dir));
    }
    if let Some(home) = home_dir() {
        editions.push(("cn", home.join(".workbuddy")));
        editions.push(("ai", home.join(".workbuddy-ai")));
    }
    let mut seen = std::collections::HashSet::new();
    for (kind, dir) in editions {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let path = dir.join("models.json");
        match read_optional_text(&path) {
            Ok(Some(text)) => {
                detected = true;
                locations.push(path.clone());
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) => parse_workbuddy_models(&value, kind, &mut providers, &mut notes),
                    Err(parse_error) => {
                        error = Some(format!("解析 {} 失败：{parse_error}", path.display()));
                    }
                }
            }
            Ok(None) => {
                detected |= dir.exists();
            }
            Err(read_error) => {
                error = Some(read_error);
            }
        }
    }
    PlatformScan {
        platform: Platform::WorkBuddy,
        path: locations.into_iter().next(),
        providers,
        notes,
        account_only: false,
        detected,
        error,
    }
}

fn parse_workbuddy_models(
    value: &Value,
    kind: &str,
    output: &mut Vec<ProviderConfig>,
    notes: &mut Vec<String>,
) {
    let top = value.as_object();
    let fallback_url = top
        .and_then(|top| top.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let fallback_key = top
        .and_then(|top| top.get("apiKey"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let fallback_api = top
        .and_then(|top| top.get("api"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let entries = value
        .get("models")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(entries) = entries else {
        return;
    };
    let prefix = if kind == "ai" {
        "workbuddy-ai"
    } else {
        "workbuddy"
    };
    // Group per-model entries by endpoint/protocol because WorkBuddy stores
    // credentials on each model instead of on a provider.
    let mut groups: std::collections::BTreeMap<(String, ApiFormat), (String, Vec<String>, String)> =
        BTreeMap::new();
    for entry in entries {
        let Some(id) = entry
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let url = entry
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or(fallback_url);
        let url = expand_env(url);
        if url.trim().is_empty() {
            notes.push(format!("WorkBuddy 模型 {id} 缺少 URL"));
            continue;
        }
        let api = entry
            .get("api")
            .and_then(Value::as_str)
            .unwrap_or(fallback_api);
        let api_lower = api.to_ascii_lowercase();
        let api_format = if api_lower.contains("anthropic") {
            ApiFormat::Anthropic
        } else if api_lower.contains("responses") || api_lower.contains("gemini") {
            notes.push(format!("WorkBuddy 模型 {id} 使用 {api} 协议，暂不支持"));
            continue;
        } else if api.is_empty()
            || api_lower.contains("openai")
            || api_lower.contains("completions")
        {
            ApiFormat::Openai
        } else {
            notes.push(format!("WorkBuddy 模型 {id} 使用 {api} 协议，暂不支持"));
            continue;
        };
        let vendor = entry
            .get("vendor")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .filter(|vendor| !vendor.trim().is_empty())
            .unwrap_or("WorkBuddy");
        let key = entry
            .get("apiKey")
            .and_then(Value::as_str)
            .unwrap_or(fallback_key);
        let key = expand_env(key);
        if key.trim().is_empty() && !is_local_endpoint(&url) {
            notes.push(format!("WorkBuddy 模型 {id} 未找到 API Key"));
        }
        let (name, models, group_key) = groups
            .entry((url.clone(), api_format))
            .or_insert_with(|| (vendor.to_string(), Vec::new(), key.clone()));
        if name != vendor {
            *name = "WorkBuddy".to_string();
        }
        if group_key.is_empty() {
            *group_key = key;
        }
        if !models.iter().any(|model| model == id) {
            models.push(id.to_string());
        }
    }
    for ((url, api_format), (name, models, key)) in groups {
        output.push(ProviderConfig {
            id: format!("{prefix}-{}", config::slug(&name)),
            name: if kind == "ai" {
                format!("{name} (WorkBuddy AI)")
            } else {
                name
            },
            base_url: url,
            api_format,
            api_key: key,
            models,
            disabled_models: Vec::new(),
            context_limits: BTreeMap::new(),
            enabled: true,
        });
    }
}

fn scan_trae() -> PlatformScan {
    let mut candidates = Vec::new();
    if let Some(dir) = env_path("TRAE_CONFIG_DIR") {
        candidates.push(dir);
    }
    if let Some(home) = home_dir() {
        #[cfg(target_os = "macos")]
        {
            let base = home.join("Library").join("Application Support");
            for name in ["Trae", "Trae CN", "Trae Work", "Trae Work CN"] {
                candidates.push(base.join(name));
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = env_path("APPDATA") {
                for name in ["Trae", "Trae CN", "Trae Work", "Trae Work CN"] {
                    candidates.push(appdata.join(name));
                }
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let base = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            for name in ["Trae", "Trae CN", "Trae Work", "Trae Work CN"] {
                candidates.push(base.join(name));
            }
        }
    }
    let path = candidates.into_iter().find(|path| path.exists());
    let detected = path.is_some();
    PlatformScan {
        platform: Platform::Trae,
        path,
        providers: Vec::new(),
        notes: if detected {
            vec![
                "Trae 使用账号登录，模型清单与凭据由服务端下发，本机没有可导入的 API 供应商配置"
                    .to_string(),
            ]
        } else {
            Vec::new()
        },
        account_only: detected,
        detected,
        error: None,
    }
}

fn empty_scan(platform: Platform) -> PlatformScan {
    PlatformScan {
        platform,
        path: None,
        providers: Vec::new(),
        notes: Vec::new(),
        account_only: false,
        detected: false,
        error: None,
    }
}

fn scan_error(platform: Platform, path: Option<PathBuf>, error: String) -> PlatformScan {
    PlatformScan {
        platform,
        detected: path.as_ref().is_some_and(|path| path.exists()),
        path,
        providers: Vec::new(),
        notes: Vec::new(),
        account_only: false,
        error: Some(error),
    }
}

fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

fn read_optional_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("读取 {} 失败：{error}", path.display())),
    }
}

fn read_json_file(path: &Path) -> Result<Option<Value>, String> {
    let Some(text) = read_optional_text(path)? else {
        return Ok(None);
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map(Some)
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))
}

fn push_model(models: &mut Vec<String>, model: &str) {
    let model = model.trim();
    if !model.is_empty() && !models.iter().any(|current| current == model) {
        models.push(model.to_string());
    }
}

fn expand_env(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let name = &after[..end];
            output.push_str(&env::var(name).unwrap_or_default());
            rest = &after[end + 1..];
        } else {
            output.push_str(&rest[start..]);
            rest = "";
        }
    }
    output.push_str(rest);
    output
}

fn is_local_endpoint(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("127.0.0.1")
        || lower.contains("localhost")
        || lower.contains("0.0.0.0")
        || lower.contains("[::1]")
}

/// Strip comments and trailing commas from JSONC without touching string
/// contents. Qoder writes its settings as JSONC.
fn strip_jsonc(input: &str) -> String {
    let mut without_comments = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            without_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                without_comments.push(ch);
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\n' {
                        without_comments.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = '\0';
                while let Some(next) = chars.next() {
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            _ => without_comments.push(ch),
        }
    }
    remove_trailing_commas(&without_comments)
}

fn remove_trailing_commas(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in input.char_indices() {
        if in_string {
            output.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            output.push(ch);
            continue;
        }
        if ch == ',' {
            let rest = &input[index + 1..];
            let next = rest.chars().find(|ch| !ch.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        output.push(ch);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_jsonc_comments_without_touching_strings() {
        let input = r#"{
            // line comment
            "url": "https://example.test/a//b",
            "items": [1, 2,],
            /* block comment */
            "ok": true,
        }"#;
        let value: Value = serde_json::from_str(&strip_jsonc(input)).unwrap();
        assert_eq!(value["url"], "https://example.test/a//b");
        assert_eq!(value["items"], json!([1, 2]));
        assert_eq!(value["ok"], true);
    }

    #[test]
    fn expands_environment_references() {
        assert_eq!(expand_env("${PATH}"), env::var("PATH").unwrap());
        assert_eq!(expand_env("${OL_IMPORT_TEST_UNSET_VARIABLE}"), "");
        assert_eq!(expand_env("plain"), "plain");
    }

    #[test]
    fn imports_claude_code_env_as_anthropic_provider() {
        let global = json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://relay.test/anthropic",
                "ANTHROPIC_AUTH_TOKEN": "sk-claude",
                "ANTHROPIC_MODEL": "claude-sonnet",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL": "claude-haiku"
            }
        });
        let scan = scan_claude_settings(
            Platform::ClaudeCode,
            PathBuf::from("/tmp/settings.json"),
            Some(global),
            None,
            true,
        );
        assert_eq!(scan.providers.len(), 1);
        let provider = &scan.providers[0];
        assert_eq!(provider.api_format, ApiFormat::Anthropic);
        assert_eq!(provider.api_key, "sk-claude");
        assert_eq!(provider.models, ["claude-sonnet", "claude-haiku"]);
        assert_eq!(
            provider.endpoint(),
            "https://relay.test/anthropic/v1/messages"
        );
        assert!(scan.notes.iter().any(|note| note.contains("AUTH_TOKEN")));
    }

    #[test]
    fn claude_code_account_login_is_reported_not_imported() {
        let global = json!({"env": {}, "apiKeyHelper": "/bin/echo"});
        let scan = scan_claude_settings(
            Platform::ClaudeCode,
            PathBuf::from("/tmp/settings.json"),
            Some(global),
            None,
            true,
        );
        assert!(scan.providers.is_empty());
        assert!(scan.account_only);
    }

    #[test]
    fn parses_qoder_jsonc_providers() {
        let input = r#"{
            // Qoder keeps providers in JSONC
            "providers": {
                "relay": {
                    "displayName": "Relay",
                    "protocol": "anthropic",
                    "baseUrl": "https://relay.test",
                    "apiKey": "sk-qoder",
                    "models": [{"model": "claude-a"}, {"model": "claude-b"},],
                },
                "responses": {
                    "displayName": "Responses",
                    "protocol": "openai-responses",
                    "baseUrl": "https://responses.test",
                    "apiKey": "sk-r",
                    "models": [{"model": "r1"}],
                },
            },
        }"#;
        let value: Value = serde_json::from_str(&strip_jsonc(input)).unwrap();
        let mut providers = Vec::new();
        let mut notes = Vec::new();
        parse_qoder_providers(&value, "global", &mut providers, &mut notes);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].name, "Relay");
        assert_eq!(providers[0].api_format, ApiFormat::Anthropic);
        assert_eq!(providers[0].models, ["claude-a", "claude-b"]);
        assert_eq!(providers[0].endpoint(), "https://relay.test/v1/messages");
        assert!(notes.iter().any(|note| note.contains("Responses")));
    }

    #[test]
    fn parses_codex_chat_providers_and_skips_responses() {
        let text = r#"
model = "gpt-5"
model_provider = "relay"

[model_providers.relay]
name = "Relay"
base_url = "https://relay.test/v1"
env_key = "OL_IMPORT_RELAY_KEY"
wire_api = "chat"

[model_providers.official]
name = "OpenAI"
base_url = "https://api.openai.com/v1"
wire_api = "responses"

[profiles.fast]
model = "relay-fast"
model_provider = "relay"
"#;
        let value: toml::Value = toml::from_str(text).unwrap();
        let scan = parse_codex_config(&value, "", PathBuf::from("/tmp/config.toml"));
        assert_eq!(scan.providers.len(), 1);
        let provider = &scan.providers[0];
        assert_eq!(provider.name, "Relay");
        assert_eq!(provider.api_format, ApiFormat::Openai);
        assert_eq!(provider.models, ["gpt-5", "relay-fast"]);
        assert_eq!(
            provider.endpoint(),
            "https://relay.test/v1/chat/completions"
        );
        assert!(scan.notes.iter().any(|note| note.contains("Responses")));
    }

    #[test]
    fn parses_workbuddy_models_and_groups_by_endpoint() {
        let value = json!({
            "models": [
                {
                    "id": "deepseek-chat",
                    "vendor": "DeepSeek",
                    "url": "https://api.deepseek.com/v1/chat/completions",
                    "apiKey": "sk-deepseek",
                    "api": "openai-completions"
                },
                {
                    "id": "deepseek-reasoner",
                    "vendor": "DeepSeek",
                    "url": "https://api.deepseek.com/v1/chat/completions",
                    "apiKey": "sk-deepseek",
                    "api": "openai-completions"
                },
                {
                    "id": "claude-sonnet",
                    "vendor": "Anthropic",
                    "url": "https://relay.test/anthropic",
                    "apiKey": "sk-claude",
                    "api": "anthropic-messages"
                },
                {
                    "id": "gemini",
                    "vendor": "Gemini",
                    "url": "https://gemini.test",
                    "api": "gemini-native"
                }
            ]
        });
        let mut providers = Vec::new();
        let mut notes = Vec::new();
        parse_workbuddy_models(&value, "cn", &mut providers, &mut notes);
        assert_eq!(providers.len(), 2);
        let deepseek = providers
            .iter()
            .find(|provider| provider.name == "DeepSeek")
            .unwrap();
        assert_eq!(deepseek.models, ["deepseek-chat", "deepseek-reasoner"]);
        assert_eq!(deepseek.api_key, "sk-deepseek");
        assert_eq!(
            deepseek.endpoint(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        let anthropic = providers
            .iter()
            .find(|provider| provider.name == "Anthropic")
            .unwrap();
        assert_eq!(anthropic.api_format, ApiFormat::Anthropic);
        assert!(notes.iter().any(|note| note.contains("gemini-native")));
    }

    #[test]
    fn parses_antigravity_openai_gateway() {
        let value = json!({
            "gateway": {
                "enabled": true,
                "url": "https://gateway.test/v1",
                "wireProtocol": "openai",
                "apiKey": "sk-gateway",
                "customHeaders": {"X-Team": "dev"}
            },
            "models": {
                "defaultModelId": "model-b",
                "list": [{"modelId": "model-a"}, {"modelId": "model-b"}]
            }
        });
        let scan = parse_antigravity_config(&value, PathBuf::from("/tmp/config.json"));
        assert_eq!(scan.providers.len(), 1);
        let provider = &scan.providers[0];
        assert_eq!(provider.api_format, ApiFormat::Openai);
        assert_eq!(provider.api_key, "sk-gateway");
        assert_eq!(provider.models, ["model-b", "model-a"]);
        assert_eq!(
            provider.endpoint(),
            "https://gateway.test/v1/chat/completions"
        );
    }

    #[test]
    fn antigravity_native_gateway_is_reported_not_imported() {
        let value = json!({
            "gateway": {
                "enabled": true,
                "url": "https://gateway.test",
                "wireProtocol": "genai",
                "apiKey": "sk-gateway"
            }
        });
        let scan = parse_antigravity_config(&value, PathBuf::from("/tmp/config.json"));
        assert!(scan.providers.is_empty());
        assert!(scan.notes.iter().any(|note| note.contains("Gemini")));
    }
}
