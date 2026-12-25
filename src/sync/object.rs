//! Manifest-based two-way sync for object stores (S3-compatible and WebDAV).
//!
//! The remote layout is deliberately small:
//!
//! ```text
//! manifest.json             current file manifest, updated with If-Match
//! blob-<sha256>             immutable, content-addressed file bytes
//! ```
//!
//! Each device keeps the last agreed manifest in the machine-local app config
//! directory. A pass scans the workspace, merges local and remote changes
//! against that base, uploads unavoidable blobs, applies downloaded files and
//! finally advances `manifest.json` with a compare-and-swap. Downloads are
//! staged and only moved into the workspace after the CAS succeeds, so a losing
//! writer never applies stale deletions or overwrites. Concurrent edits to the
//! same file stop the pass instead of silently overwriting either side.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{config, net};

use super::{SyncBackend, SyncConfig, SyncOutcome, secret_identity};

const FORMAT_VERSION: u32 = 1;
const MAX_CAS_RETRIES: usize = 5;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Manifest {
    #[serde(default)]
    format: u32,
    #[serde(default)]
    version: u64,
    #[serde(default)]
    updated_at: u64,
    #[serde(default)]
    files: BTreeMap<String, FileEntry>,
    #[serde(default)]
    dirs: BTreeSet<String>,
}

impl Manifest {
    fn empty() -> Self {
        Self {
            format: FORMAT_VERSION,
            ..Default::default()
        }
    }

