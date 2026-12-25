//! Git-backed workspace sync.
//!
//! The selected library folder is the working tree. The remote URL stays clean
//! in `.git/config`; the GitHub token is passed to each git command through an
//! ephemeral HTTP header and is never written to disk by this module.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::config::SyncConfig;

mod object;
mod s3;
mod webdav;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBackend {
    Git,
    WebDav,
    S3,
}

impl SyncBackend {
    pub fn from_config(settings: &SyncConfig) -> Self {
        match settings.backend.trim().to_ascii_lowercase().as_str() {
            "webdav" => Self::WebDav,
            "s3" => Self::S3,
            _ => Self::Git,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::WebDav => "webdav",
            Self::S3 => "s3",
        }
    }
}

/// Stable, non-secret key for the machine-local credential store. Changing an
/// endpoint/account makes the previous secret unreachable instead of silently
/// sending it to a different server.
pub fn secret_identity(settings: &SyncConfig) -> String {
    match SyncBackend::from_config(settings) {
        SyncBackend::Git => settings.repository.trim().to_string(),
        SyncBackend::WebDav => format!(
            "webdav:{}|{}",
            settings.webdav_url.trim().trim_end_matches('/'),
            settings.webdav_username.trim()
        ),
        SyncBackend::S3 => format!(
            "s3:{}|{}|{}|{}",
            settings.s3_endpoint.trim().trim_end_matches('/'),
            settings.s3_bucket.trim(),
            settings.s3_prefix.trim().trim_matches('/'),
            settings.s3_access_key.trim()
        ),
    }
}

pub fn validate_sync_config(settings: &SyncConfig) -> Result<()> {
    match SyncBackend::from_config(settings) {
        SyncBackend::Git => {
            validate_repository(&settings.repository)?;
        }
        SyncBackend::WebDav => {
            let raw = settings.webdav_url.trim();
            if raw.is_empty() {
                bail!("请输入 WebDAV 目录地址");
            }
            let url = url::Url::parse(raw).map_err(|_| anyhow!("WebDAV 地址格式不正确"))?;
            if !matches!(url.scheme(), "http" | "https") {
                bail!("WebDAV 地址必须使用 http:// 或 https://");
            }
            if url.host_str().is_none() {
                bail!("WebDAV 地址缺少主机名");
            }
            if settings.webdav_username.trim().is_empty() {
                bail!("请输入 WebDAV 用户名");
            }
        }
        SyncBackend::S3 => {
            let raw = settings.s3_endpoint.trim();
            if raw.is_empty() {
                bail!("请输入 S3 Endpoint");
            }
            let url = url::Url::parse(raw).map_err(|_| anyhow!("S3 Endpoint 格式不正确"))?;
            if !matches!(url.scheme(), "http" | "https") {
                bail!("S3 Endpoint 必须使用 http:// 或 https://");
            }
            if url.host_str().is_none() {
                bail!("S3 Endpoint 缺少主机名");
            }
            if settings.s3_bucket.trim().is_empty() {
                bail!("请输入 S3 Bucket");
            }
            if settings.s3_region.trim().is_empty() {
                bail!("请输入 S3 区域（R2 填 auto）");
            }
            if settings.s3_access_key.trim().is_empty() {
                bail!("请输入 S3 Access Key ID");
            }
        }
    }
    Ok(())
}

pub fn sync_workspace_configured(
    root: &Path,
    settings: &SyncConfig,
    secret: &str,
) -> Result<SyncOutcome> {
    validate_sync_config(settings)?;
    match SyncBackend::from_config(settings) {
        SyncBackend::Git => sync_workspace(root, &settings.repository, secret),
        SyncBackend::WebDav | SyncBackend::S3 => {
            if secret.trim().is_empty() {
                bail!("同步凭据为空，请重新填写密码或密钥");
            }
            object::sync_object_workspace(root, settings, secret)
        }
    }
}

#[derive(Clone, Debug)]
pub struct SyncOutcome {
    pub pulled: bool,
    pub pushed: bool,
    pub committed: bool,
    pub message: String,
}

