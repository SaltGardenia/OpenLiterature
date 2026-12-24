//! Request/response bridge between the agent tools and the embedded web page
//! in the main workspace.
//!
//! Tools run on the background executor and cannot touch a `WKWebView` or a
//! WebView2 child window directly. They enqueue a request here and block on a
//! reply. The app drains requests on the UI thread, evaluates the generated
//! script in the page, and completes the request when the page posts an
//! `agentResult` message back through its existing IPC channel.

use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageCommand {
    Snapshot,
    Click {
        element: u32,
    },
    Type {
        element: u32,
        text: String,
        submit: bool,
    },
    Scroll {
        up: bool,
        amount: u32,
    },
    Evaluate {
        script: String,
    },
}

#[derive(Clone, Debug)]
pub struct PageRequest {
    pub id: u64,
    /// `None` means the external page in the active workspace tab.
    pub page: Option<String>,
    pub command: PageCommand,
}

type Pending = Mutex<HashMap<u64, Sender<Result<Value, String>>>>;

static SENDER: OnceLock<async_channel::Sender<PageRequest>> = OnceLock::new();
static PENDING: OnceLock<Pending> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

const RESPONSE_TIMEOUT: Duration = Duration::from_secs(15);

/// Create the channel consumed by the app's UI task. Called once during app
/// construction.
pub fn init() -> async_channel::Receiver<PageRequest> {
    let _ = PENDING.set(Mutex::new(HashMap::new()));
    let (sender, receiver) = async_channel::unbounded();
    let _ = SENDER.set(sender);
    receiver
}

/// Blocking request used by tools. Returns the JSON value posted by the page.
pub fn request(page: Option<String>, command: PageCommand) -> Result<Value> {
    let sender = SENDER
        .get()
        .ok_or_else(|| anyhow!("页面桥尚未初始化"))?
        .clone();
    let pending = PENDING.get().ok_or_else(|| anyhow!("页面桥尚未初始化"))?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let (reply, receiver) = mpsc::channel();
    pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id, reply);
    if let Err(error) = sender.send_blocking(PageRequest { id, page, command }) {
        pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id);
        bail!("无法投递页面请求：{error}");
    }
    match receiver.recv_timeout(RESPONSE_TIMEOUT) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => {
            pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&id);
            bail!(error)
        }
        Err(_) => {
            pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&id);
            bail!("页面在 {} 秒内没有响应", RESPONSE_TIMEOUT.as_secs())
        }
    }
}

/// Complete a request with the page's `agentResult` message.
pub fn complete(id: u64, result: Result<Value, String>) {
    let Some(pending) = PENDING.get() else {
        return;
    };
    let sender = pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    if let Some(sender) = sender {
        let _ = sender.send(result);
    }
}

