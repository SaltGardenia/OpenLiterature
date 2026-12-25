//! Free PDF translation through pdftranslator.org.
//!
//! The site's web client talks to an undocumented guest API. A guest identity
//! is a stable browser fingerprint plus a short-lived HMAC proof signed with
//! the site's public client key. We keep one random fingerprint per machine in
//! the app config directory, which is what the service sees for one browser,
//! and never reuse it across libraries or sync it to other devices.
//!
//! A translation is a small pipeline: presign an upload, PUT the PDF, wait for
//! page inspection, ask for a quote, create the task, poll its queue position
//! and progress, then download the English (`mono`) and bilingual (`dual`)
//! results. Only free quotes are submitted; anything that would spend credits
//! is cancelled before the task is created.

use std::{
    collections::HashMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

const API_ROOT: &str = "https://pdftranslator.org/api/v1/web";
const SITE_ROOT: &str = "https://pdftranslator.org";
/// Public guest-proof key shipped in the site's JavaScript bundle.
const GUEST_KEY: &str = "G-BTNMERFW2F";
const USER_AGENT: &str = "OpenLiterature/0.1 (pdf-translate)";
const IDENTITY_FILE: &str = "pdftranslate_identity.json";
const OUTPUT_PREFIX: &str = "PDFTranslator.org_";
const OUTPUT_PREFIX_LOWER: &str = "pdftranslator.org_";
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;
const INSPECTION_TIMEOUT: Duration = Duration::from_secs(120);

/// Papers are expected to be English; the result is simplified Chinese.
pub const SOURCE_LANGUAGE: &str = "en";
pub const TARGET_LANGUAGE: &str = "zh-CN";

/// A folder PDF that the user would expect to have translated. Results written
/// by this workflow are skipped so clicking the button again does not upload
/// its own output.
pub fn is_source_pdf(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".pdf")
        && !lower.starts_with(OUTPUT_PREFIX_LOWER)
        && !lower.ends_with("_dual.pdf")
        && !lower.ends_with("-dual.pdf")
        && !lower.ends_with("-mono.pdf")
        && !name.starts_with(crate::pdf_full_translate::OUTPUT_PREFIX)
        && !lower.ends_with("(双语对照).pdf")
        && !lower.ends_with("(纯译文).pdf")
}

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    fingerprint: String,
}

impl Client {
    pub fn new() -> Result<Self> {
        Ok(Self {
            agent: http_agent(),
            fingerprint: load_or_create_fingerprint()?,
        })
    }