    fn validate(&self) -> Result<()> {
        if self.format != 0 && self.format != FORMAT_VERSION {
            bail!(
                "远端同步清单版本不受支持（format {}），请升级 OpenLiterature",
                self.format
            );
        }
        for (path, entry) in &self.files {
            if !safe_relative_key(path) {
                bail!("远端同步清单包含非法路径：{path}");
            }
            if entry.hash.len() != 64 || !entry.hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                bail!("远端同步清单包含非法文件哈希：{path}");
            }
        }
        for dir in &self.dirs {
            if !safe_relative_key(dir) {
                bail!("远端同步清单包含非法目录：{dir}");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct FileEntry {
    hash: String,
    size: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LocalState {
    identity: String,
    base: Manifest,
    hashes: BTreeMap<String, CachedHash>,
    last_sync_at: u64,
    conditions_verified: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedHash {
    size: u64,
    mtime_ns: u64,
    hash: String,
}

pub(super) struct RemoteManifest {
    pub(super) manifest: Manifest,
    pub(super) etag: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ManifestPut {
    Ok,
    PreconditionFailed,
}

/// The narrow storage contract shared by WebDAV and S3. Blobs are immutable
/// and addressed by SHA-256, so only the manifest needs conditional writes.
pub(super) trait RemoteStore {
    fn get_manifest(&self) -> Result<Option<RemoteManifest>>;
    fn put_manifest(&self, body: &[u8], etag: Option<&str>) -> Result<ManifestPut>;
    fn put_blob(&self, hash: &str, file: &Path) -> Result<()>;
    fn get_blob_to_file(&self, hash: &str, dest: &Path) -> Result<()>;
    fn ensure_root(&self) -> Result<()>;
    /// Refuse a backend that accepts ETags but ignores conditional headers:
    /// otherwise a lost manifest update would silently overwrite another
    /// device's work.
    fn verify_conditional_writes(&self) -> Result<()>;
}

pub(super) fn sync_object_workspace(
    root: &Path,
    settings: &SyncConfig,
    secret: &str,
) -> Result<SyncOutcome> {
    let store: Box<dyn RemoteStore> = match SyncBackend::from_config(settings) {
        SyncBackend::WebDav => Box::new(super::webdav::WebdavClient::new(settings, secret)?),
        SyncBackend::S3 => Box::new(super::s3::S3Client::new(settings, secret)?),
        SyncBackend::Git => bail!("Git 同步由独立流程处理"),
    };
    sync_with_store(root, settings, store.as_ref())
}

pub(super) fn http_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
            .timeout_connect(Some(std::time::Duration::from_secs(15)))
            .http_status_as_error(false)
            .proxy(net::app_proxy())
            .user_agent("OpenLiterature-Sync")
            .build(),
    )
}

pub(super) fn blob_key(hash: &str) -> String {
    // Flat, content-addressed names keep WebDAV usable without MKCOL: the
    // configured collection must exist, but no subdirectories are created.
    format!("blob-{hash}")
}

pub(super) fn join_prefix(prefix: &str, key: &str) -> String {
    let prefix = prefix.trim().trim_matches('/');
    let key = key.trim_start_matches('/');
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}/{key}")
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn sync_with_store(
    root: &Path,
    settings: &SyncConfig,
    store: &dyn RemoteStore,
) -> Result<SyncOutcome> {
    let identity = secret_identity(settings);
    let state_path = state_path(root, &identity);
    sync_with_store_at(root, store, &state_path, &identity)
}

fn sync_with_store_at(
    root: &Path,
    store: &dyn RemoteStore,
    state_path: &Path,
    identity: &str,
) -> Result<SyncOutcome> {
    if !root.is_dir() {
        bail!("书库目录不存在：{}", root.display());
    }
    store.ensure_root()?;
    let mut state = load_state(state_path, identity)?;
    if !state.conditions_verified {
        store.verify_conditional_writes()?;
        state.conditions_verified = true;
    }
    let base = state.base.clone();
    let (mut local, mut hashes) = scan_workspace(root, &state.hashes)?;
    let prefer_remote = base.files.is_empty() && items_are_empty(root);

    let mut uploaded = 0usize;
    let mut downloaded = 0usize;
    let mut local_deleted = 0usize;
    let mut remote_deleted = 0usize;

    for _ in 0..MAX_CAS_RETRIES {
        let remote = store.get_manifest()?;
        let remote_manifest = remote
            .as_ref()
            .map(|remote| remote.manifest.clone())
            .unwrap_or_else(Manifest::empty);
        remote_manifest.validate()?;
        if remote.is_none() && !base.files.is_empty() {
            bail!("远端同步清单不存在，可能已被删除；为避免误删本地文件，本次同步已停止。");
        }

        let plan = merge(&base, &local, &remote_manifest, prefer_remote)?;
        if !plan.conflicts.is_empty() {
            bail!(
                "本地与远端都修改了同一批文件，自动同步已停止：{}。请先手动合并或恢复其中一侧。",
                plan.conflicts.join("、")
            );
        }

        let next = Manifest {
            format: FORMAT_VERSION,
            version: remote_manifest.version.saturating_add(1),
            updated_at: unix_timestamp(),
            files: plan.files.clone(),
            dirs: plan.dirs.clone(),
        };

        let has_changes = !plan.uploads.is_empty()
            || !plan.downloads.is_empty()
            || !plan.local_deletes.is_empty()
            || !plan.remote_deletes.is_empty()
            || !plan.local_dirs.is_empty()
            || !plan.remote_dirs.is_empty();
        let manifest_changed = remote.is_none()
            || remote_manifest.files != next.files
            || remote_manifest.dirs != next.dirs;

        if !has_changes && !manifest_changed {
            state.base = remote_manifest;
            state.hashes = hashes.clone();
            state.last_sync_at = unix_timestamp();
            save_state(state_path, &state)?;
            return Ok(SyncOutcome {
                pulled: false,
                pushed: false,
                committed: false,
                message: "已是最新".to_string(),
            });
        }

        for path in &plan.uploads {
            let entry = local
                .files
                .get(path)
                .ok_or_else(|| anyhow!("本地文件消失：{path}"))?;
            store.put_blob(&entry.hash, &root.join(path))?;
        }

        // Stage downloads inside the workspace so the final rename is atomic,
        // but do not touch user files until the manifest CAS succeeds.
        let mut staged: Vec<(tempfile::NamedTempFile, String)> = Vec::new();
        let staging = if plan.downloads.is_empty() {
            None
        } else {
            Some(
                tempfile::Builder::new()
                    .prefix(".sync-")
                    .tempdir_in(root)
                    .context("创建同步暂存目录")?,
            )
        };
        if let Some(staging) = &staging {
            for (path, entry) in &plan.downloads {
                let temporary =
                    tempfile::NamedTempFile::new_in(staging.path()).context("创建同步暂存文件")?;
                download_file(store, temporary.path(), path, entry)?;
                staged.push((temporary, path.clone()));
            }
        }

        let body = serde_json::to_vec_pretty(&next).context("序列化同步清单")?;
        let etag = remote.as_ref().map(|remote| remote.etag.as_str());
        match store.put_manifest(&body, etag)? {
            ManifestPut::Ok => {
                for (temporary, path) in staged {
                    apply_download(root, temporary, &path)?;
                }
                for path in &plan.local_deletes {
                    remove_file_if_present(&root.join(path))?;
                }
                for dir in &plan.remote_dirs {
                    fs::create_dir_all(root.join(dir))
                        .with_context(|| format!("创建同步目录 {}", root.join(dir).display()))?;
                }
                for dir in &plan.local_dirs {
                    remove_dir_if_empty(&root.join(dir));
                }
                downloaded += plan.downloads.len();
                uploaded += plan.uploads.len();
                local_deleted += plan.local_deletes.len();
                remote_deleted += plan.remote_deletes.len();
                drop(staging);
                state.base = next;
                state.hashes = hashes.clone();
                state.last_sync_at = unix_timestamp();
                save_state(state_path, &state)?;
                let message = match (downloaded > 0, uploaded > 0) {
                    (true, true) => "已同步（下载远端更新并上传本地修改）",
                    (true, false) => "已拉取远端更新",
                    (false, true) => "已推送本地修改",
                    (false, false) => "已同步",
                };
                return Ok(SyncOutcome {
                    pulled: downloaded > 0 || local_deleted > 0,
                    pushed: uploaded > 0 || remote_deleted > 0,
                    committed: uploaded > 0,
                    message: message.to_string(),
                });
            }
            ManifestPut::PreconditionFailed => {
                // Another device advanced the manifest after our GET. Uploaded
                // blobs are content-addressed and harmless, and staged
                // downloads are discarded; rescan and merge against the winner.
                drop(staged);
                drop(staging);
                let (rescanned, rescanned_hashes) = scan_workspace(root, &hashes)?;
                local = rescanned;
                hashes = rescanned_hashes;
                continue;
            }
        }
    }
    bail!("远端清单同时被其他设备修改，重试后仍未成功；请稍后再同步")
}

/// Merge result with concrete paths to move and the target manifests.
struct MergePlan {
    uploads: Vec<String>,
    downloads: Vec<(String, FileEntry)>,
    local_deletes: Vec<String>,
    remote_deletes: Vec<String>,
    local_dirs: Vec<String>,
    remote_dirs: Vec<String>,
    files: BTreeMap<String, FileEntry>,
    dirs: BTreeSet<String>,
    conflicts: Vec<String>,
}

fn merge(
    base: &Manifest,
    local: &Manifest,
    remote: &Manifest,
    prefer_remote: bool,
) -> Result<MergePlan> {
    let mut plan = MergePlan {
        uploads: Vec::new(),
        downloads: Vec::new(),
        local_deletes: Vec::new(),
        remote_deletes: Vec::new(),
        local_dirs: Vec::new(),
        remote_dirs: Vec::new(),
        files: BTreeMap::new(),
        dirs: BTreeSet::new(),
        conflicts: Vec::new(),
    };

    let paths = base
        .files
        .keys()
        .chain(local.files.keys())
        .chain(remote.files.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for path in paths {
        let base_entry = base.files.get(&path);
        let local_entry = local.files.get(&path);
        let remote_entry = remote.files.get(&path);
        if local_entry == remote_entry {
            if let Some(entry) = local_entry {
                plan.files.insert(path, entry.clone());
            }
            continue;
        }
        let local_changed = local_entry != base_entry;
        let remote_changed = remote_entry != base_entry;
        if !local_changed {
            if let Some(entry) = remote_entry {
                plan.downloads.push((path.clone(), entry.clone()));
                plan.files.insert(path, entry.clone());
            } else {
                plan.local_deletes.push(path);
            }
        } else if !remote_changed {
            if let Some(entry) = local_entry {
                plan.uploads.push(path.clone());
                plan.files.insert(path, entry.clone());
            } else {
                plan.remote_deletes.push(path);
            }
        } else if prefer_remote {
            if let Some(entry) = remote_entry {
                plan.downloads.push((path.clone(), entry.clone()));
                plan.files.insert(path, entry.clone());
            } else {
                plan.local_deletes.push(path);
            }
        } else {
            plan.conflicts.push(path);
        }
    }

    let dirs = base
        .dirs
        .iter()
        .chain(local.dirs.iter())
        .chain(remote.dirs.iter())
        .cloned()
        .collect::<BTreeSet<_>>();
    for dir in dirs {
        let in_base = base.dirs.contains(&dir);
        let in_local = local.dirs.contains(&dir);
        let in_remote = remote.dirs.contains(&dir);
        if in_local == in_remote {
            if in_local {
                plan.dirs.insert(dir);
            }
            continue;
        }
        let local_changed = in_local != in_base;
        let remote_changed = in_remote != in_base;
        if !local_changed {
            if in_remote {
                plan.remote_dirs.push(dir.clone());
                plan.dirs.insert(dir);
            } else {
                plan.local_dirs.push(dir);
            }
        } else if !remote_changed {
            if in_local {
                plan.dirs.insert(dir);
            } else {
                plan.remote_dirs.push(dir);
            }
        } else {
            // Directory presence has no content; a concurrent add wins over a
            // delete, and a directory that exists on either side is kept.
            if in_local || in_remote {
                plan.dirs.insert(dir.clone());
                if !in_local {
                    plan.remote_dirs.push(dir);
                }
            }
        }
    }
    Ok(plan)
}

fn scan_workspace(
    root: &Path,
    cache: &BTreeMap<String, CachedHash>,
) -> Result<(Manifest, BTreeMap<String, CachedHash>)> {
    let mut manifest = Manifest::empty();
    let mut hashes = BTreeMap::new();
    scan_dir(root, root, cache, &mut manifest, &mut hashes)?;
    Ok((manifest, hashes))
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    cache: &BTreeMap<String, CachedHash>,
    manifest: &mut Manifest,
    hashes: &mut BTreeMap<String, CachedHash>,
) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("读取目录 {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if excluded_name(&name) {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .with_context(|| format!("计算相对路径 {}", path.display()))?;
        let key = relative_key(rel)?;
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            manifest.dirs.insert(key.clone());
            scan_dir(root, &path, cache, manifest, hashes)?;
        } else if metadata.is_file() {
            let size = metadata.len();
            let mtime_ns = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos().min(u128::from(u64::MAX)) as u64)
                .unwrap_or(0);
            let hash = if let Some(cached) = cache.get(&key)
                && cached.size == size
                && cached.mtime_ns == mtime_ns
            {
                cached.hash.clone()
            } else {
                hash_file(&path)?
            };
            hashes.insert(
                key.clone(),
                CachedHash {
                    size,
                    mtime_ns,
                    hash: hash.clone(),
                },
            );
            manifest.files.insert(key, FileEntry { hash, size });
        }
    }
    Ok(())
}

fn excluded_name(name: &str) -> bool {
    if name.starts_with(".sync-") {
        return true;
    }
    matches!(
        name,
        ".git"
            | ".trash"
            | ".preview"
            | ".DS_Store"
            | "Thumbs.db"
            | "library.sqlite-wal"
            | "library.sqlite-shm"
            | "library.sqlite-journal"
    )
}

fn relative_key(path: &Path) -> Result<String> {
    path.to_str()
        .map(|value| value.replace('\\', "/"))
        .filter(|value| safe_relative_key(value))
        .ok_or_else(|| anyhow!("文件路径不是有效的 UTF-8 相对路径：{}", path.display()))
}

fn safe_relative_key(key: &str) -> bool {
    !key.is_empty()
        && !key.starts_with('/')
        && !key.contains('\\')
        && key
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn hash_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("读取 {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn download_file(
    store: &dyn RemoteStore,
    destination: &Path,
    path: &str,
    entry: &FileEntry,
) -> Result<()> {
    store.get_blob_to_file(&entry.hash, destination)?;
    let actual = hash_file(destination)?;
    if actual != entry.hash {
        bail!("下载的文件校验失败：{path}");
    }
    if fs::metadata(destination)?.len() != entry.size {
        bail!("下载的文件大小不一致：{path}");
    }
    Ok(())
}

fn apply_download(root: &Path, source: tempfile::NamedTempFile, path: &str) -> Result<()> {
    let target = root.join(path);
    let parent = target
        .parent()
        .ok_or_else(|| anyhow!("非法同步路径：{path}"))?;
    fs::create_dir_all(parent)?;
    source
        .persist(&target)
        .map_err(|error| anyhow!("写入 {} 失败：{}", target.display(), error.error))?;
    Ok(())
}

fn remove_file_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("删除 {}", path.display())),
    }
}