/// JavaScript evaluated in the page for a request. The script always posts
/// one `agentResult` IPC message, including on failure.
pub fn command_script(id: u64, command: &PageCommand) -> String {
    let body = match command {
        PageCommand::Snapshot => SNAPSHOT_JS.to_string(),
        PageCommand::Click { element } => format!(
            r#"
    var ref = {element};
    var el = findRef(ref);
    if (!el) throw new Error("找不到元素 #" + ref);
    var info = describe(el);
    el.scrollIntoView({{ block: "center", inline: "center" }});
    el.click();
    done(true, info);
"#
        ),
        PageCommand::Type {
            element,
            text,
            submit,
        } => {
            let text = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
            format!(
                r#"
    var ref = {element};
    var text = {text};
    var submit = {submit};
    var el = findRef(ref);
    if (!el) throw new Error("找不到元素 #" + ref);
    el.scrollIntoView({{ block: "center", inline: "center" }});
    el.focus();
    if (el.isContentEditable) {{
      el.textContent = text;
    }} else {{
      var proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      var setter = Object.getOwnPropertyDescriptor(proto, "value");
      if (!setter || !setter.set) throw new Error("元素不支持文本输入");
      setter.set.call(el, text);
    }}
    el.dispatchEvent(new Event("input", {{ bubbles: true }}));
    el.dispatchEvent(new Event("change", {{ bubbles: true }}));
    if (submit) {{
      el.dispatchEvent(new KeyboardEvent("keydown", {{ key: "Enter", code: "Enter", bubbles: true }}));
      if (el.form && typeof el.form.requestSubmit === "function") {{
        el.form.requestSubmit();
      }}
    }}
    done(true, describe(el));
"#
            )
        }
        PageCommand::Scroll { up, amount } => {
            let amount = if *up {
                -(*amount as i64)
            } else {
                *amount as i64
            };
            format!(
                r#"
    window.scrollBy({{ top: {amount}, left: 0, behavior: "instant" }});
    done(true, {{ x: window.scrollX, y: window.scrollY }});
"#
            )
        }
        PageCommand::Evaluate { script } => {
            format!(
                r#"
    var value = ({script});
    if (typeof value === "function") {{
      value = value();
    }}
    if (value && typeof value.then === "function") {{
      value.then(function (resolved) {{
        done(true, resolved === undefined ? null : resolved);
      }}, fail);
    }} else {{
      done(true, value === undefined ? null : value);
    }}
"#
            )
        }
    };
    format!(
        r#"(function () {{
  var __id = {id};
  var post = function (payload) {{
    try {{
      var text = JSON.stringify(payload);
      if (window.ipc && typeof window.ipc.postMessage === "function") {{
        window.ipc.postMessage(text);
      }} else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.openliterature) {{
        window.webkit.messageHandlers.openliterature.postMessage(text);
      }}
    }} catch (e) {{}}
  }};
  var done = function (ok, value) {{
    var result;
    try {{ result = JSON.stringify(value === undefined ? null : value); }}
    catch (e) {{ result = JSON.stringify(String(value)); }}
    post({{ type: "agentResult", id: __id, ok: ok, result: result === undefined ? "null" : result }});
  }};
  var fail = function (e) {{
    post({{ type: "agentResult", id: __id, ok: false, result: String(e && (e.stack || e.message) || e) }});
  }};
  var visible = function (el) {{
    if (!el) return false;
    var rect = el.getBoundingClientRect();
    var style = window.getComputedStyle(el);
    return rect.width > 0 && rect.height > 0 && style.visibility !== "hidden" && style.display !== "none" &&
      rect.bottom > -100 && rect.top < window.innerHeight + 100;
  }};
  var interactive = function () {{
    var selector = 'a,button,input,textarea,select,[role="button"],[role="link"],[role="textbox"],[role="searchbox"],[contenteditable="true"],[onclick]';
    return Array.prototype.slice.call(document.querySelectorAll(selector)).filter(visible);
  }};
  var describe = function (el) {{
    var text = (el.innerText || el.value || el.getAttribute("aria-label") || el.getAttribute("placeholder") || el.title || "")
      .replace(/\s+/g, " ").trim().slice(0, 180);
    return {{ ref: Number(el.getAttribute("data-openlit-agent-ref") || 0), tag: el.tagName.toLowerCase(), text: text, href: el.href || "" }};
  }};
  var findRef = function (ref) {{
    var tagged = document.querySelector('[data-openlit-agent-ref="' + ref + '"]');
    if (tagged) return tagged;
    return interactive()[ref - 1] || null;
  }};
  try {{
{body}
  }} catch (e) {{ fail(e); }}
}})();"#
    )
}

const SNAPSHOT_JS: &str = r#"
    var nodes = interactive().slice(0, 120);
    var elements = nodes.map(function (el, index) {
      el.setAttribute("data-openlit-agent-ref", String(index + 1));
      var item = describe(el);
      item.ref = index + 1;
      item.role = el.getAttribute("role") || "";
      item.type = el.type || "";
      return item;
    });
    var text = document.body ? document.body.innerText : "";
    text = text.replace(/\n{3,}/g, "\n\n").trim().slice(0, 16000);
    done(true, {
      title: document.title,
      url: location.href,
      text: text,
      elements: elements,
      body_chars: document.body ? document.body.innerText.length : 0
    });
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_escape_user_text_and_carry_the_request_id() {
        let script = command_script(
            7,
            &PageCommand::Type {
                element: 3,
                text: "a \"quote\"\nline".to_string(),
                submit: true,
            },
        );
        assert!(script.contains("\"a \\\"quote\\\"\\nline\""));
        assert!(script.contains("var __id = 7;"));
        assert!(script.contains("requestSubmit"));
        assert!(script.contains("agentResult"));
    }

    #[test]
    fn snapshot_script_numbers_interactive_elements() {
        let script = command_script(1, &PageCommand::Snapshot);
        assert!(script.contains("data-openlit-agent-ref"));
        assert!(script.contains("body_chars"));
        assert!(script.contains("document.querySelectorAll(selector)"));
    }
}
