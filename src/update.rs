//! GitHub Releases based updater.
//!
//! The release workflow publishes one installer per platform. This module
//! discovers the latest release, selects the asset for the running platform,
//! downloads it to the user cache and only then asks the user to launch the
//! installer. Network access is always done on the background executor.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use serde_json::Value;

const RELEASES_API: &str =
    "https://api.github.com/repos/SaltGardenia/OpenLiterature/releases/latest";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    NoRelease,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Installing,
    Error,
}

#[derive(Clone, Debug)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub message: String,
    pub current: String,
    pub latest: Option<String>,
    pub notes: String,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub downloaded: u64,
    pub downloaded_path: Option<PathBuf>,
}

impl UpdateState {
    pub fn new() -> Self {
        Self {
            phase: UpdatePhase::Idle,
            message: String::new(),
            current: current_version().to_string(),
            latest: None,
            notes: String::new(),
            release_url: String::new(),
            asset_name: None,
            asset_url: None,
            asset_size: 0,
            downloaded: 0,
            downloaded_path: None,
        }
    }

    pub fn progress(&self) -> f32 {
        if self.asset_size == 0 {
            0.0
        } else {
            (self.downloaded as f32 / self.asset_size as f32).clamp(0.0, 1.0)
        }
    }
}

impl Default for UpdateState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct UpdateCandidate {
    pub version: String,
    pub notes: String,
    pub release_url: String,
    pub asset: Asset,
}

#[derive(Clone, Debug)]
pub enum CheckResult {
    NoRelease,
    UpToDate { version: String },
    Available(UpdateCandidate),
}

pub fn current_version() -> &'static str {
    env!("OPENLITERATURE_VERSION")
}

fn http_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .timeout_connect(Some(Duration::from_secs(10)))
            // Honour HTTPS_PROXY/HTTP_PROXY, but do not let a stale Windows
            // system proxy stall the updater before it can reach GitHub.
            .proxy(ureq::Proxy::try_from_env())
            .http_status_as_error(false)
            .user_agent("OpenLiterature-Updater")
            .build(),
    )
}

