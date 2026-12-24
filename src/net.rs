//! Machine-local network settings.
//!
//! The proxy is a property of the machine, not of a synced library, so this
//! configuration lives next to the provider secrets in the app config
//! directory. Application requests (embedded pages, imports, sync, translation
//! and the updater) use the proxy by default; Agent requests only follow it
//! when the user opts in. Without a configured proxy the previous environment
//! variable support is preserved for development and shell launches.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const NETWORK_FILE: &str = "network.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    /// Master switch for the configured proxy.
    pub enabled: bool,
    /// Proxy URL such as `http://127.0.0.1:7897` or `socks5://127.0.0.1:7891`.
    pub proxy: String,
    /// Embedded pages, web imports, PDF downloads, sync and translation.
    #[serde(default = "default_true")]
    pub app_use_proxy: bool,
    /// Agent model, MCP and tool requests.
    pub agent_use_proxy: bool,
    /// Release checks and installer downloads.
    #[serde(default = "default_true")]
    pub update_use_proxy: bool,
}

fn default_true() -> bool {
    true
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            proxy: String::new(),
            app_use_proxy: true,
            agent_use_proxy: false,
            update_use_proxy: true,
        }
    }
}

impl NetworkConfig {
    pub fn spec(&self) -> Result<ProxySpec, String> {
        parse_proxy(&self.proxy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyProtocol {
    Http,
    Socks5,
}

impl ProxyProtocol {
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
        }
    }
}

/// A validated proxy endpoint. Web views only support HTTP CONNECT and
/// SOCKSv5, so the configuration deliberately rejects other schemes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxySpec {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
}

impl ProxySpec {
    pub fn url(&self) -> String {
        format!(
            "{}://{}:{}",
            self.protocol.scheme(),
            self.display_host(),
            self.port
        )
    }

    fn display_host(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    fn to_ureq(&self) -> Option<ureq::Proxy> {
        let protocol = match self.protocol {
            ProxyProtocol::Http => ureq::ProxyProtocol::Http,
            ProxyProtocol::Socks5 => ureq::ProxyProtocol::Socks5,
        };
        ureq::Proxy::builder(protocol)
            .host(&self.host)
            .port(self.port)
            // Local services (MCP servers, callbacks) must never be sent to a
            // remote proxy even when the user opts Agent traffic in.
            .no_proxy("localhost")
            .no_proxy("127.0.0.1")
            .build()
            .ok()
    }
}

/// Which family of requests is asking for a proxy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyScope {
    /// Embedded pages, imports, sync, translation.
    App,
    /// Model API, MCP and Agent tools.
    Agent,
    /// GitHub release checks and installer downloads.
    Update,
}

/// Parse a proxy address. Bare `host:port` defaults to HTTP; `socks5://` and
/// `socks://` select SOCKSv5.
pub fn parse_proxy(input: &str) -> Result<ProxySpec, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("代理地址不能为空".to_string());
    }
    let (scheme, rest) = match input.split_once("://") {
        Some((scheme, rest)) => (scheme, rest),
        None => ("http", input),
    };
    let protocol = match scheme.to_ascii_lowercase().as_str() {
        "http" => ProxyProtocol::Http,
        "socks5" | "socks" => ProxyProtocol::Socks5,
        other => {
            return Err(format!(
                "暂不支持 {other} 代理，请填写 http:// 或 socks5:// 地址"
            ));
        }
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if authority.is_empty() {
        return Err("代理地址缺少主机和端口".to_string());
    }
    if authority.contains('@') {
        return Err("暂不支持带用户名或密码的代理".to_string());
    }
    let (host, port_text) = if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return Err("代理地址中的 IPv6 地址缺少右括号".to_string());
        };
        let Some(port) = tail.strip_prefix(':') else {
            return Err("代理地址缺少端口".to_string());
        };
        (host, port)
    } else {
        let Some((host, port)) = authority.rsplit_once(':') else {
            return Err("代理地址缺少端口，例如 http://127.0.0.1:7897".to_string());
        };
        (host, port)
    };
    let host = host.trim();
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err("代理主机无效".to_string());
    }
    let port: u16 = port_text
        .trim()
        .parse()
        .map_err(|_| "代理端口无效".to_string())?;
    if port == 0 {
        return Err("代理端口无效".to_string());
    }
    Ok(ProxySpec {
        protocol,
        host: host.to_string(),
        port,
    })
}

