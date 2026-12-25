//! Minimal S3-compatible store for sync: SigV4-signed GET / PUT / DELETE.
//!
//! Only the manifest uses conditional writes. File objects are immutable
//! content-addressed blobs (`blob-<sha256>`), so re-uploading them is
//! idempotent even if two devices race.

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Context as _, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use url::Url;

use super::{
    SyncConfig,
    object::{
        ManifestPut, RemoteManifest, RemoteStore, blob_key, hex, http_agent, join_prefix,
        probe_key, sha256_hex, strong_etag,
    },
};

type HmacSha256 = Hmac<Sha256>;

enum BodyRef<'a> {
    Bytes(&'a [u8]),
    File(&'a fs::File),
}

pub(super) struct S3Client {
    endpoint: Url,
    region: String,
    bucket: String,
    prefix: String,
    access_key: String,
    secret_key: String,
    path_style: bool,
    agent: ureq::Agent,
}

impl S3Client {
    pub(super) fn new(settings: &SyncConfig, secret: &str) -> Result<Self> {
        let endpoint = Url::parse(settings.s3_endpoint.trim()).context("S3 Endpoint 格式不正确")?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            bail!("S3 Endpoint 必须使用 http:// 或 https://");
        }
        if endpoint.host_str().is_none() {
            bail!("S3 Endpoint 缺少主机名");
        }
        if endpoint.query().is_some() || endpoint.fragment().is_some() {
            bail!("S3 Endpoint 不能包含查询参数或片段");
        }
        let bucket = settings.s3_bucket.trim().to_string();
        if bucket.is_empty() {
            bail!("请输入 S3 Bucket");
        }
        let region = settings.s3_region.trim().to_string();
        if region.is_empty() {
            bail!("请输入 S3 区域（R2 填 auto）");
        }
        if settings.s3_access_key.trim().is_empty() {
            bail!("请输入 S3 Access Key ID");
        }
        if secret.trim().is_empty() {
            bail!("请输入 S3 Secret Access Key");
        }
        Ok(Self {
            endpoint,
            region,
            bucket,
            prefix: settings.s3_prefix.trim().trim_matches('/').to_string(),
            access_key: settings.s3_access_key.trim().to_string(),
            secret_key: secret.to_string(),
            path_style: settings.s3_path_style,
            agent: http_agent(600),
        })
    }

    fn object_url(&self, key: &str) -> Result<Url> {
        let mut url = self.endpoint.clone();
        if !self.path_style {
            let host = url
                .host_str()
                .ok_or_else(|| anyhow!("S3 Endpoint 缺少主机名"))?;
            let host = format!("{}.{host}", self.bucket);
            url.set_host(Some(&host))
                .map_err(|_| anyhow!("无法构造 S3 Bucket 域名"))?;
        }
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| anyhow!("S3 Endpoint 不能作为路径使用"))?;
            segments.pop_if_empty();
            if self.path_style {
                segments.push(&self.bucket);
            }
            for part in join_prefix(&self.prefix, key).split('/') {
                segments.push(part);
            }
        }
        Ok(url)
    }

    fn host_header(url: &Url) -> Result<String> {
        let host = url
            .host_str()
            .ok_or_else(|| anyhow!("S3 Endpoint 缺少主机名"))?;
        Ok(match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        })
    }

    fn authorization(
        &self,
        method: &str,
        url: &Url,
        payload_hash: &str,
        extra_headers: &[(&str, &str)],
    ) -> Result<(String, BTreeMap<String, String>)> {
        self.authorization_at(Utc::now(), method, url, payload_hash, extra_headers)
    }

    fn authorization_at(
        &self,
        now: DateTime<Utc>,
        method: &str,
        url: &Url,
        payload_hash: &str,
        extra_headers: &[(&str, &str)],
    ) -> Result<(String, BTreeMap<String, String>)> {
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();
        let mut headers = BTreeMap::new();
        headers.insert("host".to_string(), Self::host_header(url)?);
        headers.insert("x-amz-content-sha256".to_string(), payload_hash.to_string());
        headers.insert("x-amz-date".to_string(), amz_date.clone());
        for (name, value) in extra_headers {
            headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
        }
        let canonical_headers = headers
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect::<String>();
        let signed_headers = headers.keys().cloned().collect::<Vec<_>>().join(";");
        let canonical_request = format!(
            "{method}\n{}\n{}\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
            url.path(),
            url.query().unwrap_or("")
        );
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let date_key = hmac(
            format!("AWS4{}", self.secret_key).as_bytes(),
            date.as_bytes(),
        )?;
        let region_key = hmac(&date_key, self.region.as_bytes())?;
        let service_key = hmac(&region_key, b"s3")?;
        let signing_key = hmac(&service_key, b"aws4_request")?;
        let signature = hex(&hmac(&signing_key, string_to_sign.as_bytes())?);
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key
        );
        Ok((authorization, headers))
    }

    fn request(
        &self,
        method: &str,
        key: &str,
        payload_hash: &str,
        extra_headers: &[(&str, &str)],
        body: Option<BodyRef<'_>>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let url = self.object_url(key)?;
        let (authorization, headers) =
            self.authorization(method, &url, payload_hash, extra_headers)?;
        match body {
            Some(BodyRef::Bytes(bytes)) => {
                with_signed_headers(self.agent.put(url.as_str()), &headers, &authorization)
                    .send(bytes)
                    .context("S3 请求失败")
            }
            Some(BodyRef::File(file)) => {
                with_signed_headers(self.agent.put(url.as_str()), &headers, &authorization)
                    .send(file)
                    .context("S3 请求失败")
            }
            None => match method {
                "GET" => {
                    with_signed_headers(self.agent.get(url.as_str()), &headers, &authorization)
                        .call()
                        .context("S3 请求失败")
                }
                "DELETE" => {
                    with_signed_headers(self.agent.delete(url.as_str()), &headers, &authorization)
                        .call()
                        .context("S3 请求失败")
                }
                _ => bail!("不支持的 S3 请求方法：{method}"),
            },
        }
    }

    fn error(&self, action: &str, response: ureq::http::Response<ureq::Body>) -> anyhow::Error {
        let status = response.status().as_u16();
        let body = response.into_body().read_to_string().unwrap_or_default();
        let detail = body.trim();
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!("：{}", detail.chars().take(500).collect::<String>())
        };
        match status {
            401 | 403 => anyhow!(
                "S3 认证失败（HTTP {status}），请检查 Access Key、Secret Key、区域与 Bucket 权限{suffix}"
            ),
            404 => anyhow!(
                "S3 Bucket 或对象不存在（HTTP 404），请检查 Endpoint、Bucket 与路径前缀{suffix}"
            ),
            _ => anyhow!("S3 {action} 失败（HTTP {status}）{suffix}"),
        }
    }
}

