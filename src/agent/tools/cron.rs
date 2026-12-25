//! ZCode-compatible CronCreate / CronList / CronUpdate / CronDelete /
//! CronPauseSelf tools.

use std::path::Path;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::agent::automation::{self, CreateAutomation, ScheduleUnit, UpdateAutomation};

use super::{ToolOutcome, ToolSession};

const CRON_COMMON_INSTRUCTIONS: &str = "\
Use this only when the user explicitly asks to schedule future automatic work. \
Interpret cron in the user's local timezone with five fields (minute hour day-of-month month day-of-week); never convert to UTC. \
For any relative delay from now — 'in 3 minutes' (3), '8分钟后' (8), 'in 2 hours' (120), 'later'/'稍后' — set delayMinutes to the total whole minutes, omit cron, set recurring=false, and omit maxRuns. The host anchors to its real current clock; never compute the time yourself. \
For every N minutes/hours/days/weeks/months/years, always pass intervalUnit and interval together (1-200), even when cron could express N. Supply only a legal five-field compatible cron for the time/day slots; for example every 31 hours at minute 49 uses intervalUnit='hourly', interval=31, cron='49 * * * *'. \
Use a plain calendar cron only for ordinary wall-clock schedules such as weekdays at 09:00. \
For exactly N scheduled runs set recurring=false and maxRuns=N; recurring=true is indefinite and must not be combined with maxRuns. \
Write prompt as a complete instruction that can run later without relying on unstated conversation context. The prompt must describe the final scheduled work directly and must never ask the run to create, schedule, or configure another automation or call CronCreate. \
If the user describes a stop condition, write it into prompt and tell the run to call CronPauseSelf once it is met.";

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "CronCreate",
                "description": format!(
                    "Create a persistent scheduled automation in the current workspace. It survives app restarts and runs while OpenLiterature is open. {CRON_COMMON_INSTRUCTIONS}"
                ),
                "parameters": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "cron": {
                            "type": "string",
                            "description": "Standard five-field cron expression in the user's local timezone. Required unless delayMinutes is set. For a relative delay omit cron entirely."
                        },
                        "delayMinutes": {
                            "type": ["integer", "null"],
                            "minimum": 1,
                            "maximum": 525600,
                            "description": "Relative delay in whole minutes from the host's real clock. Mutually exclusive with cron; creates a one-shot task."
                        },
                        "prompt": {
                            "type": "string",
                            "description": "Complete prompt sent at every scheduled fire. Describe the final work directly; never ask the run to create another automation."
                        },
                        "title": {
                            "type": "string",
                            "description": "Concise title that preserves the user's natural-language schedule phrase, for example '每20分钟喝水提醒'."
                        },
                        "recurring": {
                            "type": "boolean",
                            "description": "true (default) repeats until paused or deleted. false is finite; without maxRuns it runs once."
                        },
                        "maxRuns": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Maximum scheduled dispatches. Only valid with recurring=false."
                        },
                        "intervalUnit": {
                            "type": "string",
                            "enum": ["minute", "hourly", "daily", "weekly", "monthly", "yearly"],
                            "description": "Custom recurring unit for every N units. Pair with interval."
                        },
                        "interval": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 200,
                            "description": "Positive interval paired with intervalUnit."
                        }
                    },
                    "required": ["title", "prompt"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "CronList",
                "description": "List scheduled automations in the current workspace, including their schedule, next run and lifecycle state.",
                "parameters": {"type": "object", "additionalProperties": false, "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "CronUpdate",
                "description": format!(
                    "Update selected definition fields of an existing scheduled automation while preserving its id and run history. {CRON_COMMON_INSTRUCTIONS} Always pass title, rewritten to describe the task after the update and to keep the schedule phrase consistent with cron. Omit fields the user did not ask to change. Do not simulate an update by deleting and recreating the automation. After success reply with a brief confirmation; the UI renders an automation card."
                ),
                "parameters": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "id": {"type": "string", "description": "Automation id from CronCreate or CronList."},
                        "title": {"type": "string", "description": "Required synchronized title after this update."},
                        "cron": {"type": "string", "description": "Replacement five-field cron. Omit to preserve the schedule."},
                        "prompt": {"type": "string", "description": "Replacement prompt for future fires. Omit to preserve it."},
                        "recurring": {"type": "boolean", "description": "true repeats indefinitely and clears an old finite limit; false is finite."},
                        "maxRuns": {
                            "type": ["integer", "null"],
                            "minimum": 1,
                            "description": "Replacement finite dispatch count. null clears it and requires recurring=true in the same update."
                        },
                        "intervalUnit": {
                            "type": "string",
                            "enum": ["minute", "hourly", "daily", "weekly", "monthly", "yearly"]
                        },
                        "interval": {"type": "integer", "minimum": 1, "maximum": 200}
                    },
                    "required": ["id", "title"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "CronDelete",
                "description": "Delete a scheduled automation in the current workspace by id. Run history for that automation is removed with it.",
                "parameters": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {"id": {"type": "string"}},
                    "required": ["id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "CronPauseSelf",
                "description": "Pause the scheduled automation that triggered the current run so it stops running on schedule until the user resumes it. Only valid inside a scheduled run; it takes no input and cannot change the definition.",
                "parameters": {"type": "object", "additionalProperties": false, "properties": {}}
            }
        }),
    ]
}

