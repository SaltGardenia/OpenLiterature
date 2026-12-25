//! CocoTranslate cloud PDF translation.
//!
//! The API flow mirrors the MIT-licensed Zotero plugin at
//! <https://github.com/iftechio/zotero-cocotranslate>: browser login with PKCE,
//! direct PDF upload to object storage, a queued translation task, then signed
//! downloads for the bilingual (`dual`) and translated-only (`mono`) PDFs.
//!
//! Access and refresh tokens are machine-local secrets and are stored through
//! [`crate::config::save_coco_session`]. They never enter workspace config.

use std::{
    collections::BTreeMap,
    fmt,
    io::{Read as _, Write as _},
    net::{Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

pub const SITE_URL: &str = "https://cocotranslate.com";
const API_ROOT: &str = "https://cocotranslate.com/api/v1";
const APP_ID: &str = "ZOTERO";
const USER_AGENT: &str = "OpenLiterature (CocoTranslate)";
const CALLBACK_PATH: &str = "/coco/auth";
pub const MAX_PAGES: usize = 150;
pub const MAX_UPLOAD_BYTES: usize = 100 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default)]
    pub access_token_expires_at: Option<String>,
    #[serde(default)]
    pub refresh_token_expires_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CocoError {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub details: Value,
}

impl CocoError {
    pub fn is_network(&self) -> bool {
        self.status == 0
    }

    pub fn is_auth(&self) -> bool {
        self.status == 401
    }

    pub fn is_quota(&self) -> bool {
        self.status == 402
    }

    pub fn is_model_locked(&self) -> bool {
        self.status == 403
    }

    pub fn is_page_limit(&self) -> bool {
        self.code == "PAGE_LIMIT_EXCEEDED"
    }

    pub fn is_parse(&self) -> bool {
        self.code == "PDF_PARSE_ERROR"
    }

    pub fn is_too_large(&self) -> bool {
        self.status == 413 || self.code == "FILE_TOO_LARGE"
    }
}

impl fmt::Display for CocoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.code.is_empty() {
            write!(f, "{}", self.message)
        } else if self.message.is_empty() {
            write!(f, "{}", self.code)
        } else {
            write!(f, "{}（{}）", self.message, self.code)
        }
    }
}

impl std::error::Error for CocoError {}

#[derive(Debug, Deserialize)]
struct Envelope {
    success: Option<bool>,
    #[serde(default)]
    data: Value,
    error: Option<ApiErrorBody>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    code: Option<String>,
    message: Option<String>,
    #[serde(default)]
    details: Value,
}

fn parse_envelope(status: u16, text: &str) -> Result<Value, CocoError> {
    let parsed = serde_json::from_str::<Envelope>(text).unwrap_or(Envelope {
        success: Some(status >= 200 && status < 300),
        data: Value::Null,
        error: None,
    });
    if !(200..300).contains(&status) || parsed.success == Some(false) {
        let error = parsed.error.unwrap_or(ApiErrorBody {
            code: None,
            message: None,
            details: Value::Null,
        });
        return Err(CocoError {
            status,
            code: error.code.unwrap_or_else(|| {
                if status >= 500 {
                    "SERVICE_UNAVAILABLE".to_string()
                } else {
                    "UNKNOWN_ERROR".to_string()
                }
            }),
            message: error
                .message
                .unwrap_or_else(|| format!("CocoTranslate HTTP {status}")),
            details: error.details,
        });
    }
    Ok(parsed.data)
}

fn refresh_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .proxy(crate::net::app_proxy())
        .user_agent(USER_AGENT)
        .build();
    ureq::Agent::new_with_config(config)
}

pub struct Client {
    agent: ureq::Agent,
    tokens: Tokens,
}

impl Client {
    pub fn from_stored() -> Result<Option<Self>> {
        let Some(raw) = crate::config::coco_session()? else {
            return Ok(None);
        };
        let tokens: Tokens =
            serde_json::from_str(&raw).context("parsing the CocoTranslate session")?;
        Ok(Some(Self {
            agent: http_agent(),
            tokens,
        }))
    }

    pub fn new(tokens: Tokens) -> Self {
        Self {
            agent: http_agent(),
            tokens,
        }
    }

