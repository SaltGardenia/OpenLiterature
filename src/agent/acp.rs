//! Agent Client Protocol (ACP) client.
//!
//! Host agents that are not Claude Code or Codex are driven over ACP, the same
//! interface the reference project (`poco-ai/agentero`) uses. One turn is one
//! JSON-RPC connection: `initialize`, `session/new` (or `session/load`), then
//! `session/prompt` while `session/update` notifications stream assistant text,
//! reasoning and tool calls. Library tools travel as a stdio MCP server
//! declared in `session/new`, so nothing outside this app's workspace config is
//! touched.
//!
//! The transport is a trait so unit tests can script an agent's replies without
//! spawning processes.

use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Write},
    process::ChildStdin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    agent::{
        external::{CANCELLED, ExternalEvent},
        host::LaunchPlan,
        permissions::PermissionMode,
    },
    i18n::tr,
};

/// How long a session request may take before the turn fails.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);
const SESSION_TIMEOUT: Duration = Duration::from_secs(30);
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
const CANCEL_GRACE: Duration = Duration::from_secs(10);
/// Granularity for cancellation checks while waiting for agent output.
const POLL: Duration = Duration::from_millis(150);

#[derive(Clone, Debug)]
pub struct ProbeReport {
    pub agent: String,
    pub version: String,
    pub protocol_version: u64,
    pub load_session: bool,
    pub elapsed_ms: u64,
}

enum Recv {
    Line(String),
    Eof,
    Idle,
}

trait AcpTransport {
    fn send_line(&mut self, line: &str) -> Result<(), String>;
    fn recv_line(&mut self, timeout: Duration) -> Recv;
    fn terminate(&mut self);
    fn stderr_tail(&self) -> String {
        String::new()
    }
}

struct ChildTransport {
    child: std::process::Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    stderr: Arc<Mutex<String>>,
}

impl ChildTransport {
    fn spawn(plan: &LaunchPlan) -> Result<Self, String> {
        let mut child = crate::agent::host::spawn(plan)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| tr!("Agent 没有 stdin 通道", "Agent has no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| tr!("Agent 没有 stdout 通道", "Agent has no stdout pipe"))?;
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(pipe) = child.stderr.take() {
            let tail = stderr.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(pipe).lines() {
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
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            lines,
            stderr,
        })
    }
}

impl AcpTransport for ChildTransport {
    fn send_line(&mut self, line: &str) -> Result<(), String> {
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|error| {
                tr!(
                    format!("写入 Agent 失败：{error}"),
                    format!("Could not write to the agent: {error}")
                )
            })
    }

    fn recv_line(&mut self, timeout: Duration) -> Recv {
        match self.lines.recv_timeout(timeout) {
            Ok(line) => Recv::Line(line),
            Err(mpsc::RecvTimeoutError::Timeout) => Recv::Idle,
            Err(mpsc::RecvTimeoutError::Disconnected) => Recv::Eof,
        }
    }

    fn terminate(&mut self) {
        crate::agent::host::terminate(&mut self.child);
    }

    fn stderr_tail(&self) -> String {
        self.stderr
            .lock()
            .map(|tail| tail.trim().chars().rev().take(1_200).collect::<String>())
            .map(|tail| tail.chars().rev().collect())
            .unwrap_or_default()
    }
}

struct InitInfo {
    agent: String,
    version: String,
    protocol_version: u64,
    load_session: bool,
    /// Agent advertises `sessionCapabilities.systemPrompt`.
    system_prompt: bool,
}

struct Connection<T: AcpTransport> {
    transport: T,
    next_id: u64,
    permission: PermissionMode,
}

