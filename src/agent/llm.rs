//! OpenAI-compatible chat completions transport with SSE streaming and tool
//! call assembly. This mirrors the standard dsh agent loop's provider seam:
//! the rest of the app only sees messages, tools and a single assistant turn.

use std::{
    io::{BufRead, BufReader},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::{ChatMessage, ToolCall, Usage};

pub const CANCELLED: &str = "agent request cancelled";

#[derive(Clone, Debug)]
pub enum StreamEvent {
    Reasoning(String),
    Content(String),
}

#[derive(Clone, Debug, Default)]
pub struct ChatResult {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    pub usage: Usage,
}

pub fn messages_json(system: &str, messages: &[ChatMessage]) -> Vec<Value> {
    let mut output = Vec::with_capacity(messages.len() + 1);
    output.push(json!({"role": "system", "content": system}));
    for message in messages {
        match message.role.as_str() {
            "assistant" => {
                let mut value = json!({"role": "assistant"});
                if message.content.is_empty() {
                    if message.tool_calls.is_empty() {
                        value["content"] = json!("");
                    } else {
                        value["content"] = Value::Null;
                    }
                } else {
                    value["content"] = json!(message.content);
                }
                if !message.tool_calls.is_empty() {
                    value["tool_calls"] = Value::Array(
                        message
                            .tool_calls
                            .iter()
                            .map(|call| {
                                json!({
                                    "id": call.id,
                                    "type": "function",
                                    "function": {
                                        "name": call.name,
                                        "arguments": call.arguments,
                                    }
                                })
                            })
                            .collect(),
                    );
                }
                output.push(value);
            }
            "tool" => output.push(json!({
                "role": "tool",
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
                "content": message.content,
            })),
            "system" => output.push(json!({
                "role": "system",
                "content": message.content,
            })),
            _ => output.push(json!({
                "role": "user",
                "content": message.content,
            })),
        }
    }
    output
}

/// Convert the shared conversation transcript into Anthropic Messages. Tool
/// results are grouped into the user turn that follows an assistant tool-use
/// block, and adjacent messages with the same role are merged because the
/// Anthropic API requires alternating turns.
pub fn anthropic_messages_json(messages: &[ChatMessage]) -> Vec<Value> {
    fn flush_tool_results(output: &mut Vec<Value>, pending: &mut Vec<Value>) {
        if pending.is_empty() {
            return;
        }
        let blocks = std::mem::take(pending);
        push_blocks(output, "user", blocks);
    }

    fn push_blocks(output: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
        if blocks.is_empty() {
            return;
        }
        if let Some(last) = output.last_mut() {
            if last.get("role").and_then(Value::as_str) == Some(role) {
                if let Some(content) = last.get_mut("content").and_then(Value::as_array_mut) {
                    content.extend(blocks);
                    return;
                }
            }
        }
        output.push(json!({"role": role, "content": blocks}));
    }

    let mut output = Vec::new();
    let mut pending_tool_results = Vec::new();
    for message in messages {
        match message.role.as_str() {
            "assistant" => {
                flush_tool_results(&mut output, &mut pending_tool_results);
                let mut blocks = Vec::new();
                if !message.content.is_empty() {
                    blocks.push(json!({"type": "text", "text": message.content}));
                }
                for call in &message.tool_calls {
                    let input = serde_json::from_str::<Value>(&call.arguments)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}));
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": input,
                    }));
                }
                push_blocks(&mut output, "assistant", blocks);
            }
            "tool" => {
                let content = if message.content.trim().is_empty() {
                    "(no output)"
                } else {
                    message.content.as_str()
                };
                pending_tool_results.push(json!({
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": content,
                }));
            }
            "user" => {
                flush_tool_results(&mut output, &mut pending_tool_results);
                if !message.content.is_empty() {
                    push_blocks(
                        &mut output,
                        "user",
                        vec![json!({"type": "text", "text": message.content})],
                    );
                }
            }
            _ => {}
        }
    }
    flush_tool_results(&mut output, &mut pending_tool_results);
    output
}

/// Translate OpenAI-style function tools into Anthropic tool declarations.
pub fn anthropic_tools_json(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function")?;
            let name = function.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let description = function
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let schema = function
                .get("parameters")
                .cloned()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
            Some(json!({
                "name": name,
                "description": description,
                "input_schema": schema,
            }))
        })
        .collect()
}