/// Accept the HTTPS clone URL users copy from GitHub. Credentials embedded in
/// the URL are rejected so the token only travels through the local secret
/// store and process environment.
pub fn validate_repository(raw: &str) -> Result<String> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() {
        bail!("请输入 GitHub 仓库链接");
    }
    let Some(rest) = url.strip_prefix("https://") else {
        bail!("请使用 HTTPS 仓库链接（例如 https://github.com/user/repo.git）");
    };
    let Some((host, path)) = rest.split_once('/') else {
        bail!("仓库链接缺少仓库路径");
    };
    if host.is_empty() || path.is_empty() {
        bail!("仓库链接格式不正确");
    }
    if host.contains('@') || path.contains('@') {
        bail!("不要把 token 写进仓库链接，请填在单独的 token 输入框");
    }
    if url.chars().any(char::is_whitespace) {
        bail!("仓库链接不能包含空格");
    }
    Ok(url.to_string())
}

pub fn sync_workspace(root: &Path, repository: &str, token: &str) -> Result<SyncOutcome> {
    let repository = validate_repository(repository)?;
    let token = token.trim();
    if token.is_empty() {
        bail!("请输入 GitHub token");
    }
    sync_workspace_checked(root, &repository, token)
}

fn sync_workspace_checked(root: &Path, repository: &str, token: &str) -> Result<SyncOutcome> {
    if !root.is_dir() {
        bail!("书库目录不存在：{}", root.display());
    }
    if is_git_repository(root) {
        // Keep line endings stable when the same library is edited on Windows,
        // macOS and Linux.
        let _ = run_git(root, token, &["config", "core.autocrlf", "false"]);
    } else {
        git_ok(root, token, &["init"])?;
        let _ = run_git(root, token, &["config", "core.autocrlf", "false"]);
    }
    ensure_excludes(root)?;
    ensure_remote(root, repository, token)?;

    let remote_branch = detect_remote_branch(root, token)?;
    let branch = remote_branch.clone().unwrap_or_else(|| "main".to_string());
    let newly_initialized = !head_exists(root, token)?;
    ensure_local_branch(root, token, &branch)?;
    if newly_initialized {
        let _ = git_ok(root, token, &["config", "openliterature.fresh", "true"]);
    }
    // The flag survives a failed first attempt, when HEAD already points at
    // the generated local commit but the remote has not been integrated yet.
    let fresh_workspace = newly_initialized || fresh_workspace_flag(root, token);

    // A freshly initialized workspace contains only generated config and a
    // database with no entries. On its first integration, the remote side
    // should win conflicts so a new device adopts the existing library. Once
    // the workspace has synced before, never auto-resolve conflicts, even if
    // its item list happens to be empty.
    let first_integration = fresh_workspace && items_are_empty(root);
    let committed = commit_local(root, token)?;

    let mut pulled = false;
    if remote_branch.is_some() {
        git_ok(root, token, &["fetch", "origin", &branch])?;
        pulled = integrate_remote(root, token, &branch, first_integration)?;
    }

    git_ok(
        root,
        token,
        &["push", "-u", "origin", &format!("HEAD:refs/heads/{branch}")],
    )?;
    let _ = run_git(root, token, &["config", "--unset", "openliterature.fresh"]);

    let message = match (pulled, committed) {
        (true, true) => "已同步（拉取远端更新并推送本地修改）".to_string(),
        (true, false) => "已拉取远端更新".to_string(),
        (false, true) => "已推送本地修改".to_string(),
        (false, false) => "已是最新".to_string(),
    };
    Ok(SyncOutcome {
        pulled,
        pushed: true,
        committed,
        message,
    })
}

fn is_git_repository(root: &Path) -> bool {
    root.join(".git").is_dir()
}

fn ensure_remote(root: &Path, repository: &str, token: &str) -> Result<()> {
    let remotes = git_ok(root, token, &["remote"])?;
    let has_origin = remotes.lines().any(|line| line.trim() == "origin");
    if has_origin {
        let current = git_ok(root, token, &["remote", "get-url", "origin"])?;
        if current.trim() != repository {
            git_ok(root, token, &["remote", "set-url", "origin", repository])?;
        }
    } else {
        git_ok(root, token, &["remote", "add", "origin", repository])?;
    }
    Ok(())
}

