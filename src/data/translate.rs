//! PDF selection translation.
//!
//! This is a deliberately small adaptation of Zotero PDF Translate: two
//! services, one target language per translation, and no automatic use of the
//! agent's active route. Agent translation only runs after the user explicitly
//! picks a provider/model on the translation settings page.

use std::{fmt::Write as _, sync::atomic::AtomicBool, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{
    agent::{
        ChatMessage,
        config::{AgentConfig, ApiFormat, load_agent},
        llm,
    },
    config::TranslateConfig,
    i18n::tr,
};

pub const SERVICE_AGENT: &str = "agent";
pub const SERVICE_GOOGLE: &str = "google";
pub const MAX_SOURCE_CHARS: usize = 12_000;

const GOOGLE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetLanguage {
    pub code: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
}

pub const TARGET_LANGUAGES: &[TargetLanguage] = &[
    TargetLanguage {
        code: "zh-CN",
        zh: "简体中文",
        en: "Simplified Chinese",
    },
    TargetLanguage {
        code: "zh-TW",
        zh: "繁體中文",
        en: "Traditional Chinese",
    },
    TargetLanguage {
        code: "en",
        zh: "英语",
        en: "English",
    },
    TargetLanguage {
        code: "ja",
        zh: "日语",
        en: "Japanese",
    },
    TargetLanguage {
        code: "ko",
        zh: "韩语",
        en: "Korean",
    },
    TargetLanguage {
        code: "fr",
        zh: "法语",
        en: "French",
    },
    TargetLanguage {
        code: "de",
        zh: "德语",
        en: "German",
    },
    TargetLanguage {
        code: "es",
        zh: "西班牙语",
        en: "Spanish",
    },
    TargetLanguage {
        code: "ru",
        zh: "俄语",
        en: "Russian",
    },
    TargetLanguage {
        code: "pt",
        zh: "葡萄牙语",
        en: "Portuguese",
    },
];

pub fn target_language(code: &str) -> &'static TargetLanguage {
    TARGET_LANGUAGES
        .iter()
        .find(|language| language.code == code.trim())
        .unwrap_or(&TARGET_LANGUAGES[0])
}

pub fn language_label(code: &str) -> &'static str {
    let language = target_language(code);
    if crate::i18n::is_zh() {
        language.zh
    } else {
        language.en
    }
}

pub fn target_label(code: &str) -> String {
    let language = target_language(code);
    format!("{} ({})", language_label(code), language.code)
}

/// A resolved, *explicit* agent route. Deliberately not built from
/// `AgentConfig::active_route`: the agent's current model must not become the
/// translation default behind the user's back.
#[derive(Clone, Debug)]
pub struct AgentRoute {
    pub provider_name: String,
    pub model: String,
    pub endpoint: String,
    pub api_key: String,
    pub api_format: ApiFormat,
}

pub fn explicit_agent_route(agent: &AgentConfig, settings: &TranslateConfig) -> Result<AgentRoute> {
    if settings.service.trim() != SERVICE_AGENT {
        bail!("当前翻译服务不是 Agent 模型");
    }
    let provider_id = settings.provider_id.trim();
    if provider_id.is_empty() {
        bail!(tr!(
            "尚未选择翻译模型，请先在「工具 → 划词翻译」中选择",
            "No translation model selected. Choose one in Tools → Selection translation."
        ));
    }
    let provider = agent
        .providers
        .iter()
        .find(|provider| provider.id == provider_id)
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr!(
                    format!("Agent 供应商 {provider_id} 已不存在"),
                    format!("Agent provider {provider_id} no longer exists")
                )
            )
        })?;
    if !provider.enabled {
        bail!(tr!(
            "所选 Agent 供应商已停用",
            "The selected agent provider is disabled"
        ));
    }
    let model = settings.model.trim();
    if model.is_empty() {
        bail!(tr!(
            "尚未选择翻译模型，请先在「工具 → 划词翻译」中选择",
            "No translation model selected. Choose one in Tools → Selection translation."
        ));
    }
    if !provider.models.iter().any(|candidate| candidate == model) {
        bail!(tr!(
            format!("模型 {model} 已不在该供应商的模型列表中"),
            format!("Model {model} is no longer offered by that provider")
        ));
    }
    if !provider.model_enabled(model) {
        bail!(tr!(
            format!("模型 {model} 已停用，请在模型设置中启用"),
            format!("Model {model} is disabled; enable it in Settings → Models")
        ));
    }
    Ok(AgentRoute {
        provider_name: provider.name.clone(),
        model: model.to_string(),
        endpoint: provider.endpoint(),
        api_key: provider.api_key.clone(),
        api_format: provider.api_format,
    })
}

