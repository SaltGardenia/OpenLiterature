//! MCP status tool.

use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};

use crate::agent::mcp;

use super::ToolOutcome;

pub fn specs() -> Vec<Value> {
    vec![json!({
        "type": "function",
        "function": {
            "name": "mcp_list",
            "description": "List configured MCP servers and the tools they contributed. MCP tools are named mcp__<server>__<tool>.",
            "parameters": {"type": "object", "properties": {}}
        }
    })]
}

pub fn execute(
    _root: &Path,
    _selected: Option<i64>,
    name: &str,
    _args: &Value,
) -> Option<Result<ToolOutcome>> {
    if name != "mcp_list" {
        return None;
    }
    let status = mcp::status();
    let tools = status
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| tools.len())
        .unwrap_or(0);
    Some(Ok(ToolOutcome::ok(status, format!("MCP：{tools} 个工具"))))
}