pub fn execute(
    root: &Path,
    _selected: Option<i64>,
    name: &str,
    args: &Value,
    session: &ToolSession,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "CronCreate" => cron_create(root, args, session),
        "CronList" => cron_list(root),
        "CronUpdate" => cron_update(root, args, session),
        "CronDelete" => cron_delete(root, args, session),
        "CronPauseSelf" => cron_pause_self(root, args, session),
        _ => return None,
    };
    Some(result)
}

fn assert_not_automation_turn(session: &ToolSession, tool: &str) -> Result<()> {
    if session.in_automation_turn() {
        bail!("{tool} is not allowed while running a scheduled automation.");
    }
    Ok(())
}

fn required_string(args: &Value, key: &str) -> Result<String> {
    let value = args
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("需要 {key}"))?;
    Ok(value.to_string())
}

fn optional_string(args: &Value, key: &str) -> Result<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.trim().is_empty() => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.trim().to_string())),
        Some(_) => bail!("{key} 必须是字符串"),
    }
}

fn optional_bool(args: &Value, key: &str) -> Result<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => bail!("{key} 必须是布尔值"),
    }
}

fn optional_u32(args: &Value, key: &str) -> Result<Option<u32>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|value| *value <= u32::MAX as u64)
            .map(|value| Some(value as u32))
            .ok_or_else(|| anyhow::anyhow!("{key} 必须是非负整数")),
    }
}

fn optional_interval_unit(args: &Value) -> Result<Option<ScheduleUnit>> {
    let Some(value) = args.get("intervalUnit") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let unit = value
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("intervalUnit 必须是字符串"))?;
    Ok(Some(match unit {
        "minute" => ScheduleUnit::Minute,
        "hourly" => ScheduleUnit::Hourly,
        "daily" => ScheduleUnit::Daily,
        "weekly" => ScheduleUnit::Weekly,
        "monthly" => ScheduleUnit::Monthly,
        "yearly" => ScheduleUnit::Yearly,
        _ => bail!("不支持的 intervalUnit：{unit}"),
    }))
}

fn model_automation(automation: &automation::Automation) -> Value {
    let mut map = Map::new();
    map.insert("automationId".into(), json!(automation.automation_id));
    map.insert("title".into(), json!(automation.title));
    map.insert("cronExpr".into(), json!(automation.cron_expr));
    map.insert("prompt".into(), json!(automation.prompt));
    map.insert("enabled".into(), json!(automation.enabled));
    map.insert("lifecycleStatus".into(), json!(automation.lifecycle_status));
    map.insert("nextRunAt".into(), json!(automation.next_run_at));
    map.insert("lastRunAt".into(), json!(automation.last_run_at));
    map.insert("runCount".into(), json!(automation.run_count));
    map.insert("recurring".into(), json!(automation.recurring));
    map.insert("maxRuns".into(), json!(automation.max_runs));
    map.insert("scheduleRule".into(), json!(automation.schedule_rule));
    Value::Object(map)
}

fn cron_create(root: &Path, args: &Value, session: &ToolSession) -> Result<ToolOutcome> {
    assert_not_automation_turn(session, "CronCreate")?;
    let title = required_string(args, "title")?;
    let prompt = required_string(args, "prompt")?;
    let cron = optional_string(args, "cron")?;
    let delay_minutes = optional_u32(args, "delayMinutes")?;
    if cron.is_none() && delay_minutes.is_none() {
        bail!("cron is required when delayMinutes is not set");
    }
    if cron.is_some() && delay_minutes.is_some() {
        bail!(
            "a relative delay must omit cron; the host computes the schedule from its real clock"
        );
    }
    let recurring = if delay_minutes.is_some() {
        if optional_bool(args, "recurring")? == Some(true) {
            bail!("a relative delay creates a one-shot automation and cannot use recurring=true");
        }
        None
    } else {
        Some(optional_bool(args, "recurring")?.unwrap_or(true))
    };
    let max_runs = optional_u32(args, "maxRuns")?;
    if delay_minutes.is_some() && max_runs.is_some() {
        bail!("a relative delay runs once and cannot use maxRuns");
    }
    let interval_unit = optional_interval_unit(args)?;
    let interval = optional_u32(args, "interval")?;
    let automation = automation::create(
        root,
        CreateAutomation {
            title,
            cron,
            prompt,
            delay_minutes,
            recurring,
            max_runs,
            end_at: None,
            schedule_rule: None,
            interval_unit,
            interval,
            model_selection: session.model_selection.clone(),
            mode: Some(session.permission),
            target_conversation_id: session.conversation_id.clone(),
        },
    )?;
    Ok(ToolOutcome::changed(
        json!({
            "automation": model_automation(&automation),
            "message": format!("Created automation {}.", automation.automation_id),
        }),
        "创建定时任务",
    ))
}

