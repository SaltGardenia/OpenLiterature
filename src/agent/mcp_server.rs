//! Headless MCP server that exposes this library's tools to host agents.
//!
//! The same executable runs in this mode (`--mcp-serve`) when Claude Code or
//! Codex starts the MCP server written into its per-session configuration. The
//! transport is stdio with one JSON-RPC message per line. Only tools that make
//! sense without the GPUI window are exposed; every call goes through the same
//! permission gate as the built-in agent loop.

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use serde_json::{Value, json};

use crate::{
    agent::permissions::{PermissionMode, ToolAccess},
    i18n::tr,
};

/// Tool groups handed to host agents. GUI-only groups (`workspace`), scheduling
/// and our own MCP-client management stay inside the built-in loop.
const EXPOSED_GROUPS: &[&str] = &[
    "library-org",
    "import",
    "pdf-tools",
    "academic",
    "files-shell",
    "office",
    "citations",
];

/// Core tools that only make sense inside the built-in loop.
const HIDDEN_CORE_TOOLS: &[&str] = &[
    "load_tools",
    "mcp_list",
    "skill",
    "skill_list",
    "todo_write",
];

const PROTOCOL_VERSION: &str = "2025-06-18";

/// Every tool name this server advertises.
pub fn exposed_tool_names() -> Vec<String> {
    let mut names = crate::agent::tools::CORE_TOOLS
        .iter()
        .filter(|name| !HIDDEN_CORE_TOOLS.contains(name))
        .map(|name| (*name).to_string())
        .collect::<Vec<_>>();
    for group in EXPOSED_GROUPS {
        for name in crate::agent::tools::group_tool_names(group) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Tool list for one permission mode. Read-only and workspace modes hide tools
/// the server would reject anyway, so a model never plans around a dead call.
pub fn tool_specs_for(permission: PermissionMode) -> Vec<Value> {
    let names = exposed_tool_names();
    let mut entries = Vec::with_capacity(names.len());
    for spec in crate::agent::tools::specs() {
        let Some(function) = spec.get("function") else {
            continue;
        };
        let Some(name) = function.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !names.iter().any(|candidate| candidate == name) {
            continue;
        }
        if !tool_allowed(permission, name) {
            continue;
        }
        let description = function
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut schema = function
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        if schema.get("type").is_none() {
            schema["type"] = json!("object");
        }
        entries.push(json!({
            "name": name,
            "description": description,
            "inputSchema": schema,
        }));
    }
    entries
}

/// True when the tool may be offered under this permission mode. Read-only
/// setups simply hide mutating tools instead of advertising calls that always
/// fail.
pub fn tool_allowed(permission: PermissionMode, name: &str) -> bool {
    match permission {
        PermissionMode::FullAccess => true,
        PermissionMode::ReadOnly => {
            crate::agent::permissions::tool_access(name) == ToolAccess::Read
        }
        PermissionMode::WorkspaceWrite => {
            crate::agent::permissions::tool_access(name) != ToolAccess::System
        }
    }
}

/// `mcp__openliterature__<tool>` names Claude Code should pre-approve.
pub fn claude_allowed_names(permission: PermissionMode) -> Vec<String> {
    exposed_tool_names()
        .into_iter()
        .filter(|name| tool_allowed(permission, name))
        .map(|name| format!("mcp__openliterature__{name}"))
        .collect()
}

/// Run the stdio server until the client closes stdin. Returns a process exit
/// code so `main` can finish without starting the GUI.
pub fn serve(root: PathBuf, permission: PermissionMode) -> i32 {
    if let Err(error) = crate::config::prepare_workspace(&root) {
        eprintln!("could not prepare workspace: {error:#}");
        return 2;
    }
    if let Err(error) = crate::data::library_db::ensure_library(&root) {
        eprintln!("could not open library: {error:#}");
        return 2;
    }
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                let _ = write_message(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": {"code": -32700, "message": format!("parse error: {error}")},
                    }),
                );
                continue;
            }
        };
        let responses = match value {
            Value::Array(messages) => messages
                .into_iter()
                .filter_map(|message| handle_message(&root, permission, message))
                .collect::<Vec<_>>(),
            message => handle_message(&root, permission, message)
                .into_iter()
                .collect(),
        };
        for response in responses {
            if write_message(&mut stdout, &response).is_err() {
                return 0;
            }
        }
    }
    0
}

fn write_message(stdout: &mut std::io::Stdout, value: &Value) -> std::io::Result<()> {
    let text = value.to_string();
    stdout.write_all(text.as_bytes())?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}

fn handle_message(root: &Path, permission: PermissionMode, message: Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str);
    // Notifications have no id and never get a response.
    let id = id?;
    let method = match method {
        Some(method) => method,
        None => {
            return Some(error_response(
                id,
                -32600,
                "invalid request: missing method",
            ));
        }
    };
    let result = match method {
        "initialize" => {
            let requested = message
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            Ok(initialize_result(requested, root, permission))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tool_specs_for(permission)})),
        "tools/call" => call_tool(root, permission, message.get("params")),
        _ => {
            return Some(error_response(
                id,
                -32601,
                &format!("method not found: {method}"),
            ));
        }
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => error_response(id, code, &message),
    })
}

fn initialize_result(requested: &str, root: &Path, permission: PermissionMode) -> Value {
    let version = if requested.starts_with("2024-") || requested.starts_with("2025-") {
        requested
    } else {
        PROTOCOL_VERSION
    };
    let instructions = tr!(
        format!(
            "这是 OpenLiterature 文献库 MCP 工具集。当前书库根目录：{}。当前权限模式：{}。检索、阅读、导入和写入书库时优先使用这些工具。",
            root.display(),
            permission.label()
        ),
        format!(
            "OpenLiterature library tools. Library root: {}. Permission mode: {}. Prefer these tools for searching, reading, importing and editing the library.",
            root.display(),
            permission.label()
        )
    );
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {
            "name": "openliterature",
            "title": "OpenLiterature",
            "version": crate::update::current_version(),
        },
        "instructions": instructions,
    })
}

