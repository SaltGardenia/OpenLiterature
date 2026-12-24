//! GitHub Releases based updater.
//!
//! The release workflow publishes one installer per platform. This module
//! discovers the latest release, selects the asset for the running platform
//! and downloads it to the user cache. Installing hands the package to a small
//! detached helper: the helper waits for this process to exit, installs
//! silently, then relaunches the app. Network access is always done on the
//! background executor.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Stdio;

use serde_json::Value;

const RELEASES_API: &str =
    "https://api.github.com/repos/SaltGardenia/OpenLiterature/releases/latest";
/// The unauthenticated REST API allows only 60 requests per hour per IP, which
/// is easy to exhaust. This redirect endpoint is not rate limited and tells us
/// the latest tag when the API is unavailable.
const RELEASES_LATEST: &str = "https://github.com/SaltGardenia/OpenLiterature/releases/latest";
const RELEASES_TAG_BASE: &str = "https://github.com/SaltGardenia/OpenLiterature/releases/tag";
const RELEASES_DOWNLOAD_BASE: &str =
    "https://github.com/SaltGardenia/OpenLiterature/releases/download";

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

/// Badge shown next to the title-bar settings button. It covers both an update
/// that is currently available/downloaded and the one-shot notice written when
/// the user starts installing an update (so the next launch can still point at
/// the About page).
pub fn badge_visible(phase: UpdatePhase, installed_notice: Option<&str>) -> bool {
    installed_notice.is_some()
        || matches!(
            phase,
            UpdatePhase::Available | UpdatePhase::Downloading | UpdatePhase::Ready
        )
}

const INSTALLED_NOTICE_FILE: &str = "update-installed-notice";

fn installed_notice_path() -> PathBuf {
    crate::config::app_config_dir().join(INSTALLED_NOTICE_FILE)
}

/// Version of the update the user asked to install, kept until the About page
/// is opened after the relaunch. A failed install relaunches the old version,
/// so only surface the notice when the running binary really is that version.
pub fn load_installed_notice() -> Option<String> {
    let version = fs::read_to_string(installed_notice_path()).ok()?;
    let version = version.trim().to_string();
    if version.is_empty() || version != current_version() {
        let _ = fs::remove_file(installed_notice_path());
        return None;
    }
    Some(version)
}

pub fn save_installed_notice(version: &str) {
    let directory = crate::config::app_config_dir();
    let _ = fs::create_dir_all(&directory);
    let _ = fs::write(directory.join(INSTALLED_NOTICE_FILE), version.trim());
}

pub fn clear_installed_notice() {
    let _ = fs::remove_file(installed_notice_path());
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
            // The updater always follows the configured proxy; only fall back
            // to environment variables when none is configured.
            .proxy(crate::net::update_proxy())
            .http_status_as_error(false)
            .user_agent("OpenLiterature-Updater")
            .build(),
    )
}

pub fn check_latest() -> Result<CheckResult, String> {
    let api =
        std::env::var("OPENLITERATURE_UPDATE_API").unwrap_or_else(|_| RELEASES_API.to_string());
    let current = current_version();
    match check_latest_api(&api, current) {
        Ok(result) => Ok(result),
        Err(api_error) => {
            // The REST API is rate limited for unauthenticated clients. The
            // release redirect gives the same version without that limit, so a
            // busy or unavailable API doesn't turn "up to date" into an error.
            match check_latest_web(current) {
                Ok(result) => Ok(result),
                Err(web_error) if web_error.starts_with("发现新版本") => Err(web_error),
                Err(_) => Err(api_error),
            }
        }
    }
}