fn cron_list(root: &Path) -> Result<ToolOutcome> {
    let automations = automation::list(root)?
        .iter()
        .map(model_automation)
        .collect::<Vec<_>>();
    Ok(ToolOutcome::ok(
        json!({"automations": automations}),
        "查看定时任务",
    ))
}

fn cron_update(root: &Path, args: &Value, session: &ToolSession) -> Result<ToolOutcome> {
    assert_not_automation_turn(session, "CronUpdate")?;
    let id = required_string(args, "id")?;
    let title = Some(required_string(args, "title")?);
    let max_runs = match args.get("maxRuns") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(Some(
            value
                .as_u64()
                .filter(|value| *value <= u32::MAX as u64)
                .map(|value| value as u32)
                .ok_or_else(|| anyhow::anyhow!("maxRuns 必须是正整数"))?,
        )),
    };
    let update = UpdateAutomation {
        title,
        cron: optional_string(args, "cron")?,
        prompt: optional_string(args, "prompt")?,
        model_selection: None,
        mode: None,
        recurring: optional_bool(args, "recurring")?,
        max_runs,
        end_at: None,
        schedule_rule: None,
        interval_unit: optional_interval_unit(args)?,
        interval: optional_u32(args, "interval")?,
    };
    let Some(automation) = automation::update(root, &id, update)? else {
        bail!("Automation {id} was not found in the current workspace.");
    };
    Ok(ToolOutcome::changed(
        json!({
            "automation": model_automation(&automation),
            "message": format!("Updated automation {}.", automation.automation_id),
        }),
        "更新定时任务",
    ))
}

fn cron_delete(root: &Path, args: &Value, session: &ToolSession) -> Result<ToolOutcome> {
    assert_not_automation_turn(session, "CronDelete")?;
    let id = required_string(args, "id")?;
    let deleted = automation::delete(root, &id)?;
    Ok(ToolOutcome::changed(
        json!({
            "deleted": deleted,
            "id": id,
            "message": if deleted {
                format!("Deleted automation {id}.")
            } else {
                format!("Automation {id} was not found in the current workspace.")
            },
        }),
        if deleted {
            "删除定时任务"
        } else {
            "定时任务不存在"
        },
    ))
}

fn cron_pause_self(root: &Path, _args: &Value, session: &ToolSession) -> Result<ToolOutcome> {
    let Some(id) = session
        .automation_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        bail!("CronPauseSelf is only available while running a scheduled automation.");
    };
    let paused = automation::pause(root, id)?;
    Ok(ToolOutcome::changed(
        json!({
            "paused": paused,
            "id": id,
            "message": if paused {
                format!("Paused automation {id}. It will not run on schedule until the user resumes it.")
            } else {
                format!("Automation {id} is not active (already paused, completed, failed, or deleted), so nothing changed.")
            },
        }),
        if paused {
            "暂停当前定时任务"
        } else {
            "定时任务未暂停"
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::permissions::PermissionMode;

    fn session() -> ToolSession {
        ToolSession {
            conversation_id: Some("chat-1".into()),
            permission: PermissionMode::WorkspaceWrite,
            ..ToolSession::default()
        }
    }

    #[test]
    fn cron_create_binds_the_creating_conversation_and_runtime_mode() {
        let dir = tempfile::tempdir().unwrap();
        let outcome = cron_create(
            dir.path(),
            &json!({
                "title": "every twenty minutes",
                "prompt": "check new papers",
                "cron": "*/20 * * * *"
            }),
            &session(),
        )
        .unwrap();
        assert!(!outcome.is_error);
        let store = automation::list(dir.path()).unwrap();
        assert_eq!(store.len(), 1);
        assert_eq!(store[0].target_conversation_id.as_deref(), Some("chat-1"));
        assert_eq!(store[0].mode, Some(PermissionMode::WorkspaceWrite));
    }

    #[test]
    fn relative_delay_rejects_a_cron_expression() {
        let dir = tempfile::tempdir().unwrap();
        let error = cron_create(
            dir.path(),
            &json!({
                "title": "later",
                "prompt": "remind me",
                "cron": "0 9 * * *",
                "delayMinutes": 5
            }),
            &session(),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("omit cron"));
    }

    #[test]
    fn cron_tools_are_denied_inside_an_automation_turn() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = session();
        session.automation_id = Some("automation-1".into());
        let error = cron_create(
            dir.path(),
            &json!({"title": "nested", "prompt": "no", "cron": "0 9 * * *"}),
            &session,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("not allowed"));
    }

    #[test]
    fn pause_self_requires_an_automation_identity() {
        let dir = tempfile::tempdir().unwrap();
        let error = cron_pause_self(dir.path(), &json!({}), &session()).unwrap_err();
        assert!(format!("{error:#}").contains("only available"));
    }
}