impl<T: AcpTransport> Connection<T> {
    fn new(transport: T, permission: PermissionMode) -> Self {
        Self {
            transport,
            next_id: 0,
            permission,
        }
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn send_request(&mut self, method: &str, params: Value) -> Result<u64, String> {
        let id = self.next_id();
        let line = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();
        self.transport.send_line(&line)?;
        Ok(id)
    }

    fn send_result(&mut self, id: &Value, result: Value) -> Result<(), String> {
        let line = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
        self.transport.send_line(&line)
    }

    fn send_error(&mut self, id: &Value, code: i64, message: String) -> Result<(), String> {
        let line = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": message},
        })
        .to_string();
        self.transport.send_line(&line)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let line = json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string();
        self.transport.send_line(&line)
    }

    /// Answer server-to-client requests. This client advertises no filesystem
    /// or terminal capability, so anything other than a permission prompt is
    /// rejected with "method not found" as ACP requires.
    fn answer_request(&mut self, id: &Value, method: &str, params: &Value) -> Result<(), String> {
        match method {
            "session/request_permission" => {
                let options = params["options"].as_array().cloned().unwrap_or_default();
                let selected = choose_permission(&options, self.permission);
                let result = match selected {
                    Some(option_id) => json!({
                        "outcome": {"outcome": "selected", "optionId": option_id},
                    }),
                    None => json!({"outcome": {"outcome": "cancelled"}}),
                };
                self.send_result(id, result)
            }
            other => self.send_error(
                id,
                -32601,
                format!("{other} is not supported by OpenLiterature"),
            ),
        }
    }

    /// Dispatch one incoming message. Returns a response object when `value` is
    /// the answer to a client request (the caller matches the id).
    fn dispatch(&mut self, value: &Value, on_update: &mut dyn FnMut(&Value)) -> Result<(), String> {
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            if let Some(id) = value.get("id") {
                let params = value.get("params").cloned().unwrap_or(Value::Null);
                self.answer_request(&id.clone(), method, &params)?;
            } else if method == "session/update"
                && let Some(params) = value.get("params")
            {
                on_update(params);
            }
            return Ok(());
        }
        Ok(())
    }

    fn wait_response(
        &mut self,
        id: u64,
        deadline: Instant,
        on_update: &mut dyn FnMut(&Value),
    ) -> Result<Value, String> {
        loop {
            match self.transport.recv_line(POLL) {
                Recv::Line(line) => {
                    let Ok(value) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if is_response_to(&value, id) {
                        return response_result(&value);
                    }
                    self.dispatch(&value, on_update)?;
                }
                Recv::Idle => {
                    if Instant::now() >= deadline {
                        return Err(tr!(
                            format!("等待 Agent 响应超时（请求 {id}）"),
                            format!("Timed out waiting for the agent (request {id})")
                        ));
                    }
                }
                Recv::Eof => return Err(self.exit_error()),
            }
        }
    }

    fn exit_error(&self) -> String {
        let tail = self.transport.stderr_tail();
        if tail.is_empty() {
            tr!(
                "Agent 在响应前退出。",
                "The agent exited before responding."
            )
            .to_string()
        } else {
            tr!(
                format!("Agent 在响应前退出：{tail}"),
                format!("The agent exited before responding: {tail}")
            )
        }
    }

    fn initialize(&mut self, budget: Duration) -> Result<InitInfo, String> {
        let id = self.send_request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                },
                "clientInfo": {
                    "name": "OpenLiterature",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )?;
        let result = self.wait_response(id, Instant::now() + budget, &mut |_| {})?;
        let capabilities = &result["agentCapabilities"];
        Ok(InitInfo {
            agent: result["agentInfo"]["name"]
                .as_str()
                .unwrap_or("agent")
                .to_string(),
            version: result["agentInfo"]["version"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            protocol_version: result["protocolVersion"].as_u64().unwrap_or(1),
            load_session: capabilities["loadSession"].as_bool().unwrap_or(false),
            system_prompt: capabilities["sessionCapabilities"]["systemPrompt"]
                .as_object()
                .is_some(),
        })
    }

    fn new_session(&mut self, plan: &LaunchPlan, init: &InitInfo) -> Result<String, String> {
        self.new_session_with(plan, init, SESSION_TIMEOUT)
    }

    fn new_session_with(
        &mut self,
        plan: &LaunchPlan,
        init: &InitInfo,
        budget: Duration,
    ) -> Result<String, String> {
        let id = self.send_request("session/new", session_params(plan, init, None))?;
        let result = self.wait_response(id, Instant::now() + budget, &mut |_| {})?;
        result["sessionId"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                tr!(
                    "Agent 没有返回 sessionId。",
                    "The agent did not return a sessionId."
                )
                .to_string()
            })
    }

    fn load_session(
        &mut self,
        plan: &LaunchPlan,
        init: &InitInfo,
        session_id: &str,
    ) -> Result<(), String> {
        let id = self.send_request("session/load", session_params(plan, init, Some(session_id)))?;
        // `session/load` replays the stored conversation as session updates;
        // they belong to history, not to the turn being rendered.
        self.wait_response(id, Instant::now() + LOAD_TIMEOUT, &mut |_| {})?;
        Ok(())
    }

    fn prompt(
        &mut self,
        session_id: &str,
        text: &str,
        cancel: &AtomicBool,
        on_update: &mut dyn FnMut(&Value),
    ) -> Result<String, String> {
        let id = self.send_request(
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": text}],
            }),
        )?;
        let mut cancel_sent = false;
        let mut cancel_deadline: Option<Instant> = None;
        loop {
            match self.transport.recv_line(POLL) {
                Recv::Line(line) => {
                    let Ok(value) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if is_response_to(&value, id) {
                        let result = response_result(&value)?;
                        return Ok(result["stopReason"]
                            .as_str()
                            .unwrap_or("end_turn")
                            .to_string());
                    }
                    self.dispatch(&value, on_update)?;
                }
                Recv::Idle => {
                    if cancel.load(Ordering::Relaxed) {
                        if !cancel_sent {
                            self.notify("session/cancel", json!({"sessionId": session_id}))?;
                            cancel_sent = true;
                            cancel_deadline = Some(Instant::now() + CANCEL_GRACE);
                        } else if cancel_deadline.is_some_and(|deadline| Instant::now() >= deadline)
                        {
                            self.transport.terminate();
                            return Err(CANCELLED.to_string());
                        }
                    }
                }
                Recv::Eof => {
                    if cancel_sent || cancel.load(Ordering::Relaxed) {
                        return Err(CANCELLED.to_string());
                    }
                    return Err(self.exit_error());
                }
            }
        }
    }
}