/// Check whether a translation could run without making a request.
pub fn validate(settings: &TranslateConfig) -> Result<()> {
    match settings.service.trim() {
        "" => bail!(tr!(
            "尚未选择翻译服务，请先在「工具 → 划词翻译」中选择",
            "No translation service selected. Choose one in Tools → Selection translation."
        )),
        SERVICE_AGENT => {
            let agent = load_agent();
            explicit_agent_route(&agent, settings).map(|_| ())
        }
        SERVICE_GOOGLE => Ok(()),
        other => bail!(tr!(
            format!("未知的翻译服务：{other}"),
            format!("Unknown translation service: {other}")
        )),
    }
}

pub fn engine_label(settings: &TranslateConfig) -> String {
    match settings.service.trim() {
        SERVICE_AGENT if !settings.model.trim().is_empty() => settings.model.trim().to_string(),
        SERVICE_AGENT => tr!("Agent 模型", "Agent model").to_string(),
        SERVICE_GOOGLE => tr!("Google 翻译", "Google Translate").to_string(),
        _ => tr!("未选择", "Not selected").to_string(),
    }
}

/// Translate one selected passage. Network work happens on the caller's
/// background executor; this function is synchronous and must not run on the UI
/// thread.
pub fn translate(settings: &TranslateConfig, text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        bail!(tr!("没有可翻译的文字", "No text to translate"));
    }
    if text.chars().count() > MAX_SOURCE_CHARS {
        bail!(tr!(
            format!("选中文字超过 {MAX_SOURCE_CHARS} 个字符，请分段翻译"),
            format!(
                "The selection exceeds {MAX_SOURCE_CHARS} characters. Translate it in smaller parts."
            )
        ));
    }
    match settings.service.trim() {
        SERVICE_AGENT => {
            let agent = load_agent();
            let route = explicit_agent_route(&agent, settings)?;
            translate_with_agent(&route, settings, text)
        }
        SERVICE_GOOGLE => translate_with_google(settings, text),
        "" => bail!(tr!(
            "尚未选择翻译服务，请先在「工具 → 划词翻译」中选择",
            "No translation service selected. Choose one in Tools → Selection translation."
        )),
        other => bail!(tr!(
            format!("未知的翻译服务：{other}"),
            format!("Unknown translation service: {other}")
        )),
    }
}

fn translate_with_agent(
    route: &AgentRoute,
    settings: &TranslateConfig,
    text: &str,
) -> Result<String> {
    if route.api_format == ApiFormat::Anthropic {
        let cancel = AtomicBool::new(false);
        let result = llm::stream_chat_anthropic(
            &route.provider_name,
            &route.endpoint,
            &route.api_key,
            &route.model,
            &build_system_prompt(settings),
            &[ChatMessage::user(text)],
            &[],
            &cancel,
            |_| {},
        )?;
        let content = result.content.trim().to_string();
        if content.is_empty() {
            bail!(tr!(
                "模型没有返回翻译内容",
                "The model returned an empty translation"
            ));
        }
        return Ok(content);
    }
    let body = json!({
        "model": route.model,
        "messages": [
            {"role": "system", "content": build_system_prompt(settings)},
            {"role": "user", "content": text},
        ],
        "temperature": 0.1,
        "stream": false,
    });
    let mut request = http_agent(crate::net::agent_proxy())
        .post(&route.endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    if !route.api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", route.api_key.trim()));
    }
    let mut response = request
        .send_json(&body)
        .with_context(|| format!("请求 {} · {}", route.provider_name, route.model))?;
    let status = response.status();
    let raw = response.body_mut().read_to_string().unwrap_or_default();
    if !status.is_success() {
        bail!(
            "{} 返回 HTTP {}：{}",
            route.provider_name,
            status.as_u16(),
            upstream_error(&raw)
        );
    }
    let value: Value = serde_json::from_str(&raw).context("解析模型翻译响应失败")?;
    if let Some(error) = value.get("error") {
        bail!("{}", upstream_error(&error.to_string()));
    }
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if content.is_empty() {
        bail!(tr!(
            "模型没有返回翻译内容",
            "The model returned an empty translation"
        ));
    }
    Ok(content)
}