fn check_latest_api(api: &str, current: &str) -> Result<CheckResult, String> {
    let mut response = http_agent(Duration::from_secs(30))
        .get(api)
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
    if !is_newer(&version, current) {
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

/// Fallback used when the REST API is rate limited or otherwise unavailable.
/// It reads the latest tag from GitHub's release redirect and derives the
/// installer URL from the naming scheme published by the release workflow.
fn check_latest_web(current: &str) -> Result<CheckResult, String> {
    let Some(tag) = latest_tag_from_web()? else {
        return Ok(CheckResult::NoRelease);
    };
    let version = tag.trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("最新版本缺少 tag".to_string());
    }
    if !is_newer(&version, current) {
        return Ok(CheckResult::UpToDate { version });
    }
    let asset_name = expected_asset_name()
        .ok_or_else(|| format!("发现新版本 v{version}，但当前系统暂不支持自动更新"))?;
    let asset_url = format!("{RELEASES_DOWNLOAD_BASE}/{tag}/{asset_name}");
    let asset_size = probe_asset(&asset_url, &version)?;
    Ok(CheckResult::Available(UpdateCandidate {
        version,
        notes: String::new(),
        release_url: format!("{RELEASES_TAG_BASE}/{tag}"),
        asset: Asset {
            name: asset_name,
            url: asset_url,
            size: asset_size,
        },
    }))
}

fn latest_tag_from_web() -> Result<Option<String>, String> {
    let response = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .proxy(crate::net::update_proxy())
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent("OpenLiterature-Updater")
            .build(),
    )
    .get(RELEASES_LATEST)
    .call()
    .map_err(|error| format!("连接 GitHub 失败：{error}"))?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Ok(None);
    }
    if !status.is_redirection() {
        return Err(format!("GitHub 返回 HTTP {}", status.as_u16()));
    }
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    Ok(tag_from_release_location(location))
}

fn tag_from_release_location(location: &str) -> Option<String> {
    let (_, tag) = location.split_once("/releases/tag/")?;
    let tag = tag.split(['?', '#']).next()?.trim_end_matches('/');
    (!tag.is_empty()).then(|| tag.to_string())
}

fn probe_asset(url: &str, version: &str) -> Result<u64, String> {
    let response = http_agent(Duration::from_secs(30))
        .head(url)
        .call()
        .map_err(|error| format!("发现新版本 v{version}，但检查安装包失败：{error}"))?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Err(format!(
            "发现新版本 v{version}，但当前系统的安装包尚未生成，请稍后重试"
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "发现新版本 v{version}，但安装包返回 HTTP {}",
            status.as_u16()
        ));
    }
    Ok(response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0))
}