fn is_response_to(value: &Value, id: u64) -> bool {
    value.get("method").is_none()
        && value
            .get("id")
            .and_then(Value::as_u64)
            .is_some_and(|value| value == id)
}

fn response_result(value: &Value) -> Result<Value, String> {
    if let Some(error) = value.get("error") {
        let message = error["message"].as_str().unwrap_or("unknown error");
        let code = error["code"].as_i64().unwrap_or(-1);
        return Err(tr!(
            format!("Agent 返回错误（{code}）：{message}"),
            format!("The agent returned an error ({code}): {message}")
        ));
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

/// Pick a permission option that matches our own boundary. Anything that
/// mutates outside the library is rejected in read-only and workspace-write
/// modes; only full access auto-approves the host agent's own tools. Library
/// tools never reach this path because the MCP server enforces the same mode.
fn choose_permission(options: &[Value], permission: PermissionMode) -> Option<String> {
    let pick = |wanted: &[&str]| {
        options
            .iter()
            .find(|option| {
                option["kind"]
                    .as_str()
                    .is_some_and(|kind| wanted.contains(&kind))
            })
            .and_then(|option| option["optionId"].as_str())
            .map(str::to_owned)
    };
    match permission {
        PermissionMode::ReadOnly | PermissionMode::WorkspaceWrite => {
            pick(&["reject_once", "reject_always"])
        }
        PermissionMode::FullAccess => pick(&["allow_once", "allow_always"]),
    }
}

fn session_params(plan: &LaunchPlan, init: &InitInfo, session_id: Option<&str>) -> Value {
    let mut params = json!({
        "cwd": plan.cwd.display().to_string(),
        "mcpServers": plan
            .mcp
            .as_ref()
            .map(|mcp| vec![mcp.acp_server()])
            .unwrap_or_default(),
    });
    if init.system_prompt && !plan.system_prompt.trim().is_empty() {
        params["systemPrompt"] = json!({
            "mode": "append",
            "content": [{"type": "text", "text": plan.system_prompt.trim()}],
        });
    }
    if let Some(session_id) = session_id {
        params["sessionId"] = json!(session_id);
    }
    params
}

/// Text for the first prompt of a fresh session: replayed transcript (when the
/// agent could not resume), system instructions the agent cannot take as a
/// session parameter, then the user's request.
fn prompt_text(plan: &LaunchPlan, init: &InitInfo, resumed: bool) -> String {
    let mut text = if resumed {
        plan.prompt.clone()
    } else if let Some(history) = plan
        .history
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        tr!(
            format!(
                "以下是本对话已有的内容，供你延续上下文：\n\n{history}\n\n【当前用户请求】\n{}",
                plan.prompt
            ),
            format!(
                "Here is the visible conversation so far, for context:\n\n{history}\n\n[Current request]\n{}",
                plan.prompt
            )
        )
    } else {
        plan.prompt.clone()
    };
    if !init.system_prompt && !plan.system_prompt.trim().is_empty() {
        text = format!("{}\n\n{text}", plan.system_prompt.trim());
    }
    text
}

/// Run one ACP turn. Returns after the agent finishes the prompt or the turn is
/// cancelled; the child process is always terminated.
pub fn run(
    plan: &LaunchPlan,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(ExternalEvent),
) -> Result<(), String> {
    let transport = ChildTransport::spawn(plan)?;
    run_with(plan, transport, cancel, emit)
}

fn run_with<T: AcpTransport>(
    plan: &LaunchPlan,
    transport: T,
    cancel: Arc<AtomicBool>,
    mut emit: impl FnMut(ExternalEvent),
) -> Result<(), String> {
    let mut connection = Connection::new(transport, plan.permission);
    let result = run_turn(plan, &mut connection, cancel, &mut emit);
    connection.transport.terminate();
    result
}

fn run_turn<T: AcpTransport>(
    plan: &LaunchPlan,
    connection: &mut Connection<T>,
    cancel: Arc<AtomicBool>,
    emit: &mut impl FnMut(ExternalEvent),
) -> Result<(), String> {
    let init = connection.initialize(INITIALIZE_TIMEOUT)?;
    let mut session_id = None;
    let mut resumed = false;
    if let Some(existing) = plan.session_id.as_deref()
        && init.load_session
    {
        match connection.load_session(plan, &init, existing) {
            Ok(()) => {
                session_id = Some(existing.to_string());
                resumed = true;
            }
            Err(_) => {
                // The agent may have dropped the session (restart, cleanup, or
                // a different engine). Fall back to a fresh session and replay
                // the visible transcript below.
            }
        }
    }
    let session = match session_id {
        Some(session) => session,
        None => {
            let session = connection.new_session(plan, &init)?;
            emit(ExternalEvent::Session(session.clone()));
            session
        }
    };
    let text = prompt_text(plan, &init, resumed);
    let mut started_tools = HashSet::new();
    let session_for_updates = session.clone();
    let stop_reason = connection.prompt(&session, &text, &cancel, &mut |params| {
        // Updates from subagents or other sessions are not part of this turn.
        if params["sessionId"].as_str() == Some(session_for_updates.as_str())
            && let Some(update) = params.get("update")
        {
            emit_update(update, emit, &mut started_tools);
        }
    })?;
    if stop_reason == "cancelled" || cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.to_string());
    }
    emit(ExternalEvent::Finished {
        fallback_text: None,
    });
    Ok(())
}