fn build_system_prompt(settings: &TranslateConfig) -> String {
    let language = target_language(&settings.target_lang);
    let mut prompt = format!(
        "You are a precise academic translator. Translate the user's selected PDF text into {} ({}). Preserve LaTeX math and commands, citation markers, URLs, code, symbols and proper nouns. Prefer clear academic prose. Output only the translation: no preface, notes or surrounding quotes.",
        language.en, language.code
    );
    let custom = settings.custom_prompt.trim();
    if !custom.is_empty() {
        prompt.push_str("\n\nAdditional instruction from the user: ");
        prompt.push_str(custom);
    }
    prompt
}

fn translate_with_google(settings: &TranslateConfig, text: &str) -> Result<String> {
    let url = format!(
        "{GOOGLE_ENDPOINT}?client=gtx&sl=auto&tl={}&dt=t&q={}",
        url_encode(&settings.target_lang),
        url_encode(text)
    );
    let mut response = http_agent(crate::net::app_proxy())
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .context("请求 Google 翻译失败")?;
    let status = response.status();
    let raw = response.body_mut().read_to_string().unwrap_or_default();
    if !status.is_success() {
        bail!(
            "Google 翻译返回 HTTP {}：{}",
            status.as_u16(),
            upstream_error(&raw)
        );
    }
    parse_google_response(&raw)
}

fn parse_google_response(raw: &str) -> Result<String> {
    let value: Value = serde_json::from_str(raw).context("解析 Google 翻译响应失败")?;
    let segments = value
        .get(0)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Google 翻译响应格式异常"))?;
    let mut translated = String::new();
    for segment in segments {
        if let Some(piece) = segment.get(0).and_then(Value::as_str) {
            translated.push_str(piece);
        }
    }
    if translated.trim().is_empty() {
        bail!(tr!(
            "Google 翻译没有返回内容",
            "Google Translate returned an empty translation"
        ));
    }
    Ok(translated.trim().to_string())
}

fn http_agent(proxy: Option<ureq::Proxy>) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .proxy(proxy)
        .user_agent("OpenLiterature/0.1 (selection-translate)")
        .build();
    ureq::Agent::new_with_config(config)
}

fn upstream_error(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "empty error response".to_string();
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        for path in ["/error/message", "/message", "/error"] {
            if let Some(message) = value.pointer(path).and_then(Value::as_str)
                && !message.is_empty()
            {
                return message.to_string();
            }
        }
    }
    let mut output: String = trimmed.chars().take(400).collect();
    if trimmed.chars().count() > 400 {
        output.push('…');
    }
    output
}

