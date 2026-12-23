//! Tools for recurring literature monitoring.

use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};

use crate::agent::scheduler;

use super::ToolOutcome;

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "schedule_create",
                "description": "Create a recurring prompt that runs while OpenLiterature is open. Use it for keyword/author/venue monitoring, weekly reports and PDF folder scans.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "prompt": {"type": "string", "description": "The task to run on every occurrence."},
                        "every_minutes": {"type": "integer", "minimum": 1, "maximum": 10080},
                        "run_now": {"type": "boolean", "default": false}
                    },
                    "required": ["name", "prompt", "every_minutes"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "schedule_list",
                "description": "List recurring schedules with their next run time.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "schedule_view",
                "description": "View one recurring schedule by id.",
                "parameters": {
                    "type": "object",
                    "properties": {"id": {"type": "string"}},
                    "required": ["id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "schedule_edit",
                "description": "Update, pause, resume or delete a recurring schedule. action=update applies the provided fields; action=delete removes it.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "action": {"type": "string", "enum": ["update", "delete"]},
                        "name": {"type": "string"},
                        "prompt": {"type": "string"},
                        "every_minutes": {"type": "integer", "minimum": 1, "maximum": 10080},
                        "enabled": {"type": "boolean"}
                    },
                    "required": ["id", "action"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "schedule_update",
                "description": "Enable, disable or edit a recurring schedule.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "prompt": {"type": "string"},
                        "every_minutes": {"type": "integer", "minimum": 1, "maximum": 10080},
                        "enabled": {"type": "boolean"}
                    },
                    "required": ["id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "schedule_delete",
                "description": "Delete a recurring schedule.",
                "parameters": {
                    "type": "object",
                    "properties": {"id": {"type": "string"}},
                    "required": ["id"]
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
        "schedule_create" => schedule_create(args),
        "schedule_list" => schedule_list(),
        "schedule_view" => schedule_view(args),
        "schedule_edit" => schedule_edit(args),
        "schedule_update" => schedule_update(args),
        "schedule_delete" => schedule_delete(args),
        _ => return None,
    };
    Some(result)
}

fn schedule_create(args: &Value) -> Result<ToolOutcome> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 name"))?;
    let prompt = args
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 prompt"))?;
    let every_minutes = args
        .get("every_minutes")
        .and_then(Value::as_u64)
        .unwrap_or(60) as u32;
    let run_now = args
        .get("run_now")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let schedule = scheduler::create(name, prompt, every_minutes, run_now)?;
    Ok(ToolOutcome::changed(
        json!({
            "id": schedule.id,
            "name": schedule.name,
            "every_minutes": schedule.every_minutes,
            "next_run": schedule.next_run,
        }),
        "已创建定时任务",
    ))
}

fn schedule_list() -> Result<ToolOutcome> {
    let schedules = scheduler::list();
    let values: Vec<Value> = schedules
        .iter()
        .map(|schedule| {
            json!({
                "id": schedule.id,
                "name": schedule.name,
                "prompt": schedule.prompt,
                "every_minutes": schedule.every_minutes,
                "enabled": schedule.enabled,
                "last_run": schedule.last_run,
                "next_run": schedule.next_run,
            })
        })
        .collect();
    Ok(ToolOutcome::ok(
        json!({"schedules": values, "now": scheduler::now()}),
        format!("{} 个定时任务", values.len()),
    ))
}

fn schedule_view(args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 id"))?;
    let schedule = scheduler::list()
        .into_iter()
        .find(|schedule| schedule.id == id)
        .ok_or_else(|| anyhow::anyhow!("找不到定时任务：{id}"))?;
    Ok(ToolOutcome::ok(
        json!({
            "id": schedule.id,
            "name": schedule.name,
            "prompt": schedule.prompt,
            "every_minutes": schedule.every_minutes,
            "enabled": schedule.enabled,
            "last_run": schedule.last_run,
            "next_run": schedule.next_run,
        }),
        schedule.name,
    ))
}

fn schedule_edit(args: &Value) -> Result<ToolOutcome> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 action"))?;
    match action {
        "update" => schedule_update(args),
        "delete" => schedule_delete(args),
        other => Err(anyhow::anyhow!("未知 action：{other}")),
    }
}

fn schedule_update(args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 id"))?;
    let schedule = scheduler::update(
        id,
        args.get("name").and_then(Value::as_str),
        args.get("prompt").and_then(Value::as_str),
        args.get("every_minutes")
            .and_then(Value::as_u64)
            .map(|value| value as u32),
        args.get("enabled").and_then(Value::as_bool),
    )?;
    Ok(ToolOutcome::changed(
        json!({"id": schedule.id, "enabled": schedule.enabled, "next_run": schedule.next_run}),
        "已更新定时任务",
    ))
}

fn schedule_delete(args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("需要 id"))?;
    let removed = scheduler::delete(id)?;
    Ok(ToolOutcome::changed(
        json!({"id": id, "removed": removed}),
        "已删除定时任务",
    ))
}