/// Translate one `session/update` into the panel's coarse events.
fn emit_update(
    update: &Value,
    emit: &mut impl FnMut(ExternalEvent),
    started_tools: &mut HashSet<String>,
) {
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => {
            if let Some(text) = update["content"]["text"].as_str()
                && !text.is_empty()
            {
                emit(ExternalEvent::TextDelta(text.to_string()));
            }
        }
        Some("agent_thought_chunk") => {
            if let Some(text) = update["content"]["text"].as_str()
                && !text.is_empty()
            {
                emit(ExternalEvent::ReasoningDelta(text.to_string()));
            }
        }
        Some("tool_call") => {
            let id = update["toolCallId"].as_str().unwrap_or_default();
            if id.is_empty() || !started_tools.insert(id.to_string()) {
                return;
            }
            let title = update["title"].as_str().unwrap_or("tool");
            let name = update["name"].as_str().unwrap_or(title);
            let input = update
                .get("rawInput")
                .filter(|value| !value.is_null())
                .map(|value| value.to_string())
                .unwrap_or_default();
            emit(ExternalEvent::ToolStart {
                id: id.to_string(),
                name: name.to_string(),
                label: title.to_string(),
                input,
            });
            match update["status"].as_str() {
                Some("completed") | Some("failed") => {
                    started_tools.remove(id);
                    emit(ExternalEvent::ToolEnd {
                        id: id.to_string(),
                        output: tool_output(update),
                        is_error: update["status"] == "failed",
                    });
                }
                _ => {}
            }
        }
        Some("tool_call_update") => {
            let id = update["toolCallId"].as_str().unwrap_or_default();
            if id.is_empty() || !started_tools.contains(id) {
                return;
            }
            match update["status"].as_str() {
                Some("completed") | Some("failed") => {
                    started_tools.remove(id);
                    emit(ExternalEvent::ToolEnd {
                        id: id.to_string(),
                        output: tool_output(update),
                        is_error: update["status"] == "failed",
                    });
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Text result of a tool call: ACP content blocks first, raw output otherwise.
fn tool_output(update: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(blocks) = update["content"].as_array() {
        for block in blocks {
            if let Some(text) = block["content"]["text"].as_str() {
                parts.push(text.to_string());
            } else if let Some(text) = block["text"].as_str() {
                parts.push(text.to_string());
            } else if block["type"].as_str() == Some("diff") {
                let path = block["path"].as_str().unwrap_or("");
                parts.push(format!("{path}"));
            }
        }
    }
    if parts.is_empty()
        && let Some(raw) = update.get("rawOutput").filter(|value| !value.is_null())
    {
        parts.push(raw.to_string());
    }
    parts.join("\n")
}

/// Spawn the agent, complete the ACP handshake and create one session (with
/// the library MCP server when enabled), then terminate it. Used by the
/// one-click setup so a configured engine is proven, not just detected.
pub fn probe(plan: &LaunchPlan, timeout: Duration) -> Result<ProbeReport, String> {
    let started = Instant::now();
    let transport = ChildTransport::spawn(plan)?;
    let mut connection = Connection::new(transport, plan.permission);
    let result = (|| {
        // The caller's budget bounds the whole handshake; initialize gets the
        // full budget and session creation the remainder.
        let mut init = connection.initialize(timeout)?;
        if init.agent.is_empty() {
            init.agent = "agent".to_string();
        }
        let mut budget = timeout.saturating_sub(started.elapsed());
        if budget < Duration::from_secs(5) {
            budget = Duration::from_secs(5);
        }
        let _session = connection.new_session_with(plan, &init, budget)?;
        Ok(ProbeReport {
            agent: init.agent,
            version: init.version,
            protocol_version: init.protocol_version,
            load_session: init.load_session,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    })();
    connection.transport.terminate();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    use crate::agent::{catalog, config::AgentEngine, host::HostAgentInfo};

    #[derive(Default)]
    struct Recorder {
        sent: Vec<Value>,
    }

    struct ScriptedTransport {
        incoming: VecDeque<RecvItem>,
        recorder: Arc<Mutex<Recorder>>,
        stderr: String,
    }

    enum RecvItem {
        Line(&'static str),
        Idle(usize),
        Eof,
    }

    impl ScriptedTransport {
        fn new(items: Vec<RecvItem>) -> (Self, Arc<Mutex<Recorder>>) {
            let recorder = Arc::new(Mutex::new(Recorder::default()));
            (
                Self {
                    incoming: items.into(),
                    recorder: recorder.clone(),
                    stderr: String::new(),
                },
                recorder,
            )
        }
    }

    impl AcpTransport for ScriptedTransport {
        fn send_line(&mut self, line: &str) -> Result<(), String> {
            let value: Value = serde_json::from_str(line).map_err(|error| error.to_string())?;
            self.recorder.lock().unwrap().sent.push(value);
            Ok(())
        }

        fn recv_line(&mut self, _timeout: Duration) -> Recv {
            match self.incoming.pop_front() {
                Some(RecvItem::Line(line)) => Recv::Line(line.to_string()),
                Some(RecvItem::Idle(times)) => {
                    if times > 1 {
                        self.incoming.push_front(RecvItem::Idle(times - 1));
                    }
                    Recv::Idle
                }
                Some(RecvItem::Eof) | None => Recv::Eof,
            }
        }

        fn terminate(&mut self) {}

        fn stderr_tail(&self) -> String {
            self.stderr.clone()
        }
    }

    fn plan(engine: AgentEngine, permission: PermissionMode, session: Option<&str>) -> LaunchPlan {
        let info = HostAgentInfo {
            engine,
            path: Some("/bin/echo".into()),
            acp_path: Some("/bin/echo".into()),
            version: Some("1.0".into()),
            error: None,
        };
        crate::agent::host::plan_turn(&crate::agent::host::TurnSpec {
            info: &info,
            library_root: std::path::Path::new("/tmp/library"),
            config_dir: std::path::Path::new("/tmp/config"),
            prompt: "总结这篇论文",
            system_prompt: "你是文献助手",
            history: Some("用户：你好"),
            session_id: session,
            permission,
            include_library_tools: true,
        })
        .expect("plan")
    }

    fn acp_engine() -> AgentEngine {
        AgentEngine::Acp(catalog::template("opencode").unwrap())
    }

    fn init_line(load_session: bool, system_prompt: bool) -> &'static str {
        if system_prompt {
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true,\"sessionCapabilities\":{\"systemPrompt\":{}}},\"agentInfo\":{\"name\":\"mock\",\"version\":\"9.9\"}}}"
        } else if load_session {
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true},\"agentInfo\":{\"name\":\"mock\",\"version\":\"9.9\"}}}"
        } else {
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":false},\"agentInfo\":{\"name\":\"mock\",\"version\":\"9.9\"}}}"
        }
    }

    #[test]
    fn new_session_prompt_streams_text_reasoning_and_tools() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(false, false)),
            // session/new
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"s1\"}}"),
            // prompt
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"agent_thought_chunk\",\"content\":{\"type\":\"text\",\"text\":\"思考\"}}}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"t1\",\"title\":\"检索书库\",\"name\":\"library_search\",\"status\":\"in_progress\",\"rawInput\":{\"query\":\"扩散\"}}}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"s1\",\"toolCall\":{\"toolCallId\":\"t1\"},\"options\":[{\"optionId\":\"allow\",\"name\":\"Allow\",\"kind\":\"allow_once\"},{\"optionId\":\"reject\",\"name\":\"Reject\",\"kind\":\"reject_once\"}]}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"你好\"}}}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"t1\",\"status\":\"completed\",\"content\":[{\"type\":\"content\",\"content\":{\"type\":\"text\",\"text\":\"3 results\"}}]}}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"end_turn\"}}",
            ),
        ]);
        let plan = plan(acp_engine(), PermissionMode::FullAccess, None);
        let mut events = Vec::new();
        run_with(
            &plan,
            transport,
            Arc::new(AtomicBool::new(false)),
            |event| events.push(event),
        )
        .expect("turn");

        let sent = &recorder.lock().unwrap().sent;
        assert_eq!(sent[0]["method"], "initialize");
        assert_eq!(sent[0]["params"]["protocolVersion"], 1);
        assert_eq!(sent[1]["method"], "session/new");
        assert_eq!(sent[1]["params"]["cwd"], "/tmp/library");
        assert_eq!(sent[1]["params"]["mcpServers"][0]["name"], "openliterature");
        assert_eq!(sent[1]["params"]["mcpServers"][0]["args"][0], "--mcp-serve");
        // The agent did not advertise systemPrompt, so it is folded into the
        // first prompt together with the no-session transcript.
        assert_eq!(sent[2]["method"], "session/prompt");
        let text = sent[2]["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(text.contains("你是文献助手"));
        assert!(text.contains("用户：你好"));
        assert!(text.contains("总结这篇论文"));
        // Full access approves the host agent's own tool.
        assert_eq!(sent[3]["result"]["outcome"]["optionId"], "allow");

        assert!(matches!(&events[1], ExternalEvent::ReasoningDelta(text) if text == "思考"));
        assert!(matches!(&events[2], ExternalEvent::ToolStart { id, .. } if id == "t1"));
        assert!(matches!(&events[3], ExternalEvent::TextDelta(text) if text == "你好"));
        assert!(
            matches!(&events[4], ExternalEvent::ToolEnd { id, output, is_error } if id == "t1" && output == "3 results" && !is_error)
        );
        assert!(matches!(
            events.last(),
            Some(ExternalEvent::Finished { .. })
        ));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ExternalEvent::Session(_)))
                .count(),
            1
        );
    }

    #[test]
    fn workspace_write_rejects_host_tools() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(false, false)),
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"s1\"}}"),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"s1\",\"toolCall\":{},\"options\":[{\"optionId\":\"allow\",\"name\":\"Allow\",\"kind\":\"allow_once\"},{\"optionId\":\"reject\",\"name\":\"Reject\",\"kind\":\"reject_once\"}]}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"end_turn\"}}",
            ),
        ]);
        let plan = plan(acp_engine(), PermissionMode::WorkspaceWrite, None);
        run_with(&plan, transport, Arc::new(AtomicBool::new(false)), |_| {}).expect("turn");
        let sent = &recorder.lock().unwrap().sent;
        assert_eq!(sent[3]["result"]["outcome"]["optionId"], "reject");
    }

    #[test]
    fn session_load_suppresses_replay_and_skips_history() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(true, true)),
            // Replayed history between the load request and its response must
            // not reach the transcript.
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"old\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"旧消息\"}}}}",
            ),
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}"),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"old\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"新回答\"}}}}",
            ),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"end_turn\"}}",
            ),
        ]);
        let plan = plan(acp_engine(), PermissionMode::ReadOnly, Some("old"));
        let mut events = Vec::new();
        run_with(
            &plan,
            transport,
            Arc::new(AtomicBool::new(false)),
            |event| events.push(event),
        )
        .expect("turn");
        let sent = &recorder.lock().unwrap().sent;
        assert_eq!(sent[1]["method"], "session/load");
        assert_eq!(sent[1]["params"]["sessionId"], "old");
        // systemPrompt is supported, so it travels in the session request.
        assert_eq!(sent[1]["params"]["systemPrompt"]["mode"], "append");
        let text = sent[2]["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert_eq!(text, "总结这篇论文");
        assert!(!text.contains("用户：你好"));
        let texts: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                ExternalEvent::TextDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["新回答"]);
    }

    #[test]
    fn failed_load_falls_back_to_a_fresh_session_with_history() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(true, false)),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{\"code\":-32601,\"message\":\"no such session\"}}",
            ),
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"sessionId\":\"fresh\"}}"),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":4,\"result\":{\"stopReason\":\"end_turn\"}}",
            ),
        ]);
        let plan = plan(acp_engine(), PermissionMode::WorkspaceWrite, Some("gone"));
        let mut events = Vec::new();
        run_with(
            &plan,
            transport,
            Arc::new(AtomicBool::new(false)),
            |event| events.push(event),
        )
        .expect("turn");
        let sent = &recorder.lock().unwrap().sent;
        assert_eq!(sent[1]["method"], "session/load");
        assert_eq!(sent[2]["method"], "session/new");
        let text = sent[3]["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(text.contains("用户：你好"));
        assert!(text.contains("总结这篇论文"));
        assert!(matches!(
            events.first(),
            Some(ExternalEvent::Session(id)) if id == "fresh"
        ));
    }

    #[test]
    fn cancel_sends_session_cancel_and_reports_cancelled() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(false, false)),
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"s1\"}}"),
            RecvItem::Idle(2),
            RecvItem::Line(
                "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"cancelled\"}}",
            ),
        ]);
        let plan = plan(acp_engine(), PermissionMode::WorkspaceWrite, None);
        let error = run_with(&plan, transport, Arc::new(AtomicBool::new(true)), |_| {})
            .expect_err("cancelled");
        assert_eq!(error, CANCELLED);
        let sent = &recorder.lock().unwrap().sent;
        assert!(sent.iter().any(
            |value| value["method"] == "session/cancel" && value["params"]["sessionId"] == "s1"
        ));
    }

    #[test]
    fn probe_reports_agent_and_creates_a_session() {
        let (transport, recorder) = ScriptedTransport::new(vec![
            RecvItem::Line(init_line(true, false)),
            RecvItem::Line("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"s1\"}}"),
        ]);
        let plan = plan(acp_engine(), PermissionMode::WorkspaceWrite, None);
        let mut connection = Connection::new(transport, plan.permission);
        let init = connection
            .initialize(INITIALIZE_TIMEOUT)
            .expect("initialize");
        assert_eq!(init.agent, "mock");
        assert_eq!(init.version, "9.9");
        assert!(init.load_session);
        let session = connection.new_session(&plan, &init).expect("session");
        assert_eq!(session, "s1");
        let sent = &recorder.lock().unwrap().sent;
        assert!(
            sent[1]["params"]["mcpServers"][0]["command"]
                .as_str()
                .is_some_and(|command| !command.is_empty())
        );
        assert_eq!(
            sent[1]["params"]["mcpServers"][0]["env"][0]["name"],
            "OPENLITERATURE_CONFIG_DIR"
        );
    }

    #[test]
    fn permission_selection_respects_the_mode() {
        let options = vec![
            json!({"optionId": "a", "kind": "allow_once"}),
            json!({"optionId": "r", "kind": "reject_once"}),
        ];
        assert_eq!(
            choose_permission(&options, PermissionMode::WorkspaceWrite),
            Some("r".to_string())
        );
        assert_eq!(
            choose_permission(&options, PermissionMode::ReadOnly),
            Some("r".to_string())
        );
        assert_eq!(
            choose_permission(&options, PermissionMode::FullAccess),
            Some("a".to_string())
        );
        assert_eq!(
            choose_permission(
                &[json!({"optionId": "a", "kind": "allow_once"})],
                PermissionMode::ReadOnly
            ),
            None
        );
    }

    /// A real child process speaking ACP exercises `ChildTransport`, process
    /// spawn, stdio framing and the permission round trip. The agent is
    /// compiled with the same rustc as the test, so no external runtime is
    /// required and the same test runs on every platform.
    const MOCK_AGENT: &str = r#"