impl RemoteStore for S3Client {
    fn get_manifest(&self) -> Result<Option<RemoteManifest>> {
        let empty_hash = sha256_hex(b"");
        let response = self.request("GET", "manifest.json", &empty_hash, &[], None)?;
        if response.status() == ureq::http::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(self.error("读取同步清单", response));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .and_then(strong_etag)
            .ok_or_else(|| anyhow!("S3 响应缺少强 ETag，无法安全判断并发修改"))?;
        let body = response
            .into_body()
            .read_to_vec()
            .context("读取 S3 同步清单")?;
        let manifest = serde_json::from_slice(&body).context("解析 S3 同步清单")?;
        Ok(Some(RemoteManifest { manifest, etag }))
    }

    fn put_manifest(&self, body: &[u8], etag: Option<&str>) -> Result<ManifestPut> {
        let payload_hash = sha256_hex(body);
        let mut headers = vec![("content-type", "application/json")];
        match etag {
            Some(etag) => headers.push(("if-match", etag)),
            None => headers.push(("if-none-match", "*")),
        }
        let response = self.request(
            "PUT",
            "manifest.json",
            &payload_hash,
            &headers,
            Some(BodyRef::Bytes(body)),
        )?;
        if matches!(
            response.status(),
            ureq::http::StatusCode::PRECONDITION_FAILED | ureq::http::StatusCode::CONFLICT
        ) {
            return Ok(ManifestPut::PreconditionFailed);
        }
        if !response.status().is_success() {
            return Err(self.error("写入同步清单", response));
        }
        Ok(ManifestPut::Ok)
    }

    fn put_blob(&self, hash: &str, file: &Path) -> Result<()> {
        let handle = fs::File::open(file).with_context(|| format!("读取 {}", file.display()))?;
        let response = self.request(
            "PUT",
            &blob_key(hash),
            hash,
            &[("content-type", "application/octet-stream")],
            Some(BodyRef::File(&handle)),
        )?;
        if !response.status().is_success() {
            return Err(self.error("上传文件", response));
        }
        Ok(())
    }

    fn get_blob_to_file(&self, hash: &str, dest: &Path) -> Result<()> {
        let empty_hash = sha256_hex(b"");
        let response = self.request("GET", &blob_key(hash), &empty_hash, &[], None)?;
        if response.status() == ureq::http::StatusCode::NOT_FOUND {
            bail!("S3 上缺少文件内容（{hash}）");
        }
        if !response.status().is_success() {
            return Err(self.error("下载文件", response));
        }
        let mut body = response.into_body();
        let mut reader = body.as_reader();
        let mut output =
            fs::File::create(dest).with_context(|| format!("创建 {}", dest.display()))?;
        let mut buffer = [0u8; 128 * 1024];
        loop {
            let read = reader.read(&mut buffer).context("读取 S3 文件")?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .with_context(|| format!("写入 {}", dest.display()))?;
        }
        output.flush()?;
        Ok(())
    }

    fn ensure_root(&self) -> Result<()> {
        Ok(())
    }

