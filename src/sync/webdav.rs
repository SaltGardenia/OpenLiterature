//! Minimal WebDAV store for sync: GET / conditional PUT / DELETE is not needed
//! because blobs are immutable and superseded manifests are simply replaced.
//! The configured collection must already exist; files are written flat inside
//! it as `manifest.json` and `blob-<sha256>`.

use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use url::Url;

use super::{
    SyncConfig,
    object::{
        ManifestPut, RemoteManifest, RemoteStore, blob_key, http_agent, join_prefix, strong_etag,
    },
};

pub(super) struct WebdavClient {
    base: Url,
    username: String,
    password: String,
    agent: ureq::Agent,
}

impl WebdavClient {
    pub(super) fn new(settings: &SyncConfig, password: &str) -> Result<Self> {
        let raw = settings.webdav_url.trim();
        let mut base = Url::parse(raw).context("WebDAV 地址格式不正确")?;
        if !matches!(base.scheme(), "http" | "https") {
            bail!("WebDAV 地址必须使用 http:// 或 https://");
        }
        if base.host_str().is_none() {
            bail!("WebDAV 地址缺少主机名");
        }
        if base.query().is_some() || base.fragment().is_some() {
            bail!("WebDAV 地址不能包含查询参数或片段");
        }
        if password.trim().is_empty() {
            bail!("请输入 WebDAV 密码或应用密码");
        }
        base.set_query(None);
        base.set_fragment(None);
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        Ok(Self {
            base,
            username: settings.webdav_username.trim().to_string(),
            password: password.to_string(),
            agent: http_agent(600),
        })
    }