    pub fn public() -> Self {
        Self::new(Tokens {
            access_token: String::new(),
            refresh_token: String::new(),
            access_token_expires_at: None,
            refresh_token_expires_at: None,
        })
    }

    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    pub fn save(&self) -> Result<()> {
        let raw = serde_json::to_string(&self.tokens)?;
        crate::config::save_coco_session(&raw)
    }

    pub fn fetch_plans(&self) -> Result<Plans> {
        let data = self.public_request("GET", "/subscription/plans", None)?;
        Ok(serde_json::from_value(data).context("parsing CocoTranslate plans")?)
    }

    pub fn fetch_account(&mut self) -> Result<Account> {
        let profile: Profile =
            serde_json::from_value(self.request("GET", "/user/users/me", None)?)
                .context("parsing the CocoTranslate profile")?;
        let subscription: Option<Subscription> =
            serde_json::from_value(self.request("GET", "/subscription/me", None)?)
                .ok()
                .and_then(|value: SubscriptionEnvelope| value.subscription);
        let usage: Usage =
            serde_json::from_value(self.request("GET", "/subscription/usage", None)?)
                .unwrap_or_default();
        Ok(Account {
            profile,
            subscription,
            usage,
        })
    }

    pub fn logout(&mut self) {
        let _ = self.request("POST", "/auth/logout", Some(json!({})));
        let _ = crate::config::clear_coco_session();
    }

    pub fn refresh(&mut self) -> Result<()> {
        let refresh_token = self.tokens.refresh_token.clone();
        let data = match self.public_request(
            "POST",
            "/auth/token/refresh",
            Some(json!({ "refreshToken": refresh_token })),
        ) {
            Ok(data) => data,
            Err(error) => {
                // 4xx means the refresh token is expired, revoked or was already
                // rotated; keep the stored session only for transient failures.
                if !error.is_network() && error.status < 500 {
                    let _ = crate::config::clear_coco_session();
                }
                return Err(error.into());
            }
        };
        let tokens: Tokens =
            serde_json::from_value(data).context("parsing refreshed CocoTranslate tokens")?;
        self.tokens = tokens;
        self.save()
    }

    /// Refresh tokens rotate on every use and replaying an old one revokes the
    /// whole session. Serialize refreshes across concurrent jobs and reuse a
    /// token another client already stored.
    fn refresh_serialized(&mut self) -> Result<()> {
        let _guard = refresh_lock()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        match Self::from_stored() {
            Ok(Some(stored)) if stored.tokens.access_token != self.tokens.access_token => {
                self.tokens = stored.tokens;
                Ok(())
            }
            Ok(None) => bail!("CocoTranslate 登录已失效，请重新登录"),
            _ => self.refresh(),
        }
    }