    fn verify_conditional_writes(&self) -> Result<()> {
        let key = probe_key();
        let probe_hash = sha256_hex(b"probe");
        let response = self.request(
            "PUT",
            &key,
            &probe_hash,
            &[("if-none-match", "*")],
            Some(BodyRef::Bytes(b"probe")),
        )?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let response = self.request(
            "PUT",
            &key,
            &probe_hash,
            &[("if-none-match", "*")],
            Some(BodyRef::Bytes(b"probe")),
        )?;
        let status = response.status();
        if status != ureq::http::StatusCode::PRECONDITION_FAILED {
            if status.is_success() {
                bail!(
                    "S3 存储忽略了 If-None-Match，无法安全处理多设备同时写入；请检查存储的条件写入支持"
                );
            }
            return Err(self.error("验证条件写入", response));
        }

        let empty_hash = sha256_hex(b"");
        let response = self.request("GET", &key, &empty_hash, &[], None)?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .and_then(strong_etag)
            .ok_or_else(|| anyhow!("S3 响应缺少强 ETag，无法安全同步"))?;

        let response = self.request(
            "PUT",
            &key,
            &sha256_hex(b"probe-2"),
            &[("if-match", etag.as_str())],
            Some(BodyRef::Bytes(b"probe-2")),
        )?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let response = self.request(
            "PUT",
            &key,
            &sha256_hex(b"probe-3"),
            &[("if-match", "\"openliterature-stale\"")],
            Some(BodyRef::Bytes(b"probe-3")),
        )?;
        let status = response.status();
        if status == ureq::http::StatusCode::PRECONDITION_FAILED {
            let _ = self.request("DELETE", &key, &empty_hash, &[], None);
            return Ok(());
        }
        if status.is_success() {
            bail!("S3 存储忽略了 If-Match，多设备同步可能互相覆盖；请检查存储的条件写入支持");
        }
        Err(self.error("验证条件写入", response))
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| anyhow!("构造 S3 签名失败"))?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn with_signed_headers<B>(
    mut request: ureq::RequestBuilder<B>,
    headers: &BTreeMap<String, String>,
    authorization: &str,
) -> ureq::RequestBuilder<B> {
    for (name, value) in headers {
        // The HTTP stack derives Host from the URL; signing it is enough.
        if name == "host" {
            continue;
        }
        request = request.header(name, value);
    }
    request.header("Authorization", authorization)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(path_style: bool) -> SyncConfig {
        SyncConfig {
            s3_endpoint: "https://s3.us-east-1.amazonaws.com".into(),
            s3_region: "us-east-1".into(),
            s3_bucket: "papers".into(),
            s3_prefix: "team/library".into(),
            s3_access_key: "AKIAEXAMPLE".into(),
            s3_path_style: path_style,
            ..Default::default()
        }
    }

    #[test]
    fn builds_path_and_virtual_host_urls() {
        let path = S3Client::new(&config(true), "secret").unwrap();
        assert_eq!(
            path.object_url("manifest.json").unwrap().as_str(),
            "https://s3.us-east-1.amazonaws.com/papers/team/library/manifest.json"
        );
        let virtual_host = S3Client::new(&config(false), "secret").unwrap();
        assert_eq!(
            virtual_host.object_url("manifest.json").unwrap().as_str(),
            "https://papers.s3.us-east-1.amazonaws.com/team/library/manifest.json"
        );
    }

    #[test]
    fn matches_aws_sdk_sigv4_vectors() {
        let client = S3Client::new(&config(true), "secret").unwrap();
        let url = client.object_url("manifest.json").unwrap();
        let at = DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let empty_hash = sha256_hex(b"");
        let (auth, _) = client
            .authorization_at(at, "GET", &url, &empty_hash, &[])
            .unwrap();
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=6f7e235bd94869e6bdb28a380fb84517d7f0964013cf27031fccb8409a0e487f"
        );

        let body = b"{}";
        let body_hash = sha256_hex(body);
        let (auth, headers) = client
            .authorization_at(
                at,
                "PUT",
                &url,
                &body_hash,
                &[
                    ("content-type", "application/json"),
                    ("if-match", "\"abc\""),
                ],
            )
            .unwrap();
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=content-type;host;if-match;x-amz-content-sha256;x-amz-date, Signature=279f3ee000c8799663d95b7214e98c90081e319281c7b20ab47439d751dc93bb"
        );
        assert_eq!(headers.get("if-match").map(String::as_str), Some("\"abc\""));
    }

    #[test]
    fn signs_deterministic_headers() {
        let client = S3Client::new(&config(true), "secret").unwrap();
        let url = client.object_url("manifest.json").unwrap();
        let (auth, headers) = client
            .authorization("GET", &url, &sha256_hex(b""), &[])
            .unwrap();
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/"));
        assert!(auth.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"));
        assert_eq!(
            headers.get("host").map(String::as_str),
            Some("s3.us-east-1.amazonaws.com")
        );
    }
}