    /// Reserve an upload slot and PUT the PDF to object storage.
    pub fn upload(&self, pdf: &Path) -> Result<Uploaded> {
        let source_name = pdf
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("PDF 文件名不是有效的 UTF-8"))?;
        let bytes = fs::read(pdf).with_context(|| format!("读取 {}", pdf.display()))?;
        let presign: PresignData = self.api_post(
            "/pdf-translate/file/presign",
            &json!({
                "idempotency_key": Uuid::new_v4().to_string(),
                "filename": source_name,
                "file_size": bytes.len(),
                "content_type": "application/pdf",
            }),
        )?;
        if let Some(limit) = presign.max_file_bytes
            && bytes.len() as u64 > limit
        {
            bail!("PDF 超过翻译服务的 {} MB 大小限制", limit / (1024 * 1024));
        }
        if !presign.method.eq_ignore_ascii_case("PUT") {
            bail!("翻译服务返回了不支持的上传方式：{}", presign.method);
        }
        let mut request = self
            .agent
            .put(&presign.upload_url)
            .header("Accept", "application/json");
        let mut has_content_type = false;
        for (key, value) in &presign.headers {
            if key.eq_ignore_ascii_case("content-type") {
                has_content_type = true;
            }
            request = request.header(key, value);
        }
        if !has_content_type {
            request = request.header("Content-Type", "application/pdf");
        }
        let mut response = request
            .send(bytes.as_slice())
            .context("上传 PDF 到翻译服务")?;
        let status = response.status();
        if !status.is_success() {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            bail!(
                "上传 PDF 失败（HTTP {}）：{}",
                status.as_u16(),
                truncate(&text)
            );
        }
        Ok(Uploaded {
            upload_id: presign.upload_id,
        })
    }

    /// Wait until the service has inspected the uploaded PDF.
    pub fn inspect(&self, upload_id: &str) -> Result<Inspected> {
        let created: InspectionData = self.api_post(
            "/pdf-translate/inspection/create",
            &json!({
                "idempotency_key": Uuid::new_v4().to_string(),
                "upload_id": upload_id,
            }),
        )?;
        let deadline = Instant::now() + INSPECTION_TIMEOUT;
        loop {
            let status: InspectionData = self.api_get(&format!(
                "/pdf-translate/inspection/status?inspection_id={}",
                created.inspection_id
            ))?;
            match status.status.as_str() {
                "completed" => {
                    return Ok(Inspected {
                        inspection_id: created.inspection_id,
                    });
                }
                "failed" => bail!(
                    "翻译服务无法解析这个 PDF：{}",
                    status.error.as_deref().unwrap_or("未知错误")
                ),
                _ => {}
            }
            if Instant::now() >= deadline {
                bail!("PDF 检查超时，请稍后重试");
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// Ask for a free quote and create the translation task.
    pub fn submit(&self, inspection_id: &str) -> Result<Submitted> {
        let quote: QuoteData = self.api_post(
            "/pdf-translate/quote/create",
            &json!({
                "idempotency_key": Uuid::new_v4().to_string(),
                "inspection_id": inspection_id,
                "source_language": SOURCE_LANGUAGE,
                "target_language": TARGET_LANGUAGE,
                "translation_style": "general",
            }),
        )?;
        if let Some(quota) = quota_from_quote(&quote) {
            return Err(quota.into());
        }
        if !quote.can_submit {
            let reasons = quote.block_reasons.join("、");
            bail!(
                "翻译服务暂不可提交{}",
                if reasons.is_empty() {
                    String::new()
                } else {
                    format!("：{reasons}")
                }
            );
        }
        if quote.total_credits > 0 {
            bail!(
                "该 PDF 超出免费翻译额度，需要 {} 积分，已取消提交",
                quote.total_credits
            );
        }
        let task: TaskCreated = self.api_post(
            "/pdf-translate/task/create",
            &json!({
                "idempotency_key": Uuid::new_v4().to_string(),
                "quote_id": quote.quote_id,
                "confirmed": true,
                "max_credits": quote.total_credits,
            }),
        )?;
        Ok(Submitted {
            task_id: task.task_id,
            queue_position: task
                .queue_position
                .filter(|value| *value >= 0)
                .map(|value| value as u64),
            queue_length: task
                .queue_length
                .filter(|value| *value >= 0)
                .map(|value| value as u64),
        })
    }

    pub fn status(&self, task_id: &str) -> Result<TaskStatus> {
        self.api_get(&format!("/pdf-translate/task/status?task_id={task_id}"))
    }

    /// Download both the English-only and the bilingual results, then write
    /// them next to the source paper.
    pub fn download(
        &self,
        result: &TaskResult,
        destination: &Path,
        source_name: &str,
    ) -> Result<()> {
        let mono = self.fetch_variant(&result.download_url)?;
        let dual = self.fetch_variant(&result.dual_download_url)?;
        let source_stem = Path::new(source_name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("paper");
        let mono_name = mono
            .filename
            .unwrap_or_else(|| format!("{OUTPUT_PREFIX}{source_name}"));
        let dual_name = dual
            .filename
            .unwrap_or_else(|| format!("{OUTPUT_PREFIX}{source_stem}_en_zh-CN_dual.pdf"));
        save_bytes(destination, &mono_name, &mono.bytes)?;
        save_bytes(destination, &dual_name, &dual.bytes)?;
        Ok(())
    }

    fn fetch_variant(&self, url: &str) -> Result<Downloaded> {
        let ticket: DownloadData = if let Some(path) = url.strip_prefix("/api/v1/web") {
            self.api_get(path)?
        } else if url.starts_with("http://") || url.starts_with("https://") {
            DownloadData {
                download_url: url.to_string(),
            }
        } else {
            self.api_get(url)?
        };
        let mut response = self
            .agent
            .get(&ticket.download_url)
            .header("Accept", "application/pdf")
            .call()
            .with_context(|| format!("下载翻译结果 {url}"))?;
        let status = response.status();
        if !status.is_success() {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            bail!(
                "下载翻译结果失败（HTTP {}）：{}",
                status.as_u16(),
                truncate(&text)
            );
        }
        let filename = response
            .headers()
            .get("content-disposition")
            .and_then(|value| value.to_str().ok())
            .and_then(content_disposition_filename);
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD_BYTES)
            .read_to_vec()
            .with_context(|| format!("读取翻译结果 {url}"))?;
        if !bytes.starts_with(b"%PDF") {
            bail!("翻译服务返回的内容不是 PDF");
        }
        Ok(Downloaded { bytes, filename })
    }

    fn api_get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.api(path, None)
    }

    fn api_post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.api(path, Some(body))
    }

    fn api<T: DeserializeOwned>(&self, path: &str, body: Option<&Value>) -> Result<T> {
        let url = format!("{API_ROOT}{path}");
        let identity = identity_header(&self.fingerprint);
        let response = if let Some(body) = body {
            self.agent
                .post(&url)
                .header("Accept", "application/json")
                .header("X-PDF-Identity", identity.as_str())
                .header("Origin", SITE_ROOT)
                .header("Referer", SITE_ROOT)
                .send_json(body)
        } else {
            self.agent
                .get(&url)
                .header("Accept", "application/json")
                .header("X-PDF-Identity", identity.as_str())
                .header("Origin", SITE_ROOT)
                .header("Referer", SITE_ROOT)
                .call()
        }
        .with_context(|| format!("请求 pdftranslator {path}"))?;
        let mut response = response;
        let status = response.status();
        let text = response
            .body_mut()
            .read_to_string()
            .with_context(|| format!("读取 pdftranslator {path} 响应"))?;
        let value: Value = serde_json::from_str(&text).with_context(|| {
            format!(
                "解析 pdftranslator 响应失败（HTTP {}）：{}",
                status.as_u16(),
                truncate(&text)
            )
        })?;
        let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if code != 0 {
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            bail!("pdftranslator 返回错误 {code}：{message}");
        }
        let data = value
            .get("data")
            .cloned()
            .ok_or_else(|| anyhow!("pdftranslator 没有返回数据"))?;
        serde_json::from_value(data).with_context(|| format!("解析 pdftranslator {path} 数据失败"))
    }
}