fn expected_asset_name() -> Option<String> {
    expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn expected_asset_name_for(os: &str, arch: &str) -> Option<String> {
    let arch_tag = match arch {
        "aarch64" | "arm64" => "arm64",
        "x86_64" | "amd64" => "x64",
        _ => return None,
    };
    match os {
        "windows" => Some(format!("OpenLiterature-windows-{arch_tag}-setup.exe")),
        "macos" => Some(format!("OpenLiterature-macos-{arch_tag}.dmg")),
        "linux" => Some(format!("OpenLiterature-linux-{arch_tag}.deb")),
        _ => None,
    }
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

/// Hand the downloaded installer to a detached helper. Returns true when the
/// current process should exit so the helper can replace the running app.
pub fn install(path: &Path) -> Result<bool, String> {
    if !path.exists() {
        return Err("更新安装包不存在，请重新下载".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        return install_macos(path);
    }

    #[cfg(target_os = "windows")]
    {
        return install_windows(path);
    }

    #[cfg(target_os = "linux")]
    {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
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

/// Locate the `.app` bundle that contains the running executable. Development
/// builds run straight from `target/`, so they have no bundle to replace.
#[cfg(target_os = "macos")]
fn enclosing_app_bundle(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find(|ancestor| {
            ancestor
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn install_macos(path: &Path) -> Result<bool, String> {
    use std::os::unix::fs::PermissionsExt;

    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension != "dmg" {
        return Err("macOS 更新安装包不是 DMG，无法自动安装".to_string());
    }
    let executable =
        std::env::current_exe().map_err(|error| format!("无法定位当前应用：{error}"))?;
    let target = enclosing_app_bundle(&executable).ok_or_else(|| {
        "当前不是通过 OpenLiterature.app 运行，无法自动替换应用；请使用安装后的应用更新".to_string()
    })?;
    let target_parent = target
        .parent()
        .ok_or_else(|| "无法确定当前应用所在目录，请重新安装应用后再更新".to_string())?;
    // Fail before quitting when the app bundle cannot be replaced (for example
    // a read-only or translocated copy). The helper stages the new bundle in
    // this same parent, so this probes exactly the permission it needs.
    tempfile::Builder::new()
        .prefix(".OpenLiterature-update-check.")
        .tempdir_in(target_parent)
        .map_err(|error| format!("没有权限替换当前应用：{error}"))?;
    let cache_dir = path
        .parent()
        .ok_or_else(|| "更新安装包路径无效，请重新下载".to_string())?;
    let log_path = crate::config::app_config_dir().join("update-install.log");
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建更新日志目录失败：{error}"))?;
    }
    let _ = fs::write(&log_path, "");

    let script_path = cache_dir.join(format!("install-macos-{}.sh", std::process::id()));
    fs::write(&script_path, MACOS_INSTALL_SCRIPT)
        .map_err(|error| format!("写入安装辅助脚本失败：{error}"))?;
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("设置安装辅助脚本权限失败：{error}"))?;

    use std::os::unix::process::CommandExt;
    let mut command = Command::new("/bin/sh");
    command
        .arg(&script_path)
        .arg(&log_path)
        .arg(&target)
        .arg(path)
        .arg(std::process::id().to_string())
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Leave the app's process group so quitting the GUI cannot take the
    // installer helper down with it.
    command.process_group(0);
    command
        .spawn()
        .map_err(|error| format!("启动安装辅助进程失败：{error}"))?;
    Ok(true)
}

/// Runs after the GUI exits. Mounts the DMG without browsing or auto-opening,
/// stages the new bundle beside the installed one, swaps it in, and relaunches.
/// The previous bundle is restored and reopened if any step fails.
#[cfg(target_os = "macos")]
const MACOS_INSTALL_SCRIPT: &str = r#"#!/bin/sh
set -u

LOG="$1"
TARGET="$2"
DMG="$3"
APP_PID="$4"

WORK=""
MOUNT=""
STAGE_ROOT=""
STAGE=""
BACKUP=""

log() {
    printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >>"$LOG" 2>/dev/null || true
}

cleanup() {
    if [ -n "$MOUNT" ] && [ -d "$MOUNT" ]; then
        /usr/bin/hdiutil detach "$MOUNT" -quiet >/dev/null 2>&1 || true
    fi
    if [ -n "$WORK" ]; then
        /bin/rm -rf "$WORK"
    fi
    if [ -n "$STAGE_ROOT" ]; then
        /bin/rm -rf "$STAGE_ROOT"
    fi
}

relaunch() {
    if /usr/bin/open "$TARGET" >/dev/null 2>&1; then
        log "relaunched $TARGET"
    else
        log "could not relaunch $TARGET"
    fi
}

fail() {
    log "error: $*"
    if [ -n "$BACKUP" ] && [ -e "$BACKUP" ] && [ ! -e "$TARGET" ]; then
        /bin/mv "$BACKUP" "$TARGET" >>"$LOG" 2>&1 || log "could not restore previous app"
    fi
    cleanup
    trap - EXIT
    relaunch
    exit 1
}

trap cleanup EXIT

log "waiting for process $APP_PID to exit"
while kill -0 "$APP_PID" 2>/dev/null; do
    /bin/sleep 0.2
done

WORK=$(/usr/bin/mktemp -d "${TMPDIR:-/tmp}/openliterature-update.XXXXXX") || fail "could not create temporary directory"
MOUNT="$WORK/mnt"
/bin/mkdir -p "$MOUNT" || fail "could not create mount point"

log "mounting $DMG"
if ! /usr/bin/hdiutil attach -nobrowse -noautoopen -readonly -mountpoint "$MOUNT" "$DMG" >>"$LOG" 2>&1; then
    fail "could not mount update image"
fi

SOURCE=""
for candidate in "$MOUNT"/*.app; do
    if [ -d "$candidate" ]; then
        SOURCE="$candidate"
        break
    fi
done
if [ -z "$SOURCE" ]; then
    fail "no .app bundle found in update image"
fi
if [ ! -x "$SOURCE/Contents/MacOS/OpenLiterature" ]; then
    fail "update bundle has no runnable executable"
fi

TARGET_PARENT=$(/usr/bin/dirname "$TARGET")
STAGE_ROOT=$(/usr/bin/mktemp -d "$TARGET_PARENT/.OpenLiterature-update.XXXXXX") || fail "could not create staging directory beside $TARGET"
STAGE="$STAGE_ROOT/OpenLiterature.app"
BACKUP="$STAGE_ROOT/previous.app"

log "staging $SOURCE"
if ! /usr/bin/ditto "$SOURCE" "$STAGE" >>"$LOG" 2>&1; then
    fail "could not copy update bundle"
fi
/usr/bin/xattr -dr com.apple.quarantine "$STAGE" >/dev/null 2>&1 || true
if [ ! -x "$STAGE/Contents/MacOS/OpenLiterature" ]; then
    fail "staged bundle has no runnable executable"
fi

if [ -e "$TARGET" ]; then
    if ! /bin/mv "$TARGET" "$BACKUP" >>"$LOG" 2>&1; then
        fail "could not move previous app out of the way"
    fi
fi
if ! /bin/mv "$STAGE" "$TARGET" >>"$LOG" 2>&1; then
    fail "could not move update into place"
fi

STAGE=""
log "installed $TARGET"
cleanup
trap - EXIT
/bin/rm -f "$DMG" >>"$LOG" 2>&1 || true
/bin/rm -f "$0" >>"$LOG" 2>&1 || true
relaunch
exit 0
"#;

#[cfg(any(target_os = "windows", test))]
fn powershell_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(target_os = "windows")]
fn install_windows(path: &Path) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension != "exe" && extension != "msi" {
        return Err("Windows 更新安装包格式不支持，请重新下载".to_string());
    }
    let target = std::env::current_exe().map_err(|error| format!("无法定位当前应用：{error}"))?;
    let cache_dir = path
        .parent()
        .ok_or_else(|| "更新安装包路径无效，请重新下载".to_string())?;
    let log_path = crate::config::app_config_dir().join("update-install.log");
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建更新日志目录失败：{error}"))?;
    }
    let _ = fs::write(&log_path, "");

    let script = format!(
        "$ErrorActionPreference = 'Stop'\n$parentPid = {}\n$installer = {}\n$target = {}\n$log = {}\n$useMsi = ${}\n{}",
        std::process::id(),
        powershell_literal(&path.to_string_lossy()),
        powershell_literal(&target.to_string_lossy()),
        powershell_literal(&log_path.to_string_lossy()),
        if extension == "msi" { "true" } else { "false" },
        WINDOWS_INSTALL_BODY,
    );
    let script_path = cache_dir.join(format!("install-windows-{}.ps1", std::process::id()));
    // Windows PowerShell 5.1 treats BOM-less UTF-8 as the local ANSI code page.
    let mut contents = vec![0xEF, 0xBB, 0xBF];
    contents.extend_from_slice(script.as_bytes());
    fs::write(&script_path, contents).map_err(|error| format!("写入安装辅助脚本失败：{error}"))?;

    let powershell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| {
            root.join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe")
        })
        .filter(|candidate| candidate.exists())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"));

    let mut command = Command::new(powershell);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
        .spawn()
        .map_err(|error| format!("启动安装辅助进程失败：{error}"))?;
    Ok(true)
}

/// Wait for the GUI to release the executable, run the installer without any
/// window, then start the installed executable again. Inno Setup is silent
/// through `/VERYSILENT`; its `[Run]` entry is still skipped in silent mode so
/// this helper is the only process that relaunches the app.
#[cfg(target_os = "windows")]
const WINDOWS_INSTALL_BODY: &str = r#"
function Write-InstallLog([string]$Message) {
    try {
        Add-Content -LiteralPath $log -Value ("{0} {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $Message) -Encoding UTF8
    } catch {
    }
}

try {
    while (Get-Process -Id $parentPid -ErrorAction SilentlyContinue) {
        Start-Sleep -Milliseconds 200
    }
    Write-InstallLog 'starting silent install'
    if ($useMsi) {
        $arguments = @('/i', ('"{0}"' -f $installer), '/qn', '/norestart')
        $process = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $arguments -Wait -PassThru
    } else {
        $arguments = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/CLOSEAPPLICATIONS')
        $process = Start-Process -FilePath $installer -ArgumentList $arguments -Wait -PassThru
    }
    Write-InstallLog ("installer exit code " + $process.ExitCode)
    if ($process.ExitCode -ne 0 -and $process.ExitCode -ne 3010) {
        throw ("installer exited with " + $process.ExitCode)
    }
    Remove-Item -LiteralPath $installer -Force -ErrorAction SilentlyContinue
    Start-Process -FilePath $target
    Write-InstallLog 'relaunched'
} catch {
    Write-InstallLog ("error: " + $_.Exception.Message)
    try {
        Start-Process -FilePath $target
    } catch {
        Write-InstallLog ("could not relaunch: " + $_.Exception.Message)
    }
}
"#;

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
    fn update_badge_covers_available_and_installed_states() {
        assert!(badge_visible(UpdatePhase::Available, None));
        assert!(badge_visible(UpdatePhase::Downloading, None));
        assert!(badge_visible(UpdatePhase::Ready, None));
        assert!(badge_visible(UpdatePhase::UpToDate, Some("0.4.3")));
        assert!(!badge_visible(UpdatePhase::UpToDate, None));
        assert!(!badge_visible(UpdatePhase::Checking, None));
        assert!(!badge_visible(UpdatePhase::Error, None));
        assert!(!badge_visible(UpdatePhase::Installing, None));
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

    #[test]
    fn reads_tag_from_release_redirect() {
        assert_eq!(
            tag_from_release_location(
                "https://github.com/SaltGardenia/OpenLiterature/releases/tag/v0.3.0"
            )
            .as_deref(),
            Some("v0.3.0")
        );
        assert_eq!(
            tag_from_release_location("https://github.com/SaltGardenia/OpenLiterature/releases")
                .as_deref(),
            None
        );
    }

    #[test]
    fn builds_installer_names() {
        assert_eq!(
            expected_asset_name_for("macos", "aarch64").as_deref(),
            Some("OpenLiterature-macos-arm64.dmg")
        );
        assert_eq!(
            expected_asset_name_for("macos", "x86_64").as_deref(),
            Some("OpenLiterature-macos-x64.dmg")
        );
        assert_eq!(
            expected_asset_name_for("windows", "x86_64").as_deref(),
            Some("OpenLiterature-windows-x64-setup.exe")
        );
        assert_eq!(
            expected_asset_name_for("linux", "x86_64").as_deref(),
            Some("OpenLiterature-linux-x64.deb")
        );
        assert!(expected_asset_name_for("macos", "mips").is_none());
    }

    #[test]
    fn escapes_powershell_literals() {
        assert_eq!(
            powershell_literal(r"C:\Users\O'Brien\OpenLiterature"),
            r"'C:\Users\O''Brien\OpenLiterature'"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_the_enclosing_app_bundle() {
        assert_eq!(
            enclosing_app_bundle(Path::new(
                "/Applications/OpenLiterature.app/Contents/MacOS/OpenLiterature"
            )),
            Some(PathBuf::from("/Applications/OpenLiterature.app"))
        );
        assert_eq!(
            enclosing_app_bundle(Path::new("/Users/me/project/target/release/openliterature")),
            None
        );
    }
}