fn detect_remote_branch(root: &Path, token: &str) -> Result<Option<String>> {
    let output = run_git(root, token, &["ls-remote", "--symref", "origin", "HEAD"])?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("ref: refs/heads/")
            && let Some((branch, _)) = rest.split_once('\t')
            && !branch.is_empty()
        {
            return Ok(Some(branch.to_string()));
        }
    }
    Ok(None)
}

fn ensure_local_branch(root: &Path, token: &str, branch: &str) -> Result<()> {
    if head_exists(root, token)? {
        git_ok(root, token, &["branch", "-M", branch])?;
    } else {
        git_ok(root, token, &["checkout", "-B", branch])?;
    }
    Ok(())
}

fn fresh_workspace_flag(root: &Path, token: &str) -> bool {
    run_git(root, token, &["config", "--get", "openliterature.fresh"])
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "true"
        })
        .unwrap_or(false)
}

fn head_exists(root: &Path, token: &str) -> Result<bool> {
    let output = run_git(root, token, &["rev-parse", "--verify", "HEAD"])?;
    Ok(output.status.success())
}

fn commit_local(root: &Path, token: &str) -> Result<bool> {
    git_ok(root, token, &["add", "-A"])?;
    let diff = run_git(root, token, &["diff", "--cached", "--quiet"])?;
    if diff.status.success() {
        return Ok(false);
    }
    if diff.status.code() != Some(1) {
        return Err(friendly_git_error(diff));
    }
    git_ok(
        root,
        token,
        &[
            "-c",
            "user.name=OpenLiterature",
            "-c",
            "user.email=openliterature@localhost",
            "commit",
            "-m",
            &format!("sync: {}", unix_timestamp()),
        ],
    )?;
    Ok(true)
}

fn integrate_remote(root: &Path, token: &str, branch: &str, fresh_local: bool) -> Result<bool> {
    let remote = format!("origin/{branch}");
    if is_ancestor(root, token, &remote, "HEAD")? {
        return Ok(false);
    }
    if is_ancestor(root, token, "HEAD", &remote)? {
        git_ok(root, token, &["merge", "--ff-only", &remote])?;
        return Ok(true);
    }

    let mut args = vec![
        "-c",
        "user.name=OpenLiterature",
        "-c",
        "user.email=openliterature@localhost",
        "merge",
        "--no-edit",
        "--allow-unrelated-histories",
    ];
    if fresh_local {
        // A freshly created workspace has only generated config/DB files. Let
        // the remote side win those conflicts while keeping local-only files.
        args.extend(["-X", "theirs"]);
    }
    args.push(&remote);
    let output = run_git(root, token, &args)?;
    if output.status.success() {
        return Ok(true);
    }

    let conflicts = run_git(root, token, &["diff", "--name-only", "--diff-filter=U"])
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "未知文件".to_string());
    let _ = run_git(root, token, &["merge", "--abort"]);
    bail!(
        "本地与远端都有修改，自动合并冲突：{}。请先手动解决冲突后再同步。",
        conflicts.replace('\n', "、")
    )
}

fn is_ancestor(root: &Path, token: &str, ancestor: &str, descendant: &str) -> Result<bool> {
    let output = run_git(
        root,
        token,
        &["merge-base", "--is-ancestor", ancestor, descendant],
    )?;
    Ok(output.status.success())
}

fn items_are_empty(root: &Path) -> bool {
    let items = root.join("items");
    let Ok(entries) = fs::read_dir(items) else {
        return true;
    };
    !entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_none_or(|name| !name.starts_with('.'))
    })
}