use std::io::{BufRead, Write};

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next()
    } else {
        rest.split([',', '}']).next()
    }
}

/// JSON-RPC ids may be strings or numbers; echo the id exactly as received.
fn raw_id(line: &str) -> String {
    let start = line.find("\"id\":").map(|index| index + 5).unwrap_or(0);
    let rest = &line[start..];
    if let Some(stripped) = rest.strip_prefix('"') {
        format!("\"{}\"", stripped.split('"').next().unwrap_or(""))
    } else {
        rest.split([',', '}']).next().unwrap_or("0").to_string()
    }
}

fn main() {
    let log = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("MOCK_ACP_LOG").ok())
        .unwrap_or_default();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.unwrap_or_default();
        if !log.is_empty() {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .expect("log");
            writeln!(file, "{line}").expect("log line");
        }
        let method = field(&line, "method");
        let id = raw_id(&line);
        match method {
            Some("initialize") => {
                
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"protocolVersion\":1,\"agentCapabilities\":{{\"loadSession\":true}},\"agentInfo\":{{\"name\":\"mock-acp\",\"version\":\"1.0.0\"}}}}}}").unwrap();
                stdout.flush().unwrap();
            }
            Some("session/new") => {
                
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"sessionId\":\"mock-session\"}}}}").unwrap();
                stdout.flush().unwrap();
            }
            Some("session/load") => {
                
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32601,\"message\":\"no such session\"}}}}").unwrap();
                stdout.flush().unwrap();
            }
            Some("session/prompt") => {
                
                let session = "mock-session";
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"sessionId\":\"{session}\",\"update\":{{\"sessionUpdate\":\"agent_thought_chunk\",\"content\":{{\"type\":\"text\",\"text\":\"thinking\"}}}}}}}}").unwrap();
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"sessionId\":\"{session}\",\"update\":{{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"t1\",\"title\":\"library_search\",\"status\":\"in_progress\",\"rawInput\":{{\"query\":\"x\"}}}}}}}}").unwrap();
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"id\":77,\"method\":\"session/request_permission\",\"params\":{{\"sessionId\":\"{session}\",\"toolCall\":{{\"toolCallId\":\"t1\"}},\"options\":[{{\"optionId\":\"reject\",\"name\":\"Reject\",\"kind\":\"reject_once\"}},{{\"optionId\":\"allow\",\"name\":\"Allow\",\"kind\":\"allow_once\"}}]}}}}").unwrap();
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"sessionId\":\"{session}\",\"update\":{{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{{\"type\":\"text\",\"text\":\"answer\"}}}}}}}}").unwrap();
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{\"sessionId\":\"{session}\",\"update\":{{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"t1\",\"status\":\"completed\",\"content\":[{{\"type\":\"content\",\"content\":{{\"type\":\"text\",\"text\":\"ok\"}}}}]}}}}}}").unwrap();
                writeln!(stdout, "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"stopReason\":\"end_turn\"}}}}").unwrap();
                stdout.flush().unwrap();
            }
            _ => {}
        }
    }
}
"#;

    fn compile_mock_agent(dir: &std::path::Path) -> std::path::PathBuf {
        let source = dir.join("mock_acp_agent.rs");
        std::fs::write(&source, MOCK_AGENT).expect("write mock");
        let executable = dir.join(if cfg!(windows) {
            "mock_acp_agent.exe"
        } else {
            "mock_acp_agent"
        });
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let status = std::process::Command::new(rustc)
            .arg(&source)
            .arg("-O")
            .arg("-o")
            .arg(&executable)
            .status()
            .expect("run rustc");
        assert!(status.success(), "mock agent must compile");
        executable
    }

    fn mock_plan(executable: &std::path::Path, log: &std::path::Path) -> LaunchPlan {
        let info = HostAgentInfo {
            engine: acp_engine(),
            path: Some(executable.to_path_buf()),
            acp_path: Some(executable.to_path_buf()),
            version: Some("1.0.0".into()),
            error: None,
        };
        let mut plan = crate::agent::host::plan_turn(&crate::agent::host::TurnSpec {
            info: &info,
            library_root: log.parent().expect("temp dir"),
            config_dir: log.parent().expect("temp dir"),
            prompt: "总结这篇论文",
            system_prompt: "你是文献助手",
            history: Some("用户：你好"),
            session_id: None,
            permission: PermissionMode::FullAccess,
            include_library_tools: true,
        })
        .expect("plan");
        plan.args = vec![log.display().to_string()];
        plan
    }

    #[test]
    fn child_process_turn_round_trips_the_acp_handshake() {
        let dir = tempfile::tempdir().expect("temp");
        let executable = compile_mock_agent(dir.path());
        let log = dir.path().join("requests.jsonl");
        let plan = mock_plan(&executable, &log);
        let mut events = Vec::new();
        run(&plan, Arc::new(AtomicBool::new(false)), |event| {
            events.push(event)
        })
        .expect("turn");

        let texts: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                ExternalEvent::TextDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["answer"]);
        assert!(
            events.iter().any(
                |event| matches!(event, ExternalEvent::ToolEnd { output, .. } if output == "ok")
            )
        );
        assert!(matches!(
            events.last(),
            Some(ExternalEvent::Finished { .. })
        ));

        let raw = std::fs::read_to_string(&log).expect("log");
        let requests: Vec<Value> = raw
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let methods: Vec<&str> = requests
            .iter()
            .filter_map(|value| value["method"].as_str())
            .collect();
        assert!(methods.contains(&"initialize"));
        assert!(methods.contains(&"session/new"));
        assert!(methods.contains(&"session/prompt"));
        // The permission request is answered with the allow option.
        assert!(requests.iter().any(|value| {
            value.get("method").is_none()
                && value["id"] == 77
                && value["result"]["outcome"]["optionId"] == "allow"
        }));
        let new_session = requests
            .iter()
            .find(|value| value["method"] == "session/new")
            .expect("session/new");
        assert_eq!(
            new_session["params"]["mcpServers"][0]["name"],
            "openliterature"
        );
        let prompt = requests
            .iter()
            .find(|value| value["method"] == "session/prompt")
            .expect("session/prompt");
        let text = prompt["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(text.contains("总结这篇论文"));
    }

    #[test]
    fn child_process_probe_reports_the_agent() {
        let dir = tempfile::tempdir().expect("temp");
        let executable = compile_mock_agent(dir.path());
        let log = dir.path().join("probe.jsonl");
        let plan = mock_plan(&executable, &log);
        let report = probe(&plan, Duration::from_secs(10)).expect("probe");
        assert_eq!(report.agent, "mock-acp");
        assert_eq!(report.version, "1.0.0");
        assert_eq!(report.protocol_version, 1);
        assert!(report.load_session);
    }
}