fn apply_anthropic_usage(usage: &mut Usage, value: &Value) {
    if let Some(input) = value.get("input_tokens").and_then(Value::as_u64) {
        usage.prompt_tokens = usage.prompt_tokens.max(input);
    }
    if let Some(output) = value.get("output_tokens").and_then(Value::as_u64) {
        usage.completion_tokens = usage.completion_tokens.max(output);
    }
    if let Some(total) = value.get("total_tokens").and_then(Value::as_u64) {
        usage.total_tokens = usage.total_tokens.max(total);
    }
}

#[derive(Default)]
struct AnthropicBlock {
    kind: String,
    id: String,
    name: String,
    text: String,
    initial_input: Option<Value>,
    partial_json: String,
}

/// Send one Anthropic Messages request and consume its SSE stream. The agent
/// only needs a single assistant turn, so the event vocabulary is mapped onto
/// the same [`ChatResult`] shape as the OpenAI transport.
pub fn stream_chat_anthropic(
    provider_name: &str,
    endpoint: &str,
    api_key: &str,
    model: &str,
    system: &str,
    messages: &[ChatMessage],
    tools: &[Value],
    cancel: &std::sync::atomic::AtomicBool,
    mut on_event: impl FnMut(StreamEvent),
) -> Result<ChatResult> {
    let mut body = json!({
        "model": model,
        "max_tokens": 8192,
        "temperature": 0.2,
        "stream": true,
        "messages": anthropic_messages_json(messages),
    });
    if !system.trim().is_empty() {
        body["system"] = json!(system);
    }
    let tool_specs = anthropic_tools_json(tools);
    if !tool_specs.is_empty() {
        body["tools"] = json!(tool_specs);
    }
    let mut request = http_agent()
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .header("anthropic-version", "2023-06-01");
    if !api_key.trim().is_empty() {
        // x-api-key is the official header; Bearer is what most Anthropic
        // relays and ANTHROPIC_AUTH_TOKEN setups expect. Sending both keeps
        // imported providers working across both styles.
        request = request
            .header("x-api-key", api_key.trim())
            .header("Authorization", format!("Bearer {}", api_key.trim()));
    }
    let mut response = request
        .send_json(&body)
        .with_context(|| format!("requesting {provider_name} · {model}"))?;

    let status = response.status();
    if !status.is_success() {
        let mut text = String::new();
        let _ = response.body_mut().read_to_string().map(|chunk| {
            text = chunk;
        });
        bail!(
            "{} 返回 HTTP {}：{}",
            provider_name,
            status.as_u16(),
            error_message(&text)
        );
    }

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if content_type.contains("application/json") {
        let text = response
            .body_mut()
            .read_to_string()
            .context("reading JSON response")?;
        return parse_full_anthropic_response(&text, &mut on_event);
    }

    let mut result = ChatResult::default();
    let mut blocks: Vec<AnthropicBlock> = Vec::new();
    let mut saw_event = false;
    let mut finished = false;
    let reader = response.body_mut().as_reader();
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();

    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!(CANCELLED);
        }
        line.clear();
        let read = reader
            .read_until(b'\n', &mut line)
            .context("reading Anthropic stream")?;
        if read == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() || text.starts_with(':') || text.starts_with("event:") {
            continue;
        }
        let Some(data) = text.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let value: Value = match serde_json::from_str(data) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let event_type = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event_type == "error" {
            let detail = value
                .get("error")
                .map(|error| error_message(&error.to_string()))
                .unwrap_or_else(|| error_message(&value.to_string()));
            bail!("{detail}");
        }
        saw_event = true;
        match event_type {
            "message_start" => {
                if let Some(usage) = value.pointer("/message/usage") {
                    apply_anthropic_usage(&mut result.usage, usage);
                }
            }
            "content_block_start" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(block) = value.get("content_block") else {
                    continue;
                };
                let kind = block
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let mut state = AnthropicBlock {
                    kind,
                    id: block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    name: block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    ..AnthropicBlock::default()
                };
                if state.kind == "text" || state.kind == "thinking" {
                    state.text = block
                        .get("text")
                        .or_else(|| block.get("thinking"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if !state.text.is_empty() {
                        if state.kind == "thinking" {
                            result.reasoning.push_str(&state.text);
                            on_event(StreamEvent::Reasoning(state.text.clone()));
                        } else {
                            result.content.push_str(&state.text);
                            on_event(StreamEvent::Content(state.text.clone()));
                        }
                    }
                } else if state.kind == "tool_use" {
                    state.initial_input = block.get("input").cloned();
                }
                while blocks.len() <= index {
                    blocks.push(AnthropicBlock::default());
                }
                blocks[index] = state;
            }
            "content_block_delta" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                while blocks.len() <= index {
                    blocks.push(AnthropicBlock::default());
                }
                let delta = value.get("delta").unwrap_or(&Value::Null);
                let delta_type = delta
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match delta_type {
                    "text_delta" => {
                        if let Some(piece) = delta.get("text").and_then(Value::as_str) {
                            if !piece.is_empty() {
                                result.content.push_str(piece);
                                on_event(StreamEvent::Content(piece.to_string()));
                            }
                        }
                    }
                    "thinking_delta" => {
                        if let Some(piece) = delta.get("thinking").and_then(Value::as_str) {
                            if !piece.is_empty() {
                                result.reasoning.push_str(piece);
                                on_event(StreamEvent::Reasoning(piece.to_string()));
                            }
                        }
                    }
                    "input_json_delta" => {
                        if let Some(piece) = delta.get("partial_json").and_then(Value::as_str) {
                            blocks[index].partial_json.push_str(piece);
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(block) = blocks.get_mut(index) else {
                    continue;
                };
                if block.kind != "tool_use" || block.name.is_empty() {
                    continue;
                }
                let input = if block.partial_json.trim().is_empty() {
                    block
                        .initial_input
                        .take()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}))
                } else {
                    serde_json::from_str::<Value>(&block.partial_json)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}))
                };
                result.tool_calls.push(ToolCall {
                    id: if block.id.is_empty() {
                        format!("call_{index}")
                    } else {
                        block.id.clone()
                    },
                    name: block.name.clone(),
                    arguments: input.to_string(),
                });
            }
            "message_delta" => {
                if let Some(reason) = value.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    result.finish_reason = Some(reason.to_string());
                }
                if let Some(usage) = value.get("usage") {
                    apply_anthropic_usage(&mut result.usage, usage);
                }
            }
            "message_stop" => finished = true,
            _ => {}
        }
    }

    if result.usage.total_tokens == 0 {
        result.usage.total_tokens = result.usage.prompt_tokens + result.usage.completion_tokens;
    }
    if !saw_event && result.content.is_empty() && result.tool_calls.is_empty() && !finished {
        bail!("{} 没有返回任何内容", provider_name);
    }
    Ok(result)
}

