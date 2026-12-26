//! Streaming runner for host-installed agents.
//!
//! Host CLIs are invoked in their non-interactive JSON mode. Their output is
//! translated into the same coarse events the built-in loop renders: assistant
//! text, reasoning, tool cards and token usage. Conversation state stays in the
//! host CLI and is resumed by id on the next turn.

use std::{
    io::{BufRead, BufReader, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use serde_json::Value;

use crate::{agent::host::LaunchPlan, i18n::tr};

pub const CANCELLED: &str = "cancelled";

#[derive(Clone, Debug)]
pub enum ExternalEvent {
    Session(String),
    /// A complete assistant message (headless CLIs report whole messages).
    Text(String),
    /// A token-sized assistant delta streamed by an ACP agent.
    TextDelta(String),
    /// A complete reasoning block (headless CLIs).
    Reasoning(String),
    /// A token-sized reasoning delta streamed by an ACP agent.
    ReasoningDelta(String),
    ToolStart {
        id: String,
        name: String,
        label: String,
        input: String,
    },
    ToolEnd {
        id: String,
        output: String,
        is_error: bool,
    },
    Usage {
        input: u64,
        output: u64,
    },
    Finished {
        /// Final answer reported by the CLI. Used only when no assistant text
        /// was streamed, so the two channels cannot duplicate each other.
        fallback_text: Option<String>,
    },
}

/// Run one turn to completion. `emit` is called from this blocking worker
/// thread; the UI forwards events through a channel.
pub fn run(
    plan: &LaunchPlan,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(ExternalEvent),
) -> Result<(), String> {
    if plan.protocol == crate::agent::host::LaunchProtocol::Acp {
        return crate::agent::acp::run(plan, cancel, emit);
    }
    run_headless(plan, cancel, emit)
}

fn run_headless(
    plan: &LaunchPlan,
    cancel: Arc<AtomicBool>,
    mut emit: impl FnMut(ExternalEvent),
) -> Result<(), String> {
    let mut child = crate::agent::host::spawn(plan)?;
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = plan.stdin.clone();
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
            let _ = stdin.flush();
        });
    }

    let (tx, rx) = mpsc::channel::<Option<String>>();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(Some(line)).is_err() {
                    return;
                }
            }
            let _ = tx.send(None);
        });
    } else {
        let _ = tx.send(None);
    }
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if let Ok(mut tail) = tail.lock() {
                    tail.push_str(&line);
                    tail.push('\n');
                    if tail.len() > 8_000 {
                        let mut keep = tail.len() - 8_000;
                        while !tail.is_char_boundary(keep) {
                            keep += 1;
                        }
                        tail.drain(..keep);
                    }
                }
            }
        });
    }

    let mut finished = false;
    let mut cancelled = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(Some(line)) => {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let value: Value = match serde_json::from_str(line) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                match parse_event(plan.engine, &value) {
                    Ok(events) => {
                        for event in events {
                            if matches!(event, ExternalEvent::Finished { .. }) {
                                finished = true;
                            }
                            emit(event);
                        }
                    }
                    Err(error) => {
                        crate::agent::host::terminate(&mut child);
                        return Err(error);
                    }
                }
            }
            Ok(None) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    crate::agent::host::terminate(&mut child);
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if cancelled || cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.to_string());
    }
    let status = child
        .wait()
        .map_err(|error| format!("等待 Agent 退出失败：{error}"))?;
    if !finished {
        if !status.success() {
            let tail = stderr_tail
                .lock()
                .map(|tail| tail.trim().to_string())
                .unwrap_or_default();
            let message = if tail.is_empty() {
                format!(
                    "{} 退出码 {}",
                    plan.engine.label(),
                    status.code().unwrap_or(-1)
                )
            } else {
                format!(
                    "{} 运行失败（退出码 {}）：{}",
                    plan.engine.label(),
                    status.code().unwrap_or(-1),
                    tail.chars()
                        .rev()
                        .take(1_200)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()
                )
            };
            return Err(message);
        }
        emit(ExternalEvent::Finished {
            fallback_text: None,
        });
    }
    Ok(())
}

fn parse_event(
    engine: crate::agent::config::AgentEngine,
    value: &Value,
) -> Result<Vec<ExternalEvent>, String> {
    match engine {
        crate::agent::config::AgentEngine::ClaudeCode => parse_claude(value),
        crate::agent::config::AgentEngine::Codex => parse_codex(value),
        // ACP turns are parsed by `agent::acp` from protocol notifications, not
        // from a headless JSON stream.
        _ => Ok(Vec::new()),
    }
}