fn call_tool(
    root: &Path,
    permission: PermissionMode,
    params: Option<&Value>,
) -> Result<Value, (i32, String)> {
    let params = params.ok_or((-32602, "missing params".to_string()))?;
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or((-32602, "missing tool name".to_string()))?;
    if !exposed_tool_names().iter().any(|tool| tool == name) {
        return Ok(tool_error(format!(
            "未知工具 {name}；可用的工具：{}",
            exposed_tool_names().join(", ")
        )));
    }
    if !tool_allowed(permission, name) {
        return Ok(tool_error(format!(
            "当前权限模式为“{}”，已拒绝工具 {name}。",
            permission.label()
        )));
    }
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let cancel = AtomicBool::new(false);
    let session = crate::agent::tools::ToolSession {
        permission,
        ..crate::agent::tools::ToolSession::default()
    };
    let outcome = crate::agent::tools::execute_with_session(
        root, None, name, &arguments, &cancel, permission, &session,
    );
    let mut text = outcome.content;
    const MAX_CHARS: usize = 1_000_000;
    if text.chars().count() > MAX_CHARS {
        let mut truncated: String = text.chars().take(MAX_CHARS).collect();
        truncated.push_str("\n…[truncated]");
        text = truncated;
    }
    Ok(json!({
        "content": [{"type": "text", "text": text}],
        "isError": outcome.is_error,
    }))
}

fn tool_error(message: String) -> Value {
    json!({
        "content": [{"type": "text", "text": message}],
        "isError": true,
    })
}

fn error_response(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    })
}

/// In-process handshake used by the one-click setup checklist. It exercises the
/// same request handlers the host agent will talk to.
pub fn self_check(root: &Path, permission: PermissionMode) -> Result<usize, String> {
    // A check must not decide which library this machine opens next: the
    // checklist runs against a throwaway folder in tests, and persisting that
    // as the active workspace would send the next launch to a deleted path.
    if let Err(error) = crate::config::prepare_draft_workspace(root) {
        return Err(format!("无法准备工作区：{error:#}"));
    }
    if let Err(error) = crate::data::library_db::ensure_library(root) {
        return Err(format!("无法打开书库：{error:#}"));
    }
    let initialize = handle_message(
        root,
        permission,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": PROTOCOL_VERSION, "capabilities": {}},
        }),
    )
    .ok_or("初始化没有返回")?;
    if initialize.get("result").is_none() {
        return Err(format!("初始化失败：{initialize}"));
    }
    let list = handle_message(
        root,
        permission,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
    )
    .ok_or("工具列表没有返回")?;
    let count = list
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if count == 0 {
        return Err("没有可用的文献库工具".to_string());
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertises_library_tools_without_gui_only_entries() {
        let names = exposed_tool_names();
        assert!(names.contains(&"library_list".to_string()));
        assert!(names.contains(&"note_write".to_string()));
        assert!(names.contains(&"library_import".to_string()));
        assert!(!names.contains(&"load_tools".to_string()));
        assert!(!names.contains(&"workspace_page_act".to_string()));
        assert!(!names.contains(&"CronCreate".to_string()));
    }

    #[test]
    fn tool_schemas_are_valid_mcp_entries() {
        let tools = tool_specs_for(PermissionMode::FullAccess);
        assert!(tools.len() > 20);
        for tool in &tools {
            assert!(tool.get("name").and_then(Value::as_str).is_some());
            assert_eq!(
                tool.pointer("/inputSchema/type").and_then(Value::as_str),
                Some("object")
            );
        }
    }

    #[test]
    fn permission_filters_mutating_and_system_tools() {
        assert!(tool_allowed(PermissionMode::ReadOnly, "library_list"));
        assert!(!tool_allowed(PermissionMode::ReadOnly, "note_write"));
        assert!(tool_allowed(PermissionMode::WorkspaceWrite, "note_write"));
        assert!(!tool_allowed(PermissionMode::WorkspaceWrite, "bash"));
        assert!(tool_allowed(PermissionMode::FullAccess, "bash"));

        let names = |permission| {
            tool_specs_for(permission)
                .into_iter()
                .filter_map(|tool| {
                    tool.get("name")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .collect::<Vec<_>>()
        };
        let read = names(PermissionMode::ReadOnly);
        assert!(read.contains(&"library_list".to_string()));
        assert!(!read.contains(&"note_write".to_string()));
        let write = names(PermissionMode::WorkspaceWrite);
        assert!(write.contains(&"note_write".to_string()));
        assert!(!write.contains(&"bash".to_string()));
        let full = names(PermissionMode::FullAccess);
        assert!(full.contains(&"bash".to_string()));
    }

    #[test]
    fn initialize_and_list_handshake_works() {
        let dir = tempfile::tempdir().unwrap();
        let count = self_check(dir.path(), PermissionMode::ReadOnly).unwrap();
        assert!(count > 20);
    }

    #[test]
    fn calls_are_rejected_when_the_tool_is_not_exposed() {
        let dir = tempfile::tempdir().unwrap();
        let response = handle_message(
            dir.path(),
            PermissionMode::ReadOnly,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "workspace_page_act", "arguments": {}},
            }),
        )
        .unwrap();
        assert_eq!(
            response.pointer("/result/isError").and_then(Value::as_bool),
            Some(true)
        );
    }
}
