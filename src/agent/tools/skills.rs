//! Skill catalogue tools.

use std::path::Path;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::agent::skills;

use super::{ToolOutcome, truncate};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "skill",
                "description": "Load one skill's full instructions. Call it before a task that names a skill or clearly matches an entry in the available skills list.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string", "description": "The exact skill name from the available skills list."}
                    },
                    "required": ["name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "skill_list",
                "description": "List local skills available on this machine. Skills are Markdown playbooks under the library's skills/ folder or the app config skills/ folder.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "skill_read",
                "description": "Read one skill's full Markdown instructions. Use it before following a specialized workflow.",
                "parameters": {
                    "type": "object",
                    "properties": {"name": {"type": "string"}},
                    "required": ["name"]
                }
            }
        }),
    ]
}

pub fn execute(
    root: &Path,
    _selected: Option<i64>,
    name: &str,
    args: &Value,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "skill" | "skill_read" => skill_read(root, args),
        "skill_list" => skill_list(root),
        _ => return None,
    };
    Some(result)
}

fn skill_list(root: &Path) -> Result<ToolOutcome> {
    let found = skills::discover_all(root);
    let values: Vec<Value> = found
        .iter()
        .map(|skill| {
            json!({
                "name": skill.name,
                "description": skill.description,
                "path": skill.path.display().to_string(),
            })
        })
        .collect();
    Ok(ToolOutcome::ok(
        json!({"skills": values, "count": values.len()}),
        format!("{} 个 skill", values.len()),
    ))
}

fn skill_read(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 name"))?;
    let (skill, body) = skills::read(root, name).ok_or_else(|| anyhow!("找不到 skill：{name}"))?;
    Ok(ToolOutcome::ok(
        json!({
            "name": skill.name,
            "description": skill.description,
            "path": skill.path.display().to_string(),
            "content": truncate(&body, 40_000),
        }),
        format!("读取 skill {}", skill.name),
    ))
}
