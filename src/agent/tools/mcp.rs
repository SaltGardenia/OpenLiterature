//! MCP status and resource tools.

use std::path::Path;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::agent::mcp;

use super::ToolOutcome;

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "mcp_list",
                "description": "List configured MCP servers and the tools they contributed. MCP tools are named mcp__<server>__<tool>.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_mcp_resources",
                "description": "List resources exposed by one MCP server.",
                "parameters": {
                    "type": "object",
                    "properties": {"server": {"type": "string", "description": "MCP server id or name."}},
                    "required": ["server"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_mcp_resource_templates",
                "description": "List resource templates exposed by one MCP server.",
                "parameters": {
                    "type": "object",
                    "properties": {"server": {"type": "string", "description": "MCP server id or name."}},
                    "required": ["server"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_mcp_resource",
                "description": "Read one MCP resource by URI from a server.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "server": {"type": "string", "description": "MCP server id or name."},
                        "uri": {"type": "string", "description": "Resource URI exactly as listed by the server."}
                    },
                    "required": ["server", "uri"]
                }
            }
        }),
    ]
}

pub fn execute(
    _root: &Path,
    _selected: Option<i64>,
    name: &str,
    args: &Value,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "mcp_list" => {
            let status = mcp::status();
            let tools = status
                .get("tools")
                .and_then(Value::as_array)
                .map(|tools| tools.len())
                .unwrap_or(0);
            Ok(ToolOutcome::ok(status, format!("MCP：{tools} 个工具")))
        }
        "list_mcp_resources" => mcp_resource(args, "resources"),
        "list_mcp_resource_templates" => mcp_resource(args, "templates"),
        "read_mcp_resource" => read_mcp_resource(args),
        _ => return None,
    };
    Some(result)
}

fn server_arg(args: &Value) -> Result<&str> {
    args.get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|server| !server.is_empty())
        .ok_or_else(|| anyhow!("需要 server"))
}

fn mcp_resource(args: &Value, kind: &str) -> Result<ToolOutcome> {
    let server = server_arg(args)?;
    let value = if kind == "templates" {
        mcp::list_resource_templates(server)?
    } else {
        mcp::list_resources(server)?
    };
    let count = value
        .get(if kind == "templates" {
            "resourceTemplates"
        } else {
            "resources"
        })
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    Ok(ToolOutcome::ok(
        json!({"server": server, "result": value}),
        format!("{count} 个 MCP 资源"),
    ))
}

fn read_mcp_resource(args: &Value) -> Result<ToolOutcome> {
    let server = server_arg(args)?;
    let uri = args
        .get("uri")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .ok_or_else(|| anyhow!("需要 uri"))?;
    let value = mcp::read_resource(server, uri)?;
    Ok(ToolOutcome::ok(
        json!({"server": server, "uri": uri, "result": value}),
        "读取 MCP 资源",
    ))
}