fn remove_dir_if_empty(path: &Path) {
    let _ = fs::remove_dir(path);
}

fn items_are_empty(root: &Path) -> bool {
    let Ok(entries) = fs::read_dir(root.join("items")) else {
        return true;
    };
    !entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_none_or(|name| !name.starts_with('.'))
    })
}

fn state_path(root: &Path, identity: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(identity.as_bytes());
    hasher.update(b"\0");
    hasher.update(root.to_string_lossy().as_bytes());
    config::app_config_dir()
        .join("sync-state")
        .join(format!("{}.json", hex(&hasher.finalize())))
}

fn load_state(path: &Path, identity: &str) -> Result<LocalState> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LocalState {
                identity: identity.to_string(),
                ..Default::default()
            });
        }
        Err(error) => return Err(error).with_context(|| format!("读取 {}", path.display())),
    };
    let mut state: LocalState =
        serde_json::from_str(&text).with_context(|| format!("解析同步状态 {}", path.display()))?;
    if state.identity != identity {
        state = LocalState {
            identity: identity.to_string(),
            ..Default::default()
        };
    }
    state.base.validate()?;
    Ok(state)
}

fn save_state(path: &Path, state: &LocalState) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_vec_pretty(state)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

pub(super) fn probe_key() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!(".sync-probe-{}-{nanos}", std::process::id())
}