fn parse_claude(value: &Value) -> Result<Vec<ExternalEvent>, String> {
    let mut events = Vec::new();
    match value.get("type").and_then(Value::as_str) {
        Some("system") => {
            if let Some(id) = value.get("session_id").and_then(Value::as_str) {
                events.push(ExternalEvent::Session(id.to_string()));
            }
        }
        Some("assistant") => {
            if let Some(content) = value.pointer("/message/content").and_then(Value::as_array) {
                for block in content {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(text) = block.get("text").and_then(Value::as_str)
                                && !text.trim().is_empty()
                            {
                                events.push(ExternalEvent::Text(text.to_string()));
                            }
                        }
                        Some("thinking") => {
                            if let Some(text) = block.get("thinking").and_then(Value::as_str)
                                && !text.trim().is_empty()
                            {
                                events.push(ExternalEvent::Reasoning(text.to_string()));
                            }
                        }
                        Some("tool_use") => {
                            let id = block
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("tool")
                                .to_string();
                            let input = block
                                .get("input")
                                .map(|input| {
                                    serde_json::to_string_pretty(input).unwrap_or_default()
                                })
                                .unwrap_or_default();
                            events.push(ExternalEvent::ToolStart {
                                label: tool_label(&name),
                                id,
                                name,
                                input,
                            });
                        }
                        _ => {}
                    }
                }
            }
        }
        Some("user") => {
            if let Some(content) = value.pointer("/message/content").and_then(Value::as_array) {
                for block in content {
                    if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                        continue;
                    }
                    let id = block
                        .get("tool_use_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let output = block
                        .get("content")
                        .map(content_to_text)
                        .unwrap_or_default();
                    let is_error = block
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output,
                        is_error,
                    });
                }
            }
        }
        Some("result") => {
            let subtype = value
                .get("subtype")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let is_error = value
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || (subtype != "success" && !subtype.is_empty());
            let result = value
                .get("result")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if is_error {
                let message = if result.trim().is_empty() {
                    tr!("Claude Code 返回了错误", "Claude Code reported an error").to_string()
                } else {
                    result.to_string()
                };
                return Err(message);
            }
            if let Some(usage) = value.get("usage") {
                events.push(usage_event(usage));
            }
            if let Some(id) = value.get("session_id").and_then(Value::as_str) {
                events.push(ExternalEvent::Session(id.to_string()));
            }
            events.push(ExternalEvent::Finished {
                fallback_text: (!result.trim().is_empty()).then(|| result.to_string()),
            });
        }
        _ => {}
    }
    Ok(events)
}