fn parse_full_anthropic_response(
    text: &str,
    on_event: &mut impl FnMut(StreamEvent),
) -> Result<ChatResult> {
    let value: Value = serde_json::from_str(text).context("parsing Anthropic message")?;
    if let Some(error) = value.get("error") {
        bail!("{}", error_message(&error.to_string()));
    }
    if value.get("type").and_then(Value::as_str) == Some("error") {
        bail!("{}", error_message(text));
    }
    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Anthropic message has no content"))?;
    let mut result = ChatResult::default();
    for (index, block) in content.iter().enumerate() {
        match block
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "text" => {
                let piece = block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !piece.is_empty() {
                    result.content.push_str(piece);
                    on_event(StreamEvent::Content(piece.to_string()));
                }
            }
            "thinking" => {
                let piece = block
                    .get("thinking")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !piece.is_empty() {
                    result.reasoning.push_str(piece);
                    on_event(StreamEvent::Reasoning(piece.to_string()));
                }
            }
            "tool_use" => {
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let input = block
                    .get("input")
                    .cloned()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({}));
                result.tool_calls.push(ToolCall {
                    id: block
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| format!("call_{index}")),
                    name: name.to_string(),
                    arguments: input.to_string(),
                });
            }
            _ => {}
        }
    }
    result.finish_reason = value
        .get("stop_reason")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    if let Some(usage) = value.get("usage") {
        apply_anthropic_usage(&mut result.usage, usage);
    }
    if result.usage.total_tokens == 0 {
        result.usage.total_tokens = result.usage.prompt_tokens + result.usage.completion_tokens;
    }
    Ok(result)
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .http_status_as_error(false)
        .proxy(crate::net::agent_proxy())
        .user_agent("OpenLiterature/0.1 (literature agent)")
        .build();
    ureq::Agent::new_with_config(config)
}