fn url_encode(text: &str) -> String {
    let mut output = String::with_capacity(text.len() * 3);
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(*byte as char);
            }
            _ => {
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::config::ProviderConfig;
    use std::collections::BTreeMap;

    fn provider(id: &str, models: &[&str]) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            name: format!("{id} provider"),
            base_url: format!("https://{id}.example/v1"),
            api_key: format!("{id}-secret"),
            models: models.iter().map(|model| (*model).into()).collect(),
            disabled_models: Vec::new(),
            api_format: ApiFormat::Openai,
            context_limits: BTreeMap::new(),
            enabled: true,
        }
    }

    #[test]
    fn default_config_selects_no_service_or_model() {
        let config = TranslateConfig::default();
        assert!(config.service.is_empty());
        assert!(config.provider_id.is_empty());
        assert!(config.model.is_empty());
        assert_eq!(config.target_lang, "zh-CN");
        assert!(!config.auto_translate);
    }

    #[test]
    fn older_configs_without_translate_fields_keep_the_default_route() {
        let config: TranslateConfig = serde_json::from_str("{\"target_lang\":\"en\"}").unwrap();
        assert!(config.service.is_empty());
        assert!(config.provider_id.is_empty());
        assert!(config.model.is_empty());
        assert_eq!(config.target_lang, "en");
        assert!(!config.auto_translate);
        assert!(config.show_original);
    }

    #[test]
    fn explicit_route_never_borrows_the_agent_active_model() {
        let agent = AgentConfig {
            providers: vec![provider("first", &["a"]), provider("second", &["b"])],
            active_provider: Some("second".into()),
            active_model: Some("b".into()),
            ..AgentConfig::default()
        };
        let mut settings = TranslateConfig {
            service: SERVICE_AGENT.into(),
            provider_id: "first".into(),
            model: "a".into(),
            ..TranslateConfig::default()
        };
        let route = explicit_agent_route(&agent, &settings).unwrap();
        assert_eq!(route.model, "a");

        settings.provider_id.clear();
        settings.model.clear();
        assert!(explicit_agent_route(&agent, &settings).is_err());
        settings.service.clear();
        assert!(explicit_agent_route(&agent, &settings).is_err());
    }

    #[test]
    fn stale_or_disabled_selection_is_rejected() {
        let mut second = provider("second", &["b"]);
        second.enabled = false;
        let agent = AgentConfig {
            providers: vec![provider("first", &["a"]), second],
            ..AgentConfig::default()
        };
        let settings = TranslateConfig {
            service: SERVICE_AGENT.into(),
            provider_id: "first".into(),
            model: "missing".into(),
            ..TranslateConfig::default()
        };
        assert!(explicit_agent_route(&agent, &settings).is_err());
        let settings = TranslateConfig {
            service: SERVICE_AGENT.into(),
            provider_id: "second".into(),
            model: "b".into(),
            ..TranslateConfig::default()
        };
        assert!(explicit_agent_route(&agent, &settings).is_err());
    }

    #[test]
    fn agent_prompt_contains_target_and_custom_instruction() {
        let settings = TranslateConfig {
            service: SERVICE_AGENT.into(),
            target_lang: "ja".into(),
            custom_prompt: "Prefer formal tone".into(),
            ..TranslateConfig::default()
        };
        let prompt = build_system_prompt(&settings);
        assert!(prompt.contains("Japanese (ja)"));
        assert!(prompt.contains("Prefer formal tone"));
        assert!(prompt.contains("Output only the translation"));
    }

    #[test]
    fn parses_and_joins_google_segments() {
        let raw =
            r#"[[["你好，","Hello, ",null,null,10],["世界","world",null,null,10]],null,"en"]"#;
        assert_eq!(parse_google_response(raw).unwrap(), "你好，世界");
    }

    #[test]
    fn google_errors_and_empty_segments_are_reported() {
        assert!(parse_google_response("not json").is_err());
        assert!(parse_google_response("[[],null,\"en\"]").is_err());
    }

    #[test]
    fn url_encoding_handles_unicode_and_reserved_characters() {
        assert_eq!(url_encode("a b&c"), "a%20b%26c");
        assert_eq!(url_encode("中文"), "%E4%B8%AD%E6%96%87");
    }

    #[test]
    fn unknown_target_falls_back_to_simplified_chinese() {
        assert_eq!(target_language("xx").code, "zh-CN");
        assert_eq!(target_language("ja").code, "ja");
    }
}