pub fn network_path() -> PathBuf {
    crate::config::app_config_dir().join(NETWORK_FILE)
}

pub fn load() -> NetworkConfig {
    load_from(&network_path())
}

pub fn load_from(path: &Path) -> NetworkConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(config: &NetworkConfig) -> Result<()> {
    let path = network_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(config)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text).with_context(|| format!("writing {}", temporary.display()))?;
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(&path).with_context(|| format!("replacing {}", path.display()))?;
    }
    fs::rename(&temporary, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// Explicit proxy for the request family, without the environment fallback.
fn configured_proxy(config: &NetworkConfig, scope: ProxyScope) -> Option<ProxySpec> {
    if !config.enabled || config.proxy.trim().is_empty() {
        return None;
    }
    let allowed = match scope {
        ProxyScope::App => config.app_use_proxy,
        ProxyScope::Agent => config.agent_use_proxy,
        ProxyScope::Update => config.update_use_proxy,
    };
    if !allowed {
        return None;
    }
    config.spec().ok()
}

/// Proxy for a request family. When no explicit proxy is configured, the
/// conventional proxy environment variables still apply so command-line
/// launches behave as before.
pub fn ureq_proxy(scope: ProxyScope) -> Option<ureq::Proxy> {
    let config = load();
    if config.enabled || !config.proxy.trim().is_empty() {
        // Once the user configured a proxy, the switches are authoritative;
        // environment variables must not silently re-enable a route that the
        // user turned off.
        return configured_proxy(&config, scope).and_then(|spec| spec.to_ureq());
    }
    proxy_from_env()
}

pub fn app_proxy() -> Option<ureq::Proxy> {
    ureq_proxy(ProxyScope::App)
}

pub fn agent_proxy() -> Option<ureq::Proxy> {
    ureq_proxy(ProxyScope::Agent)
}

pub fn update_proxy() -> Option<ureq::Proxy> {
    ureq_proxy(ProxyScope::Update)
}

/// Proxy for embedded browser pages. `None` leaves the platform web view on
/// its system proxy behavior.
pub fn web_proxy() -> Option<ProxySpec> {
    configured_proxy(&load(), ProxyScope::App)
}

/// Proxy URL for subprocesses such as `git`. Only returns a value for an
/// explicitly enabled proxy; otherwise the child inherits the environment.
pub fn subprocess_proxy_url() -> Option<String> {
    configured_proxy(&load(), ProxyScope::App).map(|spec| spec.url())
}

/// Respect the conventional proxy environment variables. Desktop apps launched
/// from a shell (or from a launcher that inherits them) otherwise ignore the
/// proxy and appear to hang on scholarly APIs.
pub fn proxy_from_env() -> Option<ureq::Proxy> {
    ureq::Proxy::try_from_env()
}

#[derive(Clone, Debug)]
pub struct ClashImport {
    pub proxy: String,
    pub source: PathBuf,
}

/// Read the local Clash configuration and return its active HTTP/mixed port.
/// Only top-level port keys are consulted; proxy credentials and rules are
/// never copied.
pub fn import_from_clash() -> Result<ClashImport, String> {
    select_clash_import(clash_candidates())
}

fn select_clash_import(candidates: Vec<PathBuf>) -> Result<ClashImport, String> {
    let candidates: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|path| path.is_file())
        .collect();
    if candidates.is_empty() {
        return Err("未检测到本机 Clash 配置，请先启动 Clash 或手动填写代理地址。".to_string());
    }
    let mut best: Option<(SystemTime, ClashImport)> = None;
    let mut saw_ports_file = false;
    for path in candidates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Some(ports) = clash_ports(&text) else {
            continue;
        };
        saw_ports_file = true;
        let proxy = match ports {
            ClashPorts {
                mixed: Some(port), ..
            } => format!("http://127.0.0.1:{port}"),
            ClashPorts {
                http: Some(port), ..
            } => format!("http://127.0.0.1:{port}"),
            ClashPorts {
                socks: Some(port), ..
            } => format!("socks5://127.0.0.1:{port}"),
            _ => continue,
        };
        let modified = fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let found = ClashImport {
            proxy,
            source: path.clone(),
        };
        if best
            .as_ref()
            .is_none_or(|(best_time, _)| modified > *best_time)
        {
            best = Some((modified, found));
        }
    }
    if let Some((_, found)) = best {
        return Ok(found);
    }
    if saw_ports_file {
        Err("Clash 配置中的端口无效，请手动填写代理地址。".to_string())
    } else {
        Err("Clash 配置中没有 mixed-port、port 或 socks-port，请手动填写代理地址。".to_string())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ClashPorts {
    mixed: Option<u16>,
    http: Option<u16>,
    socks: Option<u16>,
}

fn clash_ports(text: &str) -> Option<ClashPorts> {
    let mut ports = ClashPorts::default();
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Only top-level keys are ports; nested proxy and rule sections have
        // their own indentation.
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.split('#').next().unwrap_or_default().trim();
        let value = value
            .trim_matches('"')
            .trim_matches('\'')
            .trim_matches('"')
            .trim();
        let Ok(port) = value.parse::<u16>() else {
            continue;
        };
        if port == 0 {
            continue;
        }
        match key.trim() {
            "mixed-port" => ports.mixed = Some(port),
            "port" => ports.http = Some(port),
            "socks-port" => ports.socks = Some(port),
            _ => {}
        }
    }
    (ports.mixed.is_some() || ports.http.is_some() || ports.socks.is_some()).then_some(ports)
}

