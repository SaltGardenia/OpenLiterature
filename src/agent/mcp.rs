//! Minimal MCP (Model Context Protocol) client.
//!
//! Servers come from manual `mcp_servers`, user-provided JSON config paths, or
//! both. Local entries launch over stdio; `url` entries use streamable HTTP.
//! At startup each enabled server is initialized and its `tools/list` catalog
//! is cached. Tool names are exposed as `mcp__<server>__<tool>` so
//! model-visible names stay stable even when two servers share a tool name.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::agent::config;

#[derive(Clone, Debug)]
pub struct DynamicTool {
    pub alias: String,
    pub server: String,
    pub tool: String,
    pub description: String,
    pub parameters: Value,
}

/// Servers discovered under one user-provided source.
#[derive(Clone, Debug, Default)]
pub struct PathSource {
    pub path: PathBuf,
    pub server_names: Vec<String>,
}

/// Result of scanning user-provided MCP config files without launching them.
#[derive(Clone, Debug, Default)]
pub struct PathScan {
    pub servers: Vec<config::McpServerConfig>,
    pub sources: Vec<PathSource>,
    pub errors: Vec<String>,
}

/// Runtime summary used by the settings page and the slash menu.
#[derive(Clone, Debug)]
pub struct ServerInfo {
    pub id: String,
    pub name: String,
    pub command: String,
    pub url: Option<String>,
    pub tools: Vec<String>,
    pub running: bool,
    pub enabled: bool,
    pub error: Option<String>,
}

const MAX_CONFIG_SCAN_DEPTH: usize = 4;

struct ParsedFile {
    servers: Vec<config::McpServerConfig>,
    errors: Vec<String>,
    recognized: bool,
}

/// Parse every configured source. Unsupported transports are kept in the list
/// so the settings page can explain why a server will not start.
pub fn scan_paths(paths: &[PathBuf]) -> PathScan {
    let mut scan = PathScan::default();
    let mut ids = HashSet::new();
    let mut signatures = HashSet::new();
    for path in paths {
        let before = scan.servers.len();
        let errors_before = scan.errors.len();
        if path.is_file() {
            let parsed = parse_config_file(path, true);
            if !parsed.recognized {
                scan.errors.push(format!(
                    "{}：不是可识别的 MCP 配置（需要 mcpServers 或 servers）",
                    path.display()
                ));
            }
            collect_parsed(&mut scan, parsed, &mut ids, &mut signatures);
        } else if path.is_dir() {
            let mut files = Vec::new();
            let mut visited = HashSet::new();
            config_files_in_dir(path, 0, true, &mut files, &mut visited);
            if files.is_empty() {
                scan.errors
                    .push(format!("{}：目录中没有 MCP 配置文件", path.display()));
                scan.sources.push(PathSource {
                    path: path.clone(),
                    server_names: Vec::new(),
                });
                continue;
            }
            for file in files {
                let parsed = parse_config_file(&file, false);
                collect_parsed(&mut scan, parsed, &mut ids, &mut signatures);
            }
        } else {
            scan.errors.push(format!("{}：路径不存在", path.display()));
            scan.sources.push(PathSource {
                path: path.clone(),
                server_names: Vec::new(),
            });
            continue;
        }
        if scan.servers.len() == before && scan.errors.len() == errors_before {
            scan.errors
                .push(format!("{}：未发现可识别的 MCP server", path.display()));
        }
        scan.sources.push(PathSource {
            path: path.clone(),
            server_names: scan.servers[before..]
                .iter()
                .map(|server| server.name.clone())
                .collect(),
        });
    }
    scan.servers
        .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    scan
}

fn collect_parsed(
    scan: &mut PathScan,
    parsed: ParsedFile,
    ids: &mut HashSet<String>,
    signatures: &mut HashSet<String>,
) {
    scan.errors.extend(parsed.errors);
    for mut server in parsed.servers {
        let signature = format!(
            "{}\u{0}{}\u{0}{}\u{0}{:?}",
            server.command,
            server.args.join("\u{1}"),
            server.url.as_deref().unwrap_or_default(),
            server.headers
        );
        if !signatures.insert(signature) {
            continue;
        }
        server.id = unique_server_id(&server.id, ids);
        scan.servers.push(server);
    }
}

