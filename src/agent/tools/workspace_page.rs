//! Agent tools for the embedded external page in the main workspace.
//!
//! Names and shapes follow the browser tools exposed by DeepSeek Harness's
//! browser-use providers: a numbered snapshot, then actions against those
//! element references. The transport is the app's own page bridge rather than
//! Playwright, because the page lives in the same `WKWebView`/WebView2 the user
//! sees.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::agent::page_bridge::{self, PageCommand};

use super::ToolOutcome;

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "workspace_page_read",
                "description": "Read the external page open in the app's main workspace (ccfddl, coolpaper, Hugging Face daily papers, paper with code, Google Scholar, Scopus, CVF Open Access or arXiv). Returns title, URL, visible text and a numbered list of interactive elements. Use it whenever the user says 'this page', '当前页面' or asks about content visible in the workspace. This reads the embedded in-app page, not a separate browser.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "page": {"type": "string", "enum": ["ccfddl", "coolpaper", "huggingface", "paperswithcode", "scholar", "scopus", "cvf"], "description": "Defaults to the external page in the active workspace tab."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "workspace_page_act",
                "description": "Operate the external page open in the app's main workspace. Element numbers come from the latest workspace_page_read snapshot. Actions: click an element, type into an input (optionally submit), scroll the page, or evaluate a JavaScript expression in the page. Read the page again after an action that changes content.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["click", "type", "scroll", "evaluate"]},
                        "page": {"type": "string", "enum": ["ccfddl", "coolpaper", "huggingface", "paperswithcode", "scholar", "scopus", "cvf", "arxiv"], "description": "Defaults to the external page in the active workspace tab."},
                        "element": {"type": "integer", "minimum": 1, "description": "Element number from workspace_page_read. Required for click and type."},
                        "text": {"type": "string", "description": "Text to enter for type."},
                        "submit": {"type": "boolean", "default": false, "description": "Submit the form after typing."},
                        "direction": {"type": "string", "enum": ["up", "down"], "default": "down"},
                        "amount": {"type": "integer", "minimum": 1, "maximum": 5000, "default": 600, "description": "Pixels to scroll."},
                        "script": {"type": "string", "description": "JavaScript expression for evaluate, e.g. document.title or (() => { const links = [...document.querySelectorAll('a')]; return links.slice(0, 5).map(a => a.href); })(). The expression may return a promise. Do not use it for navigation unless the user asked."}
                    },
                    "required": ["action"]
                }
            }
        }),
    ]
}

pub fn execute(name: &str, args: &Value) -> Option<Result<ToolOutcome>> {
    match name {
        "workspace_page_read" => Some(read_page(args)),
        "workspace_page_act" => Some(act_on_page(args)),
        _ => None,
    }
}

fn page_arg(args: &Value) -> Option<String> {
    args.get("page")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|page| !page.is_empty())
        .map(ToOwned::to_owned)
}

fn read_page(args: &Value) -> Result<ToolOutcome> {
    let page = page_arg(args);
    let value = page_bridge::request(page, PageCommand::Snapshot)?;
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("页面")
        .to_string();
    let count = value
        .get("elements")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    Ok(ToolOutcome::ok(
        value,
        format!("读取「{title}」，{} 个可交互元素", count),
    ))
}

fn act_on_page(args: &Value) -> Result<ToolOutcome> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 action"))?;
    let page = page_arg(args);
    let (command, summary) = match action {
        "click" => {
            let element = element_arg(args)?;
            (
                PageCommand::Click { element },
                format!("点击页面元素 #{element}"),
            )
        }
        "type" => {
            let element = element_arg(args)?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("type 需要 text"))?
                .to_string();
            let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);
            (
                PageCommand::Type {
                    element,
                    text,
                    submit,
                },
                format!("在元素 #{element} 输入文本"),
            )
        }
        "scroll" => {
            let up = args.get("direction").and_then(Value::as_str) == Some("up");
            let amount = args
                .get("amount")
                .and_then(Value::as_u64)
                .unwrap_or(600)
                .clamp(1, 5000) as u32;
            (
                PageCommand::Scroll { up, amount },
                format!("向{}滚动 {amount} 像素", if up { "上" } else { "下" }),
            )
        }
        "evaluate" => {
            let script = args
                .get("script")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|script| !script.is_empty())
                .ok_or_else(|| anyhow!("evaluate 需要 script"))?;
            let script = normalize_script(script);
            if script.is_empty() {
                bail!("evaluate 需要 script");
            }
            (
                PageCommand::Evaluate { script },
                "在页面执行脚本".to_string(),
            )
        }
        other => bail!("未知页面操作：{other}"),
    };
    let value = page_bridge::request(page, command)?;
    Ok(ToolOutcome::ok(value, summary))
}

fn element_arg(args: &Value) -> Result<u32> {
    let element = args
        .get("element")
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("需要 element（来自 workspace_page_read）"))?;
    if element == 0 {
        bail!("element 从 1 开始");
    }
    Ok(element as u32)
}

/// The page bridge splices the script into an expression position, so drop the
/// statement punctuation models habitually add. A leading `return` is unwrapped
/// for the same reason: function-body style scripts still evaluate.
fn normalize_script(script: &str) -> String {
    let script = script.trim();
    let script = script
        .strip_prefix("return ")
        .map(str::trim_start)
        .unwrap_or(script);
    script.trim_end_matches(';').trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_expression_scripts() {
        assert_eq!(normalize_script("document.title"), "document.title");
        assert_eq!(normalize_script(" document.title; "), "document.title");
        assert_eq!(
            normalize_script("return [...document.querySelectorAll('a')].length;"),
            "[...document.querySelectorAll('a')].length"
        );
        assert_eq!(
            normalize_script("(() => { return document.title; })();"),
            "(() => { return document.title; })()"
        );
    }
}