/// Send one chat-completions request. `on_event` is invoked from the same
/// worker thread for each streamed delta.
pub fn stream_chat(
    provider_name: &str,
    endpoint: &str,
    api_key: &str,
    model: &str,
    messages: &[Value],
    tools: &[Value],
    cancel: &std::sync::atomic::AtomicBool,
    mut on_event: impl FnMut(StreamEvent),
) -> Result<ChatResult> {
    let mut body = json!({
        "model": model,
        "messages": messages,
        "temperature": 0.2,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
    }
    let mut request = http_agent()
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream");
    if !api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", api_key.trim()));
    }
    let mut response = request
        .send_json(&body)
        .with_context(|| format!("requesting {provider_name} · {model}"))?;

    let status = response.status();
    if !status.is_success() {
        let mut text = String::new();
        let _ = response.body_mut().read_to_string().map(|chunk| {
            text = chunk;
        });
        let detail = error_message(&text);
        bail!(
            "{} 返回 HTTP {}：{}",
            provider_name,
            status.as_u16(),
            detail
        );
    }

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if content_type.contains("application/json") {
        let text = response
            .body_mut()
            .read_to_string()
            .context("reading JSON response")?;
        return parse_full_response(&text);
    }

    let mut result = ChatResult::default();
    let mut partials: Vec<PartialCall> = Vec::new();
    let mut saw_event = false;
    let mut finished = false;
    let reader = response.body_mut().as_reader();
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();

    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!(CANCELLED);
        }
        line.clear();
        let read = reader
            .read_until(b'\n', &mut line)
            .context("reading stream")?;
        if read == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() || text.starts_with(':') || text.starts_with("event:") {
            continue;
        }
        let Some(data) = text.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            finished = true;
            break;
        }
        if data.is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(data) {
            Ok(value) => value,
            Err(_) => continue,
        };
        if let Some(error) = value.get("error") {
            bail!("{}", error_message(&error.to_string()));
        }
        saw_event = true;

        if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
            result.usage = parse_usage(usage);
        }
        let Some(choice) = value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
        else {
            continue;
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            result.finish_reason = Some(reason.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            continue;
        };
        if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str) {
            if !reasoning.is_empty() {
                result.reasoning.push_str(reasoning);
                on_event(StreamEvent::Reasoning(reasoning.to_string()));
            }
        }
        if let Some(piece) = delta.get("content").and_then(Value::as_str) {
            if !piece.is_empty() {
                result.content.push_str(piece);
                on_event(StreamEvent::Content(piece.to_string()));
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                let index = call
                    .get("index")
                    .and_then(Value::as_u64)
                    .unwrap_or(partials.len() as u64) as usize;
                while partials.len() <= index {
                    partials.push(PartialCall::default());
                }
                let partial = &mut partials[index];
                if let Some(id) = call.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        partial.id = id.to_string();
                    }
                }
                if let Some(function) = call.get("function") {
                    if let Some(name) = function.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            partial.name = name.to_string();
                        }
                    }
                    if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                        partial.arguments.push_str(arguments);
                    }
                }
            }
        }
    }

    if !saw_event && result.content.is_empty() && !finished {
        bail!("{} 没有返回任何内容", provider_name);
    }
    result.tool_calls = partials
        .into_iter()
        .enumerate()
        .filter(|(_, call)| !call.name.is_empty())
        .map(|(index, call)| ToolCall {
            id: if call.id.is_empty() {
                format!("call_{index}")
            } else {
                call.id
            },
            name: call.name,
            arguments: call.arguments,
        })
        .collect();
    Ok(result)
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
}

/// Send one minimal non-streaming request to verify a provider/model pair from
/// the settings page. It never carries tools or conversation state and returns
/// the round-trip latency on success.
pub fn test_connection(
    provider_name: &str,
    endpoint: &str,
    api_key: &str,
    model: &str,
) -> Result<u128> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .proxy(crate::net::agent_proxy())
        .user_agent("OpenLiterature/0.1 (literature agent)")
        .build();
    let body = json!({
        "model": model,
        "messages": [{"role": "user", "content": "ping"}],
        "max_tokens": 1,
        "temperature": 0,
        "stream": false,
    });
    let mut request = ureq::Agent::new_with_config(config)
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    if !api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", api_key.trim()));
    }
    let started = Instant::now();
    let mut response = request
        .send_json(&body)
        .with_context(|| format!("requesting {provider_name} · {model}"))?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .context("reading test response")?;
    ensure_test_response(status.as_u16(), &text)?;
    Ok(started.elapsed().as_millis())
}