pub(super) fn strong_etag(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.starts_with("W/") {
        None
    } else {
        Some(value.to_string())
    }
}

fn unix_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct MemoryData {
        manifest: Option<(Vec<u8>, String)>,
        etag_seq: u64,
        blobs: BTreeMap<String, Vec<u8>>,
    }

    #[derive(Default)]
    struct MemoryStore {
        data: RefCell<MemoryData>,
        race_manifest: RefCell<Option<Manifest>>,
    }

    impl MemoryStore {
        fn restore_before_next_put(&self, manifest: Manifest) {
            *self.race_manifest.borrow_mut() = Some(manifest);
        }
    }

    impl RemoteStore for MemoryStore {
        fn get_manifest(&self) -> Result<Option<RemoteManifest>> {
            let data = self.data.borrow();
            match &data.manifest {
                Some((body, etag)) => Ok(Some(RemoteManifest {
                    manifest: serde_json::from_slice(body)?,
                    etag: etag.clone(),
                })),
                None => Ok(None),
            }
        }

        fn put_manifest(&self, body: &[u8], etag: Option<&str>) -> Result<ManifestPut> {
            let mut data = self.data.borrow_mut();
            if let Some(winner) = self.race_manifest.borrow_mut().take() {
                data.etag_seq += 1;
                data.manifest = Some((
                    serde_json::to_vec(&winner)?,
                    format!("\"race-{}\"", data.etag_seq),
                ));
            }
            match (&data.manifest, etag) {
                (None, Some(_)) => return Ok(ManifestPut::PreconditionFailed),
                (Some(_), None) => return Ok(ManifestPut::PreconditionFailed),
                (Some((_, current)), Some(expected)) if current != expected => {
                    return Ok(ManifestPut::PreconditionFailed);
                }
                _ => {}
            }
            data.etag_seq += 1;
            data.manifest = Some((body.to_vec(), format!("\"mem-{}\"", data.etag_seq)));
            Ok(ManifestPut::Ok)
        }

        fn put_blob(&self, hash: &str, file: &Path) -> Result<()> {
            let bytes = fs::read(file)?;
            self.data.borrow_mut().blobs.insert(hash.to_string(), bytes);
            Ok(())
        }

        fn get_blob_to_file(&self, hash: &str, dest: &Path) -> Result<()> {
            let bytes = self
                .data
                .borrow()
                .blobs
                .get(hash)
                .cloned()
                .ok_or_else(|| anyhow!("missing blob {hash}"))?;
            fs::write(dest, bytes)?;
            Ok(())
        }

        fn ensure_root(&self) -> Result<()> {
            Ok(())
        }

        fn verify_conditional_writes(&self) -> Result<()> {
            Ok(())
        }
    }

    fn object_settings() -> SyncConfig {
        SyncConfig {
            backend: "webdav".into(),
            webdav_url: "https://dav.example.com/library/".into(),
            webdav_username: "user".into(),
            ..Default::default()
        }
    }

    fn write(root: &Path, relative: &str, content: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn read(root: &Path, relative: &str) -> String {
        fs::read_to_string(root.join(relative)).unwrap()
    }

    fn sync(root: &Path, store: &MemoryStore, state: &Path) -> Result<SyncOutcome> {
        sync_with_store_at(root, store, state, &secret_identity(&object_settings()))
    }

    #[test]
    fn two_devices_converge_and_keep_independent_changes() {
        let sandbox = tempfile::tempdir().unwrap();
        let a = sandbox.path().join("a");
        let b = sandbox.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let store = MemoryStore::default();
        let state_a = sandbox.path().join("a.state.json");
        let state_b = sandbox.path().join("b.state.json");

        write(&a, "items/a/note.md", "one");
        let first = sync(&a, &store, &state_a).unwrap();
        assert!(first.pushed);
        assert!(sync(&b, &store, &state_b).unwrap().pulled);
        assert_eq!(read(&b, "items/a/note.md"), "one");

        write(&a, "items/a/note.md", "two");
        write(&a, "items/b/note.md", "bee");
        sync(&a, &store, &state_a).unwrap();

        write(&b, "items/c/note.md", "cee");
        sync(&b, &store, &state_b).unwrap();
        assert_eq!(read(&b, "items/a/note.md"), "two");
        assert_eq!(read(&b, "items/c/note.md"), "cee");
        sync(&a, &store, &state_a).unwrap();
        assert_eq!(read(&a, "items/c/note.md"), "cee");

        fs::remove_file(a.join("items/b/note.md")).unwrap();
        sync(&a, &store, &state_a).unwrap();
        sync(&b, &store, &state_b).unwrap();
        assert!(!b.join("items/b/note.md").exists());
    }

    #[test]
    fn lost_cas_does_not_apply_stale_remote_deletions() {
        let sandbox = tempfile::tempdir().unwrap();
        let a = sandbox.path().join("a");
        let b = sandbox.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let store = MemoryStore::default();
        let state_a = sandbox.path().join("a.state.json");
        let state_b = sandbox.path().join("b.state.json");

        write(&a, "items/a/paper.md", "base");
        sync(&a, &store, &state_a).unwrap();
        sync(&b, &store, &state_b).unwrap();

        fs::remove_file(b.join("items/a/paper.md")).unwrap();
        sync(&b, &store, &state_b).unwrap();
        assert!(
            store
                .get_manifest()
                .unwrap()
                .unwrap()
                .manifest
                .files
                .is_empty()
        );

        let mut winning = store.get_manifest().unwrap().unwrap().manifest;
        winning.version += 1;
        winning.files.insert(
            "items/a/paper.md".to_string(),
            FileEntry {
                hash: sha256_hex(b"base"),
                size: 4,
            },
        );
        store.restore_before_next_put(winning);

        sync(&a, &store, &state_a).unwrap();
        assert_eq!(read(&a, "items/a/paper.md"), "base");
        assert!(
            store
                .get_manifest()
                .unwrap()
                .unwrap()
                .manifest
                .files
                .contains_key("items/a/paper.md")
        );
    }

    #[test]
    fn concurrent_same_file_edits_stop_without_overwriting() {
        let sandbox = tempfile::tempdir().unwrap();
        let a = sandbox.path().join("a");
        let b = sandbox.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let store = MemoryStore::default();
        let state_a = sandbox.path().join("a.state.json");
        let state_b = sandbox.path().join("b.state.json");

        write(&a, "items/a/note.md", "base");
        sync(&a, &store, &state_a).unwrap();
        sync(&b, &store, &state_b).unwrap();

        write(&a, "items/a/note.md", "from-a");
        sync(&a, &store, &state_a).unwrap();
        write(&b, "items/a/note.md", "from-b");
        let error = sync(&b, &store, &state_b).unwrap_err();
        assert!(format!("{error:#}").contains("items/a/note.md"));
        assert_eq!(read(&b, "items/a/note.md"), "from-b");
        let remote = store.get_manifest().unwrap().unwrap();
        assert_eq!(
            remote
                .manifest
                .files
                .get("items/a/note.md")
                .map(|entry| entry.hash.clone()),
            Some(sha256_hex(b"from-a"))
        );

        write(&b, "items/a/note.md", "from-a");
        sync(&b, &store, &state_b).unwrap();
        assert_eq!(read(&b, "items/a/note.md"), "from-a");
    }

    fn manifest(entries: &[(&str, &str)]) -> Manifest {
        Manifest {
            format: FORMAT_VERSION,
            version: 1,
            updated_at: 1,
            files: entries
                .iter()
                .map(|(path, hash)| {
                    (
                        (*path).to_string(),
                        FileEntry {
                            hash: format!("{hash:0>64}"),
                            size: 1,
                        },
                    )
                })
                .collect(),
            dirs: BTreeSet::new(),
        }
    }

    #[test]
    fn merge_downloads_remote_changes_and_uploads_local_ones() {
        let base = manifest(&[("items/a/paper.txt", "a")]);
        let local = manifest(&[("items/a/paper.txt", "a"), ("items/b/paper.txt", "b")]);
        let remote = manifest(&[("items/a/paper.txt", "c"), ("items/c/paper.txt", "c")]);
        let plan = merge(&base, &local, &remote, false).unwrap();
        assert!(plan.conflicts.is_empty());
        assert_eq!(plan.uploads, vec!["items/b/paper.txt"]);
        assert_eq!(plan.downloads.len(), 2);
        assert_eq!(plan.files.len(), 3);
    }

    #[test]
    fn merge_reports_same_file_conflicts() {
        let base = manifest(&[("config/config.json", "a")]);
        let local = manifest(&[("config/config.json", "b")]);
        let remote = manifest(&[("config/config.json", "c")]);
        let plan = merge(&base, &local, &remote, false).unwrap();
        assert_eq!(plan.conflicts, vec!["config/config.json"]);
    }

    #[test]
    fn empty_local_items_prefer_remote_on_first_integration() {
        let local = manifest(&[("library.sqlite", "a")]);
        let remote = manifest(&[("library.sqlite", "b")]);
        let plan = merge(&Manifest::empty(), &local, &remote, true).unwrap();
        assert!(plan.conflicts.is_empty());
        assert_eq!(plan.downloads.len(), 1);
    }

    #[test]
    fn deleted_remote_file_is_removed_when_local_is_unchanged() {
        let base = manifest(&[("a.txt", "a")]);
        let local = base.clone();
        let remote = Manifest::empty();
        let plan = merge(&base, &local, &remote, false).unwrap();
        assert_eq!(plan.local_deletes, vec!["a.txt"]);
        assert!(plan.files.is_empty());
    }

    #[test]
    fn state_paths_are_stable_and_scoped() {
        let first = state_path(Path::new("/tmp/library-a"), "webdav:x");
        let second = state_path(Path::new("/tmp/library-b"), "webdav:x");
        assert_ne!(first, second);
        assert_eq!(first, state_path(Path::new("/tmp/library-a"), "webdav:x"));
    }
}
