//! Minimal MCP (Model Context Protocol) client over stdio.
//!
//! Servers are configured in the agent config (`mcp_servers`). At startup each
//! enabled server is launched, initialized, and its `tools/list` catalog is
//! cached. Tool names are exposed as `mcp__<server>__<tool>` so model-visible
//! names stay stable even when two servers share a tool name.

use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Mutex, OnceLock,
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

struct Server {
    id: String,
    name: String,
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: u64,
    tools: Vec<(String, String, Value)>,
    error: Option<String>,
}

impl Server {
    fn launch(config: &config::McpServerConfig) -> Result<Self> {
        if config.command.trim().is_empty() {
            bail!("MCP server {} 没有 command", config.id);
        }
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(&config.command);
            command.args(&config.args);
            command
        } else {
            let mut command = Command::new(&config.command);
            command.args(&config.args);
            command
        };
        command
            .envs(&config.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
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
        Ok(Self {
            id: config.id.clone(),
            name: config.name.clone(),
            child,
            stdin,
            rx,
            next_id: 1,
            tools: Vec::new(),
            error: None,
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
        let line = serde_json::to_string(&message)?;
        writeln!(self.stdin, "{line}").context("写入 MCP 请求")?;
        self.stdin.flush().context("刷新 MCP 请求")?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("MCP 请求超时：{method}");
            }
            match self.rx.recv_timeout(remaining) {
                Ok(value) => {
                    if value.get("id").and_then(Value::as_u64) != Some(id) {
                        // Notifications and other responses are ignored; the
                        // agent executes tools serially.
                        continue;
                    }
                    if let Some(error) = value.get("error") {
                        bail!(
                            "MCP {method} 失败：{}",
                            error
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown error")
                        );
                    }
                    return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                }
                Err(RecvTimeoutError::Timeout) => bail!("MCP 请求超时：{method}"),
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("MCP server {} 已退出", self.name)
                }
            }
        }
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
        let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        writeln!(self.stdin, "{}", serde_json::to_string(&notification)?)?;
        self.stdin.flush()?;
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

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Manager {
    servers: Vec<Server>,
    tools: Vec<DynamicTool>,
    errors: Vec<String>,
}

impl Manager {
    fn start() -> Self {
        let config = config::load_agent();
        let mut servers = Vec::new();
        let mut tools = Vec::new();
        let mut errors = Vec::new();
        for server_config in config.mcp_servers.iter().filter(|server| server.enabled) {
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
                        let _ = server.child.kill();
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
}

fn alias(server: &str, tool: &str) -> String {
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

pub fn dynamic_specs() -> Vec<Value> {
    let Some(manager) = manager() else {
        return Vec::new();
    };
    let manager = manager.lock().unwrap_or_else(|error| error.into_inner());
    manager
        .tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.alias,
                    "description": format!("[MCP {}] {}", tool.server, tool.description),
                    "parameters": tool.parameters,
                }
            })
        })
        .collect()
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
    json!({
        "started": true,
        "servers": manager.servers.iter().map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "tools": server.tools.iter().map(|(name, _, _)| name.clone()).collect::<Vec<_>>(),
                "error": server.error,
            })
        }).collect::<Vec<_>>(),
        "errors": manager.errors,
        "tools": manager.tools.iter().map(|tool| tool.alias.clone()).collect::<Vec<_>>(),
    })
}