fn parse_codex(value: &Value) -> Result<Vec<ExternalEvent>, String> {
    let mut events = Vec::new();
    match value.get("type").and_then(Value::as_str) {
        Some("thread.started") => {
            if let Some(id) = value.get("thread_id").and_then(Value::as_str) {
                events.push(ExternalEvent::Session(id.to_string()));
            }
        }
        Some("item.completed") => {
            let Some(item) = value.get("item") else {
                return Ok(events);
            };
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            match item.get("type").and_then(Value::as_str) {
                Some("agent_message") => {
                    if let Some(text) = item.get("text").and_then(Value::as_str)
                        && !text.trim().is_empty()
                    {
                        events.push(ExternalEvent::Text(text.to_string()));
                    }
                }
                Some("reasoning") => {
                    if let Some(text) = item
                        .get("text")
                        .or_else(|| item.get("summary"))
                        .and_then(Value::as_str)
                        && !text.trim().is_empty()
                    {
                        events.push(ExternalEvent::Reasoning(text.to_string()));
                    }
                }
                Some("command_execution") => {
                    let command = item
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let output = item
                        .get("aggregated_output")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let exit = item.get("exit_code").and_then(Value::as_i64);
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        name: "bash".to_string(),
                        label: tr!("运行命令", "Run command").to_string(),
                        input: command.to_string(),
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output: output.to_string(),
                        is_error: exit.is_some_and(|code| code != 0),
                    });
                }
                Some("mcp_tool_call") => {
                    let tool = item
                        .get("tool")
                        .and_then(Value::as_str)
                        .unwrap_or("mcp_tool");
                    let server = item
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let name = if server.is_empty() {
                        tool.to_string()
                    } else {
                        format!("mcp__{server}__{tool}")
                    };
                    let input = item
                        .get("arguments")
                        .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
                        .unwrap_or_default();
                    let output = item
                        .get("result")
                        .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
                        .unwrap_or_default();
                    let failed = item
                        .get("status")
                        .and_then(Value::as_str)
                        .is_some_and(|status| status == "failed");
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        label: tool_label(&name),
                        name,
                        input,
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output,
                        is_error: failed,
                    });
                }
                Some("file_change") => {
                    let input = item
                        .get("changes")
                        .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
                        .unwrap_or_default();
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        name: "apply_patch".to_string(),
                        label: tr!("修改文件", "Edit files").to_string(),
                        input,
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output: String::new(),
                        is_error: false,
                    });
                }
                Some("web_search") => {
                    let query = item
                        .get("query")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        name: "web_search".to_string(),
                        label: tr!("搜索网页", "Search the web").to_string(),
                        input: query.to_string(),
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output: String::new(),
                        is_error: false,
                    });
                }
                // Codex reports its own tool discovery calls as `tool_call`.
                Some("tool_call") => {
                    let tool = item.get("tool").and_then(Value::as_str).unwrap_or("tool");
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        name: tool.to_string(),
                        label: tool_label(tool),
                        input: String::new(),
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output: String::new(),
                        is_error: false,
                    });
                }
                // Codex reports configuration warnings as `error` items. They
                // are not tool calls and must not become failed-looking cards.
                Some("error") => {}
                Some("plan_update") | Some("todo_list") => {}
                Some(other) => {
                    let input = serde_json::to_string_pretty(item).unwrap_or_default();
                    events.push(ExternalEvent::ToolStart {
                        id: id.clone(),
                        name: other.to_string(),
                        label: other.to_string(),
                        input,
                    });
                    events.push(ExternalEvent::ToolEnd {
                        id,
                        output: String::new(),
                        is_error: false,
                    });
                }
                None => {}
            }
        }
        Some("turn.completed") => {
            if let Some(usage) = value.get("usage") {
                events.push(usage_event(usage));
            }
            events.push(ExternalEvent::Finished {
                fallback_text: None,
            });
        }
        Some("turn.failed") => {
            return Err(value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("Codex 执行失败")
                .to_string());
        }
        Some("error") => {
            return Err(value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Codex 执行失败")
                .to_string());
        }
        _ => {}
    }
    Ok(events)
}

fn usage_event(usage: &Value) -> ExternalEvent {
    let read = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    ExternalEvent::Usage {
        input: read("input_tokens").max(read("prompt_tokens")),
        output: read("output_tokens").max(read("completion_tokens")),
    }
}