pub fn check_latest() -> Result<CheckResult, String> {
    let api =
        std::env::var("OPENLITERATURE_UPDATE_API").unwrap_or_else(|_| RELEASES_API.to_string());
    let mut response = http_agent(Duration::from_secs(30))
        .get(&api)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|error| format!("连接 GitHub 失败：{error}"))?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("读取更新信息失败：{error}"))?;
    if status.as_u16() == 404 {
        return Ok(CheckResult::NoRelease);
    }
    if !status.is_success() {
        if status.as_u16() == 403 && text.to_ascii_lowercase().contains("rate limit") {
            return Err("GitHub API 请求过于频繁，请稍后再试".to_string());
        }
        return Err(format!(
            "GitHub 返回 HTTP {}：{}",
            status.as_u16(),
            truncate(&text, 200)
        ));
    }
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("解析更新信息失败：{error}"))?;
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = tag.trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("最新版本缺少 tag_name".to_string());
    }
    if !is_newer(&version, current_version()) {
        return Ok(CheckResult::UpToDate { version });
    }
    let assets: Vec<Asset> = value
        .get("assets")
        .and_then(Value::as_array)
        .map(|assets| {
            assets
                .iter()
                .filter_map(|asset| {
                    Some(Asset {
                        name: asset.get("name")?.as_str()?.to_string(),
                        url: asset.get("browser_download_url")?.as_str()?.to_string(),
                        size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let asset =
        pick_asset(assets).ok_or_else(|| format!("版本 {version} 没有适用于当前系统的安装包"))?;
    Ok(CheckResult::Available(UpdateCandidate {
        version,
        notes: value
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        release_url: value
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        asset,
    }))
}

fn pick_asset(assets: Vec<Asset>) -> Option<Asset> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let arch_tag = if arch == "aarch64" { "arm64" } else { "x64" };
    let lower = |asset: &Asset| asset.name.to_ascii_lowercase();

    let preferred_extensions: &[&str] = match os {
        "windows" => &[".exe", ".msi"],
        "macos" => &[".dmg"],
        "linux" => &[".deb", ".appimage", ".tar.gz"],
        _ => &[],
    };
    preferred_extensions
        .iter()
        .find_map(|extension| {
            let mut candidates: Vec<Asset> = assets
                .iter()
                .filter(|asset| {
                    let name = lower(asset);
                    name.ends_with(extension)
                        && (name.contains(os)
                            || (os == "macos" && name.contains("darwin"))
                            || (os == "windows" && name.contains("win")))
                        && (name.contains(arch_tag)
                            || (arch_tag == "x64"
                                && (name.contains("amd64") || name.contains("x86_64"))))
                })
                .cloned()
                .collect();
            candidates.sort_by_key(|asset| asset.name.len());
            candidates.into_iter().next()
        })
        .or_else(|| {
            assets.into_iter().find(|asset| {
                let name = lower(asset);
                preferred_extensions
                    .iter()
                    .any(|extension| name.ends_with(extension))
            })
        })
}

pub fn download(
    candidate: &UpdateCandidate,
    progress: impl Fn(u64, u64),
) -> Result<PathBuf, String> {
    let dir = dirs::cache_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("OpenLiterature")
        .join("updates");
    fs::create_dir_all(&dir).map_err(|error| format!("创建更新缓存失败：{error}"))?;
    let target = dir.join(&candidate.asset.name);
    let temporary = dir.join(format!("{}.part", candidate.asset.name));
    let mut response = http_agent(Duration::from_secs(600))
        .get(&candidate.asset.url)
        .call()
        .map_err(|error| format!("下载更新失败：{error}"))?;
    if !response.status().is_success() {
        return Err(format!("下载更新返回 HTTP {}", response.status().as_u16()));
    }
    let total = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(candidate.asset.size);
    let mut reader = response.body_mut().as_reader();
    let mut file =
        fs::File::create(&temporary).map_err(|error| format!("写入更新失败：{error}"))?;
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("读取更新失败：{error}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(|error| format!("写入更新失败：{error}"))?;
        downloaded = downloaded.saturating_add(read as u64);
        progress(downloaded, total);
    }
    file.sync_all()
        .map_err(|error| format!("保存更新失败：{error}"))?;
    drop(file);
    if let Err(error) = fs::rename(&temporary, &target) {
        if target.exists() {
            let _ = fs::remove_file(&target);
            fs::rename(&temporary, &target).map_err(|error| format!("保存更新失败：{error}"))?;
        } else {
            return Err(format!("保存更新失败：{error}"));
        }
    }
    Ok(target)
}

/// Launch the downloaded installer. Returns true when the current process
/// should exit so the installer can replace the executable.
pub fn install(path: &Path) -> Result<bool, String> {
    if !path.exists() {
        return Err("更新安装包不存在，请重新下载".to_string());
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if extension == "msi" {
            Command::new("msiexec")
                .arg("/i")
                .arg(path)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|error| format!("启动安装程序失败：{error}"))?;
        } else {
            Command::new(path)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|error| format!("启动安装程序失败：{error}"))?;
        }
        return Ok(true);
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|error| format!("打开安装包失败：{error}"))?;
        return Ok(false);
    }

    #[cfg(target_os = "linux")]
    {
        if extension == "appimage" {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
            Command::new(path)
                .spawn()
                .map_err(|error| format!("启动更新失败：{error}"))?;
            return Ok(true);
        }
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|error| format!("打开安装包失败：{error}"))?;
        return Ok(false);
    }

    #[allow(unreachable_code)]
    Err("当前系统不支持自动安装，请手动运行下载的安装包".to_string())
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => latest != current,
    }
}

fn parse_version(value: &str) -> Option<(u64, u64, u64, u8, Vec<String>)> {
    let value = value.trim().trim_start_matches('v');
    let (core, prerelease) = value
        .split_once('-')
        .map(|(core, pre)| (core, pre.split('+').next().unwrap_or_default()))
        .unwrap_or((value, ""));
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    let prerelease = if prerelease.is_empty() {
        Vec::new()
    } else {
        prerelease.split('.').map(ToOwned::to_owned).collect()
    };
    // A final release outranks its prerelease; rank 1 sorts after rank 0.
    let rank = if prerelease.is_empty() { 1 } else { 0 };
    Some((major, minor, patch, rank, prerelease))
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut output: String = text.chars().take(max).collect();
        output.push('…');
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.into(),
            url: format!("https://example.com/{name}"),
            size: 10,
        }
    }

    #[test]
    fn compares_release_versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("1.0.0", "1.0.0-beta.1"));
    }

    #[test]
    fn picks_installers_for_each_platform() {
        let assets = vec![
            asset("OpenLiterature-linux-x64.deb"),
            asset("OpenLiterature-macos-arm64.dmg"),
            asset("OpenLiterature-windows-x64-setup.exe"),
        ];
        if std::env::consts::OS == "windows" {
            assert_eq!(
                pick_asset(assets).unwrap().name,
                "OpenLiterature-windows-x64-setup.exe"
            );
        }
    }

    #[test]
    fn parses_short_versions() {
        assert_eq!(parse_version("v1.2").unwrap().0, 1);
        assert_eq!(parse_version("v1.2").unwrap().1, 2);
        assert_eq!(parse_version("v1.2").unwrap().2, 0);
    }
}