fn ensure_test_response(status: u16, text: &str) -> Result<()> {
    if !(200..300).contains(&status) {
        bail!("HTTP {status}：{}", error_message(text));
    }
    let value: Value = serde_json::from_str(text).context("解析 chat completion 响应失败")?;
    if let Some(error) = value.get("error") {
        bail!("{}", error_message(&error.to_string()));
    }
    if value
        .get("choices")
        .and_then(Value::as_array)
        .is_none_or(|choices| choices.is_empty())
    {
        bail!("响应中没有 choices");
    }
    Ok(())
}

/// Minimal Anthropic Messages probe used by imported Claude Code / Anthropic
/// providers. It uses the same one-token request as the OpenAI probe.
pub fn test_connection_anthropic(
    provider_name: &str,
    endpoint: &str,
    api_key: &str,
    model: &str,
) -> Result<u128> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .proxy(crate::net::agent_proxy())
        .user_agent("OpenLiterature/0.1 (literature agent)")
        .build();
    let body = json!({
        "model": model,
        "max_tokens": 1,
        "temperature": 0,
        "messages": [{"role": "user", "content": "ping"}],
    });
    let mut request = ureq::Agent::new_with_config(config)
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .header("anthropic-version", "2023-06-01");
    if !api_key.trim().is_empty() {
        request = request
            .header("x-api-key", api_key.trim())
            .header("Authorization", format!("Bearer {}", api_key.trim()));
    }
    let started = Instant::now();
    let mut response = request
        .send_json(&body)
        .with_context(|| format!("requesting {provider_name} · {model}"))?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .context("reading test response")?;
    ensure_anthropic_test_response(status.as_u16(), &text)?;
    Ok(started.elapsed().as_millis())
}

fn ensure_anthropic_test_response(status: u16, text: &str) -> Result<()> {
    if !(200..300).contains(&status) {
        bail!("HTTP {status}：{}", error_message(text));
    }
    let value: Value = serde_json::from_str(text).context("解析 Anthropic 响应失败")?;
    if let Some(error) = value.get("error") {
        bail!("{}", error_message(&error.to_string()));
    }
    if value.get("type").and_then(Value::as_str) == Some("error") {
        bail!("{}", error_message(text));
    }
    if value.get("content").and_then(Value::as_array).is_none() {
        bail!("响应中没有 content");
    }
    Ok(())
}