fn clash_candidates() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(config) = dirs::config_dir() {
        dirs.push(config.join("io.github.clash-verge-rev.clash-verge-rev"));
        dirs.push(config.join("clash-verge"));
        dirs.push(config.join("clash"));
        dirs.push(config.join("mihomo"));
        dirs.push(config.join("mihomo-party"));
    }
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".config/clash"));
        dirs.push(home.join(".config/clash-verge"));
        dirs.push(home.join(".config/mihomo"));
        dirs.push(home.join(".config/mihomo-party"));
        #[cfg(target_os = "macos")]
        {
            dirs.push(
                home.join("Library/Application Support/io.github.clash-verge-rev.clash-verge-rev"),
            );
            dirs.push(home.join("Library/Application Support/com.west2online.ClashX"));
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let appdata = PathBuf::from(appdata);
        dirs.push(appdata.join("io.github.clash-verge-rev.clash-verge-rev"));
        dirs.push(appdata.join("clash-verge"));
        dirs.push(appdata.join("clash"));
    }
    let mut files = Vec::new();
    for dir in dirs {
        files.push(dir.join("clash-verge.yaml"));
        files.push(dir.join("config.yaml"));
        files.push(dir.join("work/config.yaml"));
        files.push(dir.join("profiles/config.yaml"));
    }
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_and_socks_proxy_addresses() {
        assert_eq!(
            parse_proxy("http://127.0.0.1:7897").unwrap(),
            ProxySpec {
                protocol: ProxyProtocol::Http,
                host: "127.0.0.1".to_string(),
                port: 7897,
            }
        );
        assert_eq!(
            parse_proxy("127.0.0.1:7897").unwrap(),
            ProxySpec {
                protocol: ProxyProtocol::Http,
                host: "127.0.0.1".to_string(),
                port: 7897,
            }
        );
        assert_eq!(
            parse_proxy("socks5://localhost:7891/").unwrap(),
            ProxySpec {
                protocol: ProxyProtocol::Socks5,
                host: "localhost".to_string(),
                port: 7891,
            }
        );
        assert_eq!(
            parse_proxy("[::1]:7897").unwrap().url(),
            "http://[::1]:7897"
        );
    }

    #[test]
    fn rejects_invalid_proxy_addresses() {
        assert!(parse_proxy("").is_err());
        assert!(parse_proxy("ftp://127.0.0.1:7897").is_err());
        assert!(parse_proxy("127.0.0.1").is_err());
        assert!(parse_proxy("127.0.0.1:0").is_err());
        assert!(parse_proxy("user:pass@127.0.0.1:7897").is_err());
    }

    #[test]
    fn routing_policy_defaults_to_pages_and_updates_with_agent_direct() {
        let config = NetworkConfig {
            enabled: true,
            proxy: "http://127.0.0.1:7897".to_string(),
            ..NetworkConfig::default()
        };
        let spec = Some(parse_proxy(&config.proxy).unwrap());
        assert_eq!(configured_proxy(&config, ProxyScope::App), spec);
        assert_eq!(configured_proxy(&config, ProxyScope::Update), spec);
        assert_eq!(configured_proxy(&config, ProxyScope::Agent), None);

        let all_on = NetworkConfig {
            agent_use_proxy: true,
            ..config.clone()
        };
        assert_eq!(configured_proxy(&all_on, ProxyScope::Agent), spec);

        let app_off = NetworkConfig {
            app_use_proxy: false,
            ..config.clone()
        };
        assert_eq!(configured_proxy(&app_off, ProxyScope::App), None);
        assert_eq!(configured_proxy(&app_off, ProxyScope::Update), spec);

        let update_off = NetworkConfig {
            update_use_proxy: false,
            ..config.clone()
        };
        assert_eq!(configured_proxy(&update_off, ProxyScope::Update), None);

        let disabled = NetworkConfig {
            enabled: false,
            ..config
        };
        assert_eq!(configured_proxy(&disabled, ProxyScope::App), None);
    }

    #[test]
    fn defaults_and_legacy_config_keep_pages_and_updates_on() {
        let defaults = NetworkConfig::default();
        assert!(defaults.app_use_proxy);
        assert!(defaults.update_use_proxy);
        assert!(!defaults.agent_use_proxy);

        let legacy: NetworkConfig = serde_json::from_str(
            r#"{"enabled":true,"proxy":"http://127.0.0.1:7897","agent_use_proxy":false}"#,
        )
        .unwrap();
        assert!(legacy.app_use_proxy);
        assert!(legacy.update_use_proxy);
        assert!(!legacy.agent_use_proxy);
    }

    #[test]
    fn reads_top_level_clash_ports_and_skips_nested_ones() {
        let text = "\
# generated by Clash Verge
mixed-port: 7897
port: 7890
socks-port: 7891
proxies:
  - name: example
    port: 1234
";
        assert_eq!(
            clash_ports(text),
            Some(ClashPorts {
                mixed: Some(7897),
                http: Some(7890),
                socks: Some(7891),
            })
        );
        assert_eq!(
            clash_ports("port: 7890 # http\nallow-lan: true\n"),
            Some(ClashPorts {
                mixed: None,
                http: Some(7890),
                socks: None,
            })
        );
        assert_eq!(clash_ports("proxies:\n  - port: 7890\n"), None);
    }

    #[test]
    fn clash_import_prefers_mixed_port() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("clash-verge.yaml");
        fs::write(&path, "port: 7890\nmixed-port: 7897\nsocks-port: 7891\n").unwrap();
        let found = select_clash_import(vec![path.clone()]).unwrap();
        assert_eq!(found.proxy, "http://127.0.0.1:7897");
        assert_eq!(found.source, path);

        let socks = root.path().join("socks-only.yaml");
        fs::write(&socks, "socks-port: 7891\n").unwrap();
        assert_eq!(
            select_clash_import(vec![socks]).unwrap().proxy,
            "socks5://127.0.0.1:7891"
        );
        assert!(select_clash_import(vec![root.path().join("missing.yaml")]).is_err());
    }

    #[test]
    fn network_config_round_trips_in_app_config_dir() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(NETWORK_FILE);
        let config = NetworkConfig {
            enabled: true,
            proxy: "http://127.0.0.1:7897".to_string(),
            app_use_proxy: true,
            agent_use_proxy: true,
            update_use_proxy: true,
        };
        fs::write(&path, serde_json::to_string_pretty(&config).unwrap()).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.enabled, config.enabled);
        assert_eq!(loaded.proxy, config.proxy);
        assert_eq!(loaded.app_use_proxy, config.app_use_proxy);
        assert_eq!(loaded.agent_use_proxy, config.agent_use_proxy);
        assert_eq!(loaded.update_use_proxy, config.update_use_proxy);
    }
}