fn content_to_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block {
                Value::String(text) => Some(text.clone()),
                Value::Object(block) => block
                    .get("text")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .or_else(|| {
                        (block.get("type").and_then(Value::as_str) == Some("image"))
                            .then(|| "[image]".to_string())
                    }),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Human label for a host tool. Our own MCP tools reuse the library labels;
/// Claude's built-in tools get short action names.
pub fn tool_label(name: &str) -> String {
    let bare = name.strip_prefix("mcp__openliterature__").unwrap_or(name);
    let bare = if let Some(rest) = bare.strip_prefix("mcp__") {
        rest.rsplit("__").next().unwrap_or(rest)
    } else {
        bare
    };
    match bare {
        "Read" | "NotebookRead" => tr!("读取文件", "Read file").to_string(),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => tr!("修改文件", "Edit file").to_string(),
        "Bash" | "BashOutput" | "KillBash" => tr!("运行命令", "Run command").to_string(),
        "Glob" => tr!("查找文件", "Find files").to_string(),
        "Grep" => tr!("搜索内容", "Search contents").to_string(),
        "WebFetch" => tr!("读取网页", "Fetch web page").to_string(),
        "WebSearch" => tr!("搜索网页", "Search the web").to_string(),
        "Task" | "Agent" => tr!("子任务", "Subagent").to_string(),
        "TodoWrite" => tr!("任务清单", "Task list").to_string(),
        "tool_search" => tr!("查找工具", "Find tools").to_string(),
        other => crate::agent::tools::tool_label(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_claude_text_tools_and_results() {
        let events = parse_claude(&json!({
            "type": "assistant",
            "message": {"content": [
                {"type": "text", "text": "先看一下书库"},
                {"type": "tool_use", "id": "toolu_1", "name": "mcp__openliterature__library_list", "input": {"limit": 3}}
            ]}
        }))
        .unwrap();
        assert!(matches!(&events[0], ExternalEvent::Text(text) if text == "先看一下书库"));
        assert!(
            matches!(&events[1], ExternalEvent::ToolStart { id, label, .. } if id == "toolu_1" && label == "查看书库")
        );

        let result = parse_claude(&json!({
            "type": "user",
            "message": {"content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": [{"type": "text", "text": "3 条"}]}
            ]}
        }))
        .unwrap();
        assert!(
            matches!(&result[0], ExternalEvent::ToolEnd { id, output, .. } if id == "toolu_1" && output == "3 条")
        );
    }

    #[test]
    fn parses_claude_result_and_usage() {
        let events = parse_claude(&json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": "完成",
            "session_id": "s1",
            "usage": {"input_tokens": 10, "output_tokens": 4}
        }))
        .unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, ExternalEvent::Session(id) if id == "s1"))
        );
        assert!(events.iter().any(|event| matches!(
            event,
            ExternalEvent::Usage {
                input: 10,
                output: 4
            }
        )));
        assert!(events.iter().any(|event| matches!(event, ExternalEvent::Finished { fallback_text: Some(text) } if text == "完成")));
    }

    #[test]
    fn parses_codex_items() {
        let events = parse_codex(&json!({
            "type": "item.completed",
            "item": {"id": "item_1", "type": "agent_message", "text": "结论如下"}
        }))
        .unwrap();
        assert!(matches!(&events[0], ExternalEvent::Text(text) if text == "结论如下"));

        let tool = parse_codex(&json!({
            "type": "item.completed",
            "item": {"id": "item_2", "type": "mcp_tool_call", "server": "openliterature", "tool": "note_write", "arguments": {"content": "x"}, "result": {"ok": true}, "status": "completed"}
        }))
        .unwrap();
        assert!(
            matches!(&tool[0], ExternalEvent::ToolStart { name, label, .. } if name == "mcp__openliterature__note_write" && label == "写入笔记")
        );
        assert!(matches!(
            &tool[1],
            ExternalEvent::ToolEnd {
                is_error: false,
                ..
            }
        ));
    }

    #[test]
    fn reports_failures() {
        assert!(
            parse_codex(&json!({"type": "turn.failed", "error": {"message": "boom"}})).is_err()
        );
        assert!(parse_claude(&json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "result": "boom"})).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn streams_a_host_turn_from_a_process() {
        use std::sync::Mutex;
        use std::sync::atomic::AtomicBool;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-agent.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"system","subtype":"init","session_id":"s-1"}'
printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"text","text":"hi"},{"type":"tool_use","id":"t1","name":"mcp__openliterature__library_list","input":{"limit":1}}]}}'
printf '%s\n' '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"1 item"}]}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","usage":{"input_tokens":3,"output_tokens":2}}'
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plan = crate::agent::host::LaunchPlan {
            engine: crate::agent::config::AgentEngine::ClaudeCode,
            protocol: crate::agent::host::LaunchProtocol::Headless,
            program: std::path::PathBuf::from("/bin/sh"),
            args: vec![script.display().to_string()],
            stdin: "hello".to_string(),
            prompt: "hello".to_string(),
            system_prompt: String::new(),
            history: None,
            permission: crate::agent::permissions::PermissionMode::WorkspaceWrite,
            mcp: None,
            env: Vec::new(),
            cwd: dir.path().to_path_buf(),
            session_id: None,
        };
        let events = std::sync::Arc::new(Mutex::new(Vec::new()));
        let collected = events.clone();
        run(
            &plan,
            std::sync::Arc::new(AtomicBool::new(false)),
            |event| {
                collected.lock().unwrap().push(format!("{event:?}"));
            },
        )
        .unwrap();
        let events = events.lock().unwrap();
        assert!(
            events
                .iter()
                .any(|event| event.contains("Session(\"s-1\")"))
        );
        assert!(events.iter().any(|event| event.contains("Text(\"hi\")")));
        assert!(events.iter().any(|event| event.contains("ToolStart")));
        assert!(events.iter().any(|event| event.contains("ToolEnd")));
        assert!(events.iter().any(|event| event.contains("Finished")));
    }
}