fn parse_full_response(text: &str) -> Result<ChatResult> {
    let value: Value = serde_json::from_str(text).context("parsing chat completion")?;
    if let Some(error) = value.get("error") {
        bail!("{}", error_message(&error.to_string()));
    }
    let message = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .ok_or_else(|| anyhow!("chat completion has no message"))?;
    let mut result = ChatResult {
        content: message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        reasoning: message
            .get("reasoning_content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        finish_reason: value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
            .and_then(|choice| choice.get("finish_reason"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        ..ChatResult::default()
    };
    if let Some(usage) = value.get("usage") {
        result.usage = parse_usage(usage);
    }
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, call) in calls.iter().enumerate() {
            let function = call.get("function").unwrap_or(&Value::Null);
            result.tool_calls.push(ToolCall {
                id: call
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_{index}")),
                name: function
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                arguments: function
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    Ok(result)
}

fn parse_usage(value: &Value) -> Usage {
    Usage {
        prompt_tokens: value
            .get("prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        completion_tokens: value
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        total_tokens: value
            .get("total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

fn error_message(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "empty error response".to_string();
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        for path in ["/error/message", "/message", "/error"] {
            if let Some(message) = value.pointer(path).and_then(Value::as_str) {
                if !message.is_empty() {
                    return message.to_string();
                }
            }
        }
    }
    let mut output: String = trimmed.chars().take(500).collect();
    if trimmed.chars().count() > 500 {
        output.push('…');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_tool_round_messages() {
        let messages = vec![
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_1".into(),
                    name: "library_list".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_1", "{\"ok\":true}"),
        ];
        let json = messages_json("system", &messages);
        assert_eq!(json.len(), 3);
        assert_eq!(json[0]["role"], "system");
        assert_eq!(json[1]["content"], Value::Null);
        assert_eq!(json[1]["tool_calls"][0]["function"]["name"], "library_list");
        assert_eq!(json[2]["tool_call_id"], "call_1");
    }

    #[test]
    fn parses_non_streaming_response() {
        let text = r#"{"choices":[{"message":{"role":"assistant","content":"hi","tool_calls":[{"id":"c1","type":"function","function":{"name":"echo","arguments":"{\"text\":\"x\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7}}"#;
        let result = parse_full_response(text).unwrap();
        assert_eq!(result.content, "hi");
        assert_eq!(result.tool_calls.len(), 1);
        assert_eq!(result.usage.total_tokens, 7);
    }

    #[test]
    fn extracts_provider_error_message() {
        assert_eq!(
            error_message(r#"{"error":{"message":"bad key"}}"#),
            "bad key"
        );
    }

    #[test]
    fn accepts_a_minimal_chat_completion_probe() {
        let text = r#"{"choices":[{"message":{"role":"assistant","content":"p"},"finish_reason":"length"}]}"#;
        assert!(ensure_test_response(200, text).is_ok());
    }

    #[test]
    fn surfaces_http_and_json_errors_from_a_probe() {
        let http = ensure_test_response(401, r#"{"error":{"message":"bad key"}}"#)
            .unwrap_err()
            .to_string();
        assert!(http.contains("401"));
        assert!(http.contains("bad key"));
        assert!(ensure_test_response(200, r#"{"error":{"message":"model missing"}}"#).is_err());
        assert!(ensure_test_response(200, "{}").is_err());
        assert!(ensure_test_response(200, "<html>").is_err());
    }
}

#[cfg(test)]
mod anthropic_tests {
    use super::*;

    #[test]
    fn serializes_anthropic_tool_rounds_and_merges_turns() {
        let messages = vec![
            ChatMessage::user("first"),
            ChatMessage::user("second"),
            ChatMessage::assistant(
                "let me check",
                vec![ToolCall {
                    id: "toolu_1".into(),
                    name: "library_list".into(),
                    arguments: "{\"limit\":1}".into(),
                }],
            ),
            ChatMessage::tool("toolu_1", "{\"ok\":true}"),
            ChatMessage::tool("toolu_2", "no output"),
        ];
        let json = anthropic_messages_json(&messages);
        assert_eq!(json.len(), 3);
        assert_eq!(json[0]["role"], "user");
        assert_eq!(json[0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(json[1]["content"][0]["type"], "text");
        assert_eq!(json[1]["content"][1]["type"], "tool_use");
        assert_eq!(json[1]["content"][1]["input"]["limit"], 1);
        assert_eq!(json[2]["role"], "user");
        assert_eq!(json[2]["content"][0]["type"], "tool_result");
        assert_eq!(json[2]["content"][1]["type"], "tool_result");
    }

    #[test]
    fn converts_openai_tools_to_anthropic_schemas() {
        let tools = vec![json!({
            "type": "function",
            "function": {
                "name": "search",
                "description": "Search things",
                "parameters": {"type": "object", "properties": {"q": {"type": "string"}}}
            }
        })];
        let converted = anthropic_tools_json(&tools);
        assert_eq!(converted.len(), 1);
        assert_eq!(converted[0]["name"], "search");
        assert_eq!(
            converted[0]["input_schema"]["properties"]["q"]["type"],
            "string"
        );
    }

    #[test]
    fn parses_anthropic_message_content_and_tool_use() {
        let text = r#"{
            "id": "msg_1",
            "type": "message",
            "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "hmm"},
                {"type": "text", "text": "hello"},
                {"type": "tool_use", "id": "toolu_1", "name": "echo", "input": {"text": "x"}}
            ],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 3, "output_tokens": 4}
        }"#;
        let mut pieces = String::new();
        let result = parse_full_anthropic_response(text, &mut |event| match event {
            StreamEvent::Content(piece) => pieces.push_str(&piece),
            StreamEvent::Reasoning(_) => {}
        })
        .unwrap();
        assert_eq!(result.content, "hello");
        assert_eq!(result.reasoning, "hmm");
        assert_eq!(pieces, "hello");
        assert_eq!(result.tool_calls.len(), 1);
        assert_eq!(result.tool_calls[0].name, "echo");
        assert_eq!(result.finish_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.total_tokens, 7);
    }

    #[test]
    fn accepts_a_minimal_anthropic_probe() {
        let text = r#"{"type":"message","content":[{"type":"text","text":"p"}]}"#;
        assert!(ensure_anthropic_test_response(200, text).is_ok());
        assert!(
            ensure_anthropic_test_response(200, r#"{"type":"error","error":{"message":"bad"}}"#)
                .is_err()
        );
        assert!(ensure_anthropic_test_response(401, r#"{"error":{"message":"bad key"}}"#).is_err());
    }
}