fn config_files_in_dir(
    dir: &Path,
    depth: usize,
    is_root: bool,
    files: &mut Vec<PathBuf>,
    visited: &mut HashSet<PathBuf>,
) {
    let identity = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(identity) {
        return;
    }
    for name in ["mcp.json", ".mcp.json", "claude_desktop_config.json"] {
        let path = dir.join(name);
        if path.is_file() && !files.contains(&path) {
            files.push(path);
        }
    }
    let vscode = dir.join(".vscode").join("mcp.json");
    if vscode.is_file() && !files.contains(&vscode) {
        files.push(vscode);
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            // A source directory may itself be a Claude Desktop config folder
            // with an arbitrary JSON filename. Nested folders must look like a
            // dedicated MCP config so package.json and tsconfig.json are not
            // parsed as servers.
            if is_root
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
                && !files.contains(&path)
            {
                files.push(path);
            }
            continue;
        }
        if path.is_dir() && !skip_config_dir(&path) && depth + 1 < MAX_CONFIG_SCAN_DEPTH {
            config_files_in_dir(&path, depth + 1, false, files, visited);
        }
    }
}

fn skip_config_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    matches!(
        name,
        ".git"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "venv"
            | ".venv"
            | "__pycache__"
            | "site-packages"
    )
}

fn parse_config_file(path: &Path, explicit: bool) -> ParsedFile {
    let mut result = ParsedFile {
        servers: Vec::new(),
        errors: Vec::new(),
        recognized: false,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            result
                .errors
                .push(format!("{}：读取失败：{error}", path.display()));
            return result;
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            if explicit {
                result
                    .errors
                    .push(format!("{}：JSON 解析失败：{error}", path.display()));
            }
            return result;
        }
    };
    let Some(entries) = config_entries(&value, path) else {
        return result;
    };
    result.recognized = true;
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("mcp");
    for (name, server) in entries {
        match server_from_value(path, stem, &name, &server) {
            Ok(server) => result.servers.push(server),
            Err(error) => result.errors.push(format!("{}：{error}", path.display())),
        }
    }
    result
}

fn config_entries(value: &Value, path: &Path) -> Option<Vec<(String, Value)>> {
    if let Some(object) = value.as_object() {
        if let Some(servers) = object.get("mcpServers").and_then(Value::as_object) {
            return Some(
                servers
                    .iter()
                    .map(|(name, server)| (name.clone(), server.clone()))
                    .collect(),
            );
        }
        if let Some(servers) = object.get("servers") {
            if let Some(servers) = servers.as_object() {
                return Some(
                    servers
                        .iter()
                        .map(|(name, server)| (name.clone(), server.clone()))
                        .collect(),
                );
            }
            if let Some(servers) = servers.as_array() {
                return Some(named_array(servers, path));
            }
        }
        if object.contains_key("command")
            || object.contains_key("url")
            || object.contains_key("serverUrl")
        {
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| file_stem(path));
            return Some(vec![(name, value.clone())]);
        }
        // A plain `{name: {command: ...}}` map is common in project-local
        // configs. Require every value to look like a server before accepting
        // it, so arbitrary JSON files are not misread.
        if !object.is_empty()
            && object.values().all(|server| {
                server.as_object().is_some_and(|server| {
                    server.contains_key("command")
                        || server.contains_key("url")
                        || server.contains_key("serverUrl")
                })
            })
        {
            return Some(
                object
                    .iter()
                    .map(|(name, server)| (name.clone(), server.clone()))
                    .collect(),
            );
        }
    }
    if let Some(servers) = value.as_array() {
        return Some(named_array(servers, path));
    }
    None
}

fn named_array(servers: &[Value], path: &Path) -> Vec<(String, Value)> {
    let stem = file_stem(path);
    servers
        .iter()
        .enumerate()
        .map(|(index, server)| {
            let name = server
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{stem}-{}", index + 1));
            (name, server.clone())
        })
        .collect()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("mcp")
        .to_string()
}