    fn request(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        match self.authed_request(method, path, body.clone(), true) {
            Ok(value) => Ok(value),
            Err(error) if error.is_auth() => {
                self.refresh_serialized().map_err(|refresh| {
                    anyhow!("CocoTranslate 登录已过期，请重新登录（{}）", refresh)
                })?;
                self.authed_request(method, path, body, false)
                    .map_err(Into::into)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn authed_request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        allow_auth: bool,
    ) -> Result<Value, CocoError> {
        let url = format!("{API_ROOT}{path}");
        let mut response = if method == "GET" {
            let mut request = self.agent.get(&url);
            request = request
                .header("X-App-Id", APP_ID)
                .header("X-App-Version", env!("CARGO_PKG_VERSION"));
            if allow_auth {
                request = request.header(
                    "Authorization",
                    format!("Bearer {}", self.tokens.access_token),
                );
            }
            request
                .call()
                .map_err(|error| network_error(error.to_string()))?
        } else if method == "POST" {
            let mut request = self.agent.post(&url);
            request = request
                .header("X-App-Id", APP_ID)
                .header("X-App-Version", env!("CARGO_PKG_VERSION"))
                .header("Content-Type", "application/json");
            if allow_auth {
                request = request.header(
                    "Authorization",
                    format!("Bearer {}", self.tokens.access_token),
                );
            }
            request
                .send_json(body.unwrap_or(Value::Null))
                .map_err(|error| network_error(error.to_string()))?
        } else {
            return Err(network_error(format!("unsupported method {method}")));
        };
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        parse_envelope(status, &text).map_err(Into::into)
    }

    fn public_request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, CocoError> {
        self.authed_request(method, path, body, false)
    }

    pub fn upload(&mut self, filename: &str, bytes: &[u8]) -> Result<String> {
        if bytes.len() > MAX_UPLOAD_BYTES {
            bail!(
                "PDF 超过椰子翻译的 {} MB 大小限制",
                MAX_UPLOAD_BYTES / (1024 * 1024)
            );
        }
        let intent: UploadIntent = serde_json::from_value(self.request(
            "POST",
            "/pdf/uploads/intent",
            Some(json!({
                "filename": filename,
                "fileSize": bytes.len(),
            })),
        )?)
        .context("parsing the CocoTranslate upload intent")?;
        if intent.mode == "single" {
            let url = intent
                .upload_url
                .as_deref()
                .ok_or_else(|| anyhow!("椰子翻译没有返回上传地址"))?;
            self.put_signed(url, &intent.headers, bytes)?;
        } else {
            let upload_id = intent
                .upload_id
                .as_deref()
                .ok_or_else(|| anyhow!("椰子翻译没有返回分片上传 ID"))?;
            let part_size = intent
                .part_size_bytes
                .filter(|size| *size > 0)
                .ok_or_else(|| anyhow!("椰子翻译没有返回分片大小"))?;
            if intent.parts.is_empty() {
                bail!("椰子翻译没有返回分片上传地址");
            }
            let mut parts = intent.parts;
            parts.sort_by_key(|part| part.part_number);
            let mut completed = Vec::with_capacity(parts.len());
            for part in parts {
                let start = (part.part_number.saturating_sub(1)) * part_size;
                let end = (start + part_size).min(bytes.len());
                if start >= bytes.len() {
                    continue;
                }
                let etag = self.put_signed(&part.url, &intent.headers, &bytes[start..end])?;
                let etag = etag.ok_or_else(|| anyhow!("椰子翻译分片上传没有返回 ETag"))?;
                completed.push(json!({
                    "partNumber": part.part_number,
                    "etag": etag,
                }));
            }
            self.request(
                "POST",
                "/pdf/uploads/complete",
                Some(json!({
                    "objectKey": intent.object_key,
                    "uploadId": upload_id,
                    "parts": completed,
                })),
            )?;
        }
        Ok(intent.object_key)
    }

    fn put_signed(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
        bytes: &[u8],
    ) -> Result<Option<String>> {
        let mut request = self.agent.put(url);
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("content-length") || name.eq_ignore_ascii_case("host") {
                continue;
            }
            request = request.header(name, value);
        }
        let mut response = request
            .send(bytes)
            .map_err(|error| anyhow!("上传 PDF 到椰子翻译失败：{error}"))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            bail!(
                "上传 PDF 到椰子翻译失败（HTTP {status}）：{}",
                truncate(&text)
            );
        }
        Ok(response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string))
    }

    pub fn create_task(
        &mut self,
        object_key: &str,
        filename: &str,
        target_lang: &str,
        model: &str,
        output: &str,
    ) -> Result<Task> {
        let mut config = json!({
            "sourceLang": "auto",
            "targetLang": target_lang,
            "model": model,
        });
        if output == "mono" {
            config["noDual"] = json!(true);
        } else if output == "dual" {
            config["noMono"] = json!(true);
        }
        let data = self.request(
            "POST",
            "/pdf/tasks",
            Some(json!({
                "objectKey": object_key,
                "filename": filename,
                "config": config,
            })),
        )?;
        Ok(serde_json::from_value(data).context("parsing the CocoTranslate task")?)
    }

    pub fn get_task(&mut self, task_id: &str) -> Result<Task> {
        let data = self.request(
            "GET",
            &format!("/pdf/task/{}", urlencoding(id_segment(task_id))),
            None,
        )?;
        Ok(serde_json::from_value(data).context("parsing the CocoTranslate task")?)
    }

    pub fn download(
        &mut self,
        task_id: &str,
        mode: &str,
        destination: &Path,
        source_name: &str,
    ) -> Result<PathBuf> {
        let data = self.request(
            "GET",
            &format!(
                "/pdf/task/{}/download/{}",
                urlencoding(id_segment(task_id)),
                mode
            ),
            None,
        )?;
        let ticket: DownloadTicket =
            serde_json::from_value(data).context("parsing the CocoTranslate download ticket")?;
        let download_url =
            if ticket.url.starts_with("http://") || ticket.url.starts_with("https://") {
                ticket.url
            } else if ticket.url.starts_with('/') {
                format!("{SITE_URL}{}", ticket.url)
            } else {
                format!("{SITE_URL}/{}", ticket.url)
            };
        let mut response = self
            .agent
            .get(&download_url)
            .call()
            .map_err(|error| anyhow!("下载椰子翻译结果失败：{error}"))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            bail!("下载椰子翻译结果失败（HTTP {status}）：{}", truncate(&text));
        }
        let filename = response
            .headers()
            .get("content-disposition")
            .and_then(|value| value.to_str().ok())
            .and_then(content_disposition_filename)
            .unwrap_or_else(|| result_filename(source_name, mode));
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD_BYTES)
            .read_to_vec()
            .context("reading the CocoTranslate result")?;
        std::fs::create_dir_all(destination)
            .with_context(|| format!("creating {}", destination.display()))?;
        let path = destination.join(safe_filename(&filename));
        std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }
}