fn ensure_excludes(root: &Path) -> Result<()> {
    let info = root.join(".git").join("info");
    fs::create_dir_all(&info).with_context(|| format!("creating {}", info.display()))?;
    let path = info.join("exclude");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    if existing.contains("# OpenLiterature sync") {
        return Ok(());
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(
        "# OpenLiterature sync\n.DS_Store\n.trash/\n**/.preview/\nlibrary.sqlite-journal\nlibrary.sqlite-wal\nlibrary.sqlite-shm\n",
    );
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

fn git_ok(root: &Path, token: &str, args: &[&str]) -> Result<String> {
    let output = run_git(root, token, args)?;
    if !output.status.success() {
        return Err(anyhow!(
            "git {} 失败：{}",
            args.join(" "),
            friendly_git_error(output)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn run_git(root: &Path, token: &str, args: &[&str]) -> Result<Output> {
    let binary = std::env::var("OPENLITERATURE_GIT").unwrap_or_else(|_| "git".to_string());
    let mut command = Command::new(&binary);
    command
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("LC_ALL", "C")
        .env("LANG", "C");
    if !token.is_empty() {
        let auth = STANDARD.encode(format!("x-access-token:{token}"));
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {auth}"));
    }
    if let Some(proxy) = crate::net::subprocess_proxy_url() {
        command
            .env("HTTP_PROXY", &proxy)
            .env("HTTPS_PROXY", &proxy)
            .env("http_proxy", &proxy)
            .env("https_proxy", &proxy)
            .env("ALL_PROXY", &proxy)
            .env("NO_PROXY", "localhost,127.0.0.1")
            .env("no_proxy", "localhost,127.0.0.1");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            anyhow!("未找到 git 命令，请先安装 Git 并确保它在 PATH 中")
        } else {
            anyhow!("无法运行 git：{error}")
        }
    })
}

fn friendly_git_error(output: Output) -> anyhow::Error {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let text = if stderr.is_empty() { stdout } else { stderr };
    let lower = text.to_lowercase();
    if lower.contains("authentication failed")
        || lower.contains("invalid username or password")
        || lower.contains("could not read username")
        || lower.contains("permission denied")
    {
        return anyhow!("GitHub 认证失败，请检查 token 是否有效以及是否有该仓库的读写权限");
    }
    if lower.contains("repository not found") || lower.contains("not found") {
        return anyhow!("GitHub 仓库不存在或无权限访问：{text}");
    }
    if lower.contains("non-fast-forward") || lower.contains("fetch first") {
        return anyhow!("远端已有新提交，请稍后重试同步：{text}");
    }
    if text.is_empty() {
        anyhow!("git 操作失败（exit {:?}）", output.status.code())
    } else {
        anyhow!("git 操作失败：{text}")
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
    use super::*;

    #[test]
    fn accepts_https_github_urls() {
        assert_eq!(
            validate_repository(" https://github.com/user/repo.git/ ").unwrap(),
            "https://github.com/user/repo.git"
        );
    }

    #[test]
    fn two_workspaces_converge_through_a_bare_remote() {
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = sandbox.path().join("remote.git");
        let status = Command::new("git")
            .args(["init", "--bare"])
            .arg(&remote)
            .status()
            .unwrap();
        assert!(status.success());
        let remote_url = remote.display().to_string();

        let first = sandbox.path().join("first");
        fs::create_dir_all(first.join("items/alpha")).unwrap();
        fs::write(first.join("items/alpha/paper.txt"), "alpha").unwrap();
        sync_workspace_checked(&first, &remote_url, "").unwrap();

        let second = sandbox.path().join("second");
        fs::create_dir_all(second.join("config")).unwrap();
        fs::write(second.join("config/seed.txt"), "seed").unwrap();
        sync_workspace_checked(&second, &remote_url, "").unwrap();
        assert_eq!(
            fs::read_to_string(second.join("items/alpha/paper.txt")).unwrap(),
            "alpha"
        );

        fs::create_dir_all(second.join("items/beta")).unwrap();
        fs::write(second.join("items/beta/paper.txt"), "beta").unwrap();
        sync_workspace_checked(&second, &remote_url, "").unwrap();

        fs::create_dir_all(first.join("items/gamma")).unwrap();
        fs::write(first.join("items/gamma/paper.txt"), "gamma").unwrap();
        sync_workspace_checked(&first, &remote_url, "").unwrap();
        assert!(first.join("items/beta/paper.txt").is_file());
        assert!(first.join("items/gamma/paper.txt").is_file());

        sync_workspace_checked(&second, &remote_url, "").unwrap();
        assert!(second.join("items/gamma/paper.txt").is_file());
    }

    #[test]
    fn conflicting_changes_are_reported_and_not_overwritten() {
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = sandbox.path().join("remote.git");
        assert!(
            Command::new("git")
                .args(["init", "--bare"])
                .arg(&remote)
                .status()
                .unwrap()
                .success()
        );
        let remote_url = remote.display().to_string();
        let first = sandbox.path().join("first");
        let second = sandbox.path().join("second");
        fs::create_dir_all(first.join("config")).unwrap();
        fs::write(first.join("config/shared.txt"), "base").unwrap();
        fs::create_dir_all(&second).unwrap();
        sync_workspace_checked(&first, &remote_url, "").unwrap();
        sync_workspace_checked(&second, &remote_url, "").unwrap();
        sync_workspace_checked(&first, &remote_url, "").unwrap();

        fs::write(first.join("config/shared.txt"), "first").unwrap();
        sync_workspace_checked(&first, &remote_url, "").unwrap();
        fs::write(second.join("config/shared.txt"), "second").unwrap();
        let error = sync_workspace_checked(&second, &remote_url, "").unwrap_err();

        let message = format!("{error:#}");
        assert!(message.contains("shared.txt"), "{message}");
        assert_eq!(
            fs::read_to_string(second.join("config/shared.txt")).unwrap(),
            "second"
        );
    }

    #[test]
    fn validates_each_backend_before_syncing() {
        let mut settings = SyncConfig {
            backend: "webdav".into(),
            webdav_url: "https://dav.example.com/library/".into(),
            webdav_username: "alice".into(),
            ..Default::default()
        };
        assert!(validate_sync_config(&settings).is_ok());
        settings.webdav_url = "ftp://dav.example.com/library".into();
        assert!(validate_sync_config(&settings).is_err());

        let settings = SyncConfig {
            backend: "s3".into(),
            s3_endpoint: "https://s3.example.com".into(),
            s3_bucket: "papers".into(),
            s3_region: "auto".into(),
            s3_access_key: "AKIA".into(),
            ..Default::default()
        };
        assert!(validate_sync_config(&settings).is_ok());
        let mut missing_bucket = settings;
        missing_bucket.s3_bucket.clear();
        assert!(validate_sync_config(&missing_bucket).is_err());
    }

    #[test]
    fn secret_identity_is_backend_specific() {
        let git = SyncConfig {
            backend: "git".into(),
            repository: "https://github.com/example/library.git".into(),
            ..Default::default()
        };
        assert_eq!(
            secret_identity(&git),
            "https://github.com/example/library.git"
        );

        let webdav = SyncConfig {
            backend: "webdav".into(),
            webdav_url: "https://dav.example.com/library/".into(),
            webdav_username: "alice".into(),
            ..Default::default()
        };
        assert_eq!(
            secret_identity(&webdav),
            "webdav:https://dav.example.com/library|alice"
        );

        let s3 = SyncConfig {
            backend: "s3".into(),
            s3_endpoint: "https://s3.example.com/".into(),
            s3_bucket: "papers".into(),
            s3_prefix: "/team/library/".into(),
            s3_access_key: "AKIA".into(),
            ..Default::default()
        };
        assert_eq!(
            secret_identity(&s3),
            "s3:https://s3.example.com|papers|team/library|AKIA"
        );
    }

    #[test]
    fn rejects_non_https_and_embedded_credentials() {
        assert!(validate_repository("").is_err());
        assert!(validate_repository("http://github.com/user/repo").is_err());
        assert!(validate_repository("git@github.com:user/repo.git").is_err());
        assert!(validate_repository("https://token@github.com/user/repo.git").is_err());
    }
}