    fn url_for(&self, key: &str) -> Result<Url> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| anyhow!("WebDAV 地址不能作为目录使用"))?;
            segments.pop_if_empty();
            for part in join_prefix("", key).split('/') {
                segments.push(part);
            }
        }
        Ok(url)
    }

    fn auth_header(&self) -> String {
        format!(
            "Basic {}",
            STANDARD.encode(format!("{}:{}", self.username, self.password))
        )
    }

    fn error(&self, action: &str, response: ureq::http::Response<ureq::Body>) -> anyhow::Error {
        let status = response.status().as_u16();
        let body = response.into_body().read_to_string().unwrap_or_default();
        let detail = body.trim();
        match status {
            401 | 403 => anyhow!(
                "WebDAV 认证失败（HTTP {status}），请检查用户名、密码与应用权限{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ),
            404 | 409 => anyhow!(
                "WebDAV 目录不存在或不可写（HTTP {status}）。请先在 WebDAV 中创建该目录{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ),
            _ => anyhow!(
                "WebDAV {action} 失败（HTTP {status}）{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ),
        }
    }
}

impl RemoteStore for WebdavClient {
    fn get_manifest(&self) -> Result<Option<RemoteManifest>> {
        let url = self.url_for("manifest.json")?;
        let response = self
            .agent
            .get(url.as_str())
            .header("Authorization", &self.auth_header())
            .call()
            .context("连接 WebDAV 失败")?;
        let status = response.status();
        if status == ureq::http::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(self.error("读取同步清单", response));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                anyhow!(
                    "WebDAV 服务器未返回 ETag，无法安全判断并发修改；请换用支持 ETag 的 WebDAV 服务"
                )
            })?;
        let body = response
            .into_body()
            .read_to_vec()
            .context("读取 WebDAV 同步清单")?;
        let manifest = serde_json::from_slice(&body).context("解析 WebDAV 同步清单")?;
        Ok(Some(RemoteManifest { manifest, etag }))
    }

    fn put_manifest(&self, body: &[u8], etag: Option<&str>) -> Result<ManifestPut> {
        let url = self.url_for("manifest.json")?;
        let mut request = self
            .agent
            .put(url.as_str())
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json");
        request = match etag {
            Some(etag) => request.header("If-Match", etag),
            None => request.header("If-None-Match", "*"),
        };
        let response = request.send(body).context("上传 WebDAV 同步清单失败")?;
        let status = response.status();
        if status == ureq::http::StatusCode::PRECONDITION_FAILED {
            return Ok(ManifestPut::PreconditionFailed);
        }
        if !status.is_success() {
            return Err(self.error("写入同步清单", response));
        }
        Ok(ManifestPut::Ok)
    }

    fn put_blob(&self, hash: &str, file: &Path) -> Result<()> {
        let url = self.url_for(&blob_key(hash))?;
        let handle = fs::File::open(file).with_context(|| format!("读取 {}", file.display()))?;
        let response = self
            .agent
            .put(url.as_str())
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/octet-stream")
            .send(&handle)
            .with_context(|| format!("上传 {}", file.display()))?;
        if !response.status().is_success() {
            return Err(self.error("上传文件", response));
        }
        Ok(())
    }

    fn get_blob_to_file(&self, hash: &str, dest: &Path) -> Result<()> {
        let url = self.url_for(&blob_key(hash))?;
        let response = self
            .agent
            .get(url.as_str())
            .header("Authorization", &self.auth_header())
            .call()
            .context("下载 WebDAV 文件失败")?;
        if response.status() == ureq::http::StatusCode::NOT_FOUND {
            bail!("WebDAV 上缺少文件内容（{hash}）");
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
            let read = reader.read(&mut buffer).context("读取 WebDAV 文件")?;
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
        let key = super::object::probe_key();
        let url = self.url_for(&key)?;
        let authorization = self.auth_header();
        let create = |condition: &str, body: &'static [u8]| {
            self.agent
                .put(url.as_str())
                .header("Authorization", &authorization)
                .header("If-None-Match", condition)
                .send(body)
                .context("验证 WebDAV 条件写入失败")
        };
        let response = create("*", b"probe")?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let response = create("*", b"probe")?;
        let status = response.status();
        if status != ureq::http::StatusCode::PRECONDITION_FAILED {
            if status.is_success() {
                bail!(
                    "WebDAV 服务器忽略了 If-None-Match，无法安全处理多设备同时写入；请换用支持条件写入的服务"
                );
            }
            return Err(self.error("验证条件写入", response));
        }

        let response = self
            .agent
            .get(url.as_str())
            .header("Authorization", &authorization)
            .call()
            .context("验证 WebDAV 条件写入失败")?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .and_then(strong_etag)
            .ok_or_else(|| anyhow!("WebDAV 服务器未返回强 ETag，无法安全同步"))?;

        let replace = |condition: &str, body: &'static [u8]| {
            self.agent
                .put(url.as_str())
                .header("Authorization", &authorization)
                .header("If-Match", condition)
                .send(body)
                .context("验证 WebDAV 条件写入失败")
        };
        let response = replace(&etag, b"probe-2")?;
        if !response.status().is_success() {
            return Err(self.error("验证条件写入", response));
        }
        let response = replace("\"openliterature-stale\"", b"probe-3")?;
        let status = response.status();
        if status == ureq::http::StatusCode::PRECONDITION_FAILED {
            let _ = self
                .agent
                .delete(url.as_str())
                .header("Authorization", &authorization)
                .call();
            return Ok(());
        }
        if status.is_success() {
            bail!("WebDAV 服务器忽略了 If-Match，多设备同步可能互相覆盖；请换用支持条件写入的服务");
        }
        Err(self.error("验证条件写入", response))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(url: &str) -> SyncConfig {
        SyncConfig {
            webdav_url: url.to_string(),
            webdav_username: "user".into(),
            ..Default::default()
        }
    }

    #[test]
    fn normalizes_collection_urls() {
        let client = WebdavClient::new(&config("https://dav.example.com/lib"), "secret").unwrap();
        assert_eq!(
            client.url_for("manifest.json").unwrap().as_str(),
            "https://dav.example.com/lib/manifest.json"
        );
    }

    #[test]
    fn rejects_non_webdav_schemes() {
        assert!(WebdavClient::new(&config("file:///tmp/lib"), "secret").is_err());
        assert!(WebdavClient::new(&config("https://dav.example.com/lib"), "").is_err());
        assert!(
            WebdavClient::new(&config("https://dav.example.com/lib?token=x"), "secret").is_err()
        );
    }
}