#[derive(Debug)]
pub struct Uploaded {
    pub upload_id: String,
}

#[derive(Debug)]
pub struct Inspected {
    pub inspection_id: String,
}

#[derive(Debug)]
pub struct Submitted {
    pub task_id: String,
    pub queue_position: Option<u64>,
    pub queue_length: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TaskStatus {
    pub status: String,
    #[serde(default)]
    pub progress: Option<Value>,
    #[serde(default)]
    pub queue_position: Option<i64>,
    #[serde(default)]
    pub queue_length: Option<i64>,
    #[serde(default)]
    pub remaining_queue_count: Option<i64>,
    #[serde(default)]
    pub queue_total_count: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub result: Option<TaskResult>,
}

impl TaskStatus {
    pub fn progress_percent(&self) -> u8 {
        let value = match &self.progress {
            Some(Value::String(text)) => text.parse::<f64>().ok(),
            Some(Value::Number(number)) => number.as_f64(),
            _ => None,
        };
        value.unwrap_or(0.0).clamp(0.0, 100.0) as u8
    }

    /// `(position, total)` while the task waits in the queue.
    pub fn queue(&self) -> Option<(u64, u64)> {
        let position = self.queue_position.or(self.remaining_queue_count)?;
        if position <= 0 {
            return None;
        }
        let total = self
            .queue_length
            .or(self.queue_total_count)
            .unwrap_or(0)
            .max(0) as u64;
        Some((position as u64, total))
    }