fn id_segment(value: &str) -> &str {
    value.trim()
}

fn urlencoding(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn network_error(message: String) -> CocoError {
    CocoError {
        status: 0,
        code: "NETWORK_ERROR".to_string(),
        message,
        details: Value::Null,
    }
}

fn truncate(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > 300 {
        format!("{}…", text.chars().take(300).collect::<String>())
    } else {
        text.to_string()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadIntent {
    object_key: String,
    mode: String,
    upload_url: Option<String>,
    upload_id: Option<String>,
    part_size_bytes: Option<usize>,
    #[serde(default)]
    parts: Vec<UploadPart>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadPart {
    part_number: usize,
    url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadTicket {
    url: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuePosition {
    pub position: usize,
    pub total_waiting: usize,
    pub estimated_wait_time: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub progress: f64,
    pub file_name: String,
    pub page_count: Option<usize>,
    pub error_code: Option<String>,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default)]
    pub max_retries: u32,
    pub queue_position: Option<QueuePosition>,
}

impl Task {
    pub fn progress_percent(&self) -> u8 {
        self.progress.clamp(0.0, 100.0) as u8
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub nickname: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub plan_key: String,
    pub status: String,
    pub is_active: bool,
    #[serde(default)]
    pub is_first_week: bool,
    pub current_period_end: String,
    #[serde(default)]
    pub cancel_at_period_end: bool,
}

#[derive(Debug, Deserialize)]
struct SubscriptionEnvelope {
    subscription: Option<Subscription>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageBucket {
    pub tier: String,
    pub quota: Option<u64>,
    #[serde(default)]
    pub used: u64,
    pub remaining: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub plan_key: String,
    #[serde(default)]
    pub buckets: Vec<UsageBucket>,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub profile: Profile,
    pub subscription: Option<Subscription>,
    pub usage: Usage,
}

impl Account {
    pub fn display_name(&self) -> &str {
        self.profile
            .nickname
            .as_deref()
            .or(self.profile.email.as_deref())
            .or(self.profile.phone.as_deref())
            .unwrap_or("CocoTranslate")
    }

    pub fn plan_key(&self) -> &str {
        self.subscription
            .as_ref()
            .map(|subscription| subscription.plan_key.as_str())
            .unwrap_or("free")
    }

    pub fn is_active(&self) -> bool {
        self.subscription
            .as_ref()
            .is_some_and(|subscription| subscription.is_active)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub model_id: String,
    pub display_name: String,
    pub quota_tier: String,
    #[serde(default)]
    pub free_grant: bool,
    pub availability: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plans {
    #[serde(default)]
    pub skus: Vec<PlanSku>,
    pub default_model_id: Option<String>,
    #[serde(default)]
    pub showcase_models: Vec<Model>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSku {
    pub plan_key: String,
    #[serde(default)]
    pub accessible_tiers: Vec<String>,
}

impl Plans {
    pub fn default_model(&self) -> String {
        self.default_model_id
            .clone()
            .or_else(|| {
                self.showcase_models
                    .first()
                    .map(|model| model.model_id.clone())
            })
            .unwrap_or_else(|| "gpt-6-luna".to_string())
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.showcase_models
            .iter()
            .find(|model| model.model_id == id)
    }
}

pub struct LoginStart {
    pub url: String,
    pub verifier: String,
    pub state: String,
    pub receiver: async_channel::Receiver<LoginOutcome>,
}

#[derive(Clone, Debug)]
pub enum LoginOutcome {
    Code(String),
    Denied(String),
}

pub fn begin_login(locale: &str) -> Result<LoginStart> {
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let challenge = challenge_for(&verifier);
    let state = Uuid::new_v4().simple().to_string();

    let listener =
        TcpListener::bind(("127.0.0.1", 0)).context("starting the CocoTranslate login listener")?;
    listener
        .set_nonblocking(true)
        .context("configuring the CocoTranslate login listener")?;
    let port = listener
        .local_addr()
        .context("reading the CocoTranslate login listener address")?
        .port();
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}?state={state}");
    let mut url = Url::parse(&format!("{SITE_URL}/{locale}/auth/authorize"))
        .context("building the CocoTranslate login URL")?;
    url.query_pairs_mut()
        .append_pair("redirect_uri", &redirect)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");

    let (sender, receiver) = async_channel::bounded(1);
    let expected_state = state.clone();
    thread::spawn(move || {
        let deadline = Instant::now() + LOGIN_TIMEOUT;
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Some(outcome) = handle_callback(stream, &expected_state) {
                        let _ = sender.send_blocking(outcome);
                        break;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(_) => break,
            }
        }
    });

    Ok(LoginStart {
        url: url.to_string(),
        verifier,
        state,
        receiver,
    })
}

pub fn exchange_code(code: &str, verifier: &str) -> Result<Tokens> {
    let client = Client::public();
    let data = client.public_request(
        "POST",
        "/auth/code/exchange",
        Some(json!({
            "code": code,
            "codeVerifier": verifier,
        })),
    )?;
    serde_json::from_value(data).context("parsing CocoTranslate login tokens")
}

fn handle_callback(mut stream: TcpStream, expected_state: &str) -> Option<LoginOutcome> {
    // The listener is non-blocking so it can be polled with a deadline, but the
    // accepted socket must block while it reads the browser's request.
    stream.set_nonblocking(false).ok();
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut buffer = [0_u8; 8192];
    let read = stream.read(&mut buffer).ok()?;
    if read == 0 {
        return None;
    }
    let request = String::from_utf8_lossy(&buffer[..read]);
    let target = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or_default();
    let Some((path, query)) = target.split_once('?') else {
        respond(stream, 404, "未找到登录回调", "Not found");
        return None;
    };
    if path != CALLBACK_PATH {
        respond(stream, 404, "未找到登录回调", "Not found");
        return None;
    }
    let mut state = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "state" => state = Some(value.into_owned()),
            "auth_code" => code = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }
    if state.as_deref() != Some(expected_state) {
        respond(stream, 400, "登录请求已过期", "Login request expired");
        return None;
    }
    if let Some(error) = error {
        respond(stream, 200, "登录已取消", "Login cancelled");
        return Some(LoginOutcome::Denied(error));
    }
    let Some(code) = code.filter(|code| !code.is_empty()) else {
        respond(stream, 400, "登录未完成", "Login was not completed");
        return None;
    };
    respond(
        stream,
        200,
        "登录成功，可以关闭此页面并回到 OpenLiterature。",
        "Signed in. You can close this page and return to OpenLiterature.",
    );
    Some(LoginOutcome::Code(code))
}

fn respond(mut stream: TcpStream, status: u16, zh: &str, en: &str) {
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{zh}</title></head><body style=\"font:16px/1.6 -apple-system,BlinkMacSystemFont,'PingFang SC','Segoe UI',sans-serif;display:grid;place-items:center;min-height:85vh;margin:0;color:#1d1d1f;background:#f6f6f4\"><main style=\"text-align:center\"><h1 style=\"font-size:20px\">{zh}</h1><p style=\"color:#666\">{en}</p></main></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        if status == 200 { "OK" } else { "Bad Request" },
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

fn challenge_for(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn result_filename(source_name: &str, mode: &str) -> String {
    let stem = Path::new(source_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("paper");
    format!("{stem}-{mode}.pdf")
}

fn safe_filename(name: &str) -> String {
    let mut cleaned = name
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect::<String>();
    cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        return "translation.pdf".to_string();
    }
    const MAX: usize = 150;
    if cleaned.chars().count() > MAX {
        let suffix = cleaned
            .rfind('-')
            .map(|index| cleaned[index..].to_string())
            .filter(|suffix| suffix.ends_with(".pdf"))
            .unwrap_or_default();
        let keep = MAX.saturating_sub(suffix.len());
        cleaned = format!(
            "{}{}",
            cleaned.chars().take(keep).collect::<String>(),
            suffix
        );
    }
    cleaned
}

fn content_disposition_filename(value: &str) -> Option<String> {
    let extended = regex::Regex::new(r#"(?i)filename\*\s*=\s*[^']*'[^']*'([^;]+)"#).ok()?;
    if let Some(captures) = extended.captures(value)
        && let Some(name) = captures.get(1)
    {
        let name = name.as_str().trim().trim_matches('"');
        if let Ok(name) = urlencoding_decode(name) {
            return Some(name);
        }
    }
    let plain = regex::Regex::new(r#"(?i)filename\s*=\s*("([^"]*)"|[^;]+)"#).ok()?;
    let captures = plain.captures(value)?;
    let name = captures
        .get(2)
        .or_else(|| captures.get(1))?
        .as_str()
        .trim()
        .trim_matches('"');
    (!name.is_empty()).then(|| name.to_string())
}

fn urlencoding_decode(value: &str) -> Result<String> {
    url::form_urlencoded::parse(value.as_bytes())
        .next()
        .map(|(key, _)| key.into_owned())
        .ok_or_else(|| anyhow!("empty filename"))
}

pub fn validate_pages(page_count: usize) -> Result<()> {
    if page_count > MAX_PAGES {
        bail!(
            "PDF 有 {page_count} 页，超过椰子翻译单次 {} 页的限制",
            MAX_PAGES
        );
    }
    Ok(())
}

pub fn locale_for_ui(zh: bool) -> &'static str {
    if zh { "zh-CN" } else { "en" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_pkce_challenge() {
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn names_downloaded_results() {
        assert_eq!(result_filename("paper.pdf", "dual"), "paper-dual.pdf");
        assert_eq!(result_filename("paper.pdf", "mono"), "paper-mono.pdf");
        assert_eq!(safe_filename("a/b:c?.pdf"), "a_b_c_.pdf");
    }

    #[test]
    fn login_callback_returns_the_authorization_code() {
        let start = begin_login("zh-CN").unwrap();
        let auth = Url::parse(&start.url).unwrap();
        let redirect = auth
            .query_pairs()
            .find(|(key, _)| key == "redirect_uri")
            .map(|(_, value)| value.into_owned())
            .unwrap();
        let redirect = Url::parse(&redirect).unwrap();
        assert_eq!(redirect.path(), CALLBACK_PATH);
        let port = redirect.port().unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET /coco/auth?state={}&auth_code=test-code HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            start.state
        )
        .unwrap();
        stream.flush().unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        match start.receiver.recv_blocking().unwrap() {
            LoginOutcome::Code(code) => assert_eq!(code, "test-code"),
            LoginOutcome::Denied(reason) => panic!("unexpected denial: {reason}"),
        }
    }

    #[test]
    fn parses_api_errors() {
        let error = parse_envelope(
            402,
            r#"{"success":false,"error":{"code":"QUOTA_EXCEEDED","message":"no quota","details":{"remaining":0}}}"#,
        )
        .unwrap_err();
        assert!(error.is_quota());
        assert_eq!(error.code, "QUOTA_EXCEEDED");
    }

    #[test]
    fn reads_content_disposition_names() {
        assert_eq!(
            content_disposition_filename("attachment; filename=paper-dual.pdf"),
            Some("paper-dual.pdf".to_string())
        );
        assert_eq!(
            content_disposition_filename(
                "attachment; filename*=UTF-8''%E8%AE%BA%E6%96%87-dual.pdf"
            ),
            Some("论文-dual.pdf".to_string())
        );
    }
}