fn server_from_value(
    path: &Path,
    stem: &str,
    name: &str,
    value: &Value,
) -> Result<config::McpServerConfig, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("server {name} 不是对象"))?;
    let enabled = !object
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && object
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
    let command = object
        .get("command")
        .and_then(Value::as_str)
        .map(expand_env)
        .unwrap_or_default();
    let url = object
        .get("url")
        .or_else(|| object.get("serverUrl"))
        .and_then(Value::as_str)
        .map(expand_env);
    if command.trim().is_empty() && url.is_none() {
        return Err(format!("server {name} 缺少 command 或 url"));
    }
    let args = object
        .get("args")
        .and_then(Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(|arg| match arg {
                    Value::String(value) => Some(expand_env(value)),
                    Value::Number(value) => Some(value.to_string()),
                    Value::Bool(value) => Some(value.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let env = object
        .get("env")
        .or_else(|| object.get("environment"))
        .and_then(Value::as_object)
        .map(|env| {
            env.iter()
                .filter_map(|(key, value)| {
                    let value = match value {
                        Value::String(value) => value.clone(),
                        Value::Number(value) => value.to_string(),
                        Value::Bool(value) => value.to_string(),
                        _ => return None,
                    };
                    Some((key.clone(), expand_env(&value)))
                })
                .collect()
        })
        .unwrap_or_default();
    let cwd = object.get("cwd").and_then(Value::as_str).map(|cwd| {
        let cwd = PathBuf::from(expand_env(cwd));
        if cwd.is_absolute() {
            cwd
        } else {
            path.parent().unwrap_or(Path::new(".")).join(cwd)
        }
    });
    let headers = object
        .get("headers")
        .and_then(Value::as_object)
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(key, value)| {
                    let value = match value {
                        Value::String(value) => value.clone(),
                        Value::Number(value) => value.to_string(),
                        Value::Bool(value) => value.to_string(),
                        _ => return None,
                    };
                    Some((key.clone(), expand_env(&value)))
                })
                .collect()
        })
        .unwrap_or_default();
    let transport = object
        .get("type")
        .or_else(|| object.get("transport"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{stem}__{name}"));
    Ok(config::McpServerConfig {
        id: sanitize_id(&id),
        name: name.to_string(),
        command,
        args,
        env,
        cwd,
        url,
        headers,
        transport,
        enabled,
    })
}

fn sanitize_id(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "mcp".to_string()
    } else {
        sanitized
    }
}

fn unique_server_id(base: &str, used: &mut HashSet<String>) -> String {
    let base = sanitize_id(base);
    if used.insert(base.clone()) {
        return base;
    }
    let mut index = 2;
    loop {
        let candidate = format!("{base}_{index}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        index += 1;
    }
}

fn expand_env(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            output.push_str(&rest[start..]);
            return output;
        };
        let name = &after[..end];
        match std::env::var(name) {
            Ok(expanded) => output.push_str(&expanded),
            Err(_) => {
                output.push_str("${");
                output.push_str(name);
                output.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// Merge manual `mcp_servers` with servers discovered from configured paths.
pub fn configured_servers(
    agent: &config::AgentConfig,
) -> (Vec<config::McpServerConfig>, Vec<String>) {
    let mut servers = Vec::new();
    let mut used = HashSet::new();
    for mut server in agent.mcp_servers.clone() {
        if server.id.trim().is_empty() {
            server.id = sanitize_id(&server.name);
        }
        server.id = unique_server_id(&server.id, &mut used);
        servers.push(server);
    }
    let scan = scan_paths(&agent.mcp_paths);
    for mut server in scan.servers {
        if servers.iter().any(|existing| {
            existing.command == server.command
                && existing.args == server.args
                && existing.url == server.url
        }) {
            continue;
        }
        server.id = unique_server_id(&server.id, &mut used);
        servers.push(server);
    }
    (servers, scan.errors)
}

struct Server {
    id: String,
    name: String,
    command: String,
    url: Option<String>,
    transport: ServerTransport,
    next_id: u64,
    tools: Vec<(String, String, Value)>,
    error: Option<String>,
}

enum ServerTransport {
    Stdio {
        child: Child,
        stdin: ChildStdin,
        rx: Receiver<Value>,
        stderr_tail: Arc<Mutex<String>>,
    },
    Http(HttpTransport),
}

struct HttpTransport {
    agent: ureq::Agent,
    url: String,
    headers: BTreeMap<String, String>,
    session: Option<String>,
}

fn augmented_path() -> Option<std::ffi::OsString> {
    let mut paths = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    let home = dirs::home_dir().unwrap_or_default();
    let mut candidates = vec![
        home.join(".local").join("bin"),
        home.join(".cargo").join("bin"),
    ];
    if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/opt/homebrew/bin"));
    }
    candidates.push(PathBuf::from("/usr/local/bin"));
    for candidate in candidates {
        if candidate.is_dir() && !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    std::env::join_paths(paths).ok()
}

impl Server {
    fn launch(config: &config::McpServerConfig) -> Result<Self> {
        let hint = config.transport.as_deref().unwrap_or_default();
        if hint.eq_ignore_ascii_case("sse") {
            bail!(
                "MCP server {} 使用旧版 SSE transport；请改用 stdio 或 streamable HTTP",
                config.id
            );
        }
        let remote = config.url.is_some()
            && (config.command.trim().is_empty() || !hint.eq_ignore_ascii_case("stdio"));
        let transport = if remote {
            ServerTransport::Http(HttpTransport::new(config)?)
        } else {
            Self::spawn_stdio(config)?
        };
        Ok(Self {
            id: config.id.clone(),
            name: config.name.clone(),
            command: expand_env(&config.command),
            url: config.url.clone(),
            transport,
            next_id: 1,
            tools: Vec::new(),
            error: None,
        })
    }

    fn spawn_stdio(config: &config::McpServerConfig) -> Result<ServerTransport> {
        if config.command.trim().is_empty() {
            bail!("MCP server {} 没有 command", config.id);
        }
        let command_text = expand_env(&config.command);
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(&command_text);
            command.args(config.args.iter().map(|arg| expand_env(arg)));
            command
        } else {
            let mut command = Command::new(&command_text);
            command.args(config.args.iter().map(|arg| expand_env(arg)));
            command
        };
        command
            .envs(
                config
                    .env
                    .iter()
                    .map(|(key, value)| (key, expand_env(value))),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Finder-launched apps get a minimal PATH. Append the usual package
        // manager locations so `npx`/`uvx` style MCP commands resolve, while
        // leaving an explicit PATH in the server config untouched.
        let has_configured_path = config
            .env
            .keys()
            .any(|key| key.eq_ignore_ascii_case("PATH"));
        if !has_configured_path && let Some(path) = augmented_path() {
            command.env("PATH", path);
        }
        if let Some(cwd) = &config.cwd {
            command.current_dir(cwd);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("启动 MCP server {}", config.name))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("MCP stdin 不可用"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("MCP stdout 不可用"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("MCP stderr 不可用"))?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        {
            let stderr_tail = stderr_tail.clone();
            std::thread::spawn(move || {
                let mut tail = String::new();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    tail.push_str(&line);
                    tail.push('\n');
                    if tail.len() > 4000 {
                        let mut start = tail.len() - 3000;
                        while !tail.is_char_boundary(start) {
                            start += 1;
                        }
                        tail = tail[start..].to_string();
                    }
                    *stderr_tail
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = tail.clone();
                }
            });
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(line) {
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(ServerTransport::Stdio {
            child,
            stdin,
            rx,
            stderr_tail,
        })
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let value = match &mut self.transport {
            ServerTransport::Stdio {
                stdin,
                rx,
                stderr_tail,
                ..
            } => {
                let line = serde_json::to_string(&message)?;
                writeln!(stdin, "{line}").context("写入 MCP 请求")?;
                stdin.flush().context("刷新 MCP 请求")?;
                let deadline = Instant::now() + timeout;
                loop {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        bail!("MCP 请求超时：{method}");
                    }
                    match rx.recv_timeout(remaining) {
                        Ok(value) => {
                            if value.get("id").and_then(Value::as_u64) != Some(id) {
                                // Notifications and other responses are ignored;
                                // the agent executes tools serially.
                                continue;
                            }
                            break value;
                        }
                        Err(RecvTimeoutError::Timeout) => bail!("MCP 请求超时：{method}"),
                        Err(RecvTimeoutError::Disconnected) => {
                            let tail = stderr_tail
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .trim()
                                .to_string();
                            if tail.is_empty() {
                                bail!("MCP server {} 已退出", self.name);
                            }
                            bail!("MCP server {} 已退出：{tail}", self.name);
                        }
                    }
                }
            }
            ServerTransport::Http(http) => http
                .post(&message)?
                .ok_or_else(|| anyhow!("MCP server {} 返回了空响应：{method}", self.name))?,
        };
        if let Some(error) = value.get("error") {
            bail!(
                "MCP {method} 失败：{}",
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            );
        }
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    fn notify(&mut self, method: &str) -> Result<()> {
        let message = json!({"jsonrpc": "2.0", "method": method});
        match &mut self.transport {
            ServerTransport::Stdio { stdin, .. } => {
                writeln!(stdin, "{}", serde_json::to_string(&message)?)?;
                stdin.flush()?;
            }
            ServerTransport::Http(http) => {
                http.post(&message)?;
            }
        }
        Ok(())
    }

    fn initialize(&mut self) -> Result<()> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "OpenLiterature", "version": env!("CARGO_PKG_VERSION")}
            }),
            Duration::from_secs(20),
        )?;
        self.notify("notifications/initialized")?;
        let result = self.request("tools/list", json!({}), Duration::from_secs(15))?;
        self.tools = result
            .get("tools")
            .and_then(Value::as_array)
            .map(|tools| {
                tools
                    .iter()
                    .filter_map(|tool| {
                        let name = tool.get("name").and_then(Value::as_str)?.to_string();
                        let description = tool
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("MCP tool")
                            .to_string();
                        let schema = tool
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                        Some((name, description, schema))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(())
    }

    fn shutdown(&mut self) {
        if let ServerTransport::Stdio { child, .. } = &mut self.transport {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn call(&mut self, tool: &str, arguments: Value, timeout: Duration) -> Result<(String, bool)> {
        let result = self.request(
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
            timeout,
        )?;
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut text = String::new();
        if let Some(content) = result.get("content").and_then(Value::as_array) {
            for block in content {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(value) = block.get("text").and_then(Value::as_str) {
                            text.push_str(value);
                            text.push('\n');
                        }
                    }
                    Some("resource") => {
                        text.push_str(&format!(
                            "[resource] {}\n",
                            block
                                .pointer("/resource/uri")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                        ));
                    }
                    _ => {}
                }
            }
        }
        if let Some(structured) = result.get("structuredContent") {
            if !structured.is_null() {
                text.push_str(&serde_json::to_string_pretty(structured)?);
            }
        }
        Ok((text.trim_end().to_string(), is_error))
    }
}

impl HttpTransport {
    fn new(config: &config::McpServerConfig) -> Result<Self> {
        let url = config
            .url
            .as_deref()
            .map(expand_env)
            .filter(|url| !url.trim().is_empty())
            .ok_or_else(|| anyhow!("MCP server {} 没有 url", config.id))?;
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            bail!(
                "MCP server {} 的 url 必须以 http:// 或 https:// 开头",
                config.id
            );
        }
        let headers = config
            .headers
            .iter()
            .map(|(key, value)| (key.clone(), expand_env(value)))
            .collect();
        Ok(Self {
            agent: http_agent(),
            url,
            headers,
            session: None,
        })
    }

    fn post(&mut self, message: &Value) -> Result<Option<Value>> {
        let mut request = self
            .agent
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2024-11-05");
        for (key, value) in &self.headers {
            request = request.header(key.as_str(), value.as_str());
        }
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session.as_str());
        }
        let mut response = request
            .send_json(message)
            .with_context(|| format!("请求 MCP HTTP server {}", self.url))?;
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
        {
            self.session = Some(session);
        }
        let status = response.status();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !status.is_success() {
            let body = response.body_mut().read_to_string().unwrap_or_default();
            bail!(
                "MCP HTTP {}：{}",
                status.as_u16(),
                body.chars().take(300).collect::<String>()
            );
        }
        let expected = message.get("id").and_then(Value::as_u64);
        if content_type.contains("text/event-stream") {
            // Stop reading as soon as the response for this request arrives:
            // some servers keep the event stream open for later notifications.
            let mut reader = BufReader::new(response.body_mut().as_reader());
            return parse_sse_response(&mut reader, expected);
        }
        let body = response.body_mut().read_to_string().unwrap_or_default();
        if body.trim().is_empty() {
            return Ok(None);
        }
        parse_json_response(&body, expected)
    }
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .proxy(crate::net::proxy_from_env())
        .user_agent("OpenLiterature/0.1 (MCP client)")
        .build();
    ureq::Agent::new_with_config(config)
}

fn response_matches(value: &Value, expected: Option<u64>) -> bool {
    expected.is_none() || value.get("id").and_then(Value::as_u64) == expected
}

fn parse_json_response(body: &str, expected: Option<u64>) -> Result<Option<Value>> {
    let value: Value = serde_json::from_str(body).context("解析 MCP JSON 响应")?;
    if let Some(batch) = value.as_array() {
        return Ok(batch
            .iter()
            .find(|value| response_matches(value, expected))
            .cloned());
    }
    if response_matches(&value, expected) {
        Ok(Some(value))
    } else {
        Ok(None)
    }
}

/// Streamable HTTP servers may answer a POST with an SSE stream. Only the
/// JSON-RPC response carrying our request id matters; progress notifications
/// in the same stream are ignored.
fn parse_sse_response<R: BufRead>(reader: &mut R, expected: Option<u64>) -> Result<Option<Value>> {
    let mut data = String::new();
    for line in reader.lines() {
        let line = line.context("读取 MCP SSE 响应")?;
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("data:") {
            data.push_str(rest.trim_start());
            data.push('\n');
        } else if line.trim().is_empty() && !data.trim().is_empty() {
            if let Ok(value) = serde_json::from_str::<Value>(data.trim()) {
                if response_matches(&value, expected) {
                    return Ok(Some(value));
                }
            }
            data.clear();
        }
    }
    if !data.trim().is_empty()
        && let Ok(value) = serde_json::from_str::<Value>(data.trim())
        && response_matches(&value, expected)
    {
        return Ok(Some(value));
    }
    Ok(None)
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Manager {
    servers: Vec<Server>,
    tools: Vec<DynamicTool>,
    errors: Vec<String>,
}

impl Manager {
    fn start() -> Self {
        Self::start_with_config(&config::load_agent())
    }

    fn start_with_config(config: &config::AgentConfig) -> Self {
        let (configured, mut errors) = configured_servers(config);
        let mut servers = Vec::new();
        let mut tools = Vec::new();
        for server_config in configured.iter().filter(|server| server.enabled) {
            match Server::launch(server_config) {
                Ok(mut server) => match server.initialize() {
                    Ok(()) => {
                        for (name, description, parameters) in &server.tools {
                            tools.push(DynamicTool {
                                alias: alias(&server.id, name),
                                server: server.id.clone(),
                                tool: name.clone(),
                                description: description.clone(),
                                parameters: parameters.clone(),
                            });
                        }
                        servers.push(server);
                    }
                    Err(error) => {
                        errors.push(format!("{}: {error:#}", server.name));
                        server.shutdown();
                    }
                },
                Err(error) => errors.push(format!("{}: {error:#}", server_config.id)),
            }
        }
        Self {
            servers,
            tools,
            errors,
        }
    }

    fn status_value(&self) -> Value {
        json!({
            "started": true,
            "servers": self.servers.iter().map(|server| {
                json!({
                    "id": server.id,
                    "name": server.name,
                    "tools": server.tools.iter().map(|(name, _, _)| name.clone()).collect::<Vec<_>>(),
                    "error": server.error,
                })
            }).collect::<Vec<_>>(),
            "errors": self.errors,
            "tools": self.tools.iter().map(|tool| tool.alias.clone()).collect::<Vec<_>>(),
        })
    }
}

pub fn alias(server: &str, tool: &str) -> String {
    let sanitize = |value: &str| {
        value
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '_' {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    format!("mcp__{}__{}", sanitize(server), sanitize(tool))
}

static MANAGER: OnceLock<Mutex<Manager>> = OnceLock::new();

/// Start configured servers once. Safe to call on every launch.
pub fn ensure_started() -> bool {
    MANAGER.get().is_some() || {
        let manager = Manager::start();
        MANAGER.set(Mutex::new(manager)).is_ok()
    }
}

fn manager() -> Option<&'static Mutex<Manager>> {
    MANAGER.get()
}

/// Rebuild every MCP process from the current workspace config. The previous
/// manager is replaced under the same lock, so a running tool call finishes
/// before its server is dropped.
pub fn reload_with_config(agent: &config::AgentConfig) -> Value {
    let manager = Manager::start_with_config(agent);
    let status = manager.status_value();
    if let Some(slot) = MANAGER.get() {
        *slot.lock().unwrap_or_else(|error| error.into_inner()) = manager;
    } else {
        let _ = MANAGER.set(Mutex::new(manager));
    }
    status
}

pub fn reload() -> Value {
    reload_with_config(&config::load_agent())
}

/// Running servers plus configured-but-unavailable entries, used by the
/// settings page. `tools` is empty for servers that failed to start.
pub fn server_infos(agent: &config::AgentConfig) -> Vec<ServerInfo> {
    let (configured, errors) = configured_servers(agent);
    let running = manager().map(|manager| {
        let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
        manager
            .servers
            .iter()
            .map(|server| {
                (
                    server.id.clone(),
                    server
                        .tools
                        .iter()
                        .map(|(name, _, _)| name.clone())
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<std::collections::HashMap<_, _>>()
    });
    configured
        .into_iter()
        .map(|server| {
            let tools = running
                .as_ref()
                .and_then(|running| running.get(&server.id))
                .cloned()
                .unwrap_or_default();
            let error = errors
                .iter()
                .find(|error| error.contains(&server.id) || error.contains(&server.name))
                .cloned();
            let is_running = running
                .as_ref()
                .is_some_and(|running| running.contains_key(&server.id));
            ServerInfo {
                id: server.id,
                name: server.name,
                command: server.command,
                url: server.url,
                tools,
                running: is_running,
                enabled: server.enabled,
                error,
            }
        })
        .collect()
}

pub fn running_servers() -> Vec<ServerInfo> {
    let Some(manager) = manager() else {
        return Vec::new();
    };
    let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    manager
        .servers
        .iter()
        .map(|server| ServerInfo {
            id: server.id.clone(),
            name: server.name.clone(),
            command: server.command.clone(),
            url: server.url.clone(),
            tools: server
                .tools
                .iter()
                .map(|(name, _, _)| name.clone())
                .collect(),
            running: true,
            enabled: true,
            error: None,
        })
        .collect()
}

/// Dynamic MCP tools paired with the server that owns them. The server id is
/// the on-demand group suffix (`mcp:<server>`).
pub fn dynamic_specs_with_server() -> Vec<(String, Value)> {
    let Some(manager) = manager() else {
        return Vec::new();
    };
    let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    manager
        .tools
        .iter()
        .map(|tool| {
            (
                tool.server.clone(),
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.alias,
                        "description": format!("[MCP {}] {}", tool.server, tool.description),
                        "parameters": tool.parameters,
                    }
                }),
            )
        })
        .collect()
}

pub fn dynamic_specs() -> Vec<Value> {
    dynamic_specs_with_server()
        .into_iter()
        .map(|(_, spec)| spec)
        .collect()
}

/// The MCP server that owns a public tool alias.
pub fn server_of_tool(alias: &str) -> Option<String> {
    let manager = manager()?;
    let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    manager
        .tools
        .iter()
        .find(|tool| tool.alias == alias)
        .map(|tool| tool.server.clone())
}

pub fn is_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__")
}

pub fn execute(name: &str, arguments: &Value, timeout: Duration) -> Option<Result<(String, bool)>> {
    let manager = manager()?;
    let mut manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    let tool = manager
        .tools
        .iter()
        .find(|tool| tool.alias == name)?
        .clone();
    let Some(server) = manager
        .servers
        .iter_mut()
        .find(|server| server.id == tool.server)
    else {
        return Some(Err(anyhow!("MCP server {} 不可用", tool.server)));
    };
    Some(server.call(&tool.tool, arguments.clone(), timeout))
}

pub fn status() -> Value {
    let Some(manager) = manager() else {
        return json!({"started": false, "servers": [], "tools": []});
    };
    let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    manager.status_value()
}

fn resource_request(server: &str, method: &str, params: Value) -> Result<Value> {
    let manager = manager().ok_or_else(|| anyhow!("MCP 尚未启动"))?;
    let mut manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    let server = manager
        .servers
        .iter_mut()
        .find(|candidate| candidate.id == server || candidate.name == server)
        .ok_or_else(|| anyhow!("找不到 MCP server：{server}"))?;
    server.request(method, params, Duration::from_secs(30))
}

pub fn list_resources(server: &str) -> Result<Value> {
    resource_request(server, "resources/list", json!({}))
}

pub fn list_resource_templates(server: &str) -> Result<Value> {
    resource_request(server, "resources/templates/list", json!({}))
}

pub fn read_resource(server: &str, uri: &str) -> Result<Value> {
    resource_request(server, "resources/read", json!({"uri": uri}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn parses_claude_style_mcp_config_and_resolves_relative_cwd() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("mcp.json");
        write(
            &config,
            r#"{
              "mcpServers": {
                "filesystem": {
                  "command": "npx",
                  "args": ["-y", "@modelcontextprotocol/server-filesystem", "."],
                  "env": {"ROOT": "${HOME}"},
                  "cwd": "."
                },
                "disabled": {"command": "noop", "disabled": true},
                "remote": {
                  "url": "https://example.com/mcp",
                  "type": "http",
                  "headers": {"Authorization": "Bearer example"}
                }
              }
            }"#,
        );
        let scan = scan_paths(&[config.clone()]);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.servers.len(), 3);
        let filesystem = scan
            .servers
            .iter()
            .find(|server| server.name == "filesystem")
            .unwrap();
        assert_eq!(filesystem.command, "npx");
        assert_eq!(
            filesystem.args[1],
            "@modelcontextprotocol/server-filesystem"
        );
        assert_eq!(filesystem.cwd.as_deref(), Some(config.parent().unwrap()));
        assert!(filesystem.enabled);
        let disabled = scan
            .servers
            .iter()
            .find(|server| server.name == "disabled")
            .unwrap();
        assert!(!disabled.enabled);
        let remote = scan
            .servers
            .iter()
            .find(|server| server.name == "remote")
            .unwrap();
        assert_eq!(remote.url.as_deref(), Some("https://example.com/mcp"));
        assert_eq!(remote.transport.as_deref(), Some("http"));
        assert_eq!(
            remote.headers.get("Authorization").map(String::as_str),
            Some("Bearer example")
        );
    }

    #[test]
    fn parses_vscode_servers_object_and_array() {
        let dir = tempfile::tempdir().unwrap();
        let object = dir.path().join("object.json");
        write(
            &object,
            r#"{"servers": {"tavily": {"type": "stdio", "command": "npx", "args": ["tavily-mcp"]}}}"#,
        );
        let array = dir.path().join("array.json");
        write(
            &array,
            r#"[{"name": "memory", "command": "npx", "args": ["memory-mcp"]}]"#,
        );
        let scan = scan_paths(&[object, array]);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.servers.len(), 2);
        assert!(scan.servers.iter().any(|server| server.name == "tavily"));
        assert!(scan.servers.iter().any(|server| server.name == "memory"));
    }

    #[test]
    fn scans_directories_and_ignores_unrelated_json() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("notes.json"), r#"{"hello": "world"}"#);
        write(
            &dir.path().join(".vscode/mcp.json"),
            r#"{"mcpServers": {"demo": {"command": "demo-mcp"}}}"#,
        );
        let scan = scan_paths(&[dir.path().to_path_buf()]);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.servers.len(), 1);
        assert_eq!(scan.servers[0].name, "demo");
    }

    #[test]
    fn scans_nested_known_configs_and_reports_source_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        write(
            &root.join("services/agent/.vscode/mcp.json"),
            r#"{"servers": {"nested": {"command": "nested-mcp"}}}"#,
        );
        let scan = scan_paths(&[root.clone()]);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.servers.len(), 1);
        assert_eq!(scan.sources.len(), 1);
        let names: Vec<&str> = scan.sources[0]
            .server_names
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(names, ["nested"]);
    }

    #[test]
    fn parses_json_and_sse_transport_responses() {
        use std::io::Cursor;

        let batch = r#"[{"jsonrpc":"2.0","method":"notifications/progress"},{"jsonrpc":"2.0","id":7,"result":{"ok":true}}]"#;
        let parsed = parse_json_response(batch, Some(7)).unwrap().unwrap();
        assert_eq!(parsed.pointer("/result/ok"), Some(&Value::Bool(true)));

        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n\
                   event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"tools\":[]}}\n\n";
        let mut reader = Cursor::new(sse.as_bytes());
        let parsed = parse_sse_response(&mut reader, Some(7)).unwrap().unwrap();
        assert!(parsed.pointer("/result/tools").is_some());
    }

    #[test]
    fn merges_manual_and_path_servers_with_unique_ids() {
        let mut agent = config::AgentConfig::default();
        agent.mcp_servers.push(config::McpServerConfig {
            id: "demo".to_string(),
            name: "desktop".to_string(),
            command: "demo-mcp".to_string(),
            enabled: true,
            ..Default::default()
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");
        write(
            &path,
            r#"{"mcpServers": {"demo": {"command": "other-mcp"}}}"#,
        );
        agent.mcp_paths.push(path);
        let (servers, errors) = configured_servers(&agent);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(servers.len(), 2);
        assert_ne!(servers[0].id, servers[1].id);
    }
}