    pub fn failure_message(&self) -> String {
        self.error
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| self.error_code.clone())
            .unwrap_or_else(|| "翻译失败".to_string())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct TaskResult {
    pub download_url: String,
    pub dual_download_url: String,
}

#[derive(Debug, Deserialize)]
struct PresignData {
    upload_id: String,
    method: String,
    upload_url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    max_file_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct InspectionData {
    inspection_id: String,
    status: String,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct QuoteData {
    quote_id: String,
    #[serde(default)]
    page_count: u64,
    #[serde(default)]
    free_pages: u64,
    #[serde(default)]
    total_credits: u64,
    #[serde(default)]
    can_submit: bool,
    #[serde(default)]
    block_reasons: Vec<String>,
}

/// The guest monthly free page allowance is exhausted. This is a terminal but
/// non-error state: the service did not fail, it simply will not translate for
/// free until the allowance resets.
#[derive(Clone, Debug)]
pub struct QuotaExceeded {
    pub page_count: u64,
    pub free_pages: u64,
    pub required_credits: u64,
}

impl std::fmt::Display for QuotaExceeded {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "pdftranslator 本月免费额度已用完（每月免费 {} 页，本文件 {} 页）",
            self.free_pages, self.page_count
        )
    }
}

impl std::error::Error for QuotaExceeded {}

pub fn quota_exceeded(error: &anyhow::Error) -> Option<&QuotaExceeded> {
    error.downcast_ref::<QuotaExceeded>()
}

fn quota_from_quote(quote: &QuoteData) -> Option<QuotaExceeded> {
    if quote
        .block_reasons
        .iter()
        .any(|reason| reason.to_ascii_uppercase().contains("QUOTA"))
    {
        Some(QuotaExceeded {
            page_count: quote.page_count,
            free_pages: quote.free_pages,
            required_credits: quote.total_credits,
        })
    } else {
        None
    }
}

#[derive(Debug, Deserialize)]
struct TaskCreated {
    task_id: String,
    #[serde(default)]
    queue_position: Option<i64>,
    #[serde(default)]
    queue_length: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DownloadData {
    download_url: String,
}

#[derive(Debug)]
struct Downloaded {
    bytes: Vec<u8>,
    filename: Option<String>,
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .proxy(crate::net::app_proxy())
        .user_agent(USER_AGENT)
        .build();
    ureq::Agent::new_with_config(config)
}

#[derive(serde::Serialize, Deserialize)]
struct IdentityStore {
    fingerprint: String,
}

/// Two items can start translating at the same time; make sure they agree on
/// the machine's guest fingerprint instead of racing to create two of them.
static IDENTITY_LOCK: Mutex<()> = Mutex::new(());

fn load_or_create_fingerprint() -> Result<String> {
    let _guard = IDENTITY_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let dir = crate::config::app_config_dir();
    fs::create_dir_all(&dir).with_context(|| format!("创建配置目录 {}", dir.display()))?;
    let path = dir.join(IDENTITY_FILE);
    if let Ok(text) = fs::read_to_string(&path)
        && let Ok(store) = serde_json::from_str::<IdentityStore>(&text)
        && is_fingerprint(&store.fingerprint)
    {
        return Ok(store.fingerprint);
    }
    let fingerprint = random_fingerprint();
    let text = serde_json::to_string_pretty(&IdentityStore {
        fingerprint: fingerprint.clone(),
    })?;
    fs::write(&path, text).with_context(|| format!("保存 {}", path.display()))?;
    Ok(fingerprint)
}

fn random_fingerprint() -> String {
    format!(
        "{:032x}{:032x}",
        Uuid::new_v4().as_u128(),
        Uuid::new_v4().as_u128()
    )
}

fn is_fingerprint(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn identity_header(fingerprint: &str) -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let uuid = Uuid::new_v4().simple().to_string();
    let nonce = &uuid[..10];
    let mut mac =
        Hmac::<Sha256>::new_from_slice(GUEST_KEY.as_bytes()).expect("HMAC accepts any key length");
    mac.update(format!("{fingerprint}:{nonce}:{timestamp}").as_bytes());
    let sign = hex(&mac.finalize().into_bytes());
    let payload = json!({
        "fingerprint": fingerprint,
        "timestamp": timestamp,
        "nonce": nonce,
        "sign": sign,
    });
    STANDARD.encode(payload.to_string())
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn truncate(text: &str) -> String {
    let mut chars = text.chars();
    let excerpt: String = chars.by_ref().take(300).collect();
    if chars.next().is_some() {
        format!("{excerpt}…")
    } else {
        excerpt
    }
}

fn content_disposition_filename(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if let Some(index) = lower.find("filename*=") {
        let rest = &value[index + "filename*=".len()..];
        let rest = rest.split(';').next().unwrap_or(rest).trim();
        let rest = rest.trim_matches('"');
        let encoded = rest
            .split_once("''")
            .map(|(_, encoded)| encoded)
            .unwrap_or(rest);
        let decoded = percent_decode(encoded);
        if !decoded.trim().is_empty() {
            return Some(decoded);
        }
    }
    let index = lower.find("filename=")?;
    let rest = &value[index + "filename=".len()..];
    let rest = rest.split(';').next().unwrap_or(rest).trim();
    let rest = rest.trim_matches('"');
    let decoded = percent_decode(rest);
    if decoded.trim().is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            output.push(high * 16 + low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn save_bytes(destination: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let name = sanitize_filename(name).unwrap_or_else(|| "translated.pdf".to_string());
    let path = unique_path(destination, &name);
    fs::write(&path, bytes).with_context(|| format!("保存 {}", path.display()))?;
    Ok(path)
}

fn sanitize_filename(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let mut cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    cleaned = cleaned.trim_end_matches([' ', '.']).to_string();
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned.to_ascii_lowercase().ends_with(".pdf") {
        cleaned.push_str(".pdf");
    }
    const MAX_NAME_BYTES: usize = 180;
    if cleaned.len() > MAX_NAME_BYTES {
        let mut stem = cleaned.trim_end_matches(".pdf").to_string();
        while stem.len() + 4 > MAX_NAME_BYTES {
            stem.pop();
        }
        cleaned = format!("{stem}.pdf");
    }
    Some(cleaned)
}

fn unique_path(directory: &Path, name: &str) -> PathBuf {
    let candidate = directory.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("translated");
    let extension = path.extension().and_then(|extension| extension.to_str());
    for index in 2..10_000 {
        let candidate = match extension {
            Some(extension) => directory.join(format!("{stem} ({index}).{extension}")),
            None => directory.join(format!("{stem} ({index})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    directory.join(format!("{stem}-{}.pdf", Uuid::new_v4().simple()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_pdfs_skip_generated_results() {
        assert!(is_source_pdf(Path::new("paper.pdf")));
        assert!(is_source_pdf(Path::new("nested/Paper.PDF")));
        assert!(!is_source_pdf(Path::new("PDFTranslator.org_paper.pdf")));
        assert!(!is_source_pdf(Path::new("notes.md")));
        assert!(!is_source_pdf(Path::new("paper_en_zh-CN_dual.pdf")));
        assert!(!is_source_pdf(Path::new("paper-dual.pdf")));
        assert!(!is_source_pdf(Path::new("paper-mono.pdf")));
    }

    #[test]
    fn identity_header_is_signed_with_the_guest_key() {
        let fingerprint = "a".repeat(64);
        let header = identity_header(&fingerprint);
        let decoded = STANDARD.decode(header).unwrap();
        let payload: Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(payload["fingerprint"], Value::String(fingerprint.clone()));
        let timestamp = payload["timestamp"].as_u64().unwrap();
        let nonce = payload["nonce"].as_str().unwrap();
        assert_eq!(nonce.len(), 10);
        let mut mac = Hmac::<Sha256>::new_from_slice(GUEST_KEY.as_bytes()).unwrap();
        mac.update(format!("{fingerprint}:{nonce}:{timestamp}").as_bytes());
        assert_eq!(
            payload["sign"].as_str().unwrap(),
            hex(&mac.finalize().into_bytes())
        );
    }

    #[test]
    fn content_disposition_prefers_the_utf8_name() {
        let value = "attachment; filename=\"PDFTranslator.org_paper.pdf\"; filename*=UTF-8''PDFTranslator.org_%E8%AE%BA%E6%96%87.pdf";
        assert_eq!(
            content_disposition_filename(value).as_deref(),
            Some("PDFTranslator.org_论文.pdf")
        );
        assert_eq!(
            content_disposition_filename("attachment; filename=\"plain.pdf\"").as_deref(),
            Some("plain.pdf")
        );
    }

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(
            sanitize_filename("../a:b?.pdf").as_deref(),
            Some("a_b_.pdf")
        );
        assert!(sanitize_filename("..").is_none());
        assert!(sanitize_filename("   ").is_none());
        assert_eq!(
            sanitize_filename("PDFTranslator.org_论文.pdf").as_deref(),
            Some("PDFTranslator.org_论文.pdf")
        );
    }

    #[test]
    fn existing_results_get_a_numbered_name() {
        let dir = tempfile::tempdir().unwrap();
        let first = unique_path(dir.path(), "PDFTranslator.org_paper.pdf");
        fs::write(&first, b"pdf").unwrap();
        let second = unique_path(dir.path(), "PDFTranslator.org_paper.pdf");
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("PDFTranslator.org_paper (2).pdf")
        );
    }

    #[test]
    fn monthly_quota_block_reason_is_not_a_generic_failure() {
        let quote: QuoteData = serde_json::from_value(json!({
            "quote_id": "q",
            "page_count": 36,
            "free_pages": 30,
            "translation_credit_pages": 6,
            "total_credits": 60,
            "available_credits": 0,
            "credit_shortfall": 60,
            "can_submit": false,
            "block_reasons": ["MONTHLY_QUOTA_EXCEEDED"]
        }))
        .unwrap();
        let quota = quota_from_quote(&quote).expect("quota should be recognized");
        assert_eq!(quota.page_count, 36);
        assert_eq!(quota.free_pages, 30);
        assert_eq!(quota.required_credits, 60);

        let quote: QuoteData = serde_json::from_value(json!({
            "quote_id": "q",
            "total_credits": 0,
            "can_submit": true
        }))
        .unwrap();
        assert!(quota_from_quote(&quote).is_none());
    }

    #[test]
    fn task_status_reads_queue_and_progress() {
        let status: TaskStatus = serde_json::from_value(json!({
            "status": "pending",
            "progress": "0",
            "queue_position": 3,
            "queue_length": 8,
        }))
        .unwrap();
        assert_eq!(status.queue(), Some((3, 8)));
        assert_eq!(status.progress_percent(), 0);

        let status: TaskStatus = serde_json::from_value(json!({
            "status": "processing",
            "progress": "42",
            "queue_position": null,
            "queue_length": null,
        }))
        .unwrap();
        assert_eq!(status.queue(), None);
        assert_eq!(status.progress_percent(), 42);

        let status: TaskStatus = serde_json::from_value(json!({
            "status": "processing",
            "progress": 55,
        }))
        .unwrap();
        assert_eq!(status.progress_percent(), 55);

        let status: TaskStatus = serde_json::from_value(json!({
            "status": "processing",
            "progress": 155,
        }))
        .unwrap();
        assert_eq!(status.progress_percent(), 100);
    }
}
