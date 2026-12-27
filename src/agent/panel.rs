//! dsh-style agent sidebar: transcript, tool cards, composer, model menu and
//! provider management embedded in the Settings page.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui::{
    Anchor, AnyElement, Bounds, ClipboardItem, Context, Div, ElementId, EventEmitter, Focusable,
    IntoElement, KeyDownEvent, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString,
    Stateful, Subscription, Task, Window, anchored, div, point, prelude::*, px, rems, rgb, rgba,
};
use gpui_component::{
    highlighter::HighlightTheme,
    input::{InlineToken, InputEvent, Textarea, TextareaState},
    text::{TextView, TextViewStyle},
};
use serde::{Deserialize, Serialize};

use crate::{
    agent::{
        ChatMessage, TodoItem, TodoStatus, Usage, automation, config, external, host, llm, mcp,
        permissions, platform_import, skills, tools,
    },
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

const DEFAULT_CONTEXT_LIMIT: u64 = 500_000;
const COMPACT_KEEP_TAIL: usize = 8;
const COMPACT_KEEP_USERS: usize = 2;
const COMPACT_MIN_MESSAGES: usize = 10;

#[derive(Clone, Debug)]
pub enum AgentEvent {
    LibraryChanged,
    OpenSettings,
    OpenModels,
    OpenSkills,
    OpenMcp,
    /// Open the Agent configuration page where the runtime is picked.
    OpenAgentConfig,
    CloseSidebar,
    /// A scheduled or manual automation turn reached a terminal state. The app
    /// writes the outcome back to the automation store.
    AutomationFinished {
        automation_id: String,
        run_id: String,
        trigger: automation::Trigger,
        outcome: automation::RunOutcome,
        error: Option<String>,
    },
}

impl EventEmitter<AgentEvent> for AgentPanel {}

impl Drop for AgentPanel {
    fn drop(&mut self) {
        // Best effort: an external host process polls this flag and kills its
        // process group, so closing the workspace does not leave it running.
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolStatus {
    Running,
    Ok,
    Error,
}

#[derive(Clone, Debug)]
enum Entry {
    User {
        id: u64,
        text: String,
        created_at: Option<u64>,
    },
    Assistant {
        id: u64,
        reasoning: String,
        text: String,
        streaming: bool,
        created_at: Option<u64>,
        completed_at: Option<u64>,
        tool_calls: usize,
    },
    Tool {
        id: u64,
        name: String,
        arguments: String,
        status: ToolStatus,
        result: String,
        summary: String,
        duration_ms: u128,
    },
    Todos {
        id: u64,
        items: Vec<TodoItem>,
    },
    Notice {
        id: u64,
        text: String,
        is_error: bool,
    },
}

impl Entry {
    fn id(&self) -> u64 {
        match self {
            Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::Tool { id, .. }
            | Self::Todos { id, .. }
            | Self::Notice { id, .. } => *id,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct TurnRange {
    start: usize,
    end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionReference {
    pub text: String,
    pub title: String,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceTarget {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// A text selection from the open PDF. Path references insert a library
    /// token; a selection inserts the quoted sentence itself so the model can
    /// read it without another tool round.
    pub selection: Option<SelectionReference>,
}

impl ReferenceTarget {
    fn token(&self) -> Option<InlineToken> {
        if let Some(selection) = &self.selection {
            let text = normalize_reference_text(&selection.text);
            if text.is_empty() {
                return None;
            }
            return Some(
                InlineToken::new(
                    "selection",
                    format!(
                        "「{text}」（《{}》第 {} 页）",
                        selection.title, selection.page
                    ),
                )
                .with_label(self.name.clone()),
            );
        }
        let url = format!(
            "ol://{}",
            self.path.display().to_string().replace('\\', "/")
        );
        Some(InlineToken::new("reference", url).with_label(self.name.clone()))
    }
}

fn normalize_reference_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct ProviderForm {
    editing: Option<usize>,
    name: gpui::Entity<TextInput>,
    base_url: gpui::Entity<TextInput>,
    api_format: config::ApiFormat,
    api_key: gpui::Entity<TextInput>,
    models: Vec<String>,
    /// Draft model switches, saved alongside the model list.
    disabled_models: Vec<String>,
    model_input: gpui::Entity<TextInput>,
    error: Option<String>,
}

struct ContextLimitForm {
    provider_id: String,
    model: String,
    input: gpui::Entity<TextInput>,
    error: Option<String>,
}

/// Transient connectivity feedback. ZCode keeps the outcome out of the model
/// row and shows a dismissible, auto-expiring toast instead; we mirror that so
/// stale successes or failures never linger in the settings page.
#[derive(Clone, Debug)]
enum ModelFeedbackKind {
    Pending,
    Success,
    Failed(String),
}

#[derive(Clone, Debug)]
struct ModelFeedback {
    id: u64,
    provider_id: String,
    provider: String,
    model: String,
    kind: ModelFeedbackKind,
}

#[derive(Clone, Debug)]
struct CompactionPlan {
    keep_head: Vec<ChatMessage>,
    keep_tail: Vec<ChatMessage>,
    summarize: Vec<ChatMessage>,
    old_tokens: u64,
}

struct CompactionSpec {
    provider_name: String,
    endpoint: String,
    api_key: String,
    api_format: config::ApiFormat,
    model: String,
    prompt: String,
    wire_messages: Vec<serde_json::Value>,
    plan: CompactionPlan,
}

struct RequestSpec {
    provider_name: String,
    endpoint: String,
    api_key: String,
    api_format: config::ApiFormat,
    model: String,
    system: String,
    history: Vec<ChatMessage>,
    messages: Vec<serde_json::Value>,
    tools: Vec<serde_json::Value>,
    max_steps: u32,
}

const HISTORY_LIMIT: usize = 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredConversation {
    id: String,
    title: String,
    updated_at: u64,
    messages: Vec<ChatMessage>,
    /// Host CLI session used by external engines, so reopening a conversation
    /// can resume it in the same agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    engine: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct ConversationStore {
    #[serde(default)]
    conversations: Vec<StoredConversation>,
}

/// One dispatch handed to the Agent panel. The panel is the only execution
/// runtime available to scheduled work, so automations are serialized through
/// this queue instead of starting a second hidden transcript.
#[derive(Clone, Debug)]
pub struct AutomationRunRequest {
    pub automation_id: String,
    pub run_id: String,
    pub title: String,
    pub prompt: String,
    pub target_conversation_id: Option<String>,
    pub model_selection: Option<automation::ModelSelection>,
    pub mode: Option<permissions::PermissionMode>,
    pub trigger: automation::Trigger,
}

#[derive(Clone, Debug)]
struct PendingAutomationRun {
    request: AutomationRunRequest,
    session_id: String,
}

#[derive(Clone, Debug)]
struct ActiveAutomationRun {
    automation_id: String,
    run_id: String,
    trigger: automation::Trigger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlashKind {
    Skill,
    Mcp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPage {
    Models,
    Skills,
    Mcp,
}

#[derive(Clone)]
struct SlashItem {
    kind: SlashKind,
    name: String,
    detail: String,
    available: bool,
}

struct SlashMenu {
    /// Byte range of the typed `/query` that the chosen token replaces.
    range: std::ops::Range<usize>,
    query: String,
    selected: usize,
    items: Vec<SlashItem>,
}

#[derive(Default)]
struct SlashSelections {
    skills: Vec<String>,
    mcps: Vec<String>,
}

impl SlashSelections {
    fn is_empty(&self) -> bool {
        self.skills.is_empty() && self.mcps.is_empty()
    }
}

pub struct AgentPanel {
    root: PathBuf,
    width: f32,
    selected: Option<i64>,
    selected_title: Option<String>,
    /// Name and URL of the external page in the active workspace tab, if any.
    active_page: Option<String>,
    library_items: usize,
    tags: Vec<String>,
    config: config::AgentConfig,
    messages: Vec<ChatMessage>,
    conversation_id: Option<String>,
    history: Vec<StoredConversation>,
    history_menu: bool,
    input: gpui::Entity<TextareaState>,
    scroll: ScrollHandle,
    entries: Vec<Entry>,
    running: bool,
    stop: Arc<AtomicBool>,
    generation: u64,
    status: String,
    error: Option<String>,
    todos: Vec<TodoItem>,
    todo_entry: Option<usize>,
    usage: Usage,
    context_tokens: u64,
    compaction_cooldown: u64,
    steps: u32,
    model_menu: bool,
    /// Window-space bounds of the composer's model pill. The menu attaches to
    /// this instead of floating at a fixed corner of the sidebar.
    model_button_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Current session's tool permission mode. Defaults to workspace-write and
    /// is deliberately not persisted as a new-session default.
    permission: permissions::PermissionMode,
    /// On-demand tool groups loaded in this conversation, in load order. Core
    /// tools are always available; these groups add their full schemas to the
    /// next request and never get reordered.
    loaded_tool_groups: Vec<String>,
    permission_menu: bool,
    permission_button_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Cached detection result for the selected host engine. `None` until the
    /// background probe finishes.
    host_info: Option<host::HostAgentInfo>,
    host_probe_running: bool,
    /// Session id reported by the host CLI; the next turn resumes it.
    host_session_id: Option<String>,
    /// Assistant text accumulated for the current external turn. The host CLI
    /// streams complete assistant messages rather than token deltas.
    external_text: String,
    external_reasoning: String,
    /// Tool entry index and start time keyed by the host's tool call id.
    external_tools: HashMap<String, (usize, Instant)>,
    /// Full access needs an explicit risk acknowledgement before it applies.
    permission_confirm: bool,
    permission_acknowledged: bool,
    /// Files and folders selected in the library tree, offered as inline
    /// references in the composer.
    references: Vec<ReferenceTarget>,
    /// Window-space bounds of the composer text area, used to anchor the `/`
    /// completion menu directly above the cursor's input field.
    composer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    slash_menu: Option<SlashMenu>,
    slash_catalog: Vec<SlashItem>,
    pending_slash_accept: bool,
    slash_interceptor: Option<Subscription>,
    /// Skill bodies and MCP tool hints for the current turn. Injected into the
    /// leading system prompt without entering the persisted conversation.
    ephemeral_system: Option<String>,
    skill_scan: skills::PathScan,
    skill_catalog: Vec<skills::Skill>,
    mcp_scan: mcp::PathScan,
    mcp_infos: Vec<mcp::ServerInfo>,
    mcp_busy: bool,
    skill_path_input: gpui::Entity<TextInput>,
    mcp_path_input: gpui::Entity<TextInput>,
    expanded_reasoning: HashSet<u64>,
    expanded_tools: HashSet<u64>,
    /// Failed tool cards open automatically so their error is visible; this
    /// records an explicit user collapse so the click still works both ways.
    collapsed_tools: HashSet<u64>,
    /// Completed turns keep their intermediate reasoning and tool cards folded
    /// unless the user explicitly opens them. The running turn is always open.
    expanded_turns: HashSet<u64>,
    /// User entry currently being edited. Sending the composer truncates that
    /// message and everything after it, then starts a fresh turn.
    editing_entry: Option<u64>,
    /// Index of the edited user message in `messages`, computed at edit time
    /// before any compaction can change the message list.
    editing_message_index: Option<usize>,
    /// Live clock for the current turn's "worked for" header.
    turn_started: Option<Instant>,
    turn_started_at: Option<u64>,
    provider_form: Option<ProviderForm>,
    context_limit_form: Option<ContextLimitForm>,
    /// Provider/model pairs with a connectivity probe currently in flight.
    model_test_running: HashSet<(String, String)>,
    /// Kept alive while probes run; a dropped Task would cancel the request.
    model_test_tasks: HashMap<(String, String), Task<()>>,
    /// Transient toast shown after a probe. Replaced by the next probe and
    /// cleared automatically after the same delay ZCode uses.
    model_feedback: Option<ModelFeedback>,
    /// Kept alive for the feedback expiry; a dropped Task would cancel it.
    model_feedback_task: Option<Task<()>>,
    settings_error: Option<String>,
    settings_notice: Option<String>,
    settings_page: Option<SettingsPage>,
    platform_import_open: bool,
    platform_scans: Vec<platform_import::PlatformScan>,
    next_entry_id: u64,
    last_scroll: Instant,
    pending_submit: bool,
    pending_scheduled: Option<String>,
    /// Scheduled work queued by the app; rendered into the transcript only
    /// when the panel is idle.
    pending_automation: Option<PendingAutomationRun>,
    /// Identity of the automation turn currently running in this transcript.
    automation_run: Option<ActiveAutomationRun>,
    /// Per-run model override. It never mutates the user's active route.
    run_route_override: Option<(String, String)>,
    /// The user's permission choice before a scheduled run borrowed the panel.
    permission_before_automation: Option<permissions::PermissionMode>,
    /// First persisted title for a new automation conversation.
    pending_conversation_title: Option<String>,
}

impl AgentPanel {
    pub fn new(
        root: PathBuf,
        selected: Option<(i64, String)>,
        library_items: usize,
        tags: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = config::load_agent();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder(tr!(
                    "让 agent 检索、下载、补齐元数据或写笔记…",
                    "Ask the agent to search, download, enrich metadata or write notes…"
                ))
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => this.sync_slash_menu(cx),
            InputEvent::PressEnter {
                secondary: false,
                shift: false,
            } => {
                // The key handler accepts a highlighted slash item first. This
                // fallback covers IMEs or key paths that bypass it.
                if this.slash_menu.is_some() {
                    this.pending_slash_accept = true;
                } else {
                    this.pending_submit = true;
                }
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let (selected, selected_title) = match selected {
            Some((id, title)) => (Some(id), Some(title)),
            None => (None, None),
        };
        let host_engine = config.engine.is_host();
        let cached_host_info = host_engine.then(|| host::cached(config.engine)).flatten();
        let status = if host_engine {
            tr!(
                format!("{} 已选择", config.engine.label()),
                format!("{} selected", config.engine.label())
            )
            .to_string()
        } else if config.active_route().is_some() {
            tr!("就绪", "Ready").to_string()
        } else {
            tr!("尚未配置模型", "No model configured").to_string()
        };
        let skill_scan = skills::scan_paths(&config.skill_paths);
        let skill_catalog = skills::discover_all(&root);
        let mcp_scan = mcp::scan_paths(&config.mcp_paths);
        let mcp_infos = mcp::server_infos(&config);
        let skill_path_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "粘贴 SKILL.md、技能文件夹或技能目录的路径",
                    "Paste a SKILL.md, skill folder or catalogue path"
                ),
                cx,
            )
        });
        let mcp_path_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "粘贴 MCP JSON 配置文件或包含配置的文件夹",
                    "Paste an MCP JSON config or a folder containing one"
                ),
                cx,
            )
        });
        let mut panel = Self {
            root,
            width: 400.0,
            selected,
            selected_title,
            active_page: None,
            library_items,
            tags,
            config,
            messages: Vec::new(),
            conversation_id: None,
            history: load_conversations(),
            history_menu: false,
            input,
            scroll: ScrollHandle::new(),
            entries: Vec::new(),
            running: false,
            stop: Arc::new(AtomicBool::new(false)),
            generation: 0,
            status,
            error: None,
            todos: Vec::new(),
            todo_entry: None,
            usage: Usage::default(),
            context_tokens: 0,
            compaction_cooldown: 0,
            steps: 0,
            model_menu: false,
            model_button_bounds: Rc::new(Cell::new(None)),
            permission: permissions::PermissionMode::default(),
            loaded_tool_groups: Vec::new(),
            permission_menu: false,
            permission_button_bounds: Rc::new(Cell::new(None)),
            permission_confirm: false,
            permission_acknowledged: false,
            host_info: cached_host_info,
            host_probe_running: false,
            host_session_id: None,
            external_text: String::new(),
            external_reasoning: String::new(),
            external_tools: HashMap::new(),
            references: Vec::new(),
            composer_bounds: Rc::new(Cell::new(None)),
            slash_menu: None,
            slash_catalog: Vec::new(),
            pending_slash_accept: false,
            slash_interceptor: None,
            ephemeral_system: None,
            skill_scan,
            skill_catalog,
            mcp_scan,
            mcp_infos,
            mcp_busy: false,
            skill_path_input,
            mcp_path_input,
            expanded_reasoning: HashSet::new(),
            expanded_tools: HashSet::new(),
            collapsed_tools: HashSet::new(),
            expanded_turns: HashSet::new(),
            editing_entry: None,
            editing_message_index: None,
            turn_started: None,
            turn_started_at: None,
            provider_form: None,
            context_limit_form: None,
            model_test_running: HashSet::new(),
            model_test_tasks: HashMap::new(),
            model_feedback: None,
            model_feedback_task: None,
            settings_error: None,
            settings_notice: None,
            settings_page: None,
            platform_import_open: false,
            platform_scans: Vec::new(),
            next_entry_id: 1,
            last_scroll: Instant::now(),
            pending_submit: false,
            pending_scheduled: None,
            pending_automation: None,
            automation_run: None,
            run_route_override: None,
            permission_before_automation: None,
            pending_conversation_title: None,
        };
        panel.slash_interceptor = Some(panel.install_slash_interceptor(cx));
        if host_engine {
            panel.probe_host(cx);
        }
        panel
    }

    /// Update the composer placeholder after the interface language changes.
    pub fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = tr!(
            "让 agent 检索、下载、补齐元数据或写笔记…",
            "Ask the agent to search, download, enrich metadata or write notes…"
        );
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
        cx.notify();
    }

    /// Refresh the detected host CLI after the Agent configuration page saves.
    pub fn reload_agent_config(&mut self, cx: &mut Context<Self>) {
        let previous = self.config.engine;
        self.config = config::load_agent();
        self.model_menu = false;
        if self.config.engine != previous {
            // The running turn belongs to the previous runtime; let it cancel
            // instead of mixing its events with the newly selected engine.
            self.stop(cx);
            self.host_session_id = None;
            self.host_info = host::cached(self.config.engine);
            self.status = if self.config.engine.is_host() {
                tr!(
                    format!("{} 已选择", self.config.engine.label()),
                    format!("{} selected", self.config.engine.label())
                )
                .to_string()
            } else if self.config.active_route().is_some() {
                tr!("就绪", "Ready").to_string()
            } else {
                tr!("尚未配置模型", "No model configured").to_string()
            };
        }
        if self.config.engine.is_host() {
            self.probe_host(cx);
        }
        cx.notify();
    }

    fn probe_host(&mut self, cx: &mut Context<Self>) {
        if !self.config.engine.is_host() || self.host_probe_running {
            return;
        }
        let engine = self.config.engine;
        self.host_probe_running = true;
        cx.spawn(async move |this, cx| {
            let info = cx
                .background_executor()
                .spawn(async move { host::detect(engine, false) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.host_probe_running = false;
                let available = info.available();
                let message = info
                    .version
                    .as_deref()
                    .map(|version| format!("{} v{version}", info.label()))
                    .unwrap_or_else(|| info.label().to_string());
                this.host_info = Some(info);
                if !this.running {
                    this.status = if available {
                        tr!(format!("{message} 就绪"), format!("{message} ready"))
                    } else {
                        tr!("主机 Agent 不可用", "Host agent unavailable").to_string()
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Key bindings such as `down` run before `capture_key_down`, so a focused
    /// text area would move its cursor instead of the slash menu. Interceptors
    /// run before action dispatch and let the menu own navigation while it is
    /// open.
    fn install_slash_interceptor(&self, cx: &mut Context<Self>) -> Subscription {
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let Some(view) = view.upgrade() else {
                return;
            };
            let open = view.read(cx).slash_menu.is_some();
            if !open || event.keystroke.modifiers.shift {
                return;
            }
            match event.keystroke.key.as_str() {
                "up" => {
                    cx.stop_propagation();
                    view.update(cx, |panel, cx| panel.move_slash_selection(-1, cx));
                }
                "down" => {
                    cx.stop_propagation();
                    view.update(cx, |panel, cx| panel.move_slash_selection(1, cx));
                }
                "enter" | "tab" => {
                    let has_items = view
                        .read(cx)
                        .slash_menu
                        .as_ref()
                        .is_some_and(|menu| !menu.items.is_empty());
                    if has_items {
                        cx.stop_propagation();
                        view.update(cx, |panel, cx| {
                            panel.accept_slash_selection(window, cx);
                        });
                    } else {
                        view.update(cx, |panel, cx| panel.slash_menu = None);
                    }
                }
                "escape" => {
                    cx.stop_propagation();
                    view.update(cx, |panel, cx| {
                        panel.slash_menu = None;
                        cx.notify();
                    });
                }
                _ => {}
            }
        })
    }

    /// Queue a prompt produced by the scheduler. It is submitted on the next
    /// render that finds the panel idle.
    pub fn queue_scheduled(&mut self, prompt: String, cx: &mut Context<Self>) {
        if self.pending_scheduled.is_none() {
            self.pending_scheduled = Some(prompt);
            cx.notify();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.running
            || self.pending_submit
            || self.automation_run.is_some()
            || self.pending_automation.is_some()
            || self.pending_scheduled.is_some()
    }

    pub fn active_automation(&self) -> Option<(String, String, automation::Trigger)> {
        self.automation_run
            .as_ref()
            .map(|run| (run.automation_id.clone(), run.run_id.clone(), run.trigger))
    }

    /// Queue one automation dispatch. Returns the conversation id the run will
    /// use, or `None` when the panel is busy. A conversation-bound automation
    /// reuses its conversation; a form-created automation opens a fresh one.
    pub fn queue_automation(
        &mut self,
        request: AutomationRunRequest,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.is_busy() {
            return None;
        }
        let target_usable = request.target_conversation_id.as_deref().is_some_and(|id| {
            self.conversation_id.as_deref() == Some(id)
                || self
                    .history
                    .iter()
                    .any(|conversation| conversation.id == id)
        });
        let session_id = if target_usable {
            request.target_conversation_id.clone().unwrap_or_default()
        } else {
            format!("automation-{}", uuid::Uuid::new_v4())
        };
        self.pending_automation = Some(PendingAutomationRun {
            request,
            session_id: session_id.clone(),
        });
        cx.notify();
        Some(session_id)
    }

    fn begin_pending_automation(
        &mut self,
        pending: PendingAutomationRun,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = pending.request;
        let target = request
            .target_conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        if let Some(target) = target {
            if self.conversation_id.as_deref() != Some(target) {
                self.persist_conversation();
                if let Some(record) = self
                    .history
                    .iter()
                    .find(|conversation| conversation.id == target)
                    .cloned()
                {
                    self.apply_conversation_record(record);
                } else {
                    self.reset_conversation(cx);
                    self.conversation_id = Some(pending.session_id.clone());
                    self.pending_conversation_title = Some(request.title.clone());
                }
            }
        } else {
            self.reset_conversation(cx);
            self.conversation_id = Some(pending.session_id.clone());
            self.pending_conversation_title = Some(request.title.clone());
        }
        if self.permission_before_automation.is_none() {
            self.permission_before_automation = Some(self.permission);
        }
        self.permission = request.mode.unwrap_or_default();
        self.run_route_override = request
            .model_selection
            .as_ref()
            .filter(|selection| selection.is_valid())
            .map(|selection| (selection.provider_id.clone(), selection.model_id.clone()));
        self.automation_run = Some(ActiveAutomationRun {
            automation_id: request.automation_id,
            run_id: request.run_id,
            trigger: request.trigger,
        });
        self.input
            .update(cx, |input, cx| input.set_value(request.prompt, window, cx));
        self.pending_submit = true;
        self.status = tr!("正在启动定时任务…", "Starting scheduled task…").to_string();
        cx.notify();
    }

    fn effective_route(&self) -> Option<(&config::ProviderConfig, String)> {
        if let Some((provider_id, model_id)) = &self.run_route_override
            && let Some(provider) = self.config.provider(provider_id)
            && provider.enabled
            && provider.models.iter().any(|model| model == model_id)
            && provider.model_enabled(model_id)
        {
            return Some((provider, model_id.clone()));
        }
        self.config.active_route()
    }

    fn effective_context_limit(&self) -> u64 {
        self.effective_route()
            .and_then(|(provider, model)| provider.context_limit_for(&model))
            .unwrap_or(DEFAULT_CONTEXT_LIMIT)
    }

    fn tool_session(&self) -> tools::ToolSession {
        let model_selection =
            self.effective_route()
                .map(|(provider, model)| automation::ModelSelection {
                    provider_id: provider.id.clone(),
                    model_id: model,
                });
        tools::ToolSession {
            conversation_id: self.conversation_id.clone(),
            automation_id: self
                .automation_run
                .as_ref()
                .map(|run| run.automation_id.clone()),
            model_selection,
            permission: self.permission,
        }
    }

    fn finish_automation_run(
        &mut self,
        outcome: automation::RunOutcome,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.automation_run.take() else {
            return;
        };
        self.run_route_override = None;
        if let Some(permission) = self.permission_before_automation.take() {
            self.permission = permission;
        }
        cx.emit(AgentEvent::AutomationFinished {
            automation_id: run.automation_id,
            run_id: run.run_id,
            trigger: run.trigger,
            outcome,
            error,
        });
    }

    /// Offer the current library-tree selection as inline references above the
    /// composer. The selected paths stay hidden behind their display names.
    pub fn set_references(&mut self, references: Vec<ReferenceTarget>, cx: &mut Context<Self>) {
        if self.references == references {
            return;
        }
        self.references = references;
        cx.notify();
    }

    fn insert_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.references.is_empty() {
            return;
        }
        let references = self.references.clone();
        self.input.update(cx, |input, cx| {
            for reference in &references {
                if let Some(token) = reference.token() {
                    let _ = input.replace_with_token(token, window, cx);
                    input.insert(" ", window, cx);
                }
            }
        });
        self.references.clear();
        let focus = self.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn refresh_slash_catalog(&mut self) {
        let mut items = Vec::with_capacity(self.skill_catalog.len() + self.mcp_infos.len());
        for skill in &self.skill_catalog {
            items.push(SlashItem {
                kind: SlashKind::Skill,
                name: skill.name.clone(),
                detail: truncate(&skill.description, 120),
                available: true,
            });
        }
        for server in self.mcp_infos.iter().filter(|server| server.enabled) {
            let detail = if server.running {
                format!("{} {}", server.tools.len(), tr!("个工具", "tools"))
            } else if let Some(error) = &server.error {
                format!("{}：{}", tr!("未运行", "Not running"), truncate(error, 90))
            } else {
                tr!("未运行", "Not running").to_string()
            };
            items.push(SlashItem {
                kind: SlashKind::Mcp,
                name: server.name.clone(),
                detail,
                available: server.running,
            });
        }
        self.slash_catalog = items;
    }

    fn sync_slash_menu(&mut self, cx: &mut Context<Self>) {
        let (value, cursor, has_selection) = {
            let input = self.input.read(cx);
            (
                input.value().to_string(),
                input.cursor().min(input.value().len()),
                !input.selected_range().is_empty(),
            )
        };
        if has_selection {
            self.slash_menu = None;
            cx.notify();
            return;
        }
        let Some((range, query)) = slash_query_at(&value, cursor) else {
            self.slash_menu = None;
            cx.notify();
            return;
        };
        let was_open = self.slash_menu.is_some();
        if !was_open {
            self.refresh_skill_data();
            self.model_menu = false;
            self.history_menu = false;
        }
        let previous_query = self
            .slash_menu
            .as_ref()
            .map(|menu| menu.query.clone())
            .unwrap_or_default();
        let previous_selected = self
            .slash_menu
            .as_ref()
            .map(|menu| menu.selected)
            .unwrap_or(0);
        let items = filter_slash_items(&self.slash_catalog, &query);
        let selected = if was_open && previous_query == query {
            previous_selected.min(items.len().saturating_sub(1))
        } else {
            0
        };
        self.slash_menu = Some(SlashMenu {
            range,
            query,
            selected,
            items,
        });
        cx.notify();
    }

    fn move_slash_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.slash_menu else {
            return;
        };
        let len = menu.items.len();
        if len == 0 {
            return;
        }
        menu.selected = (menu.selected as isize + delta).rem_euclid(len as isize) as usize;
        cx.notify();
    }

    fn accept_slash_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.slash_menu.take() else {
            return false;
        };
        let Some(item) = menu.items.get(menu.selected).cloned() else {
            cx.notify();
            return false;
        };
        // The menu is an autocomplete over plain text, matching the host-side
        // `/name` gesture: typing, pasting and picking a candidate all produce
        // the same submitted text.
        let text = format!("/{} ", item.name);
        let end = menu.range.end.min(self.input.read(cx).value().len());
        self.input.update(cx, |input, cx| {
            input.set_selected_range(menu.range.start.min(end)..end, cx);
            input.replace(text, window, cx);
        });
        self.model_menu = false;
        self.history_menu = false;
        let focus = self.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    fn slash_system_prompt(&self, selections: &SlashSelections) -> Option<String> {
        if selections.is_empty() {
            return None;
        }
        let mut extra = String::from(
            "本轮用户通过输入框里的 /名称 显式指定了以下能力。把它们当作本轮任务的强约束。",
        );
        if !selections.skills.is_empty() {
            extra.push_str("\n\n## 显式指定的 Skills\n");
            for name in &selections.skills {
                let Some(skill) = self
                    .skill_catalog
                    .iter()
                    .find(|skill| skill.name.eq_ignore_ascii_case(name))
                else {
                    extra.push_str(&format!(
                        "\n技能 `{name}` 已不在可用目录中，请告知用户重新导入。\n"
                    ));
                    continue;
                };
                let body = fs::read_to_string(&skill.path)
                    .map(|body| truncate(&body, 40_000))
                    .unwrap_or_else(|error| format!("（读取失败：{error}）"));
                let base = skill
                    .path
                    .parent()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                extra.push_str(&format!(
                    "\n<skill_content name=\"{}\">\n<skill_resources>Base directory for this skill: {}</skill_resources>\n<skill_instructions>\n{}\n</skill_instructions>\n</skill_content>\n",
                    skill.name, base, body
                ));
            }
        }
        if !selections.mcps.is_empty() {
            extra.push_str("\n\n## 显式指定的 MCP Servers\n");
            for name in &selections.mcps {
                let Some(server) = self
                    .mcp_infos
                    .iter()
                    .find(|server| server.name.eq_ignore_ascii_case(name))
                else {
                    extra.push_str(&format!(
                        "\nMCP server `{name}` 已不在配置中，请告知用户检查设置。\n"
                    ));
                    continue;
                };
                if !server.enabled || !server.running {
                    extra.push_str(&format!(
                        "\nMCP server `{}` 当前不可用{}。如果任务依赖它，请先告知用户检查 MCP 设置。\n",
                        server.name,
                        server
                            .error
                            .as_deref()
                            .map(|error| format!("：{error}"))
                            .unwrap_or_default()
                    ));
                    continue;
                }
                extra.push_str(&format!(
                    "\nMCP server `{}` 可用。使用前先调用 load_tools({{\"groups\":[\"mcp:{}\"]}})，再调用下面这些工具：\n",
                    server.name, server.id
                ));
                for tool in server.tools.iter().take(40) {
                    extra.push_str(&format!("- {}\n", mcp::alias(&server.id, tool)));
                }
                if server.tools.is_empty() {
                    extra.push_str("- （server 没有暴露工具）\n");
                }
            }
        }
        Some(extra)
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.width = width;
        cx.notify();
    }

    /// Update the ambient library context. Returns true when something that the
    /// sidebar displays changed and a repaint is useful.
    pub fn set_context(
        &mut self,
        root: &Path,
        selected: Option<(i64, String)>,
        library_items: usize,
        tags: Vec<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if self.root != root {
            self.root = root.to_path_buf();
            self.config = config::load_agent();
            self.history = load_conversations();
            self.refresh_skill_data();
            self.mcp_scan = mcp::scan_paths(&self.config.mcp_paths);
            self.mcp_infos = mcp::server_infos(&self.config);
            self.slash_catalog.clear();
            self.clear_conversation(cx);
            changed = true;
        }
        let (selected_id, selected_title) = match selected {
            Some((id, title)) => (Some(id), Some(title)),
            None => (None, None),
        };
        if self.selected != selected_id {
            self.selected = selected_id;
            changed = true;
        }
        if self.selected_title != selected_title {
            self.selected_title = selected_title;
            changed = true;
        }
        if self.library_items != library_items {
            self.library_items = library_items;
            changed = true;
        }
        if self.tags != tags {
            self.tags = tags;
            changed = true;
        }
        changed
    }

    /// Record which external page (if any) is in the active workspace tab. The
    /// page name enters the system prompt so the model knows that "this page"
    /// refers to the embedded browser rather than a library item.
    pub fn set_active_page(&mut self, page: Option<String>, cx: &mut Context<Self>) -> bool {
        if self.active_page == page {
            return false;
        }
        self.active_page = page;
        cx.notify();
        true
    }

    /// Start a fresh conversation with a question produced by the PDF reader
    /// and submit it as soon as the panel next renders.
    pub fn ask_about_selection(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.reset_conversation(cx);
        self.references.clear();
        self.pending_submit = false;
        self.pending_scheduled = Some(prompt);
        cx.notify();
    }

    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Append a saved prompt to the composer and focus it, so the prompt card
    /// can hand off immediately without replacing anything already typed.
    pub fn insert_prompt(&mut self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return;
        }
        self.input.update(cx, |input, cx| {
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            if !input.value().trim().is_empty() {
                input.insert("\n\n", window, cx);
            }
            input.insert(prompt, window, cx);
        });
        self.focus_composer(window, cx);
        cx.notify();
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_entry_id;
        self.next_entry_id += 1;
        id
    }

    fn push_notice(&mut self, text: impl Into<String>, is_error: bool) {
        let id = self.next_id();
        self.entries.push(Entry::Notice {
            id,
            text: text.into(),
            is_error,
        });
        self.scroll_to_bottom();
    }

    fn scroll_to_bottom(&mut self) {
        self.last_scroll = Instant::now();
        self.scroll.scroll_to_bottom();
    }

    fn reset_conversation(&mut self, cx: &mut Context<Self>) {
        self.persist_conversation();
        self.clear_conversation(cx);
    }

    /// Clear the in-memory conversation without writing it to the active
    /// workspace. Used when switching to another workspace, whose transcript
    /// must not receive the previous workspace's conversation.
    fn clear_conversation(&mut self, cx: &mut Context<Self>) {
        self.finish_automation_run(automation::RunOutcome::Stopped, None, cx);
        self.generation = self.generation.wrapping_add(1);
        self.stop.store(true, Ordering::Relaxed);
        self.running = false;
        self.run_route_override = None;
        self.pending_conversation_title = None;
        self.messages.clear();
        self.conversation_id = None;
        self.ephemeral_system = None;
        self.slash_menu = None;
        self.history_menu = false;
        // A new session starts from the safe default instead of inheriting a
        // wider permission mode from the previous task.
        self.permission = permissions::PermissionMode::default();
        self.loaded_tool_groups.clear();
        self.permission_menu = false;
        self.permission_confirm = false;
        self.permission_acknowledged = false;
        self.host_session_id = None;
        self.external_text.clear();
        self.external_reasoning.clear();
        self.external_tools.clear();
        self.entries.clear();
        self.expanded_reasoning.clear();
        self.expanded_tools.clear();
        self.collapsed_tools.clear();
        self.expanded_turns.clear();
        self.editing_entry = None;
        self.editing_message_index = None;
        self.turn_started = None;
        self.turn_started_at = None;
        self.todos.clear();
        self.todo_entry = None;
        self.usage = Usage::default();
        self.context_tokens = 0;
        self.compaction_cooldown = 0;
        self.steps = 0;
        self.error = None;
        self.status = if self.config.active_route().is_some() {
            tr!("就绪", "Ready").to_string()
        } else {
            tr!("尚未配置模型", "No model configured").to_string()
        };
        self.expanded_reasoning.clear();
        self.expanded_tools.clear();
        self.collapsed_tools.clear();
        cx.notify();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_conversation(cx);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_composer(window, cx);
    }

    fn persist_conversation(&mut self) {
        if self.messages.is_empty() {
            return;
        }
        let id = match &self.conversation_id {
            Some(id) => id.clone(),
            None => {
                let id = format!("{}-{}", now_secs(), self.generation);
                self.conversation_id = Some(id.clone());
                id
            }
        };
        let title = self
            .pending_conversation_title
            .take()
            .unwrap_or_else(|| conversation_title(&self.messages));
        let record = StoredConversation {
            id: id.clone(),
            title,
            updated_at: now_secs(),
            messages: self.messages.clone(),
            host_session_id: self.host_session_id.clone(),
            engine: self
                .config
                .engine
                .is_host()
                .then(|| self.config.engine.key().to_string()),
        };
        self.history.retain(|conversation| conversation.id != id);
        self.history.insert(0, record);
        self.history.truncate(HISTORY_LIMIT);
        let _ = save_conversations(&self.history);
    }

    fn open_conversation(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = self
            .history
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
        else {
            return;
        };
        self.finish_automation_run(automation::RunOutcome::Stopped, None, cx);
        self.apply_conversation_record(record);
        self.status = if self.config.engine.is_host() || self.config.active_route().is_some() {
            tr!("已载入历史对话", "History loaded").to_string()
        } else {
            tr!("尚未配置模型", "No model configured").to_string()
        };
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.scroll_to_bottom();
        cx.notify();
    }

    /// Load a transcript without touching the composer. Used when a scheduled
    /// run is resumed in its bound conversation.
    fn apply_conversation_record(&mut self, record: StoredConversation) {
        self.generation = self.generation.wrapping_add(1);
        self.stop.store(true, Ordering::Relaxed);
        self.running = false;
        self.conversation_id = Some(record.id);
        self.messages = record.messages;
        self.host_session_id = record
            .engine
            .as_deref()
            .filter(|engine| *engine == self.config.engine.key())
            .and(record.host_session_id);
        self.ephemeral_system = None;
        self.loaded_tool_groups.clear();
        self.slash_menu = None;
        self.rebuild_transcript();
        self.context_tokens = estimate_messages_tokens(&self.messages);
        self.usage = Usage::default();
        self.todos.clear();
        self.todo_entry = None;
        self.compaction_cooldown = 0;
        self.steps = 0;
        self.error = None;
        self.history_menu = false;
        self.model_menu = false;
        self.pending_conversation_title = None;
        self.expanded_reasoning.clear();
        self.expanded_tools.clear();
        self.collapsed_tools.clear();
        self.expanded_turns.clear();
        self.editing_entry = None;
        self.editing_message_index = None;
        self.turn_started = None;
        self.turn_started_at = None;
    }

    fn rebuild_transcript(&mut self) {
        self.entries.clear();
        let tool_results = self
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .filter_map(|message| {
                message.tool_call_id.clone().map(|id| {
                    (
                        id,
                        (
                            message.content.clone(),
                            message.duration_ms.unwrap_or_default() as u128,
                        ),
                    )
                })
            })
            .collect::<std::collections::HashMap<_, _>>();
        for message in self.messages.clone() {
            match message.role.as_str() {
                "user" => {
                    let id = self.next_id();
                    self.entries.push(Entry::User {
                        id,
                        text: message.content,
                        created_at: message.created_at,
                    });
                }
                "assistant" => {
                    if !message.content.trim().is_empty() {
                        let id = self.next_id();
                        self.entries.push(Entry::Assistant {
                            id,
                            reasoning: String::new(),
                            text: message.content,
                            streaming: false,
                            created_at: message.created_at,
                            completed_at: message.completed_at,
                            tool_calls: message.tool_calls.len(),
                        });
                    }
                    for call in message.tool_calls {
                        let id = self.next_id();
                        let (result, duration_ms) =
                            tool_results.get(&call.id).cloned().unwrap_or_default();
                        let status = if serde_json::from_str::<serde_json::Value>(&result)
                            .ok()
                            .and_then(|value| value.get("ok").and_then(|ok| ok.as_bool()))
                            == Some(false)
                        {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Ok
                        };
                        self.entries.push(Entry::Tool {
                            id,
                            summary: tools::argument_preview(&call.name, &call.arguments),
                            name: call.name,
                            arguments: call.arguments,
                            status,
                            result,
                            duration_ms,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn delete_conversation(&mut self, id: &str, cx: &mut Context<Self>) {
        self.history.retain(|conversation| conversation.id != id);
        let _ = save_conversations(&self.history);
        if self.conversation_id.as_deref() == Some(id) {
            // Avoid re-saving the conversation we are deleting.
            self.messages.clear();
            self.reset_conversation(cx);
            self.history_menu = true;
        }
        cx.notify();
    }

    fn history_popup(&mut self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex().flex_col().gap(px(1.)).p(px(5.));
        if self.history.is_empty() {
            rows = rows.child(
                div()
                    .px(px(9.))
                    .py(px(14.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("还没有保存的对话", "No saved chats yet")),
            );
        } else {
            for conversation in self.history.clone() {
                let id = conversation.id.clone();
                let delete_id = conversation.id.clone();
                rows = rows.child(
                    div()
                        .id(ElementId::Name(
                            format!("agent-history-{}", conversation.id).into(),
                        ))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(9.))
                        .py(px(7.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_conversation(&id, window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(theme::ui_text(10.5))
                                        .text_color(rgb(theme::colors().text))
                                        .child(conversation.title),
                                )
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .text_size(theme::ui_text(8.5))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(theme::colors().faint))
                                        .child(format!(
                                            "{} · {} {}",
                                            relative_time(conversation.updated_at),
                                            conversation.messages.len(),
                                            tr!("条消息", "messages")
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-history-delete-{}", conversation.id).into(),
                                ))
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .tooltip(ui::tooltip(tr!("删除对话", "Delete chat")))
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.delete_conversation(&delete_id, cx);
                                }))
                                .child(ui::icon("trash", 10., theme::colors().faint)),
                        ),
                );
            }
        }
        let menu = div()
            .id("agent-history-menu")
            .absolute()
            .top(px(38.))
            .right(px(8.))
            .w(px(320.))
            .max_h(px(430.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("历史对话", "CHAT HISTORY")))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-history-close")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history_menu = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .child(rows);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("agent-history-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_menu = false;
                        cx.notify();
                    })),
            )
            .child(menu)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let previous_engine = self.config.engine;
        self.config = config::load_agent();
        if self.config.engine != previous_engine {
            self.host_session_id = None;
            self.host_info = host::cached(self.config.engine);
        }
        let text = self.input.read(cx).value().to_string();
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        if !self.host_engine_active() && self.effective_route().is_none() {
            let message = tr!(
                "尚未配置供应商和模型。请先在设置页添加，或从其他 Agent 平台导入。",
                "No provider/model configured. Add one in Settings or import from another agent app."
            )
            .to_string();
            self.error = Some(message.clone());
            self.finish_automation_run(automation::RunOutcome::Failed, Some(message), cx);
            cx.notify();
            return;
        }
        // Resolve `/name` against the current catalogue. This runs on the
        // submitted text, so menu picks, hand-typed mentions and pasted text
        // all take the same path.
        self.refresh_skill_data();
        let selections = parse_slash_mentions(&text, &self.slash_catalog);
        self.ephemeral_system = self.slash_system_prompt(&selections);
        self.slash_menu = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let (Some(entry_id), Some(message_index)) =
            (self.editing_entry.take(), self.editing_message_index.take())
        {
            self.discard_tail_for_edit(entry_id, message_index);
        }
        let now = now_secs();
        let id = self.next_id();
        self.entries.push(Entry::User {
            id,
            text: text.clone(),
            created_at: Some(now),
        });
        let mut user_message = ChatMessage::user(text.clone());
        user_message.created_at = Some(now);
        self.messages.push(user_message);
        self.persist_conversation();
        self.error = None;
        self.todos.clear();
        self.todo_entry = None;
        self.running = true;
        self.steps = 0;
        self.turn_started = Some(Instant::now());
        self.turn_started_at = Some(now);
        self.stop.store(false, Ordering::Relaxed);
        self.status = if self.host_engine_active() {
            tr!(
                format!("正在启动 {}…", self.config.engine.label()),
                format!("Starting {}…", self.config.engine.label())
            )
            .to_string()
        } else {
            tr!("正在连接模型…", "Connecting to model…").to_string()
        };
        self.scroll_to_bottom();
        self.start_turn_ticker(cx);
        if self.host_engine_active() {
            self.start_external_turn(text, cx);
        } else {
            self.start_loop(cx);
        }
        cx.notify();
    }

    /// Drop the edited user message and everything after it before resending.
    /// The destructive part happens only after the user explicitly submits the
    /// edited composer text.
    fn discard_tail_for_edit(&mut self, entry_id: u64, message_index: usize) {
        if let Some(position) = self.entries.iter().position(|entry| entry.id() == entry_id) {
            self.entries.truncate(position);
        }
        if message_index <= self.messages.len() {
            self.messages.truncate(message_index);
        }
        // The host CLI keeps the old tail in its own session, so edits cannot
        // resume it anymore.
        self.host_session_id = None;
        self.todos.clear();
        self.todo_entry = None;
        self.usage = Usage::default();
        self.context_tokens = estimate_messages_tokens(&self.messages);
        self.compaction_cooldown = 0;
        self.error = None;
        self.pending_conversation_title = None;
    }

    fn start_turn_ticker(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_running = this
                    .update(cx, |this, cx| {
                        if this.running {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();
    }

    fn engine_ready(&self) -> bool {
        if self.host_engine_active() {
            return true;
        }
        self.config.active_route().is_some()
    }

    /// Automation runs keep their configured model route; only interactive
    /// chats follow the selected host engine.
    fn host_engine_active(&self) -> bool {
        self.config.engine.is_host() && self.automation_run.is_none()
    }

    fn external_system_prompt(&self) -> String {
        let selected = match (self.selected, self.selected_title.as_ref()) {
            (Some(id), Some(title)) => format!("当前打开的条目：{title}（item_id={id}）。"),
            _ => "当前没有打开条目。".to_string(),
        };
        let tools = if self.config.host_agent.include_library_tools {
            "使用 openliterature MCP 工具检索、读取、导入和修改书库；它们与内置 Agent 使用同一套权限。"
        } else {
            "本次未注入文献库 MCP 工具；只能通过你自己的文件工具访问书库目录。"
        };
        let mut prompt = format!(
            "你是 OpenLiterature 文献库中的助手。书库根目录：{}。条目位于 items/ 下，笔记是 Markdown（notes.md）。{}{} 回答使用用户的语言。",
            self.root.display(),
            selected,
            tools
        );
        if let Some(extra) = &self.ephemeral_system {
            prompt.push_str("\n\n");
            prompt.push_str(extra.trim());
        }
        prompt
    }

    /// Transcript of the visible conversation (excluding the user message that
    /// is about to be sent). ACP turns pass this separately: if `session/load`
    /// succeeds the agent already owns it, otherwise it is replayed into the
    /// fresh session after the load fails.
    fn external_history(&self) -> Option<String> {
        if self.messages.len() <= 1 {
            return None;
        }
        const BUDGET: usize = 24_000;
        let mut blocks: Vec<String> = Vec::new();
        let mut used = 0usize;
        for message in self.messages[..self.messages.len() - 1].iter().rev() {
            if message.role == "tool" {
                continue;
            }
            let content = message.content.trim();
            if content.is_empty() {
                continue;
            }
            let label = if message.role == "assistant" {
                "助手"
            } else {
                "用户"
            };
            let block = format!("{label}：{content}");
            let chars = block.chars().count();
            if used + chars > BUDGET {
                break;
            }
            used += chars;
            blocks.push(block);
        }
        if blocks.is_empty() {
            return None;
        }
        blocks.reverse();
        Some(blocks.join("\n\n"))
    }

    /// A fresh host session has no memory of the messages already visible in the
    /// panel, which happens when the engine changed or a failed turn dropped the
    /// session. Carry the recent transcript inside the prompt so the host agent
    /// still answers in context. A resumed session already owns that history.
    fn external_prompt(&self, prompt: &str, has_session: bool) -> String {
        if has_session {
            return prompt.to_string();
        }
        match self.external_history() {
            Some(history) => format!(
                "以下是本对话已有的内容，供你延续上下文：\n\n{}\n\n【当前用户请求】\n{}",
                history, prompt
            ),
            None => prompt.to_string(),
        }
    }

    fn start_external_turn(&mut self, prompt: String, cx: &mut Context<Self>) {
        let engine = self.config.engine;
        let include_library_tools = self.config.host_agent.include_library_tools;
        let detected = self.host_info.clone().filter(|info| info.available());
        let root = self.root.clone();
        let config_dir = crate::config::app_config_dir();
        let system_prompt = self.external_system_prompt();
        let session_id = self.host_session_id.clone();
        // ACP engines decide after `session/load` whether the transcript is
        // needed, so they always receive the bare request plus the history.
        let history = engine.is_acp().then(|| self.external_history()).flatten();
        let prompt = if engine.is_acp() {
            prompt
        } else {
            self.external_prompt(&prompt, session_id.is_some())
        };
        let permission = self.permission;
        let cancel = self.stop.clone();
        let generation = self.generation;
        self.external_text.clear();
        self.external_reasoning.clear();
        self.external_tools.clear();
        self.status = tr!(
            format!("正在启动 {}…", engine.label()),
            format!("Starting {}…", engine.label())
        )
        .to_string();
        self.push_assistant_step(cx);
        let assistant_index = self.entries.len().saturating_sub(1);
        self.scroll_to_bottom();
        cx.notify();

        let (tx, rx) = async_channel::unbounded::<Result<external::ExternalEvent, String>>();
        cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                match message {
                    Ok(event) => {
                        let _ = this.update(cx, |this, cx| {
                            this.apply_external_event(generation, assistant_index, event, cx);
                        });
                    }
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            this.finish_external_turn(generation, error, cx);
                        });
                    }
                }
            }
        })
        .detach();

        cx.background_executor()
            .spawn(async move {
                let info = match detected {
                    Some(info) => info,
                    None => host::detect(engine, true),
                };
                if !info.available() {
                    let error = info
                        .error
                        .unwrap_or_else(|| "主机 Agent 不可用".to_string());
                    let _ = tx.send_blocking(Err(format!(
                        "{}。请在 Agent 菜单 → 配置中检测并完成配置。",
                        error
                    )));
                    return;
                }
                let plan = host::plan_turn(&host::TurnSpec {
                    info: &info,
                    library_root: &root,
                    config_dir: &config_dir,
                    prompt: &prompt,
                    system_prompt: &system_prompt,
                    history: history.as_deref(),
                    session_id: session_id.as_deref(),
                    permission,
                    include_library_tools,
                });
                let plan = match plan {
                    Ok(plan) => plan,
                    Err(error) => {
                        let _ = tx.send_blocking(Err(error));
                        return;
                    }
                };
                if let Some(id) = plan.session_id.clone() {
                    let _ = tx.send_blocking(Ok(external::ExternalEvent::Session(id)));
                }
                let result = external::run(&plan, cancel, |event| {
                    let _ = tx.send_blocking(Ok(event));
                });
                if let Err(error) = result {
                    let _ = tx.send_blocking(Err(error));
                }
            })
            .detach();
    }

    fn apply_external_event(
        &mut self,
        generation: u64,
        assistant_index: usize,
        event: external::ExternalEvent,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        match event {
            external::ExternalEvent::Session(id) => {
                if !id.trim().is_empty() {
                    self.host_session_id = Some(id);
                }
            }
            external::ExternalEvent::Text(text) => {
                let text = text.trim();
                if !text.is_empty() {
                    if !self.external_text.is_empty() {
                        self.external_text.push_str("\n\n");
                    }
                    self.external_text.push_str(text);
                    self.set_external_text(assistant_index);
                    self.status = tr!("正在回答…", "Responding…").to_string();
                    if self.last_scroll.elapsed() > Duration::from_millis(90) {
                        self.scroll_to_bottom();
                    }
                }
            }
            // ACP streams token-sized deltas; appending them verbatim keeps
            // spaces and line breaks inside a sentence intact.
            external::ExternalEvent::TextDelta(text) => {
                if !text.is_empty() {
                    self.external_text.push_str(&text);
                    self.set_external_text(assistant_index);
                    self.status = tr!("正在回答…", "Responding…").to_string();
                    if self.last_scroll.elapsed() > Duration::from_millis(90) {
                        self.scroll_to_bottom();
                    }
                }
            }
            external::ExternalEvent::ReasoningDelta(text) => {
                if !text.is_empty() {
                    self.external_reasoning.push_str(&text);
                    if let Some(Entry::Assistant { reasoning, .. }) =
                        self.entries.get_mut(assistant_index)
                    {
                        *reasoning = self.external_reasoning.clone();
                    }
                }
            }
            external::ExternalEvent::Reasoning(text) => {
                let text = text.trim();
                if !text.is_empty() {
                    if !self.external_reasoning.is_empty() {
                        self.external_reasoning.push('\n');
                    }
                    self.external_reasoning.push_str(text);
                    if let Some(Entry::Assistant { reasoning, .. }) =
                        self.entries.get_mut(assistant_index)
                    {
                        *reasoning = self.external_reasoning.clone();
                    }
                }
            }
            external::ExternalEvent::ToolStart {
                id,
                name,
                label,
                input,
            } => {
                let bare = name.strip_prefix("mcp__openliterature__").unwrap_or(&name);
                let preview = tools::argument_preview(bare, &input);
                let summary = if preview.trim().is_empty() {
                    label
                } else {
                    format!("{} · {}", label, preview)
                };
                let entry_id = self.next_id();
                self.entries.push(Entry::Tool {
                    id: entry_id,
                    name,
                    arguments: input,
                    status: ToolStatus::Running,
                    result: String::new(),
                    summary,
                    duration_ms: 0,
                });
                let index = self.entries.len() - 1;
                self.external_tools.insert(id, (index, Instant::now()));
                self.status = tr!("正在执行工具…", "Running tool…").to_string();
                self.scroll_to_bottom();
            }
            external::ExternalEvent::ToolEnd {
                id,
                output,
                is_error,
            } => {
                if let Some((index, started)) = self.external_tools.remove(&id) {
                    let duration_ms = started.elapsed().as_millis();
                    let mut text: String = output.chars().take(24_000).collect();
                    if output.chars().count() > 24_000 {
                        text.push_str("\n…[truncated]");
                    }
                    if let Some(Entry::Tool {
                        status,
                        result,
                        duration_ms: duration,
                        ..
                    }) = self.entries.get_mut(index)
                    {
                        *status = if is_error {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Ok
                        };
                        *result = text;
                        *duration = duration_ms;
                    }
                    self.status = tr!("正在回答…", "Responding…").to_string();
                }
            }
            external::ExternalEvent::Usage { input, output } => {
                self.usage.add(Usage {
                    prompt_tokens: input,
                    completion_tokens: output,
                    total_tokens: input.saturating_add(output),
                });
            }
            external::ExternalEvent::Finished { fallback_text } => {
                if self.external_text.trim().is_empty()
                    && let Some(text) = fallback_text
                {
                    let text = text.trim();
                    if !text.is_empty() {
                        self.external_text = text.to_string();
                        self.set_external_text(assistant_index);
                    }
                }
                self.finish_external_success(generation, assistant_index, cx);
            }
        }
        cx.notify();
    }

    fn set_external_text(&mut self, assistant_index: usize) {
        let text = self.external_text.clone();
        if let Some(Entry::Assistant {
            text: entry_text,
            streaming,
            ..
        }) = self.entries.get_mut(assistant_index)
        {
            *entry_text = text;
            *streaming = true;
        }
    }

    fn finish_external_success(
        &mut self,
        generation: u64,
        assistant_index: usize,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation || !self.running {
            return;
        }
        self.finish_assistant_entry(assistant_index);
        for (_, (index, _)) in self.external_tools.drain() {
            if let Some(Entry::Tool {
                status: status @ ToolStatus::Running,
                ..
            }) = self.entries.get_mut(index)
            {
                *status = ToolStatus::Ok;
            }
        }
        let completed_at = now_secs();
        let mut message = ChatMessage::assistant(self.external_text.clone(), Vec::new());
        message.created_at = self.turn_started_at;
        message.completed_at = Some(completed_at);
        self.messages.push(message);
        self.persist_conversation();
        self.context_tokens = estimate_messages_tokens(&self.messages);
        self.finish_turn();
        self.running = false;
        self.finish_automation_run(automation::RunOutcome::Succeeded, None, cx);
        self.status = tr!("完成", "Done").to_string();
        self.scroll_to_bottom();
        cx.emit(AgentEvent::LibraryChanged);
        cx.notify();
    }

    fn finish_external_turn(&mut self, generation: u64, error: String, cx: &mut Context<Self>) {
        if generation != self.generation || !self.running {
            return;
        }
        // A failed or interrupted CLI turn may leave a half-written host
        // session; resuming it is unreliable, so the next prompt starts fresh.
        self.host_session_id = None;
        if error == external::CANCELLED || self.stop.load(Ordering::Relaxed) {
            self.finish_turn();
            self.running = false;
            self.finish_automation_run(automation::RunOutcome::Stopped, None, cx);
            self.status = tr!("已停止", "Stopped").to_string();
            self.push_notice(tr!("已停止本轮任务。", "This turn was stopped."), false);
            cx.notify();
            return;
        }
        let message = format!("{}：{error}", self.config.engine.label());
        self.finish_error(message, cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.running {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        self.status = tr!("正在停止…", "Stopping…").to_string();
        cx.notify();
    }

    fn needs_compaction(&self) -> bool {
        self.context_tokens >= compact_trigger(self.effective_context_limit())
            && self.context_tokens > self.compaction_cooldown
            && plan_compaction(&self.messages).is_some()
    }

    fn begin_compaction(&mut self, cx: &mut Context<Self>) -> Option<CompactionSpec> {
        let plan = plan_compaction(&self.messages)?;
        let (provider_name, endpoint, api_key, api_format, model) = {
            let (provider, model) = self.effective_route()?;
            (
                provider.name.clone(),
                provider.endpoint(),
                provider.api_key.clone(),
                provider.api_format,
                model,
            )
        };
        let transcript = render_compaction_transcript(&plan.summarize);
        let prompt = compaction_prompt(&transcript);
        self.status = tr!("正在压缩上下文…", "Compacting context…").to_string();
        self.push_notice(
            format!(
                "{}（{} tokens）",
                tr!(
                    "上下文达到阈值，正在自动压缩较早的对话与工具结果",
                    "Context limit reached; automatically compacting older messages and tool results"
                ),
                format_tokens(self.context_tokens)
            ),
            false,
        );
        cx.notify();
        Some(CompactionSpec {
            provider_name,
            endpoint,
            api_key,
            api_format,
            model,
            prompt: prompt.clone(),
            wire_messages: vec![serde_json::json!({
                "role": "user",
                "content": prompt,
            })],
            plan,
        })
    }

    fn apply_compaction(&mut self, spec: CompactionSpec, summary: String, cx: &mut Context<Self>) {
        self.messages = compacted_messages(&spec.plan, &summary);
        self.persist_conversation();
        let new_tokens = estimate_messages_tokens(&self.messages);
        self.context_tokens = new_tokens;
        let cooldown = (self.effective_context_limit() / 20).clamp(1_000, 4_000);
        self.compaction_cooldown = new_tokens.saturating_add(cooldown);
        self.status = tr!("上下文已压缩", "Context compacted").to_string();
        self.push_notice(
            format!(
                "{} {} → {} tokens。{}",
                tr!("上下文已自动压缩：", "Context compacted:"),
                format_tokens(spec.plan.old_tokens),
                format_tokens(new_tokens),
                tr!(
                    "聊天记录仍保留，模型接下来使用摘要和最近消息。",
                    "The visible transcript is kept; the model continues with the summary and recent messages."
                )
            ),
            false,
        );
        cx.notify();
    }

    fn fail_compaction(&mut self, message: String, cx: &mut Context<Self>) {
        let backoff = (self.effective_context_limit() / 10).clamp(1_000, 10_000);
        self.compaction_cooldown = self.context_tokens.saturating_add(backoff);
        self.status = tr!("上下文压缩失败", "Context compaction failed").to_string();
        self.push_notice(
            format!(
                "{}：{}",
                tr!(
                    "自动上下文压缩失败，继续使用现有上下文",
                    "Auto-compaction failed; continuing with the current context"
                ),
                truncate(&message, 300)
            ),
            true,
        );
        cx.notify();
    }

    fn prepare_request(&self) -> Option<RequestSpec> {
        let (provider, model) = self.effective_route()?;
        let selected_line = match (self.selected, self.selected_title.as_ref()) {
            (Some(id), Some(title)) => format!("当前打开的条目：{title}（item_id={id}）。"),
            _ => "当前没有打开条目。".to_string(),
        };
        let selected_line = match &self.active_page {
            Some(page) => format!(
                "{selected_line}主工作区当前打开的外部页面：{page}（可用 workspace_page_read 读取，workspace_page_act 操作）。"
            ),
            None => selected_line,
        };
        let mut system = tools::system_prompt(
            &self.root,
            &selected_line,
            self.library_items,
            &self.tags,
            self.permission,
            &self.loaded_tool_groups,
        );
        // Compaction stores its summary as a system message. Fold any system
        // messages into the single leading system prompt so providers that
        // reject mid-conversation system turns still work.
        let mut history = Vec::with_capacity(self.messages.len());
        for message in &self.messages {
            if message.role == "system" {
                system.push_str("\n\n");
                system.push_str(message.content.trim());
            } else {
                history.push(message.clone());
            }
        }
        if let Some(extra) = &self.ephemeral_system {
            system.push_str("\n\n");
            system.push_str(extra);
        }
        let messages = llm::messages_json(&system, &history);
        Some(RequestSpec {
            provider_name: provider.name.clone(),
            endpoint: provider.endpoint(),
            api_key: provider.api_key.clone(),
            api_format: provider.api_format,
            model,
            system,
            history,
            messages,
            tools: if self.automation_run.is_some() {
                tools::specs_for_automation_run(&self.loaded_tool_groups)
            } else {
                tools::specs_for(&self.loaded_tool_groups)
            },
            max_steps: self.config.max_steps(),
        })
    }

    /// Apply one `load_tools` call. Validation is all-or-nothing so a typo in
    /// one group never leaves the conversation half-loaded.
    fn apply_load_tools(&mut self, arguments: &serde_json::Value) -> tools::ToolOutcome {
        let requested = arguments
            .get("groups")
            .and_then(serde_json::Value::as_array)
            .map(|groups| {
                groups
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|group| !group.is_empty())
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if requested.is_empty() {
            return tools::ToolOutcome {
                content: serde_json::json!({
                    "ok": false,
                    "error": "groups 不能为空；请传入系统提示目录中的组名。",
                    "available_groups": tools::available_group_keys(),
                })
                .to_string(),
                is_error: true,
                summary: tr!("加载工具组失败", "Could not load tools").to_string(),
                ..tools::ToolOutcome::default()
            };
        }
        let unknown = requested
            .iter()
            .filter(|group| !tools::is_known_group(group))
            .cloned()
            .collect::<Vec<_>>();
        if !unknown.is_empty() {
            return tools::ToolOutcome {
                content: serde_json::json!({
                    "ok": false,
                    "error": format!("未知工具组：{}", unknown.join("、")),
                    "unknown_groups": unknown,
                    "available_groups": tools::available_group_keys(),
                })
                .to_string(),
                is_error: true,
                summary: tr!("加载工具组失败", "Could not load tools").to_string(),
                ..tools::ToolOutcome::default()
            };
        }
        let mut newly_loaded = Vec::new();
        let mut already_loaded = Vec::new();
        let mut available_tools = Vec::new();
        for group in &requested {
            if !self.loaded_tool_groups.contains(group) {
                self.loaded_tool_groups.push(group.clone());
                newly_loaded.push(group.clone());
                for name in tools::group_tool_names(group) {
                    if !available_tools.contains(&name) {
                        available_tools.push(name);
                    }
                }
            } else {
                already_loaded.push(group.clone());
            }
        }
        tools::ToolOutcome {
            content: serde_json::json!({
                "ok": true,
                "loaded_groups": newly_loaded,
                "already_loaded": already_loaded,
                "tools": available_tools,
                "note": "工具已加入下一步请求的 tools；本轮剩余调用仍按当前步骤的工具列表执行。",
            })
            .to_string(),
            summary: format!(
                "{}：{}",
                tr!("加载工具组", "Loaded tool groups"),
                requested.join("、")
            ),
            ..tools::ToolOutcome::default()
        }
    }

    fn start_loop(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut step = 0u32;
            loop {
                // Compact before the next request when the previous round
                // pushed the wire context past the threshold. The summary
                // request intentionally carries no tools so it cannot start
                // another tool round of its own.
                let compaction = this
                    .update(cx, |this, cx| {
                        if generation != this.generation || !this.needs_compaction() {
                            return None;
                        }
                        this.begin_compaction(cx)
                    })
                    .ok()
                    .flatten();
                if let Some(compact) = compaction {
                    let cancel = this
                        .update(cx, |this, _| this.stop.clone())
                        .unwrap_or_else(|_| Arc::new(AtomicBool::new(true)));
                    let provider_name = compact.provider_name.clone();
                    let endpoint = compact.endpoint.clone();
                    let api_key = compact.api_key.clone();
                    let api_format = compact.api_format;
                    let model = compact.model.clone();
                    let prompt = compact.prompt.clone();
                    let wire_messages = compact.wire_messages.clone();
                    let worker_cancel = cancel.clone();
                    let outcome = cx
                        .background_executor()
                        .spawn(async move {
                            match api_format {
                                config::ApiFormat::Openai => llm::stream_chat(
                                    &provider_name,
                                    &endpoint,
                                    &api_key,
                                    &model,
                                    &wire_messages,
                                    &[],
                                    &worker_cancel,
                                    |_| {},
                                ),
                                config::ApiFormat::Anthropic => {
                                    let history = vec![ChatMessage::user(prompt)];
                                    llm::stream_chat_anthropic(
                                        &provider_name,
                                        &endpoint,
                                        &api_key,
                                        &model,
                                        "",
                                        &history,
                                        &[],
                                        &worker_cancel,
                                        |_| {},
                                    )
                                }
                            }
                        })
                        .await;
                    if cancel.load(Ordering::Relaxed) {
                        let _ = this.update(cx, |this, cx| {
                            if generation != this.generation {
                                return;
                            }
                            this.finish_turn();
                            this.running = false;
                            this.finish_automation_run(automation::RunOutcome::Stopped, None, cx);
                            this.status = tr!("已停止", "Stopped").to_string();
                            this.push_notice(
                                tr!("已停止本轮任务。", "This turn was stopped."),
                                false,
                            );
                            cx.notify();
                        });
                        break;
                    }
                    match outcome {
                        Ok(result) if !result.content.trim().is_empty() => {
                            let _ = this.update(cx, |this, cx| {
                                if generation != this.generation {
                                    return;
                                }
                                this.apply_compaction(compact, result.content, cx);
                            });
                        }
                        Ok(_) => {
                            let _ = this.update(cx, |this, cx| {
                                if generation != this.generation {
                                    return;
                                }
                                this.fail_compaction(
                                    tr!("模型返回了空摘要", "the model returned an empty summary")
                                        .to_string(),
                                    cx,
                                );
                            });
                        }
                        Err(error) => {
                            let _ = this.update(cx, |this, cx| {
                                if generation != this.generation {
                                    return;
                                }
                                this.fail_compaction(format!("{error:#}"), cx);
                            });
                        }
                    }
                    if this
                        .update(cx, |this, _| generation != this.generation)
                        .unwrap_or(true)
                    {
                        break;
                    }
                }

                let Some(spec) = this
                    .update(cx, |this, _| this.prepare_request())
                    .ok()
                    .flatten()
                else {
                    let _ = this.update(cx, |this, cx| {
                        this.finish_error(
                            tr!("未配置可用的供应商或模型", "No usable provider or model")
                                .to_string(),
                            cx,
                        );
                    });
                    break;
                };
                if step >= spec.max_steps {
                    let _ = this.update(cx, |this, cx| {
                        this.finish_error(
                            tr!(
                                "已达到单轮工具调用上限；任务可能尚未完成。",
                                "Tool-step limit reached; the task may be incomplete."
                            )
                            .to_string(),
                            cx,
                        );
                    });
                    break;
                }
                step += 1;
                let allowed_tools = tools::spec_names(&spec.tools);
                let assistant_index = this
                    .update(cx, |this, cx| {
                        if generation != this.generation {
                            return None;
                        }
                        this.steps = step;
                        this.status = tr!("正在思考…", "Thinking…").to_string();
                        this.push_assistant_step(cx);
                        cx.notify();
                        this.entries.len().checked_sub(1)
                    })
                    .ok()
                    .flatten();
                if assistant_index.is_none() {
                    break;
                }

                let mut attempt = 0u32;
                let result = loop {
                    let (tx, rx) = async_channel::unbounded::<llm::StreamEvent>();
                    let cancel = this
                        .update(cx, |this, _| this.stop.clone())
                        .unwrap_or_else(|_| Arc::new(AtomicBool::new(true)));
                    let provider_name = spec.provider_name.clone();
                    let endpoint = spec.endpoint.clone();
                    let api_key = spec.api_key.clone();
                    let api_format = spec.api_format;
                    let model = spec.model.clone();
                    let system = spec.system.clone();
                    let history = spec.history.clone();
                    let messages = spec.messages.clone();
                    let tool_specs = spec.tools.clone();
                    let worker_cancel = cancel.clone();
                    let drain_entity = this.clone();
                    let drain = cx.spawn(async move |cx| {
                        while let Ok(event) = rx.recv().await {
                            let _ = drain_entity.update(cx, |this, cx| {
                                if let Some(index) = assistant_index {
                                    this.apply_stream_event(generation, index, event, cx);
                                }
                            });
                        }
                    });
                    let outcome = cx
                        .background_executor()
                        .spawn(async move {
                            match api_format {
                                config::ApiFormat::Openai => llm::stream_chat(
                                    &provider_name,
                                    &endpoint,
                                    &api_key,
                                    &model,
                                    &messages,
                                    &tool_specs,
                                    &worker_cancel,
                                    move |event| {
                                        let _ = tx.send_blocking(event);
                                    },
                                ),
                                config::ApiFormat::Anthropic => llm::stream_chat_anthropic(
                                    &provider_name,
                                    &endpoint,
                                    &api_key,
                                    &model,
                                    &system,
                                    &history,
                                    &tool_specs,
                                    &worker_cancel,
                                    move |event| {
                                        let _ = tx.send_blocking(event);
                                    },
                                ),
                            }
                        })
                        .await;
                    let _ = drain.await;
                    match outcome {
                        Ok(result) => break Ok(result),
                        Err(error) => {
                            if cancel.load(Ordering::Relaxed)
                                || format!("{error:#}") == llm::CANCELLED
                            {
                                break Err(error);
                            }
                            if attempt < 1 {
                                attempt += 1;
                                let _ = this.update(cx, |this, cx| {
                                    if generation != this.generation {
                                        return;
                                    }
                                    if let Some(index) = assistant_index {
                                        this.reset_assistant_entry(index);
                                    }
                                    this.status = format!(
                                        "{}（重试 {attempt}/1）",
                                        tr!("连接失败，正在重试", "Request failed, retrying")
                                    );
                                    cx.notify();
                                });
                                cx.background_executor()
                                    .timer(Duration::from_millis(1400))
                                    .await;
                                continue;
                            }
                            break Err(error);
                        }
                    }
                };

                let result = match result {
                    Ok(result) => result,
                    Err(error) => {
                        let message = format!("{error:#}");
                        let cancelled = this
                            .update(cx, |this, _| this.stop.load(Ordering::Relaxed))
                            .unwrap_or(true);
                        let _ = this.update(cx, |this, cx| {
                            if generation != this.generation {
                                return;
                            }
                            if let Some(index) = assistant_index {
                                this.finish_assistant_entry(index);
                            }
                            if cancelled || message == llm::CANCELLED {
                                this.push_notice(
                                    tr!("已停止本轮任务。", "This turn was stopped."),
                                    false,
                                );
                                this.finish_turn();
                                this.running = false;
                                this.finish_automation_run(
                                    automation::RunOutcome::Stopped,
                                    None,
                                    cx,
                                );
                                this.status = tr!("已停止", "Stopped").to_string();
                            } else {
                                this.finish_error(message, cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                };

                let tool_calls = result.tool_calls.clone();
                let completed_at = now_secs();
                let _ = this.update(cx, |this, cx| {
                    if generation != this.generation {
                        return;
                    }
                    this.usage.add(result.usage);
                    if let Some(index) = assistant_index {
                        this.apply_assistant_result(index, &result, completed_at);
                    }
                    let mut assistant_message =
                        ChatMessage::assistant(result.content.clone(), tool_calls.clone());
                    assistant_message.created_at = this.turn_started_at;
                    assistant_message.completed_at = Some(completed_at);
                    this.messages.push(assistant_message);
                    this.persist_conversation();
                    this.context_tokens = if result.usage.prompt_tokens > 0 {
                        result.usage.prompt_tokens + result.usage.completion_tokens
                    } else {
                        estimate_messages_tokens(&this.messages)
                    };
                    if !tool_calls.is_empty() {
                        this.status = tr!("准备调用工具…", "Preparing tools…").to_string();
                    }
                    cx.notify();
                });
                if generation
                    != this
                        .update(cx, |this, _| this.generation)
                        .unwrap_or(generation)
                {
                    break;
                }
                if tool_calls.is_empty() {
                    let _ = this.update(cx, |this, cx| {
                        if generation != this.generation {
                            return;
                        }
                        this.finish_turn();
                        this.running = false;
                        this.finish_automation_run(automation::RunOutcome::Succeeded, None, cx);
                        this.status = tr!("完成", "Done").to_string();
                        this.scroll_to_bottom();
                        cx.emit(AgentEvent::LibraryChanged);
                        cx.notify();
                    });
                    break;
                }

                let root = this
                    .update(cx, |this, _| this.root.clone())
                    .unwrap_or_else(|_| PathBuf::new());
                let selected = this.update(cx, |this, _| this.selected).unwrap_or(None);
                let mut any_changed = false;
                let mut stopped = false;
                for call in tool_calls {
                    let cancelled = this
                        .update(cx, |this, _| this.stop.load(Ordering::Relaxed))
                        .unwrap_or(true);
                    if cancelled {
                        stopped = true;
                        break;
                    }
                    let arguments = serde_json::from_str::<serde_json::Value>(&call.arguments)
                        .unwrap_or_else(|_| serde_json::json!({}));
                    let label = tools::tool_label(&call.name).to_string();
                    let tool_index = this
                        .update(cx, |this, cx| {
                            if generation != this.generation {
                                return 0;
                            }
                            this.status = format!("{} {}…", tr!("正在执行", "Running"), label);
                            let id = this.next_id();
                            this.entries.push(Entry::Tool {
                                id,
                                name: call.name.clone(),
                                arguments: call.arguments.clone(),
                                status: ToolStatus::Running,
                                result: String::new(),
                                summary: tools::argument_preview(&call.name, &call.arguments),
                                duration_ms: 0,
                            });
                            this.scroll_to_bottom();
                            cx.notify();
                            this.entries.len() - 1
                        })
                        .unwrap_or(0);
                    let started = Instant::now();
                    let outcome = if call.name == "load_tools" {
                        this.update(cx, |this, _| this.apply_load_tools(&arguments))
                            .unwrap_or_else(|_| tools::ToolOutcome {
                                content: serde_json::json!({
                                    "ok": false,
                                    "cancelled": true,
                                })
                                .to_string(),
                                is_error: true,
                                summary: tr!("已取消", "Cancelled").to_string(),
                                ..tools::ToolOutcome::default()
                            })
                    } else if !allowed_tools.contains(&call.name) {
                        tools::unloaded_tool_outcome(&call.name)
                    } else {
                        let worker_root = root.clone();
                        let worker_cancel = this
                            .update(cx, |this, _| this.stop.clone())
                            .unwrap_or_else(|_| Arc::new(AtomicBool::new(true)));
                        let worker_name = call.name.clone();
                        let worker_args = arguments.clone();
                        let worker_permission = this
                            .update(cx, |this, _| this.permission)
                            .unwrap_or_default();
                        let worker_session = this
                            .update(cx, |this, _| this.tool_session())
                            .unwrap_or_default();
                        cx.background_executor()
                            .spawn(async move {
                                tools::execute_with_session(
                                    &worker_root,
                                    selected,
                                    &worker_name,
                                    &worker_args,
                                    &worker_cancel,
                                    worker_permission,
                                    &worker_session,
                                )
                            })
                            .await
                    };
                    let duration_ms = started.elapsed().as_millis();
                    let call_id = call.id.clone();
                    let content = if outcome.content.chars().count() > 24000 {
                        let mut text: String = outcome.content.chars().take(24000).collect();
                        text.push_str("\n…[truncated]");
                        text
                    } else {
                        outcome.content.clone()
                    };
                    if outcome.library_changed {
                        any_changed = true;
                    }
                    let todos = outcome.todos.clone();
                    let _ = this.update(cx, |this, cx| {
                        if generation != this.generation {
                            return;
                        }
                        if let Some(entry) = this.entries.get_mut(tool_index) {
                            if let Entry::Tool {
                                status,
                                result,
                                summary,
                                duration_ms: duration,
                                ..
                            } = entry
                            {
                                *status = if outcome.is_error {
                                    ToolStatus::Error
                                } else {
                                    ToolStatus::Ok
                                };
                                *result = content.clone();
                                *summary = outcome.summary.clone();
                                *duration = duration_ms;
                            }
                        }
                        let mut tool_message = ChatMessage::tool(call_id, content);
                        tool_message.duration_ms = Some(duration_ms as u64);
                        this.messages.push(tool_message);
                        this.persist_conversation();
                        if let Some(todos) = todos {
                            this.todos = todos;
                            this.upsert_todo_entry();
                        }
                        this.status = if outcome.is_error {
                            format!("{}：{}", tr!("工具失败", "Tool failed"), outcome.summary)
                        } else {
                            format!("{}：{}", label, outcome.summary)
                        };
                        this.scroll_to_bottom();
                        cx.notify();
                    });
                }
                if any_changed {
                    let _ = this.update(cx, |this, cx| {
                        if generation == this.generation {
                            cx.emit(AgentEvent::LibraryChanged);
                        }
                    });
                }
                if stopped {
                    let _ = this.update(cx, |this, cx| {
                        if generation != this.generation {
                            return;
                        }
                        this.push_notice(tr!("已停止本轮任务。", "This turn was stopped."), false);
                        this.finish_turn();
                        this.running = false;
                        this.finish_automation_run(automation::RunOutcome::Stopped, None, cx);
                        this.status = tr!("已停止", "Stopped").to_string();
                        cx.notify();
                    });
                    break;
                }
                if generation
                    != this
                        .update(cx, |this, _| this.generation)
                        .unwrap_or(generation)
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn push_assistant_step(&mut self, _cx: &mut Context<Self>) {
        let id = self.next_id();
        self.entries.push(Entry::Assistant {
            id,
            reasoning: String::new(),
            text: String::new(),
            streaming: true,
            created_at: self.turn_started_at.or_else(|| Some(now_secs())),
            completed_at: None,
            tool_calls: 0,
        });
    }

    fn reset_assistant_entry(&mut self, index: usize) {
        if let Some(Entry::Assistant {
            reasoning,
            text,
            streaming,
            completed_at,
            tool_calls,
            ..
        }) = self.entries.get_mut(index)
        {
            reasoning.clear();
            text.clear();
            *streaming = true;
            *completed_at = None;
            *tool_calls = 0;
        }
    }

    fn finish_assistant_entry(&mut self, index: usize) {
        if let Some(Entry::Assistant {
            streaming,
            completed_at,
            ..
        }) = self.entries.get_mut(index)
        {
            *streaming = false;
            if completed_at.is_none() {
                *completed_at = Some(now_secs());
            }
        }
    }

    /// Close the live clock and stamp the last assistant step with the turn's
    /// real end time. Tool execution after the final model response is part of
    /// the turn, so this can be later than the response's own completion.
    fn finish_turn(&mut self) {
        let now = now_secs();
        if let Some(Entry::Assistant {
            streaming,
            completed_at,
            ..
        }) = self
            .entries
            .iter_mut()
            .rev()
            .find(|entry| matches!(entry, Entry::Assistant { .. }))
        {
            *streaming = false;
            *completed_at = Some(now);
        }
        if let Some(index) = self
            .messages
            .iter()
            .rposition(|message| message.role == "assistant")
        {
            self.messages[index].completed_at = Some(now);
        }
        self.turn_started = None;
        self.turn_started_at = None;
        self.persist_conversation();
    }

    fn apply_stream_event(
        &mut self,
        generation: u64,
        index: usize,
        event: llm::StreamEvent,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        match event {
            llm::StreamEvent::Reasoning(piece) => {
                if let Some(Entry::Assistant { reasoning, .. }) = self.entries.get_mut(index) {
                    reasoning.push_str(&piece);
                }
            }
            llm::StreamEvent::Content(piece) => {
                if let Some(Entry::Assistant { text, .. }) = self.entries.get_mut(index) {
                    text.push_str(&piece);
                }
            }
        }
        if self.last_scroll.elapsed() > Duration::from_millis(90) {
            self.scroll_to_bottom();
        }
        cx.notify();
    }

    fn apply_assistant_result(
        &mut self,
        index: usize,
        result: &llm::ChatResult,
        completed_at: u64,
    ) {
        if let Some(Entry::Assistant {
            reasoning,
            text,
            streaming,
            completed_at: entry_completed_at,
            tool_calls,
            ..
        }) = self.entries.get_mut(index)
        {
            if !result.reasoning.is_empty() {
                *reasoning = result.reasoning.clone();
            }
            if !result.content.is_empty() {
                *text = result.content.clone();
            }
            *streaming = false;
            *entry_completed_at = Some(completed_at);
            *tool_calls = result.tool_calls.len();
        }
    }

    fn finish_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let message = message.into();
        self.push_notice(message.clone(), true);
        self.finish_turn();
        self.running = false;
        self.finish_automation_run(automation::RunOutcome::Failed, Some(message), cx);
        self.status = tr!("出错", "Error").to_string();
        self.error = None;
        cx.notify();
    }

    fn upsert_todo_entry(&mut self) {
        let id = self.todos.len() as u64;
        if let Some(index) = self.todo_entry {
            if let Some(Entry::Todos { items, .. }) = self.entries.get_mut(index) {
                *items = self.todos.clone();
                return;
            }
        }
        let id = self.next_id().max(id);
        self.entries.push(Entry::Todos {
            id,
            items: self.todos.clone(),
        });
        self.todo_entry = Some(self.entries.len() - 1);
        self.scroll_to_bottom();
    }

    // -----------------------------------------------------------------------
    // Provider management

    fn open_provider_form(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.model_menu = false;
        self.context_limit_form = None;
        self.settings_error = None;
        let provider = index.and_then(|index| self.config.providers.get(index));
        let (name, base_url, api_format, models, disabled_models) = provider
            .map(|provider| {
                (
                    provider.name.clone(),
                    provider.base_url.clone(),
                    provider.api_format,
                    provider.models.clone(),
                    provider.disabled_models.clone(),
                )
            })
            .unwrap_or_default();
        let name_input = cx.new(|cx| {
            TextInput::with_content(tr!("供应商名称，如 mavis", "Provider name"), name, cx)
        });
        let base_input =
            cx.new(|cx| TextInput::with_content("https://api.example.com/v1", base_url, cx));
        let key_input = cx.new(|cx| {
            let placeholder = if index.is_some() {
                tr!(
                    "留空则保持现有密钥，输入新值则替换",
                    "Leave blank to keep the saved key"
                )
            } else {
                tr!("API Key（本地服务可留空）", "API key")
            };
            let mut input = TextInput::with_content(placeholder, "", cx);
            input.set_masked(true, cx);
            input
        });
        let models_input = cx.new(|cx| {
            TextInput::with_content(
                tr!("模型 ID，如 deepseek-chat", "Model id, e.g. deepseek-chat"),
                "",
                cx,
            )
        });
        self.provider_form = Some(ProviderForm {
            editing: index,
            name: name_input,
            base_url: base_input,
            api_format,
            api_key: key_input,
            models,
            disabled_models,
            model_input: models_input,
            error: None,
        });
        cx.notify();
    }

    fn save_provider_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.provider_form else {
            return;
        };
        let editing = form.editing;
        let name = form.name.read(cx).content().trim().to_string();
        let base_url = form.base_url.read(cx).content().trim().to_string();
        let api_format = form.api_format;
        let api_key = form.api_key.read(cx).content().trim().to_string();
        let models = config::normalize_model_ids(form.models.iter().cloned());
        let disabled_models = config::normalize_model_ids(form.disabled_models.iter().cloned())
            .into_iter()
            .filter(|model| models.contains(model))
            .collect::<Vec<_>>();
        if name.is_empty() {
            self.set_form_error(tr!("请填写供应商名称", "Provider name is required"), cx);
            return;
        }
        if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
            self.set_form_error(
                tr!(
                    "Base URL 必须以 http:// 或 https:// 开头",
                    "Base URL must start with http:// or https://"
                ),
                cx,
            );
            return;
        }
        if models.is_empty() {
            self.set_form_error(
                tr!("请至少填写一个模型 ID", "Add at least one model id"),
                cx,
            );
            return;
        }
        if let Some(index) = editing {
            if let Some(provider) = self.config.providers.get_mut(index) {
                provider.name = name;
                provider.base_url = base_url.trim_end_matches('/').to_string();
                provider.api_format = api_format;
                if !api_key.is_empty() {
                    provider.api_key = api_key;
                }
                provider.models = models;
                provider.disabled_models = disabled_models;
                provider.prune_model_state();
            }
        } else {
            let id = self.config.new_provider_id(&name);
            self.config.providers.push(config::ProviderConfig {
                id,
                name,
                base_url: base_url.trim_end_matches('/').to_string(),
                api_format,
                api_key,
                models,
                disabled_models,
                context_limits: Default::default(),
                enabled: true,
            });
        }
        self.config.ensure_active();
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.provider_form = None;
                self.prune_model_tests();
                self.settings_error = None;
                self.settings_notice = Some(tr!("供应商已保存", "Provider saved").to_string());
                self.status = tr!("就绪", "Ready").to_string();
            }
            Err(error) => {
                self.set_form_error(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
                return;
            }
        }
        cx.notify();
    }

    fn add_provider_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.provider_form else {
            return;
        };
        let raw = form.model_input.read(cx).content().to_string();
        if raw.trim().is_empty() {
            form.error = Some(tr!("请填写模型 ID", "Enter a model id").to_string());
            cx.notify();
            return;
        }
        let mut added = false;
        for model in raw.split([',', ';', '\n']) {
            added |= config::push_model_id(&mut form.models, model);
        }
        if added {
            form.model_input
                .update(cx, |input, cx| input.clear(window, cx));
            form.error = None;
        } else {
            form.error = Some(tr!("该模型已在列表中", "That model is already listed").to_string());
        }
        cx.notify();
    }

    fn remove_provider_model(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.provider_form {
            if index < form.models.len() {
                let model = form.models.remove(index);
                form.disabled_models.retain(|current| current != &model);
                form.error = None;
            }
        }
        cx.notify();
    }

    fn set_provider_form_api_format(&mut self, format: config::ApiFormat, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.provider_form {
            form.api_format = format;
            form.error = None;
        }
        cx.notify();
    }

    fn toggle_provider_form_model(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.provider_form {
            if let Some(model) = form.models.get(index).cloned() {
                if let Some(position) = form
                    .disabled_models
                    .iter()
                    .position(|current| current == &model)
                {
                    form.disabled_models.remove(position);
                } else {
                    form.disabled_models.push(model);
                }
                form.error = None;
            }
        }
        cx.notify();
    }

    fn set_form_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.provider_form {
            form.error = Some(message.into());
        }
        cx.notify();
    }

    fn delete_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(provider) = self.config.providers.get(index) else {
            return;
        };
        let id = provider.id.clone();
        let editing = self.provider_form.as_ref().and_then(|form| form.editing);
        self.config.remove_provider(&id);
        if let Some(editing) = editing {
            if editing == index {
                self.provider_form = None;
            } else if editing > index {
                if let Some(form) = &mut self.provider_form {
                    form.editing = Some(editing - 1);
                }
            }
        }
        if self
            .context_limit_form
            .as_ref()
            .is_some_and(|form| form.provider_id == id)
        {
            self.context_limit_form = None;
        }
        self.model_test_running
            .retain(|(provider_id, _)| provider_id != &id);
        self.model_test_tasks
            .retain(|(provider_id, _), _| provider_id != &id);
        if self
            .model_feedback
            .as_ref()
            .is_some_and(|feedback| feedback.provider_id == id)
        {
            self.model_feedback = None;
            self.model_feedback_task = None;
        }
        if let Err(error) = config::save_agent(&self.config) {
            self.settings_error = Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
        } else {
            self.settings_notice = Some(tr!("供应商已删除", "Provider removed").to_string());
        }
        cx.notify();
    }

    fn toggle_platform_import(&mut self, cx: &mut Context<Self>) {
        self.platform_import_open = !self.platform_import_open;
        if self.platform_import_open {
            self.platform_scans = platform_import::scan_all();
            self.settings_error = None;
        }
        cx.notify();
    }

    fn import_platform(&mut self, platform: platform_import::Platform, cx: &mut Context<Self>) {
        let scan = platform_import::scan(platform);
        self.import_platform_scans(vec![scan], cx);
    }

    fn import_all_platforms(&mut self, cx: &mut Context<Self>) {
        self.import_platform_scans(platform_import::scan_all(), cx);
    }

    fn import_platform_scans(
        &mut self,
        scans: Vec<platform_import::PlatformScan>,
        cx: &mut Context<Self>,
    ) {
        let previous = self.config.clone();
        let mut added = 0;
        let mut updated = 0;
        let mut notes = Vec::new();
        let mut errors = Vec::new();
        let mut platforms = 0;
        for scan in &scans {
            if let Some(error) = &scan.error {
                errors.push(error.clone());
            }
            if scan.providers.is_empty() {
                continue;
            }
            let report = platform_import::import_scan_into(&mut self.config, scan);
            if report.total() > 0 {
                platforms += 1;
            }
            added += report.added;
            updated += report.updated;
            notes.extend(report.notes);
        }
        if added + updated == 0 {
            self.platform_scans = scans;
            self.settings_notice = None;
            self.settings_error = Some(if errors.is_empty() {
                tr!(
                    "没有找到可导入的供应商配置",
                    "No importable provider configuration found"
                )
                .to_string()
            } else {
                errors.join("；")
            });
            cx.notify();
            return;
        }
        if !self.persist_agent_settings() {
            self.config = previous;
            cx.notify();
            return;
        }
        self.prune_model_tests();
        self.refresh_route_status();
        self.platform_scans = platform_import::scan_all();
        let mut message = format!(
            "{} {} {}（{} {}，{} {}）",
            tr!("已从", "Imported"),
            platforms,
            tr!("个平台导入", "platform(s)"),
            tr!("新增", "new"),
            added,
            tr!("更新", "updated"),
            updated
        );
        if !notes.is_empty() {
            message.push_str(&format!("；{} {}", notes.len(), tr!("条提示", "note(s)")));
        }
        self.settings_notice = Some(message);
        self.settings_error = if errors.is_empty() {
            None
        } else {
            Some(errors.join("；"))
        };
        cx.notify();
    }

    fn select_model(&mut self, provider_id: &str, model: &str, cx: &mut Context<Self>) {
        self.config.set_active(provider_id, model);
        if let Err(error) = config::save_agent(&self.config) {
            self.error = Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
        }
        self.context_limit_form = None;
        self.model_menu = false;
        self.status = tr!("就绪", "Ready").to_string();
        cx.notify();
    }

    /// Apply a permission mode chosen from the composer menu. Full access goes
    /// through the risk confirmation first; the other modes switch directly.
    fn choose_permission(&mut self, mode: permissions::PermissionMode, cx: &mut Context<Self>) {
        self.permission_menu = false;
        if mode == permissions::PermissionMode::FullAccess
            && self.permission != permissions::PermissionMode::FullAccess
        {
            self.permission_confirm = true;
            self.permission_acknowledged = false;
        } else {
            self.permission = mode;
            self.permission_confirm = false;
            self.permission_acknowledged = false;
        }
        cx.notify();
    }

    fn enable_full_access(&mut self, cx: &mut Context<Self>) {
        self.permission = permissions::PermissionMode::FullAccess;
        self.permission_confirm = false;
        self.permission_acknowledged = false;
        cx.notify();
    }

    fn open_context_limit_form(&mut self, provider_id: &str, model: &str, cx: &mut Context<Self>) {
        let Some(provider) = self
            .config
            .providers
            .iter()
            .find(|provider| provider.id == provider_id)
        else {
            return;
        };
        let limit = provider
            .context_limit_for(model)
            .unwrap_or(DEFAULT_CONTEXT_LIMIT);
        let input = cx.new(|cx| {
            TextInput::with_content(
                tr!("如 128000 或 128k", "e.g. 128000 or 128k"),
                limit.to_string(),
                cx,
            )
        });
        self.provider_form = None;
        self.context_limit_form = Some(ContextLimitForm {
            provider_id: provider_id.to_string(),
            model: model.to_string(),
            input,
            error: None,
        });
        cx.notify();
    }

    fn save_context_limit_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.context_limit_form else {
            return;
        };
        let provider_id = form.provider_id.clone();
        let model = form.model.clone();
        let raw = form.input.read(cx).content().to_string();
        let limit = match parse_context_limit(&raw) {
            Ok(limit) => limit,
            Err(message) => {
                if let Some(form) = &mut self.context_limit_form {
                    form.error = Some(message);
                }
                cx.notify();
                return;
            }
        };
        let Some(provider) = self
            .config
            .providers
            .iter_mut()
            .find(|provider| provider.id == provider_id)
        else {
            return;
        };
        provider.set_context_limit(&model, limit);
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.context_limit_form = None;
                self.settings_error = None;
                self.settings_notice = Some(format!(
                    "{} {} · {} tokens",
                    tr!("上下文长度已更新", "Context window updated"),
                    model,
                    format_tokens(limit)
                ));
            }
            Err(error) => {
                if let Some(form) = &mut self.context_limit_form {
                    form.error = Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
                }
            }
        }
        cx.notify();
    }

    fn clear_context_limit(&mut self, provider_id: &str, model: &str, cx: &mut Context<Self>) {
        if let Some(provider) = self
            .config
            .providers
            .iter_mut()
            .find(|provider| provider.id == provider_id)
        {
            provider.clear_context_limit(model);
        }
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.context_limit_form = None;
                self.settings_error = None;
                self.settings_notice = Some(format!(
                    "{} {} · {} tokens",
                    tr!("已恢复默认上下文长度", "Restored default context window"),
                    model,
                    format_tokens(DEFAULT_CONTEXT_LIMIT)
                ));
            }
            Err(error) => {
                self.settings_error =
                    Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
            }
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Provider state changes

    fn refresh_route_status(&mut self) {
        self.status = if self.config.active_route().is_some() {
            tr!("就绪", "Ready").to_string()
        } else {
            tr!("尚未配置模型", "No model configured").to_string()
        };
    }

    /// Drop in-flight probes and feedback that no longer belong to a provider
    /// or model.
    fn prune_model_tests(&mut self) {
        let valid: Vec<(String, String)> = self
            .config
            .providers
            .iter()
            .flat_map(|provider| {
                provider
                    .models
                    .iter()
                    .map(move |model| (provider.id.clone(), model.clone()))
            })
            .collect();
        self.model_test_running.retain(|key| valid.contains(key));
        self.model_test_tasks.retain(|key, _| valid.contains(key));
        if self.model_feedback.as_ref().is_some_and(|feedback| {
            !valid.contains(&(feedback.provider_id.clone(), feedback.model.clone()))
        }) {
            self.model_feedback = None;
            self.model_feedback_task = None;
        }
    }

    fn set_provider_enabled(&mut self, provider_id: &str, enabled: bool, cx: &mut Context<Self>) {
        let Some(index) = self
            .config
            .providers
            .iter()
            .position(|provider| provider.id == provider_id)
        else {
            return;
        };
        if self.config.providers[index].enabled == enabled {
            return;
        }
        let name = self.config.providers[index].name.clone();
        self.config.providers[index].enabled = enabled;
        self.config.ensure_active();
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.settings_error = None;
                self.settings_notice = Some(if enabled {
                    format!("{} {name}", tr!("已启用供应商", "Provider enabled"))
                } else {
                    format!("{} {name}", tr!("已停用供应商", "Provider disabled"))
                });
                self.refresh_route_status();
            }
            Err(error) => {
                self.config.providers[index].enabled = !enabled;
                self.config.ensure_active();
                self.settings_error =
                    Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
            }
        }
        cx.notify();
    }

    fn set_model_enabled(
        &mut self,
        provider_id: &str,
        model: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .config
            .providers
            .iter()
            .position(|provider| provider.id == provider_id)
        else {
            return;
        };
        if self.config.providers[index].model_enabled(model) == enabled {
            return;
        }
        self.config.providers[index].set_model_enabled(model, enabled);
        self.config.ensure_active();
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.settings_error = None;
                self.settings_notice = Some(if enabled {
                    format!("{} {model}", tr!("已启用模型", "Model enabled"))
                } else {
                    format!("{} {model}", tr!("已停用模型", "Model disabled"))
                });
                self.refresh_route_status();
            }
            Err(error) => {
                self.config.providers[index].set_model_enabled(model, !enabled);
                self.config.ensure_active();
                self.settings_error =
                    Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
            }
        }
        cx.notify();
    }

    fn test_model_connection(&mut self, provider_id: &str, model: &str, cx: &mut Context<Self>) {
        let key = (provider_id.to_string(), model.to_string());
        if self.model_test_running.contains(&key) {
            return;
        }
        let Some(provider) = self.config.provider(provider_id) else {
            return;
        };
        if !provider.enabled || !provider.models.iter().any(|candidate| candidate == model) {
            return;
        }
        let (provider_name, endpoint, api_key, api_format) = (
            provider.name.clone(),
            provider.endpoint(),
            provider.api_key.clone(),
            provider.api_format,
        );
        let model_id = model.to_string();
        let feedback_provider_id = provider_id.to_string();
        let feedback_id = self.next_id();
        self.model_test_running.insert(key.clone());
        self.model_feedback = Some(ModelFeedback {
            id: feedback_id,
            provider_id: feedback_provider_id.clone(),
            provider: provider_name.clone(),
            model: model_id.clone(),
            kind: ModelFeedbackKind::Pending,
        });
        // Drop the previous expiry so an older toast cannot clear this one.
        self.model_feedback_task = None;
        self.settings_error = None;
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let request_provider = provider_name.clone();
            let request_model = model_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match api_format {
                        config::ApiFormat::Openai => llm::test_connection(
                            &request_provider,
                            &endpoint,
                            &api_key,
                            &request_model,
                        ),
                        config::ApiFormat::Anthropic => llm::test_connection_anthropic(
                            &request_provider,
                            &endpoint,
                            &api_key,
                            &request_model,
                        ),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.model_test_running.remove(&key);
                let (kind, duration) = match result {
                    // ZCode does not surface the round-trip latency: the row
                    // returns to its normal state and the result expires.
                    Ok(_) => (ModelFeedbackKind::Success, 3_500),
                    Err(error) => (ModelFeedbackKind::Failed(format!("{error:#}")), 8_000),
                };
                this.model_feedback = Some(ModelFeedback {
                    id: feedback_id,
                    provider_id: feedback_provider_id,
                    provider: provider_name,
                    model: model_id,
                    kind,
                });
                let timer = cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(duration))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this
                            .model_feedback
                            .as_ref()
                            .is_some_and(|feedback| feedback.id == feedback_id)
                        {
                            this.model_feedback = None;
                            cx.notify();
                        }
                    });
                });
                this.model_feedback_task = Some(timer);
                cx.notify();
            });
        });
        self.model_test_tasks
            .insert((provider_id.to_string(), model.to_string()), task);
    }

    // -----------------------------------------------------------------------
    // Sidebar rendering

    fn provider_label(&self) -> String {
        if self.config.engine.is_host() {
            self.config.engine.label().to_string()
        } else if let Some((provider, model)) = self.config.active_route() {
            format!("{} · {}", provider.name, model)
        } else {
            tr!("未配置模型", "No model").to_string()
        }
    }

    fn header(&mut self, cx: &mut Context<Self>) -> Div {
        div()
            .h(theme::TAB_BAR_H)
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .text_size(theme::ui_text(11.5))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(tr!("Agent", "Agent")),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("agent-history")
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("历史对话", "Chat history")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_menu = !this.history_menu;
                        this.model_menu = false;
                        this.permission_menu = false;
                        this.slash_menu = None;
                        cx.notify();
                    }))
                    .child(ui::icon("clock", 12., theme::colors().muted)),
            )
            .child(
                div()
                    .id("agent-settings")
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("Agent 设置", "Agent settings")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.model_menu = false;
                        this.permission_menu = false;
                        this.history_menu = false;
                        cx.emit(AgentEvent::OpenModels);
                    }))
                    .child(ui::icon("settings", 12., theme::colors().muted)),
            )
            .child(
                div()
                    .id("agent-new-chat")
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("新对话", "New chat")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.new_chat(window, cx);
                    }))
                    .child(ui::icon("plus", 12., theme::colors().muted)),
            )
            .child(
                div()
                    .id("close-agent-panel")
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("折叠右侧边栏", "Collapse right sidebar")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentEvent::CloseSidebar);
                    }))
                    .child(ui::icon("chevron-right", 11., theme::colors().muted)),
            )
    }

    fn empty_state(&mut self, cx: &mut Context<Self>) -> Div {
        let suggestions = [
            (
                tr!(
                    "找 30 篇 LLM 经典论文并补齐元数据",
                    "Find 30 classic LLM papers and enrich their metadata"
                ),
                "请在我指定的书库文件夹中找 30 篇 LLM 领域的经典论文（按引用量排序），导入并补齐标题、作者、年份、venue、DOI 和摘要，统一打上 LLM 与 classics 标签。每批完成后汇报进度，最后核对数量。",
            ),
            (
                tr!(
                    "总结当前论文并写一篇笔记",
                    "Summarize the open paper into a note"
                ),
                "请读取当前打开的论文，写一篇中文总结笔记（一句话结论、研究问题、方法、关键结果、局限、关联工作），追加到 notes.md，并补充缺失的元数据。",
            ),
            (
                tr!("检查书库缺失的 DOI 与年份", "Audit missing DOIs and years"),
                "请检查书库中缺少 DOI、年份或作者条目的文献，先用 web 检索核实，再逐条补齐。不要编造信息，无法确认的列出来让我决定。",
            ),
        ];
        let mut block = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .py(px(26.))
            .px(px(8.))
            .child(
                div()
                    .size(px(44.))
                    .rounded(px(12.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon("sparkles", 21., theme::colors().accent)),
            )
            .child(
                div()
                    .text_size(theme::ui_text(13.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(tr!("整理你的文献库", "Curate your library")),
            )
            .child(
                div()
                    .max_w(px(300.))
                    .text_size(theme::ui_text(10.))
                    .line_height(theme::ui_text(16.))
                    .text_color(rgb(theme::colors().muted))
                    .text_center()
                    .child(tr!(
                        "检索、下载、导入、补元数据、写笔记。每一步都会显示工具调用和结果。",
                        "Search, download, import, enrich metadata and write notes. Every tool call is shown."
                    )),
            );
        if self.config.active_route().is_none() {
            block = block.child(
                div()
                    .id("agent-open-settings")
                    .mt(px(4.))
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentEvent::OpenModels);
                    }))
                    .child(ui::icon("settings", 12., theme::colors().bg))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("配置模型", "Configure models")),
                    ),
            );
        }
        for (title, prompt) in suggestions {
            let prompt = prompt.to_string();
            block = block.child(
                div()
                    .id(ElementId::Name(format!("agent-suggestion-{title}").into()))
                    .w_full()
                    .max_w(px(320.))
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .border_color(rgb(theme::colors().accent))
                            .bg(rgb(theme::colors().hover))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.input
                            .update(cx, |input, cx| input.set_value(prompt.clone(), window, cx));
                        this.focus_composer(window, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().text))
                            .child(title),
                    ),
            );
        }
        block
    }

    fn render_user_entry(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Entry::User { id, text, .. } = &self.entries[index] else {
            return div().into_any_element();
        };
        let entry_id = *id;
        let editing = self.editing_entry == Some(entry_id);
        let copy_text = text.clone();
        let edit_text = text.clone();
        let mut bubble = div()
            .max_w(px(310.))
            .min_w(px(0.))
            .px(px(11.))
            .py(px(8.))
            .rounded(px(11.))
            .bg(rgb(theme::colors().selection))
            .border_1()
            .border_color(rgb(if editing {
                theme::colors().accent
            } else {
                theme::colors().selection_hover
            }))
            .text_size(theme::ui_text(11.))
            .line_height(theme::ui_text(17.))
            .text_color(rgb(theme::colors().text_strong))
            .overflow_hidden()
            .child(wrap_long_lines(text, 44));
        if editing {
            bubble = bubble.opacity(0.82);
        }
        let mut actions = div()
            .flex()
            .items_center()
            .gap_1()
            .pr(px(2.))
            .child(copy_icon_button(
                format!("agent-copy-user-{entry_id}"),
                copy_text,
                tr!("复制", "Copy"),
                cx,
            ));
        if !self.running {
            actions = actions.child(
                div()
                    .id(ElementId::Name(
                        format!("agent-edit-user-{entry_id}").into(),
                    ))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("编辑并重新发送", "Edit and resend")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.begin_user_edit(entry_id, edit_text.clone(), window, cx);
                    }))
                    .child(ui::icon("pencil", 10., theme::colors().faint)),
            );
        }
        div()
            .w_full()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .child(bubble)
            .child(actions)
            .into_any_element()
    }

    fn assistant_actions(
        &self,
        id: u64,
        text: &str,
        completed_at: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .pt(px(2.));
        if let Some(time) = format_completion_time(completed_at) {
            row = row.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(format!("{} {}", tr!("完成于", "Completed"), time)),
            );
        }
        row.child(copy_icon_button(
            format!("agent-copy-assistant-{id}"),
            text.to_string(),
            tr!("复制", "Copy"),
            cx,
        ))
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_entry = None;
        self.editing_message_index = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_composer(window, cx);
        cx.notify();
    }

    fn begin_user_edit(
        &mut self,
        entry_id: u64,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running {
            return;
        }
        let message_index = self
            .entries
            .iter()
            .take_while(|entry| entry.id() != entry_id)
            .filter(|entry| matches!(entry, Entry::User { .. }))
            .count();
        self.editing_entry = Some(entry_id);
        self.editing_message_index = Some(message_index);
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
        });
        self.focus_composer(window, cx);
        cx.notify();
    }

    fn turn_ranges(&self) -> Vec<TurnRange> {
        let starts = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| matches!(entry, Entry::User { .. }).then_some(index))
            .collect::<Vec<_>>();
        starts
            .iter()
            .enumerate()
            .map(|(position, start)| TurnRange {
                start: *start,
                end: starts
                    .get(position + 1)
                    .copied()
                    .unwrap_or(self.entries.len()),
            })
            .collect()
    }

    fn last_user_index(&self) -> Option<usize> {
        self.entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::User { .. }))
    }

    fn turn_duration_ms(&self, turn: TurnRange, running: bool) -> Option<u128> {
        if running {
            return self
                .turn_started
                .map(|started| started.elapsed().as_millis());
        }
        let Entry::User {
            created_at: Some(started),
            ..
        } = &self.entries[turn.start]
        else {
            return None;
        };
        let completed = self.entries[turn.start + 1..turn.end]
            .iter()
            .rev()
            .find_map(|entry| match entry {
                Entry::Assistant { completed_at, .. } => *completed_at,
                _ => None,
            })?;
        Some((completed.saturating_sub(*started) as u128) * 1_000)
    }

    fn final_assistant_index(&self, turn: TurnRange) -> Option<usize> {
        let mut last_text = None;
        let mut last_final = None;
        for index in turn.start + 1..turn.end {
            if let Entry::Assistant {
                text, tool_calls, ..
            } = &self.entries[index]
                && !text.trim().is_empty()
            {
                last_text = Some(index);
                if *tool_calls == 0 {
                    last_final = Some(index);
                }
            }
        }
        last_final.or(last_text)
    }

    /// One user turn, modelled after ZCode's `ConversationSegment`:
    /// `workStatus` becomes the "worked for" header, intermediate reasoning
    /// and tool rows are the collapsible `assistantHistory`, and the final
    /// assistant text stays outside that fold. User rows keep copy/edit; the
    /// assistant row keeps copy and completion time.
    fn render_turn(&self, turn: TurnRange, cx: &mut Context<Self>) -> Div {
        let user_id = self.entries[turn.start].id();
        let running = self.running && self.last_user_index() == Some(turn.start);
        let final_assistant = self.final_assistant_index(turn);
        let has_work = (turn.start + 1..turn.end).any(|index| match &self.entries[index] {
            Entry::Tool { .. } | Entry::Todos { .. } => true,
            Entry::Assistant {
                reasoning, text, ..
            } => {
                Some(index) != final_assistant
                    && (!reasoning.trim().is_empty() || !text.trim().is_empty())
            }
            _ => false,
        });
        // ZCode keeps the running turn, interrupted/failed turns, and turns
        // that contain only work (no final answer) expanded. A completed turn
        // with an answer starts folded.
        let force_open = (turn.start + 1..turn.end)
            .any(|index| matches!(self.entries[index], Entry::Notice { .. }));
        let default_open = final_assistant.is_none() && has_work;
        let expanded =
            running || force_open || default_open || self.expanded_turns.contains(&user_id);
        let can_toggle = !running && !force_open && !default_open;
        let duration = self.turn_duration_ms(turn, running);
        let mut container = div().w_full().min_w(px(0.)).flex().flex_col().gap_2();
        container = container.child(self.render_entry(turn.start, false, cx));

        let label = if running {
            match duration {
                Some(duration) => format!(
                    "{} {}",
                    tr!("工作中", "Working for"),
                    format_work_duration(duration)
                ),
                None => tr!("工作中", "Working").to_string(),
            }
        } else if let Some(duration) = duration {
            format!(
                "{} {}",
                tr!("已工作", "Worked for"),
                format_work_duration(duration)
            )
        } else {
            tr!("本轮对话", "This turn").to_string()
        };
        let mut header = div()
            .id(ElementId::Name(format!("agent-turn-head-{user_id}").into()))
            .w_full()
            .min_w(px(0.))
            .flex()
            .items_center()
            .gap_2()
            .pb(px(5.))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft));
        if running {
            header = header
                .child(
                    div()
                        .size(px(6.))
                        .rounded(px(3.))
                        .bg(rgb(theme::colors().accent)),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().accent))
                        .child(label),
                );
        } else {
            if can_toggle {
                header = header
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.78))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded_turns.insert(user_id) {
                            this.expanded_turns.remove(&user_id);
                        }
                        cx.notify();
                    }))
                    .child(ui::icon(
                        if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        9.,
                        theme::colors().faint,
                    ));
            }
            header = header.child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(theme::ui_text(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(label),
            );
        }
        container = container.child(header);

        for index in turn.start + 1..turn.end {
            let is_final = Some(index) == final_assistant;
            let show = expanded || is_final || matches!(self.entries[index], Entry::Notice { .. });
            if show {
                container = container.child(self.render_entry(index, is_final, cx));
            }
        }
        container
    }

    fn render_entry(
        &self,
        index: usize,
        final_assistant: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.entries[index];
        let id = entry.id();
        match entry {
            Entry::User { .. } => self.render_user_entry(index, cx),
            Entry::Assistant {
                reasoning,
                text,
                streaming,
                completed_at,
                ..
            } => {
                if reasoning.is_empty() && text.is_empty() && !*streaming {
                    return div().into_any_element();
                }
                let expanded = self.expanded_reasoning.contains(&id);
                let mut block = div()
                    .id(ElementId::Name(format!("agent-assistant-{id}").into()))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1();
                if !reasoning.is_empty() {
                    let preview: String = reasoning
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(110)
                        .collect();
                    block = block.child(
                        div()
                            .id(ElementId::Name(format!("agent-reason-{id}").into()))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px(px(2.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.expanded_reasoning.insert(id) {
                                    this.expanded_reasoning.remove(&id);
                                }
                                cx.notify();
                            }))
                            .child(ui::icon(
                                if expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                9.,
                                theme::colors().faint,
                            ))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(if *streaming {
                                        tr!("思考中…", "Thinking…").to_string()
                                    } else {
                                        tr!("思考过程", "Reasoning").to_string()
                                    }),
                            )
                            .when(!expanded, |row| {
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(theme::ui_text(9.))
                                        .text_color(rgb(theme::colors().faint))
                                        .child(preview),
                                )
                            }),
                    );
                    if expanded {
                        block = block.child(
                            div()
                                .w_full()
                                .p(px(8.))
                                .rounded(px(6.))
                                .bg(rgb(theme::colors().panel_alt))
                                .border_1()
                                .border_color(rgb(theme::colors().border_soft))
                                .min_w(px(0.))
                                .overflow_hidden()
                                .text_size(theme::ui_text(9.5))
                                .line_height(theme::ui_text(15.))
                                .text_color(rgb(theme::colors().muted))
                                .child(wrap_long_lines(reasoning, 64)),
                        );
                    }
                }
                if !text.is_empty() {
                    let dark = !theme::is_light_mode();
                    let style = TextViewStyle {
                        paragraph_gap: rems(0.45),
                        heading_base_font_size: theme::ui_text(14.),
                        highlight_theme: if dark {
                            HighlightTheme::default_dark()
                        } else {
                            HighlightTheme::default_light()
                        },
                        is_dark: dark,
                        ..Default::default()
                    };
                    block = block.child(
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(11.5))
                            .line_height(theme::ui_text(18.))
                            .child(
                                TextView::markdown(
                                    ElementId::Name(format!("agent-md-{id}").into()),
                                    SharedString::from(sidebar_markdown(text)),
                                )
                                .selectable(true)
                                .style(style),
                            ),
                    );
                } else if *streaming {
                    block = block.child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child("…"),
                    );
                }
                if final_assistant && !text.is_empty() {
                    block = block.child(self.assistant_actions(id, text, *completed_at, cx));
                }
                block.into_any_element()
            }
            Entry::Tool {
                name,
                arguments,
                status,
                result,
                summary,
                duration_ms,
                ..
            } => {
                let running = *status == ToolStatus::Running;
                let is_error = *status == ToolStatus::Error;
                let expanded = !self.collapsed_tools.contains(&id)
                    && (self.expanded_tools.contains(&id) || is_error);
                let color = tools::status_color(is_error, running);
                let status_label = match status {
                    ToolStatus::Running => tr!("运行中", "Running"),
                    ToolStatus::Ok => tr!("完成", "Done"),
                    ToolStatus::Error => tr!("失败", "Failed"),
                };
                let mut card = div()
                    .id(ElementId::Name(format!("agent-tool-{id}").into()))
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(if running {
                        theme::colors().accent
                    } else if is_error {
                        theme::colors().red
                    } else {
                        theme::colors().border_soft
                    }))
                    .overflow_hidden()
                    .child(
                        div()
                            .id(ElementId::Name(format!("agent-tool-head-{id}").into()))
                            .h(px(30.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(8.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if expanded {
                                    this.collapsed_tools.insert(id);
                                    this.expanded_tools.remove(&id);
                                } else {
                                    this.collapsed_tools.remove(&id);
                                    this.expanded_tools.insert(id);
                                }
                                cx.notify();
                            }))
                            .child(div().size(px(6.)).rounded(px(3.)).bg(rgb(color)))
                            .child(ui::icon(tool_icon(name), 10., color))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme::ui_text(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text))
                                    .child(tools::tool_label(name)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(summary.clone()),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(color))
                                    .child(if *duration_ms > 0 {
                                        format!(
                                            "{} · {}",
                                            status_label,
                                            format_tool_duration(*duration_ms)
                                        )
                                    } else {
                                        status_label.to_string()
                                    }),
                            )
                            .child(ui::icon(
                                if expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                9.,
                                theme::colors().faint,
                            )),
                    );
                if expanded {
                    let pretty_args = serde_json::from_str::<serde_json::Value>(arguments)
                        .ok()
                        .and_then(|value| serde_json::to_string_pretty(&value).ok())
                        .unwrap_or_else(|| arguments.clone());
                    let pretty_result = serde_json::from_str::<serde_json::Value>(result)
                        .ok()
                        .and_then(|value| serde_json::to_string_pretty(&value).ok())
                        .unwrap_or_else(|| result.clone());
                    card = card
                        .child(ui::divider())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .p(px(8.))
                                .child(ui::section_label("ARGS"))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .text_size(theme::ui_text(8.5))
                                        .line_height(theme::ui_text(13.))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(theme::colors().muted))
                                        .child(wrap_long_lines(&truncate(&pretty_args, 1600), 64)),
                                ),
                        )
                        .when(!result.is_empty(), |card| {
                            card.child(ui::divider()).child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(ui::section_label("RESULT"))
                                            .child(div().flex_1())
                                            .child(copy_icon_button(
                                                format!("agent-tool-copy-{id}"),
                                                result.clone(),
                                                tr!("复制结果", "Copy result"),
                                                cx,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w(px(0.))
                                            .overflow_hidden()
                                            .text_size(theme::ui_text(8.5))
                                            .line_height(theme::ui_text(13.))
                                            .font_family(theme::MONO)
                                            .text_color(rgb(if is_error {
                                                theme::colors().red
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(wrap_long_lines(
                                                &truncate(&pretty_result, 2600),
                                                64,
                                            )),
                                    ),
                            )
                        });
                }
                card.into_any_element()
            }
            Entry::Todos { items, .. } => {
                let completed = items
                    .iter()
                    .filter(|todo| todo.status == TodoStatus::Completed)
                    .count();
                let mut card = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p(px(8.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("check", 10., theme::colors().green))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("任务清单", "Task list")),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(format!("{completed}/{}", items.len())),
                            ),
                    );
                for todo in items {
                    let marker: AnyElement = match todo.status {
                        TodoStatus::Completed => {
                            ui::icon("check", 9., theme::colors().green).into_any_element()
                        }
                        TodoStatus::InProgress => {
                            ui::icon("clock", 9., theme::colors().accent).into_any_element()
                        }
                        TodoStatus::Pending => div()
                            .mt(px(2.))
                            .size(px(7.))
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(rgb(theme::colors().faint))
                            .into_any_element(),
                    };
                    card = card.child(
                        div().flex().items_start().gap_2().child(marker).child(
                            div()
                                .flex_1()
                                .text_size(theme::ui_text(9.5))
                                .line_height(theme::ui_text(14.))
                                .text_color(rgb(if todo.status == TodoStatus::Completed {
                                    theme::colors().faint
                                } else {
                                    theme::colors().text
                                }))
                                .child(todo.content.clone()),
                        ),
                    );
                }
                card.into_any_element()
            }
            Entry::Notice { id, text, is_error } => div()
                .w_full()
                .min_w(px(0.))
                .flex()
                .items_start()
                .gap_2()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(rgb(if *is_error {
                    theme::colors().warning_bg
                } else {
                    theme::colors().panel_alt
                }))
                .border_1()
                .border_color(rgb(if *is_error {
                    theme::colors().warning_border
                } else {
                    theme::colors().border_soft
                }))
                .child(ui::icon(
                    if *is_error { "info" } else { "check" },
                    10.,
                    if *is_error {
                        theme::colors().red
                    } else {
                        theme::colors().green
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_size(theme::ui_text(9.5))
                        .line_height(theme::ui_text(14.))
                        .text_color(rgb(if *is_error {
                            theme::colors().red
                        } else {
                            theme::colors().muted
                        }))
                        .child(wrap_long_lines(text, 64)),
                )
                .child(copy_icon_button(
                    format!("agent-notice-copy-{id}"),
                    text.clone(),
                    tr!("复制", "Copy"),
                    cx,
                ))
                .into_any_element(),
        }
    }

    fn transcript(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut list = div()
            .id("agent-transcript")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(9.));
        if self.entries.is_empty() && !self.running {
            list = list.child(self.empty_state(cx));
        }
        let ranges = self.turn_ranges();
        let mut cursor = 0;
        for turn in ranges {
            while cursor < turn.start {
                list = list.child(self.render_entry(cursor, false, cx));
                cursor += 1;
            }
            list = list.child(self.render_turn(turn, cx));
            cursor = turn.end;
        }
        while cursor < self.entries.len() {
            list = list.child(self.render_entry(cursor, false, cx));
            cursor += 1;
        }
        if self.running {
            list = list.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(3.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(theme::colors().accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(self.status.clone()),
                    )
                    .when(self.steps > 1, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("step {}", self.steps)),
                        )
                    }),
            );
        }
        if let Some(error) = &self.error {
            list = list.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 10., theme::colors().red))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().red))
                            .child(wrap_long_lines(error, 64)),
                    )
                    .child(copy_icon_button(
                        "agent-error-copy".to_string(),
                        error.clone(),
                        tr!("复制错误", "Copy error"),
                        cx,
                    )),
            );
        }
        list
    }

    fn reference_bar(&mut self, cx: &mut Context<Self>) -> Div {
        if self.references.is_empty() {
            return div();
        }
        let label = if self.references.len() == 1 {
            self.references[0].name.clone()
        } else {
            format!("{} {}", self.references.len(), tr!("个条目", "items"))
        };
        let is_dir = self.references.len() == 1 && self.references[0].is_dir;
        let is_selection = self.references.len() == 1 && self.references[0].selection.is_some();
        div()
            .mx(px(10.))
            .mb(px(6.))
            .h(px(32.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(8.))
            .rounded(px(7.))
            .bg(rgb(theme::colors().selection))
            .border_1()
            .border_color(rgb(theme::colors().accent))
            .child(ui::icon(
                if is_selection {
                    "sparkles"
                } else if is_dir {
                    "folder"
                } else {
                    "file-text"
                },
                11.,
                theme::colors().accent,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().text))
                    .child(format!(
                        "{}「{label}」",
                        tr!("插入到对话", "Insert into chat")
                    )),
            )
            .child(
                div()
                    .id("agent-insert-references")
                    .h(px(22.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.insert_references(window, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("插入", "Insert")),
                    ),
            )
            .child(
                div()
                    .id("agent-clear-reference")
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.references.clear();
                        cx.notify();
                    }))
                    .child(ui::icon("x", 8., theme::colors().faint)),
            )
    }

    fn editing_banner(&self, cx: &mut Context<Self>) -> Div {
        if self.editing_entry.is_none() {
            return div();
        }
        div()
            .mx(px(10.))
            .mb(px(6.))
            .h(px(30.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(8.))
            .rounded(px(7.))
            .bg(rgb(theme::colors().selection))
            .border_1()
            .border_color(rgb(theme::colors().accent))
            .child(ui::icon("pencil", 11., theme::colors().accent))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().text))
                    .child(tr!(
                        "正在编辑历史消息，发送后会删除其后的对话",
                        "Editing an earlier message. Sending will remove the messages after it."
                    )),
            )
            .child(
                div()
                    .id("agent-edit-cancel")
                    .h(px(21.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_edit(window, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!("取消", "Cancel")),
                    ),
            )
    }

    fn composer(&mut self, cx: &mut Context<Self>) -> Div {
        let running = self.running;
        let editing = self.editing_entry.is_some();
        let has_text = !self.input.read(cx).value().trim().is_empty();
        let configured = if self.config.engine.is_host() {
            self.host_info.as_ref().is_some_and(|info| info.available())
        } else {
            self.config.active_route().is_some()
        };
        let host_engine = self.config.engine.is_host();
        let mut card = div()
            .mx(px(10.))
            .mb(px(10.))
            .flex()
            .flex_col()
            .rounded(px(10.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(if self.running || editing {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .shadow_sm()
            .overflow_hidden();
        card = card
            .child(
                div()
                    .min_h(px(44.))
                    .max_h(px(136.))
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .on_children_prepainted({
                        let bounds = self.composer_bounds.clone();
                        move |children, _, _| {
                            if let Some(child) = children.first() {
                                bounds.set(Some(*child));
                            }
                        }
                    })
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key != "escape" {
                            return;
                        }
                        if this.slash_menu.is_some() {
                            this.slash_menu = None;
                            cx.notify();
                            cx.stop_propagation();
                        } else if this.running {
                            this.stop(cx);
                            cx.stop_propagation();
                        } else if this.editing_entry.is_some() {
                            this.cancel_edit(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        Textarea::new(&self.input)
                            .appearance(false)
                            .bordered(false)
                            .h_full()
                            .w_full()
                            .p(px(0.))
                            .text_size(theme::ui_text(11.5))
                            .line_height(theme::ui_text(18.))
                            .token(|context, _, _| {
                                div()
                                    .px(px(3.))
                                    .rounded(px(3.))
                                    .bg(rgba((theme::colors().accent << 8) | 0x24))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(context.token().label().clone())
                            }),
                    ),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(8.))
                    .pb(px(4.))
                    .child(
                        div()
                            .on_children_prepainted({
                                let bounds = self.permission_button_bounds.clone();
                                move |children, _, _| {
                                    if let Some(child) = children.first() {
                                        bounds.set(Some(*child));
                                    }
                                }
                            })
                            .child(
                                div()
                                    .id("agent-permission")
                                    .size(px(22.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .tooltip(ui::tooltip(format!(
                                        "{}：{}",
                                        tr!("权限模式", "Permission mode"),
                                        self.permission.label()
                                    )))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.permission_menu = !this.permission_menu;
                                        this.permission_confirm = false;
                                        this.model_menu = false;
                                        this.history_menu = false;
                                        this.slash_menu = None;
                                        cx.notify();
                                    }))
                                    .child(ui::icon(
                                        self.permission.icon(),
                                        12.,
                                        match self.permission {
                                            permissions::PermissionMode::ReadOnly => {
                                                theme::colors().muted
                                            }
                                            permissions::PermissionMode::WorkspaceWrite => {
                                                theme::colors().accent
                                            }
                                            permissions::PermissionMode::FullAccess => {
                                                theme::colors().yellow
                                            }
                                        },
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(if host_engine {
                        div().into_any_element()
                    } else {
                        let ctx = self.context_tokens;
                        let limit = context_limit(&self.config);
                        let trigger = compact_trigger(limit);
                        let hint = format!(
                            "{}\n{}\n{}\n{}",
                            format!(
                                "{} {} tokens",
                                tr!("当前上下文约", "Current context:"),
                                format_tokens(ctx)
                            ),
                            format!(
                                "{} {} tokens",
                                tr!("模型上下文窗口", "Model context window:"),
                                format_tokens(limit)
                            ),
                            format!(
                                "{}{} tokens {}",
                                tr!("达到 ", "Auto-compaction at "),
                                format_tokens(trigger),
                                tr!(
                                    "（窗口的 90%）时自动压缩较早的消息与工具结果。",
                                    "(90% of the window) – older messages and tool results are compacted automatically."
                                )
                            ),
                            format!(
                                "{} {} tokens",
                                tr!("本轮累计用量", "Cumulative usage:"),
                                format_tokens(self.usage.total_tokens)
                            ),
                        );
                        div()
                            .id("agent-context-meter")
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(if ctx >= trigger {
                                theme::colors().yellow
                            } else {
                                theme::colors().faint
                            }))
                            .tooltip(ui::tooltip(hint))
                            .child(if ctx > 0 {
                                format!(
                                    "ctx {}/{}",
                                    format_tokens(ctx),
                                    format_tokens(limit)
                                )
                            } else {
                                String::new()
                            })
                            .into_any_element()
                    })
                    .child(
                        div()
                            .on_children_prepainted({
                                let bounds = self.model_button_bounds.clone();
                                move |children, _, _| {
                                    if let Some(child) = children.first() {
                                        bounds.set(Some(*child));
                                    }
                                }
                            })
                            .child(
                                div()
                                    .id("agent-model-pill")
                                    .h(px(22.))
                                    .max_w(px(200.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .tooltip(ui::tooltip(if host_engine {
                                        tr!("打开 Agent 配置", "Open agent settings")
                                    } else {
                                        tr!("切换模型", "Switch model")
                                    }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if host_engine {
                                            cx.emit(AgentEvent::OpenAgentConfig);
                                            return;
                                        }
                                        this.model_menu = !this.model_menu;
                                        this.permission_menu = false;
                                        this.history_menu = false;
                                        this.slash_menu = None;
                                        cx.notify();
                                    }))
                                    .child(ui::icon(
                                        if host_engine { "plug" } else { "sparkles" },
                                        9.,
                                        if configured {
                                            theme::colors().accent
                                        } else {
                                            theme::colors().yellow
                                        },
                                    ))
                                    .child(
                                        div()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(8.5))
                                            .font_family(theme::MONO)
                                            .text_color(rgb(if configured {
                                                theme::colors().muted
                                            } else {
                                                theme::colors().yellow
                                            }))
                                            .child(self.provider_label()),
                                    )
                                    .when(!host_engine, |pill| {
                                        pill.child(ui::icon(
                                            "chevron-down",
                                            8.,
                                            theme::colors().faint,
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("agent-send")
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .bg(rgb(if running {
                                theme::colors().red
                            } else if has_text && configured {
                                theme::colors().accent
                            } else {
                                theme::colors().active
                            }))
                            .when((has_text && configured) || running, |button| {
                                button.cursor_pointer()
                            })
                            .hover(|style| style.opacity(0.9))
                            .tooltip(ui::tooltip(if running {
                                tr!("停止", "Stop")
                            } else {
                                tr!("发送 · Enter", "Send · Enter")
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.running {
                                    this.stop(cx);
                                } else if !this.input.read(cx).value().trim().is_empty()
                                    && this.engine_ready()
                                {
                                    this.submit(window, cx);
                                }
                            }))
                            .child(if running {
                                div()
                                    .size(px(8.))
                                    .rounded(px(1.5))
                                    .bg(rgb(theme::colors().bg))
                                    .into_any_element()
                            } else {
                                ui::icon(
                                    "arrow-up",
                                    12.,
                                    if has_text && configured {
                                        theme::colors().bg
                                    } else {
                                        theme::colors().faint
                                    },
                                )
                                .into_any_element()
                            }),
                    ),
            );
        card
    }

    fn slash_popup(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(menu) = &self.slash_menu else {
            return div();
        };
        let selected = menu.selected;
        let query = menu.query.clone();
        let items = menu.items.clone();
        let skill_count = items
            .iter()
            .filter(|item| item.kind == SlashKind::Skill)
            .count();
        let mcp_count = items.len().saturating_sub(skill_count);
        let width = (self.width - 24.).max(260.);
        let mut popup = div()
            .id("agent-slash-menu")
            .w(px(width))
            .max_h(px(340.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("技能与 MCP", "SKILLS & MCP")))
                    .when(!query.is_empty(), |row| {
                        row.child(ui::chip(&format!("/{query}"), theme::colors().faint))
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-slash-close")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.slash_menu = None;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );

        if items.is_empty() {
            popup = popup.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(12.))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "没有匹配的技能或 MCP。可以在设置中导入，或继续输入普通消息。",
                                "No matching skill or MCP. Import one in Settings or keep typing a normal message."
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.slash_manage_button(
                                "agent-slash-open-skills",
                                "book-open",
                                tr!("管理技能", "Manage skills"),
                                AgentEvent::OpenSkills,
                                cx,
                            ))
                            .child(self.slash_manage_button(
                                "agent-slash-open-mcp",
                                "network",
                                tr!("管理 MCP", "Manage MCP"),
                                AgentEvent::OpenMcp,
                                cx,
                            )),
                    ),
            );
        } else {
            let mut previous_kind = None;
            for (index, item) in items.iter().enumerate() {
                if previous_kind != Some(item.kind) {
                    previous_kind = Some(item.kind);
                    let (label, count) = match item.kind {
                        SlashKind::Skill => (tr!("技能", "SKILLS"), skill_count),
                        SlashKind::Mcp => (tr!("MCP", "MCP"), mcp_count),
                    };
                    popup = popup.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .pt(px(7.))
                            .pb(px(3.))
                            .child(ui::section_label(label))
                            .child(ui::chip(&count.to_string(), theme::colors().faint)),
                    );
                }
                let active = index == selected;
                let unavailable = !item.available;
                let icon = match item.kind {
                    SlashKind::Skill => "book-open",
                    SlashKind::Mcp => "network",
                };
                let kind_label = match item.kind {
                    SlashKind::Skill => tr!("技能", "SKILL").to_string(),
                    SlashKind::Mcp => "MCP".to_string(),
                };
                let name = item.name.clone();
                let detail = item.detail.clone();
                popup = popup.child(
                    div()
                        .id(ElementId::Name(format!("agent-slash-item-{index}").into()))
                        .h(px(38.))
                        .mx(px(5.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(5.))
                        .bg(rgb(if active {
                            theme::colors().selection
                        } else {
                            theme::colors().elevated
                        }))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(menu) = &mut this.slash_menu {
                                menu.selected = index;
                            }
                            this.accept_slash_selection(window, cx);
                        }))
                        .child(ui::icon(
                            icon,
                            11.,
                            if unavailable {
                                theme::colors().faint
                            } else {
                                theme::colors().accent
                            },
                        ))
                        .child(
                            div()
                                .w(px(120.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(theme::ui_text(10.))
                                .font_family(theme::MONO)
                                .text_color(rgb(if active {
                                    theme::colors().accent
                                } else {
                                    theme::colors().text
                                }))
                                .child(format!("/{name}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(if unavailable {
                                    theme::colors().faint
                                } else {
                                    theme::colors().muted
                                }))
                                .child(detail),
                        )
                        .child(ui::chip(
                            &kind_label,
                            if unavailable {
                                theme::colors().faint
                            } else {
                                theme::colors().accent
                            },
                        )),
                );
            }
            popup = popup.child(ui::divider()).child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "↑↓ 选择 · Enter 插入 · Esc 关闭",
                                "↑↓ select · Enter insert · Esc close"
                            )),
                    )
                    .child(div().flex_1())
                    .child(self.slash_manage_button(
                        "agent-slash-footer-skills",
                        "book-open",
                        tr!("技能", "Skills"),
                        AgentEvent::OpenSkills,
                        cx,
                    ))
                    .child(self.slash_manage_button(
                        "agent-slash-footer-mcp",
                        "network",
                        "MCP",
                        AgentEvent::OpenMcp,
                        cx,
                    )),
            );
        }

        match self.composer_bounds.get() {
            Some(target) => div().absolute().top_0().left_0().size_full().child(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .attach(target, Anchor::TopLeft)
                    .offset(point(px(0.), px(-6.)))
                    .child(popup),
            ),
            None => div().absolute().bottom(px(140.)).left(px(10.)).child(popup),
        }
    }

    fn slash_manage_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        event: AgentEvent,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.slash_menu = None;
                cx.emit(event.clone());
            }))
            .child(ui::icon(icon, 9., theme::colors().muted))
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(label),
            )
    }

    fn model_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let mut menu = div()
            .id("agent-model-menu")
            .w(px(360.))
            .max_h(px(380.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("选择模型", "CHOOSE MODEL")))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-model-menu-close")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.model_menu = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );
        let enabled_providers = self
            .config
            .providers
            .iter()
            .filter(|provider| provider.enabled && provider.enabled_models().next().is_some())
            .collect::<Vec<_>>();
        if enabled_providers.is_empty() {
            menu = menu.child(
                div()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().muted))
                            .child(if self.config.providers.is_empty() {
                                tr!(
                                    "还没有供应商。请到“设置 → 模型”添加，或从其他 Agent 平台导入。",
                                    "No providers yet. Add one in Settings → Models, or import from another agent app."
                                )
                            } else {
                                tr!(
                                    "没有启用的供应商或模型。请到“设置 → 模型”里打开开关。",
                                    "No provider or model is enabled. Turn one on in Settings → Models."
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("agent-menu-settings")
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.model_menu = false;
                                cx.emit(AgentEvent::OpenModels);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("打开设置", "Open Settings")),
                            ),
                    ),
            );
        }
        let active_route = self.config.active_route();
        let active_provider = active_route
            .as_ref()
            .map(|(provider, _)| provider.id.clone());
        let active_model = active_route.as_ref().map(|(_, model)| model.clone());
        for provider in enabled_providers {
            let provider_id = provider.id.clone();
            let provider_active = active_provider.as_deref() == Some(provider.id.as_str());
            let mut section = div().flex().flex_col().gap_1().p(px(7.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(3.))
                    .child(ui::icon(
                        "sparkles",
                        10.,
                        if provider_active {
                            theme::colors().accent
                        } else {
                            theme::colors().faint
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text))
                            .child(provider.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .truncate()
                            .max_w(px(140.))
                            .text_size(theme::ui_text(7.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(provider.base_url.clone()),
                    ),
            );
            for model in provider.enabled_models() {
                let selected = provider_active && active_model.as_deref() == Some(model.as_str());
                let provider_id = provider_id.clone();
                let model_name = model.clone();
                section = section.child(
                    div()
                        .id(ElementId::Name(
                            format!("agent-model-{}-{model}", provider.id).into(),
                        ))
                        .h(px(24.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(5.))
                        .bg(rgb(if selected {
                            theme::colors().selection
                        } else {
                            theme::colors().panel
                        }))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_model(&provider_id, &model_name, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(theme::ui_text(9.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(if selected {
                                    theme::colors().accent
                                } else {
                                    theme::colors().text
                                }))
                                .child(model.clone()),
                        )
                        .when(selected, |row| {
                            row.child(ui::icon("check", 10., theme::colors().accent))
                        }),
                );
            }
            menu = menu.child(section);
        }
        menu = menu.child(ui::divider()).child(
            div()
                .id("agent-menu-manage")
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.model_menu = false;
                    cx.emit(AgentEvent::OpenModels);
                }))
                .child(ui::icon("settings", 10., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("管理模型…", "Manage models…")),
                ),
        );
        let backdrop = div().absolute().top_0().left_0().size_full().child(
            div()
                .id("agent-model-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(rgba(0x00000022))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.model_menu = false;
                    cx.notify();
                })),
        );
        let target = self.model_button_bounds.get();
        match target {
            Some(target) => backdrop.child(
                anchored()
                    .anchor(Anchor::BottomRight)
                    .attach(target, Anchor::TopRight)
                    // The pill ends 28px before the row's right edge (24px send
                    // button + 4px gap). Shift the menu right by that much so its
                    // 360px width stays inside the 400px panel instead of being
                    // clipped by the workspace boundary on the left.
                    .offset(point(px(28.), px(-8.)))
                    .child(menu),
            ),
            None => backdrop.child(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(px(16.), px(64.)))
                    .child(menu),
            ),
        }
    }

    fn permission_popup(&mut self, cx: &mut Context<Self>) -> Div {
        let current = self.permission;
        let mut menu = div()
            .id("agent-permission-menu")
            .w(px(312.))
            .flex()
            .flex_col()
            .rounded(px(9.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("权限模式", "PERMISSION MODE")))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-permission-menu-close")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.permission_menu = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );
        let mut rows = div().flex().flex_col().gap_1().p(px(7.));
        for mode in [
            permissions::PermissionMode::ReadOnly,
            permissions::PermissionMode::WorkspaceWrite,
            permissions::PermissionMode::FullAccess,
        ] {
            let selected = mode == current;
            let color = match mode {
                permissions::PermissionMode::ReadOnly => theme::colors().muted,
                permissions::PermissionMode::WorkspaceWrite => theme::colors().accent,
                permissions::PermissionMode::FullAccess => theme::colors().yellow,
            };
            rows = rows.child(
                div()
                    .id(ElementId::Name(
                        format!("agent-permission-{}", mode.key()).into(),
                    ))
                    .px(px(7.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .bg(rgb(if selected {
                        theme::colors().selection
                    } else {
                        theme::colors().panel
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_permission(mode, cx);
                    }))
                    .child(
                        div()
                            .size(px(22.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .bg(rgba((color << 8) | 0x1c))
                            .child(ui::icon(mode.icon(), 11., color)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(if selected {
                                        color
                                    } else {
                                        theme::colors().text
                                    }))
                                    .child(mode.label()),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .line_height(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(mode.description()),
                            ),
                    )
                    .when(selected, |row| row.child(ui::icon("check", 10., color))),
            );
        }
        menu = menu.child(rows);
        let backdrop = div().absolute().top_0().left_0().size_full().child(
            div()
                .id("agent-permission-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(rgba(0x00000022))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.permission_menu = false;
                    cx.notify();
                })),
        );
        let target = self.permission_button_bounds.get();
        match target {
            Some(target) => backdrop.child(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .attach(target, Anchor::TopLeft)
                    .offset(point(px(0.), px(-8.)))
                    .child(menu),
            ),
            None => backdrop.child(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(px(16.), px(360.)))
                    .child(menu),
            ),
        }
    }

    fn permission_confirm_modal(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let acknowledged = self.permission_acknowledged;
        let card = div()
            .id("agent-permission-confirm")
            .w(px(326.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(10.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("unlock", 15., theme::colors().yellow))
                    .child(
                        div()
                            .text_size(theme::ui_text(12.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("确认启用完全权限？", "Enable Full access?")),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "启用完全权限后，智能体将减少确认步骤，并可直接执行更多操作，包括敏感操作、文件修改、外部命令与 MCP 工具。仅建议在你信任当前任务时使用。",
                        "Full access reduces confirmation steps and lets the agent perform more actions directly, including sensitive operations, file changes, external commands and MCP tools. Only use it when you trust the current task."
                    )),
            )
            .child(
                div()
                    .id("agent-permission-ack")
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.permission_acknowledged = !this.permission_acknowledged;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(if acknowledged {
                                theme::colors().accent
                            } else {
                                theme::colors().border
                            }))
                            .bg(rgb(if acknowledged {
                                theme::colors().accent
                            } else {
                                theme::colors().panel
                            }))
                            .when(acknowledged, |box_| {
                                box_.child(ui::icon("check", 9., theme::colors().bg))
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "我已了解风险，并愿意继续",
                                "I understand the risks and want to continue"
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .id("agent-permission-cancel")
                            .h(px(26.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.permission_confirm = false;
                                this.permission_acknowledged = false;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("取消", "Cancel")),
                            ),
                    )
                    .child(
                        div()
                            .id("agent-permission-enable")
                            .h(px(26.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .bg(rgb(if acknowledged {
                                theme::colors().red
                            } else {
                                theme::colors().active
                            }))
                            .when(acknowledged, |button| button.cursor_pointer())
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.permission_acknowledged {
                                    this.enable_full_access(cx);
                                }
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(if acknowledged {
                                        theme::colors().bg
                                    } else {
                                        theme::colors().faint
                                    }))
                                    .child(tr!("启用完全权限", "Enable Full access")),
                            ),
                    ),
            );
        div()
            .id("agent-permission-confirm-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.permission_confirm = false;
                this.permission_acknowledged = false;
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
    }

    // -----------------------------------------------------------------------
    // Settings section

    // -----------------------------------------------------------------------
    // Skill / MCP settings and import

    fn refresh_skill_data(&mut self) {
        self.skill_scan = skills::scan_paths(&self.config.skill_paths);
        self.skill_catalog = skills::discover_all(&self.root);
        self.refresh_slash_catalog();
    }

    fn refresh_mcp_data(&mut self) {
        self.mcp_scan = mcp::scan_paths(&self.config.mcp_paths);
        self.mcp_infos = mcp::server_infos(&self.config);
        self.refresh_slash_catalog();
    }

    fn persist_agent_settings(&mut self) -> bool {
        match config::save_agent(&self.config) {
            Ok(()) => {
                self.settings_error = None;
                true
            }
            Err(error) => {
                self.settings_error =
                    Some(format!("{}: {error:#}", tr!("保存失败", "Save failed")));
                false
            }
        }
    }

    fn add_skill_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let previous = self.config.skill_paths.clone();
        for path in paths {
            if path.as_os_str().is_empty() || self.config.skill_paths.contains(&path) {
                continue;
            }
            if !path.exists() {
                self.settings_error = Some(format!(
                    "{}：{}",
                    path.display(),
                    tr!("路径不存在", "path does not exist")
                ));
                continue;
            }
            self.config.skill_paths.push(path);
        }
        if self.config.skill_paths == previous {
            cx.notify();
            return;
        }
        if !self.persist_agent_settings() {
            self.config.skill_paths = previous;
            cx.notify();
            return;
        }
        self.refresh_skill_data();
        self.settings_notice = Some(format!(
            "{} {} {}",
            tr!("已添加 skill 路径，共识别", "Added skill paths; found"),
            self.skill_catalog.len(),
            tr!("个技能", "skills")
        ));
        self.skill_path_input
            .update(cx, |input, cx| input.replace_content("", cx));
        cx.notify();
    }

    fn add_skill_path_from_input(&mut self, cx: &mut Context<Self>) {
        let path = self.skill_path_input.read(cx).content().trim().to_string();
        if path.is_empty() {
            return;
        }
        self.add_skill_paths(vec![PathBuf::from(path)], cx);
    }

    fn remove_skill_path(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.config.skill_paths.len() {
            return;
        }
        let previous = self.config.skill_paths.clone();
        self.config.skill_paths.remove(index);
        if !self.persist_agent_settings() {
            self.config.skill_paths = previous;
            cx.notify();
            return;
        }
        self.refresh_skill_data();
        self.settings_notice = Some(tr!("已移除 skill 路径", "Skill path removed").to_string());
        cx.notify();
    }

    fn browse_skill_paths(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(
                tr!(
                    "选择 SKILL.md 或技能文件夹",
                    "Choose SKILL.md or a skill folder"
                )
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let _ = this.update(cx, |this, cx| this.add_skill_paths(paths, cx));
            }
        })
        .detach();
    }

    fn rescan_skills(&mut self, cx: &mut Context<Self>) {
        self.refresh_skill_data();
        self.settings_notice = Some(format!(
            "{} {} {}",
            tr!("已重新扫描，识别", "Rescanned; found"),
            self.skill_catalog.len(),
            tr!("个技能", "skills")
        ));
        cx.notify();
    }

    fn add_mcp_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let previous = self.config.mcp_paths.clone();
        for path in paths {
            if path.as_os_str().is_empty() || self.config.mcp_paths.contains(&path) {
                continue;
            }
            if !path.exists() {
                self.settings_error = Some(format!(
                    "{}：{}",
                    path.display(),
                    tr!("路径不存在", "path does not exist")
                ));
                continue;
            }
            self.config.mcp_paths.push(path);
        }
        if self.config.mcp_paths == previous {
            cx.notify();
            return;
        }
        if !self.persist_agent_settings() {
            self.config.mcp_paths = previous;
            cx.notify();
            return;
        }
        self.refresh_mcp_data();
        self.mcp_path_input
            .update(cx, |input, cx| input.replace_content("", cx));
        self.reload_mcp_servers(cx);
    }

    fn add_mcp_path_from_input(&mut self, cx: &mut Context<Self>) {
        let path = self.mcp_path_input.read(cx).content().trim().to_string();
        if path.is_empty() {
            return;
        }
        self.add_mcp_paths(vec![PathBuf::from(path)], cx);
    }

    fn remove_mcp_path(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.config.mcp_paths.len() {
            return;
        }
        let previous = self.config.mcp_paths.clone();
        self.config.mcp_paths.remove(index);
        if !self.persist_agent_settings() {
            self.config.mcp_paths = previous;
            cx.notify();
            return;
        }
        self.refresh_mcp_data();
        self.reload_mcp_servers(cx);
    }

    fn browse_mcp_paths(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(
                tr!(
                    "选择 MCP JSON 配置或包含配置的文件夹",
                    "Choose an MCP JSON config or a folder containing one"
                )
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let _ = this.update(cx, |this, cx| this.add_mcp_paths(paths, cx));
            }
        })
        .detach();
    }

    fn reload_mcp_servers(&mut self, cx: &mut Context<Self>) {
        if self.mcp_busy {
            return;
        }
        self.mcp_busy = true;
        self.settings_notice =
            Some(tr!("正在启动 MCP servers…", "Starting MCP servers…").to_string());
        self.settings_error = None;
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { mcp::reload_with_config(&config) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mcp_busy = false;
                this.mcp_infos = mcp::server_infos(&this.config);
                this.mcp_scan = mcp::scan_paths(&this.config.mcp_paths);
                this.refresh_slash_catalog();
                let tool_count = this
                    .mcp_infos
                    .iter()
                    .map(|server| server.tools.len())
                    .sum::<usize>();
                let running = this
                    .mcp_infos
                    .iter()
                    .filter(|server| server.running)
                    .count();
                let errors = status
                    .get("errors")
                    .and_then(|value| value.as_array())
                    .map(|errors| {
                        errors
                            .iter()
                            .filter_map(|error| error.as_str())
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if errors.is_empty() {
                    this.settings_error = None;
                    this.settings_notice =
                        Some(format!("MCP: {running} servers · {tool_count} tools"));
                } else {
                    this.settings_notice = None;
                    this.settings_error = Some(errors.join("；"));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enter_settings_page(&mut self, page: SettingsPage) {
        if self.settings_page != Some(page) {
            self.settings_page = Some(page);
            self.settings_notice = None;
            self.settings_error = None;
            if page != SettingsPage::Models {
                self.model_feedback = None;
                self.model_feedback_task = None;
            }
        }
    }

    pub fn render_settings_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.enter_settings_page(SettingsPage::Models);
        let provider_count = self.config.providers.len().to_string();
        let mut section = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("供应商", "PROVIDERS")))
                    .child(ui::chip(&provider_count, theme::colors().faint))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-provider-import")
                            .h(px(26.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().panel_alt))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_platform_import(cx);
                            }))
                            .child(ui::icon(
                                "download",
                                10.,
                                if self.platform_import_open {
                                    theme::colors().accent
                                } else {
                                    theme::colors().muted
                                },
                            ))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(if self.platform_import_open {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(if self.platform_import_open {
                                        tr!("收起导入", "Hide import")
                                    } else {
                                        tr!("从其他平台导入", "Import from other apps")
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "支持 OpenAI 兼容与 Anthropic Messages 接口。供应商和模型可以分别启用；停用的项不会用于对话。模型行的插头图标会发起一次真实连通测试。",
                        "OpenAI-compatible and Anthropic Messages endpoints. Providers and models can be switched on or off independently; disabled entries are never used for chat. The plug icon on a model row sends one real connectivity probe."
                    )),
            );
        if self.platform_import_open {
            section = section.child(self.platform_import_panel(cx));
        }

        let form = self.provider_form.as_ref();
        for (index, provider) in self.config.providers.iter().enumerate() {
            if let Some(form) = form.filter(|form| form.editing == Some(index)) {
                section = section.child(self.provider_form_card(form, cx));
            } else {
                section = section.child(self.provider_card(index, provider, cx));
            }
        }
        if let Some(form) = form.filter(|form| form.editing.is_none()) {
            section = section.child(self.provider_form_card(form, cx));
        } else if form.is_none() {
            section = section.child(
                div()
                    .id("agent-provider-add")
                    .h(px(42.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .bg(rgb(theme::colors().hover))
                            .border_color(rgb(theme::colors().accent))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_provider_form(None, cx);
                    }))
                    .child(ui::icon("plus", 12., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("添加供应商", "Add provider")),
                    ),
            );
        }

        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt(px(4.))
                .child(ui::section_label(tr!("上下文管理", "CONTEXT MANAGEMENT")))
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .line_height(theme::ui_text(15.))
                        .text_color(rgb(theme::colors().muted))
                        .child(format!(
                            "{} {} tokens{} {} tokens {}",
                            tr!("当前模型窗口", "Model window:"),
                            format_tokens(self.effective_context_limit()),
                            tr!("；约", ". Compaction near"),
                            format_tokens(compact_trigger(self.effective_context_limit())),
                            tr!(
                                "tokens 时自动压缩较早的消息与工具结果，保留任务目标、关键条目 ID、最近对话和压缩摘要。各模型的窗口可在上方模型处单独设置。",
                                "tokens: older messages and tool results are compacted automatically, keeping goals, key item IDs, recent turns and a summary. Set each model's window above."
                            )
                        )),
                ),
        );
        if let Some(notice) = &self.settings_notice {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon("check", 10., theme::colors().green))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().green))
                            .child(wrap_long_lines(notice, 96)),
                    ),
            );
        }
        if let Some(error) = &self.settings_error {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 10., theme::colors().red))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().red))
                            .child(wrap_long_lines(error, 96)),
                    )
                    .child(copy_icon_button(
                        "agent-settings-error-copy".to_string(),
                        error.clone(),
                        tr!("复制错误", "Copy error"),
                        cx,
                    )),
            );
        }
        section.into_any_element()
    }

    fn settings_action(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        primary: bool,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(26.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if primary {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .bg(rgb(if primary {
                theme::colors().accent
            } else {
                theme::colors().panel_alt
            }))
            .cursor_pointer()
            .hover(|style| style.opacity(0.9))
            .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
            .child(ui::icon(
                icon,
                10.,
                if primary {
                    theme::colors().bg
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(if primary {
                        theme::colors().bg
                    } else {
                        theme::colors().text
                    }))
                    .child(label),
            )
    }

    pub fn render_skills_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.enter_settings_page(SettingsPage::Skills);
        let paths = self.config.skill_paths.clone();
        let sources = self.skill_scan.sources.clone();
        let skills = self.skill_catalog.clone();
        let errors = self.skill_scan.errors.clone();
        let mut section = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("导入路径", "IMPORT PATHS")))
                    .child(ui::chip(&paths.len().to_string(), theme::colors().faint))
                    .child(div().flex_1())
                    .child(self.settings_action(
                        "agent-skill-browse",
                        "folder-open",
                        tr!("浏览…", "Browse…"),
                        false,
                        |this, cx| this.browse_skill_paths(cx),
                        cx,
                    ))
                    .child(self.settings_action(
                        "agent-skill-rescan",
                        "refresh",
                        tr!("重新扫描", "Rescan"),
                        false,
                        |this, cx| this.rescan_skills(cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "可添加多条路径。路径可以是 SKILL.md、单个技能文件夹，或包含多个技能的父目录；也支持仓库内的 .agents/skills、.claude/skills 等嵌套目录。内置的 <书库>/skills 与 config/skills 始终可用。",
                        "Add any number of paths: a SKILL.md, one skill folder, or a parent directory of skills. Nested layouts such as .agents/skills and .claude/skills are supported. The built-in <library>/skills and config/skills folders are always scanned."
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .h(px(34.))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .px(px(9.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key == "enter" {
                                    this.add_skill_path_from_input(cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(self.skill_path_input.clone()),
                    )
                    .child(self.settings_action(
                        "agent-skill-add-path",
                        "plus",
                        tr!("添加", "Add"),
                        true,
                        |this, cx| this.add_skill_path_from_input(cx),
                        cx,
                    )),
            );

        if paths.is_empty() {
            section = section.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "尚未添加额外路径。你仍可以使用书库自带的技能目录。",
                        "No extra paths yet. The library's built-in skill folders remain available."
                    )),
            );
        } else {
            for (index, path) in paths.iter().enumerate() {
                let count = sources
                    .iter()
                    .find(|source| &source.path == path)
                    .map(|source| source.names.len())
                    .unwrap_or(0);
                let status = if count == 0 {
                    tr!("未识别到技能", "No skills found").to_string()
                } else {
                    format!("{count} {}", tr!("个技能", "skills"))
                };
                section = section.child(
                    div()
                        .h(px(40.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(10.))
                        .rounded(px(7.))
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .child(ui::icon(
                            "folder",
                            12.,
                            if count == 0 {
                                theme::colors().faint
                            } else {
                                theme::colors().accent
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(theme::ui_text(9.5))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(theme::colors().text))
                                        .child(path.display().to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(theme::ui_text(8.5))
                                        .text_color(rgb(if count == 0 {
                                            theme::colors().yellow
                                        } else {
                                            theme::colors().faint
                                        }))
                                        .child(status),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-skill-path-remove-{index}").into(),
                                ))
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .tooltip(ui::tooltip(tr!("移除路径", "Remove path")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_skill_path(index, cx);
                                }))
                                .child(ui::icon("x", 9., theme::colors().faint)),
                        ),
                );
            }
        }

        section = section.child(ui::divider()).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::section_label(tr!("已识别技能", "DISCOVERED SKILLS")))
                .child(ui::chip(&skills.len().to_string(), theme::colors().faint))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("含内置目录", "Includes built-in folders")),
                ),
        );

        if skills.is_empty() {
            section = section.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "还没有发现技能。每个技能需要一个带 name 和 description 的 SKILL.md。",
                        "No skills yet. Each skill needs a SKILL.md with a name and description."
                    )),
            );
        } else {
            for (index, skill) in skills.iter().take(80).enumerate() {
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(5.))
                        .py(px(5.))
                        .border_b_1()
                        .border_color(rgb(theme::colors().border_soft))
                        .child(ui::icon("book-open", 11., theme::colors().accent))
                        .child(
                            div()
                                .w(px(150.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(theme::ui_text(10.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().text))
                                .child(skill.name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().muted))
                                .child(skill.description.clone()),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-skill-source-{index}").into(),
                                ))
                                .max_w(px(140.))
                                .truncate()
                                .text_size(theme::ui_text(8.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .tooltip(ui::tooltip(skill.path.display().to_string()))
                                .child(skill.path.display().to_string()),
                        ),
                );
            }
            if skills.len() > 80 {
                section = section.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(format!("+{}", skills.len() - 80)),
                );
            }
        }

        for error in errors {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().red))
                    .child(wrap_long_lines(&error, 96)),
            );
        }
        if let Some(notice) = &self.settings_notice {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon("check", 10., theme::colors().green))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().green))
                            .child(wrap_long_lines(notice, 96)),
                    ),
            );
        }
        if let Some(error) = &self.settings_error {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 10., theme::colors().red))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().red))
                            .child(wrap_long_lines(error, 96)),
                    )
                    .child(copy_icon_button(
                        "agent-settings-error-copy".to_string(),
                        error.clone(),
                        tr!("复制错误", "Copy error"),
                        cx,
                    )),
            );
        }
        section.into_any_element()
    }

    pub fn render_mcp_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.enter_settings_page(SettingsPage::Mcp);
        let paths = self.config.mcp_paths.clone();
        let sources = self.mcp_scan.sources.clone();
        let servers = self.mcp_infos.clone();
        let errors = self.mcp_scan.errors.clone();
        let busy = self.mcp_busy;
        let mut section = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("导入路径", "IMPORT PATHS")))
                    .child(ui::chip(&paths.len().to_string(), theme::colors().faint))
                    .child(div().flex_1())
                    .when(busy, |row| {
                        row.child(ui::chip(
                            tr!("启动中…", "STARTING…"),
                            theme::colors().yellow,
                        ))
                    })
                    .child(self.settings_action(
                        "agent-mcp-browse",
                        "folder-open",
                        tr!("浏览…", "Browse…"),
                        false,
                        |this, cx| this.browse_mcp_paths(cx),
                        cx,
                    ))
                    .child(self.settings_action(
                        "agent-mcp-reload",
                        "refresh",
                        tr!("重新加载", "Reload"),
                        false,
                        |this, cx| this.reload_mcp_servers(cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "支持 Claude Desktop 的 mcpServers、VS Code 的 servers，以及通用的 name→command 映射。可添加多条路径；保存后会立即启动本地 stdio server，并连接带 url 的 streamable HTTP server。旧版 SSE transport 暂不支持。",
                        "Supports Claude Desktop's mcpServers, VS Code's servers, and plain name→command maps. Multiple paths are allowed; local stdio servers and URL-based streamable HTTP servers start after saving. Legacy SSE transport is not supported."
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .h(px(34.))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .px(px(9.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key == "enter" {
                                    this.add_mcp_path_from_input(cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(self.mcp_path_input.clone()),
                    )
                    .child(self.settings_action(
                        "agent-mcp-add-path",
                        "plus",
                        tr!("添加", "Add"),
                        true,
                        |this, cx| this.add_mcp_path_from_input(cx),
                        cx,
                    )),
            );

        if paths.is_empty() {
            section = section.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "尚未添加 MCP 配置路径。可以指向 mcp.json、.mcp.json、claude_desktop_config.json，或包含这些文件的文件夹。",
                        "No MCP config paths yet. Point at mcp.json, .mcp.json, claude_desktop_config.json, or a folder containing them."
                    )),
            );
        } else {
            for (index, path) in paths.iter().enumerate() {
                let count = sources
                    .iter()
                    .find(|source| &source.path == path)
                    .map(|source| source.server_names.len())
                    .unwrap_or(0);
                let status = if count == 0 {
                    tr!("未识别到 server", "No servers found").to_string()
                } else {
                    format!("{count} {}", tr!("个 server", "servers"))
                };
                section = section.child(
                    div()
                        .h(px(40.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(10.))
                        .rounded(px(7.))
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .child(ui::icon(
                            "file-text",
                            12.,
                            if count == 0 {
                                theme::colors().faint
                            } else {
                                theme::colors().accent
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(theme::ui_text(9.5))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(theme::colors().text))
                                        .child(path.display().to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(theme::ui_text(8.5))
                                        .text_color(rgb(if count == 0 {
                                            theme::colors().yellow
                                        } else {
                                            theme::colors().faint
                                        }))
                                        .child(status),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-mcp-path-remove-{index}").into(),
                                ))
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .tooltip(ui::tooltip(tr!("移除路径", "Remove path")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_mcp_path(index, cx);
                                }))
                                .child(ui::icon("x", 9., theme::colors().faint)),
                        ),
                );
            }
        }

        section = section.child(ui::divider()).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::section_label(tr!(
                    "已识别 MCP Servers",
                    "DISCOVERED MCP SERVERS"
                )))
                .child(ui::chip(&servers.len().to_string(), theme::colors().faint))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("含手动配置", "Includes manual config")),
                ),
        );

        if servers.is_empty() {
            section = section.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "还没有 MCP server。添加配置路径后会自动解析并启动。",
                        "No MCP servers yet. Add a config path and they will be parsed and started automatically."
                    )),
            );
        } else {
            for (index, server) in servers.iter().enumerate() {
                let (label, color) = if !server.enabled {
                    (tr!("已停用", "DISABLED"), theme::colors().faint)
                } else if server.running {
                    (tr!("运行中", "RUNNING"), theme::colors().green)
                } else {
                    (tr!("未运行", "NOT RUNNING"), theme::colors().yellow)
                };
                let target = server.url.clone().unwrap_or_else(|| server.command.clone());
                section = section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p(px(10.))
                        .rounded(px(7.))
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(if server.running {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(ui::icon("network", 11., color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(theme::ui_text(10.5))
                                        .font_weight(theme::semibold())
                                        .text_color(rgb(theme::colors().text))
                                        .child(server.name.clone()),
                                )
                                .child(ui::chip(label, color))
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .text_size(theme::ui_text(8.5))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(theme::colors().faint))
                                        .child(format!(
                                            "{} {}",
                                            server.tools.len(),
                                            tr!("个工具", "tools")
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("agent-mcp-target-{index}").into()))
                                .truncate()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .tooltip(ui::tooltip(target.clone()))
                                .child(target),
                        )
                        .when_some(server.error.clone(), |card, error| {
                            card.child(
                                div()
                                    .w_full()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .text_size(theme::ui_text(8.5))
                                    .line_height(theme::ui_text(13.))
                                    .text_color(rgb(theme::colors().red))
                                    .child(wrap_long_lines(&error, 64)),
                            )
                        })
                        .when(!server.tools.is_empty(), |card| {
                            card.child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(8.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(server.tools.join(" · ")),
                            )
                        }),
                );
            }
        }

        for error in errors {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().red))
                    .child(wrap_long_lines(&error, 96)),
            );
        }
        if let Some(notice) = &self.settings_notice {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon("check", 10., theme::colors().green))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().green))
                            .child(wrap_long_lines(notice, 96)),
                    ),
            );
        }
        if let Some(error) = &self.settings_error {
            section = section.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 10., theme::colors().red))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().red))
                            .child(wrap_long_lines(error, 96)),
                    )
                    .child(copy_icon_button(
                        "agent-settings-error-copy".to_string(),
                        error.clone(),
                        tr!("复制错误", "Copy error"),
                        cx,
                    )),
            );
        }
        section.into_any_element()
    }

    fn provider_card(
        &self,
        index: usize,
        provider: &config::ProviderConfig,
        cx: &mut Context<Self>,
    ) -> Div {
        let active_route = self.config.active_route();
        let provider_active = active_route
            .as_ref()
            .is_some_and(|(active, _)| active.id == provider.id);
        let active_model = active_route.as_ref().map(|(_, model)| model.clone());
        let enabled_models = provider.enabled_models().count();
        let model_count = if provider.enabled {
            format!(
                "{} {} · {} {}",
                provider.models.len(),
                tr!("个模型", "models"),
                enabled_models,
                tr!("个已启用", "enabled")
            )
        } else {
            format!("{} {}", provider.models.len(), tr!("个模型", "models"))
        };
        let key_configured = !provider.api_key.trim().is_empty();
        let enabled = provider.enabled;
        let (status_text, status_color) = if !enabled {
            (tr!("已停用", "Disabled").to_string(), theme::colors().faint)
        } else if enabled_models == 0 {
            (
                tr!("没有启用的模型", "No enabled models").to_string(),
                theme::colors().yellow,
            )
        } else {
            (tr!("可用", "Ready").to_string(), theme::colors().green)
        };

        let switch_id = format!("agent-provider-enabled-{index}");
        let switch_provider_id = provider.id.clone();
        let switch_tooltip = if enabled {
            tr!("停用供应商", "Disable provider")
        } else {
            tr!("启用供应商", "Enable provider")
        };

        let mut card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(14.))
            .rounded(px(10.))
            .bg(rgb(if enabled {
                theme::colors().panel_alt
            } else {
                theme::colors().panel
            }))
            .border_1()
            .border_color(rgb(if !enabled {
                theme::colors().border_soft
            } else if provider_active {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(if enabled {
                                theme::colors().elevated
                            } else {
                                theme::colors().bg
                            }))
                            .child(ui::icon(
                                "sparkles",
                                13.,
                                if enabled {
                                    theme::colors().accent
                                } else {
                                    theme::colors().faint
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(12.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(if enabled {
                                                theme::colors().text_strong
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(provider.name.clone()),
                                    )
                                    .when(provider_active, |row| {
                                        row.child(ui::chip(
                                            tr!("使用中", "ACTIVE"),
                                            theme::colors().accent,
                                        ))
                                    })
                                    .when(!enabled, |row| {
                                        row.child(ui::chip(
                                            tr!("已停用", "DISABLED"),
                                            theme::colors().faint,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(status_color)))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(if enabled {
                                                theme::colors().muted
                                            } else {
                                                theme::colors().faint
                                            }))
                                            .child(status_text),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child("·"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child(model_count),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(self.switch_toggle(
                                switch_id,
                                enabled,
                                false,
                                switch_tooltip,
                                cx,
                                move |this, cx| {
                                    this.set_provider_enabled(&switch_provider_id, !enabled, cx);
                                },
                            ))
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("agent-provider-edit-{index}").into(),
                                    ))
                                    .size(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel))
                                    .cursor_pointer()
                                    .tooltip(ui::tooltip(tr!("编辑供应商", "Edit provider")))
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_provider_form(Some(index), cx);
                                    }))
                                    .child(ui::icon("pencil", 10., theme::colors().muted)),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("agent-provider-delete-{index}").into(),
                                    ))
                                    .size(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .tooltip(ui::tooltip(tr!("删除供应商", "Delete provider")))
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_provider(index, cx);
                                    }))
                                    .child(ui::icon("trash", 10., theme::colors().red)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::section_label(tr!("接口", "ENDPOINT")))
                            .child(ui::chip(
                                match provider.api_format {
                                    config::ApiFormat::Openai => {
                                        tr!("OPENAI 兼容", "OPENAI COMPATIBLE")
                                    }
                                    config::ApiFormat::Anthropic => {
                                        tr!("ANTHROPIC MESSAGES", "ANTHROPIC MESSAGES")
                                    }
                                },
                                theme::colors().faint,
                            ))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(
                                        if key_configured {
                                            theme::colors().green
                                        } else {
                                            theme::colors().faint
                                        },
                                    )))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child(if key_configured {
                                                tr!("密钥已保存", "Key saved")
                                            } else {
                                                tr!("未设置密钥", "No key")
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h(px(30.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .child(ui::icon("network", 10., theme::colors().faint))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(if enabled {
                                        theme::colors().muted
                                    } else {
                                        theme::colors().faint
                                    }))
                                    .child(provider.base_url.clone()),
                            ),
                    ),
            )
            .child(ui::divider())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("模型", "MODELS")))
                    .child(ui::chip(
                        &provider.models.len().to_string(),
                        theme::colors().faint,
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "开关控制可用性，插头图标测试连通",
                                "Switch enables a model; plug tests connectivity"
                            )),
                    ),
            );

        if provider.models.is_empty() {
            card = card.child(
                div()
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .text_size(theme::ui_text(9.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("未配置模型", "No models configured")),
            );
        } else {
            let mut models = div()
                .flex()
                .flex_col()
                .rounded(px(8.))
                .bg(rgb(theme::colors().bg))
                .border_1()
                .border_color(rgb(theme::colors().border))
                .overflow_hidden();
            for (position, model) in provider.models.iter().enumerate() {
                let model_enabled = provider.model_enabled(model);
                let selected = model_enabled
                    && provider_active
                    && active_model.as_deref() == Some(model.as_str());
                let test_key = (provider.id.clone(), model.clone());
                let test_running = self.model_test_running.contains(&test_key);

                let select_provider_id = provider.id.clone();
                let select_model_name = model.clone();
                let test_provider_id = provider.id.clone();
                let test_model_name = model.clone();
                let toggle_provider_id = provider.id.clone();
                let toggle_model_name = model.clone();
                let toggle_tooltip = if model_enabled {
                    tr!("停用模型", "Disable model")
                } else {
                    tr!("启用模型", "Enable model")
                };

                let selectable = enabled && model_enabled && !selected;
                let mut row = div()
                    .id(ElementId::Name(
                        format!("agent-settings-model-{}-{model}", provider.id).into(),
                    ))
                    .h(px(38.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.))
                    .when(position > 0, |row| {
                        row.border_t_1()
                            .border_color(rgb(theme::colors().border_soft))
                    })
                    .when(selected, |row| row.bg(rgb(theme::colors().selection)));

                // Only the name area selects the model. The switch and test
                // button are separate controls, so a click there must not
                // also change the active route.
                let mut select_area = div()
                    .id(ElementId::Name(
                        format!("agent-select-model-{}-{model}", provider.id).into(),
                    ))
                    .h_full()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(selectable, |area| {
                        area.cursor_pointer()
                            .hover(|style| style.opacity(0.85))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_model(&select_provider_id, &select_model_name, cx);
                            }))
                    })
                    .child(if selected {
                        ui::icon("check", 10., theme::colors().accent).into_any_element()
                    } else {
                        div().w(px(10.)).into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(if !model_enabled {
                                theme::colors().faint
                            } else if selected {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(model.clone()),
                    );

                if let Some(limit) = provider.context_limit_for(model) {
                    select_area = select_area.child(
                        div()
                            .h(px(18.))
                            .px(px(5.))
                            .flex()
                            .items_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().elevated))
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{} tokens", format_tokens(limit))),
                    );
                }
                row = row.child(select_area);

                let (test_icon, test_color, test_tooltip) = if test_running {
                    (
                        "refresh",
                        theme::colors().accent,
                        tr!("正在测试连通性", "Testing connectivity"),
                    )
                } else {
                    (
                        "plug",
                        theme::colors().muted,
                        if enabled {
                            tr!("测试连通性", "Test connectivity")
                        } else {
                            tr!("启用供应商后可测试", "Enable the provider to test")
                        },
                    )
                };
                let can_test = enabled && !test_running;
                row = row.child(
                    div()
                        .id(ElementId::Name(
                            format!("agent-test-model-{}-{model}", provider.id).into(),
                        ))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .tooltip(ui::tooltip(test_tooltip))
                        .when(can_test, |button| {
                            button
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.test_model_connection(
                                        &test_provider_id,
                                        &test_model_name,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }))
                        })
                        .when(!enabled, |button| button.opacity(0.45))
                        .child(ui::icon(test_icon, 11., test_color)),
                );

                row = row.child(self.switch_toggle(
                    format!("agent-model-enabled-{}-{model}", provider.id),
                    model_enabled,
                    true,
                    toggle_tooltip,
                    cx,
                    move |this, cx| {
                        this.set_model_enabled(
                            &toggle_provider_id,
                            &toggle_model_name,
                            !model_enabled,
                            cx,
                        );
                    },
                ));
                models = models.child(row);
            }
            card = card.child(models);
        }
        if !enabled {
            card = card.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "停用的供应商不会出现在对话与翻译的模型选择中。",
                        "Disabled providers are hidden from the chat and translation model pickers."
                    )),
            );
        }
        if provider_active {
            if let Some(model) = active_model.as_deref() {
                if provider.models.iter().any(|candidate| candidate == model) {
                    card = card.child(self.context_limit_row(provider, model, cx));
                }
            }
        }
        card
    }

    /// ZCode-style pill switch: a rounded track with a sliding knob. `small`
    /// uses the 28×16 model-row size; the default is the 32×18 provider size.
    fn switch_toggle(
        &self,
        id: String,
        checked: bool,
        small: bool,
        tooltip_text: &'static str,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let (width, height, knob, travel) = if small {
            (28., 16., 14., 12.)
        } else {
            (32., 18., 16., 14.)
        };
        let accent = theme::colors().accent;
        let track = if checked {
            rgba((accent << 8) | 0xff)
        } else {
            rgba((accent << 8) | 0x4d)
        };
        div()
            .id(ElementId::Name(id.into()))
            .w(px(width))
            .h(px(height))
            .p(px(1.))
            .flex()
            .items_center()
            .flex_shrink_0()
            .rounded_full()
            .bg(track)
            .cursor_pointer()
            .tooltip(ui::tooltip(tooltip_text))
            .hover(|style| style.opacity(0.9))
            .on_click(cx.listener(move |this, _, _, cx| {
                handler(this, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .size(px(knob))
                    .rounded_full()
                    .bg(rgb(0xffffff))
                    .shadow_sm()
                    .when(checked, |knob| knob.ml(px(travel))),
            )
    }

    fn platform_import_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut panel = div()
            .id("agent-platform-import-panel")
            .flex()
            .flex_col()
            .gap_2()
            .p(px(12.))
            .rounded(px(8.))
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("download", 12., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("导入现有 Agent 平台", "Import existing agent apps")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .line_height(theme::ui_text(14.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "读取本机已配置的接口与密钥；密钥仍只保存在本机，不写入工作区。导入后可随时停用或删除。",
                                        "Reads endpoints and keys already configured on this machine. Keys stay machine-local and are never written to the workspace. Imported entries can be disabled or deleted at any time."
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("agent-platform-import-close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.platform_import_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );
        for scan in &self.platform_scans {
            let name = tr!(scan.platform.name_zh(), scan.platform.name_en());
            let importable = scan.providers.len();
            let status = if scan.error.is_some() {
                tr!("读取失败", "Read failed").to_string()
            } else if scan.account_only {
                tr!("账号登录", "Account login").to_string()
            } else if importable > 0 {
                format!("{} {}", importable, tr!("个供应商", "provider(s)"))
            } else if scan.detected {
                tr!("未找到可导入项", "Nothing importable").to_string()
            } else {
                tr!("未检测到", "Not detected").to_string()
            };
            let status_color = if scan.error.is_some() {
                theme::colors().red
            } else if importable > 0 {
                theme::colors().green
            } else if scan.account_only {
                theme::colors().accent
            } else {
                theme::colors().faint
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .py(px(6.))
                .when(scan.detected, |row| {
                    row.border_t_1()
                        .border_color(rgb(theme::colors().border_soft))
                })
                .child(
                    div()
                        .w(px(132.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(if scan.detected {
                                    theme::colors().text
                                } else {
                                    theme::colors().faint
                                }))
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(status_color))
                                .child(status),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(
                                    scan.path
                                        .as_ref()
                                        .map(|path| path.display().to_string())
                                        .unwrap_or_else(|| "-".to_string()),
                                ),
                        )
                        .when(!scan.notes.is_empty(), |info| {
                            info.child(
                                div()
                                    .w_full()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .text_size(theme::ui_text(8.5))
                                    .line_height(theme::ui_text(13.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(wrap_long_lines(
                                        &scan
                                            .notes
                                            .iter()
                                            .take(2)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join("；"),
                                        48,
                                    )),
                            )
                        }),
                );
            if scan.error.is_some() {
                row = row.child(
                    div()
                        .max_w(px(160.))
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_size(theme::ui_text(8.5))
                        .line_height(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().red))
                        .child(wrap_long_lines(&scan.error.clone().unwrap_or_default(), 30)),
                );
            }
            if !scan.account_only {
                let platform = scan.platform;
                let enabled = !scan.providers.is_empty();
                row = row.child(
                    div()
                        .id(ElementId::Name(
                            format!("agent-import-{}", platform.id()).into(),
                        ))
                        .h(px(24.))
                        .px(px(9.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(if enabled {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .bg(rgb(if enabled {
                            theme::colors().panel
                        } else {
                            theme::colors().panel_alt
                        }))
                        .when(enabled, |button| {
                            button
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.import_platform(platform, cx);
                                }))
                        })
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(if enabled {
                                    theme::colors().accent
                                } else {
                                    theme::colors().faint
                                }))
                                .child(tr!("导入", "Import")),
                        ),
                );
            }
            panel = panel.child(row);
        }
        panel = panel.child(ui::divider()).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!(
                            "支持 OpenAI 兼容与 Anthropic Messages；Responses、Gemini 原生与账号登录无法直接导入。",
                            "OpenAI-compatible and Anthropic Messages are supported. Responses, Gemini-native and account-only apps cannot be imported directly."
                        )),
                )
                .child(
                    div()
                        .id("agent-import-all")
                        .h(px(26.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .bg(rgb(theme::colors().accent))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.import_all_platforms(cx);
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.5))
                                .font_weight(theme::semibold())
                                .text_color(rgb(theme::colors().bg))
                                .child(tr!("导入全部已检测", "Import all detected")),
                        ),
                ),
        );
        panel
    }

    /// Floating, auto-expiring result of the last connectivity probe. It is
    /// rendered by the Models page outside the scroll container so a probe on
    /// a low row still reports its outcome without leaving stale text behind.
    pub fn render_model_test_feedback(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(feedback) = &self.model_feedback else {
            return div().into_any_element();
        };
        let (icon, color, message) = match &feedback.kind {
            ModelFeedbackKind::Pending => (
                "refresh",
                theme::colors().accent,
                tr!(
                    format!(
                        "正在测试 {} · {} 的连通性…",
                        feedback.provider, feedback.model
                    ),
                    format!("Testing {} · {}…", feedback.provider, feedback.model)
                ),
            ),
            ModelFeedbackKind::Success => (
                "check",
                theme::colors().green,
                tr!(
                    format!("{} · {} 连通正常", feedback.provider, feedback.model),
                    format!("{} · {} is reachable", feedback.provider, feedback.model)
                ),
            ),
            ModelFeedbackKind::Failed(error) => (
                "info",
                theme::colors().red,
                tr!(
                    format!(
                        "{} · {} 连接失败：{}",
                        feedback.provider,
                        feedback.model,
                        truncate(error, 220)
                    ),
                    format!(
                        "{} · {} failed: {}",
                        feedback.provider,
                        feedback.model,
                        truncate(error, 220)
                    )
                ),
            ),
        };
        div()
            .id("agent-model-test-feedback")
            .absolute()
            .right(px(18.))
            .bottom(px(18.))
            .w(px(420.))
            .max_w(rems(42.))
            .occlude()
            .flex()
            .items_center()
            .gap_2()
            .p(px(10.))
            .rounded(px(8.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(color))
            .shadow_lg()
            .child(ui::icon(icon, 12., color))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().text_strong))
                    .child(wrap_long_lines(&message, 72)),
            )
            .when(
                !matches!(feedback.kind, ModelFeedbackKind::Pending),
                |toast| {
                    toast.child(
                        div()
                            .id("agent-model-test-feedback-close")
                            .size(px(18.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.model_feedback = None;
                                this.model_feedback_task = None;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 8., theme::colors().faint)),
                    )
                },
            )
            .into_any_element()
    }

    fn provider_format_button(
        &self,
        format: config::ApiFormat,
        current: config::ApiFormat,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = format == current;
        let (id, label) = match format {
            config::ApiFormat::Openai => (
                "agent-provider-format-openai",
                tr!("OpenAI 兼容", "OpenAI compatible"),
            ),
            config::ApiFormat::Anthropic => (
                "agent-provider-format-anthropic",
                tr!("Anthropic Messages", "Anthropic Messages"),
            ),
        };
        div()
            .id(id)
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if selected {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .bg(rgb(if selected {
                theme::colors().panel
            } else {
                theme::colors().panel_alt
            }))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_provider_form_api_format(format, cx);
            }))
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().muted
                    }))
                    .child(label),
            )
    }

    fn provider_form_card(&self, form: &ProviderForm, cx: &mut Context<Self>) -> Div {
        let editing = form.editing.is_some();
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(14.))
            .rounded(px(8.))
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().accent))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        let in_model_input = this.provider_form.as_ref().is_some_and(|form| {
                            form.model_input
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                        });
                        if in_model_input {
                            this.add_provider_model(window, cx);
                        } else {
                            this.save_provider_form(cx);
                        }
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.provider_form = None;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(12.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(if editing {
                                tr!("编辑供应商", "Edit provider")
                            } else {
                                tr!("添加供应商", "Add provider")
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().muted))
                            .child(if editing {
                                tr!(
                                    "修改接口地址、密钥或模型列表。",
                                    "Change the endpoint, key or model list."
                                )
                            } else {
                                tr!(
                                    "填写接口地址与密钥，选择协议后添加至少一个模型。",
                                    "Enter an endpoint and key, choose a protocol, then add at least one model."
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.provider_field(tr!("名称", "NAME"), form.name.clone())),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).child(
                            self.provider_field(tr!("Base URL", "BASE URL"), form.base_url.clone()),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(54.))
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("接口协议", "PROTOCOL")),
                    )
                    .child(self.provider_format_button(
                        config::ApiFormat::Openai,
                        form.api_format,
                        cx,
                    ))
                    .child(self.provider_format_button(
                        config::ApiFormat::Anthropic,
                        form.api_format,
                        cx,
                    )),
            )
            .child(self.provider_field(tr!("API Key", "API KEY"), form.api_key.clone()))
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(if editing {
                        tr!(
                            "密钥只保存在本机；留空不会改动现有密钥。",
                            "The key stays on this machine; leave the field blank to keep it."
                        )
                    } else {
                        tr!(
                            "本地服务可留空。密钥只保存在本机，不会写入工作区。",
                            "Optional for local servers. The key stays on this machine."
                        )
                    }),
            )
            .child(ui::divider())
            .child(self.provider_models_field(form, cx));

        if let Some(error) = &form.error {
            panel = panel.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().red))
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().red))
                    .child(wrap_long_lines(error, 64)),
            );
        }

        panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pt(px(2.))
                .child(
                    div()
                        .flex_1()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!(
                            "保存后可在供应商卡片中切换模型。",
                            "After saving, switch models from the provider card."
                        )),
                )
                .child(
                    div()
                        .id("agent-provider-cancel")
                        .h(px(30.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .bg(rgb(theme::colors().panel))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.provider_form = None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("取消", "Cancel")),
                        ),
                )
                .child(
                    div()
                        .id("agent-provider-save")
                        .h(px(30.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .bg(rgb(theme::colors().accent))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_provider_form(cx);
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(theme::colors().bg))
                                .child(tr!("保存供应商", "Save provider")),
                        ),
                ),
        )
    }

    fn context_limit_row(
        &self,
        provider: &config::ProviderConfig,
        model: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider_id = provider.id.clone();
        let model_name = model.to_string();
        let custom = provider.context_limit_for(model);
        let limit = custom.unwrap_or(DEFAULT_CONTEXT_LIMIT);
        let trigger = compact_trigger(limit);
        let editing = self
            .context_limit_form
            .as_ref()
            .filter(|form| form.provider_id == provider_id && form.model == model_name);
        if let Some(form) = editing {
            let mut editor = div()
                .flex()
                .flex_col()
                .gap_1()
                .pt(px(2.))
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("上下文长度（tokens）", "CONTEXT WINDOW (TOKENS)")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .h(px(27.))
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .items_center()
                                .px(px(7.))
                                .rounded(px(5.))
                                .bg(rgb(theme::colors().bg))
                                .border_1()
                                .border_color(rgb(theme::colors().accent))
                                .capture_key_down(cx.listener(
                                    |this, event: &KeyDownEvent, _, cx| {
                                        match event.keystroke.key.as_str() {
                                            "enter" => {
                                                this.save_context_limit_form(cx);
                                                cx.stop_propagation();
                                            }
                                            "escape" => {
                                                this.context_limit_form = None;
                                                cx.notify();
                                                cx.stop_propagation();
                                            }
                                            _ => {}
                                        }
                                    },
                                ))
                                .child(form.input.clone()),
                        )
                        .child(
                            div()
                                .id("agent-context-save")
                                .h(px(27.))
                                .px(px(9.))
                                .flex()
                                .items_center()
                                .rounded(px(5.))
                                .bg(rgb(theme::colors().accent))
                                .cursor_pointer()
                                .hover(|style| style.opacity(0.9))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_context_limit_form(cx);
                                }))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.5))
                                        .font_weight(theme::semibold())
                                        .text_color(rgb(theme::colors().bg))
                                        .child(tr!("保存", "Save")),
                                ),
                        )
                        .child(
                            div()
                                .id("agent-context-cancel")
                                .h(px(27.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded(px(5.))
                                .border_1()
                                .border_color(rgb(theme::colors().border))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.context_limit_form = None;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.5))
                                        .text_color(rgb(theme::colors().text))
                                        .child(tr!("取消", "Cancel")),
                                ),
                        )
                        .when(custom.is_some(), |row| {
                            row.child(
                                div()
                                    .id("agent-context-reset")
                                    .h(px(27.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener({
                                        let provider_id = provider_id.clone();
                                        let model_name = model_name.clone();
                                        move |this, _, _, cx| {
                                            this.clear_context_limit(&provider_id, &model_name, cx);
                                        }
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child(tr!("恢复默认", "Reset")),
                                    ),
                            )
                        }),
                );
            if let Some(error) = &form.error {
                editor = editor.child(
                    div()
                        .w_full()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_size(theme::ui_text(9.))
                        .line_height(theme::ui_text(14.))
                        .text_color(rgb(theme::colors().red))
                        .child(wrap_long_lines(error, 64)),
                );
            }
            return editor;
        }

        let edit_provider = provider_id.clone();
        let edit_model = model_name.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("clock", 10., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("上下文长度", "CONTEXT WINDOW")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().text))
                            .child(format!("{} tokens", format_tokens(limit))),
                    )
                    .when(custom.is_none(), |row| {
                        row.child(ui::chip(tr!("默认", "DEFAULT"), theme::colors().faint))
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("agent-context-edit-{}-{model}", provider.id).into(),
                            ))
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!(
                                "自定义该模型的上下文长度",
                                "Set this model's context window"
                            )))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_context_limit_form(&edit_provider, &edit_model, cx);
                            }))
                            .child(ui::icon("pencil", 9., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(format!(
                        "{} {} tokens {}",
                        tr!("约", "About"),
                        format_tokens(trigger),
                        tr!(
                            "时自动压缩",
                            "before the window fills; compaction runs automatically"
                        )
                    )),
            )
    }

    fn provider_models_field(&self, form: &ProviderForm, cx: &mut Context<Self>) -> Div {
        let model_count = form.models.len().to_string();
        let mut section = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::section_label(tr!("模型", "MODELS")))
                .child(ui::chip(&model_count, theme::colors().faint))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("至少添加一个", "At least one")),
                ),
        );

        if form.models.is_empty() {
            section = section.child(
                div()
                    .w_full()
                    .px(px(12.))
                    .py(px(12.))
                    .rounded(px(7.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "还没有模型。在下方输入模型 ID 后点击添加。",
                                "No models yet. Enter a model id below and add it."
                            )),
                    ),
            );
        } else {
            for (index, model) in form.models.iter().enumerate() {
                let model_enabled = !form.disabled_models.iter().any(|current| current == model);
                section = section.child(
                    div()
                        .h(px(34.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(6.))
                        .bg(rgb(theme::colors().bg))
                        .border_1()
                        .border_color(rgb(theme::colors().border_soft))
                        .child(ui::icon(
                            "sparkles",
                            10.,
                            if model_enabled {
                                theme::colors().muted
                            } else {
                                theme::colors().faint
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(theme::ui_text(10.))
                                .font_family(theme::MONO)
                                .text_color(rgb(if model_enabled {
                                    theme::colors().text
                                } else {
                                    theme::colors().faint
                                }))
                                .child(model.clone()),
                        )
                        .child(self.switch_toggle(
                            format!("agent-form-model-enabled-{index}"),
                            model_enabled,
                            true,
                            if model_enabled {
                                tr!("停用该模型", "Disable this model")
                            } else {
                                tr!("启用该模型", "Enable this model")
                            },
                            cx,
                            move |this, cx| {
                                this.toggle_provider_form_model(index, cx);
                            },
                        ))
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("agent-provider-model-remove-{index}").into(),
                                ))
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .tooltip(ui::tooltip(tr!("移除该模型", "Remove this model")))
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_provider_model(index, cx);
                                }))
                                .child(ui::icon("trash", 9., theme::colors().muted)),
                        ),
                );
            }
        }

        section.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .h(px(32.))
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(rgb(theme::colors().bg))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .child(form.model_input.clone()),
                )
                .child(
                    div()
                        .id("agent-provider-add-model")
                        .h(px(32.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .bg(rgb(theme::colors().panel))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_provider_model(window, cx);
                        }))
                        .child(ui::icon("plus", 10., theme::colors().muted))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("添加模型", "Add model")),
                        ),
                ),
        )
    }

    fn provider_field(&self, label: &str, input: gpui::Entity<TextInput>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(ui::section_label(label))
            .child(
                div()
                    .h(px(32.))
                    .w_full()
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(input),
            )
    }
}

impl Render for AgentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.running {
            if let Some(pending) = self.pending_automation.take() {
                self.begin_pending_automation(pending, window, cx);
            } else if let Some(prompt) = self.pending_scheduled.take() {
                self.input
                    .update(cx, |input, cx| input.set_value(prompt, window, cx));
                self.pending_submit = true;
            }
        }
        if self.pending_slash_accept {
            self.pending_slash_accept = false;
            if !self.accept_slash_selection(window, cx) {
                self.pending_submit = true;
            }
        }
        if self.pending_submit {
            self.pending_submit = false;
            self.submit(window, cx);
        }
        let menu_open = self.model_menu;
        let mut panel = div()
            .relative()
            .w(px(self.width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_l_1()
            .border_color(rgb(theme::colors().border))
            .child(self.header(cx))
            .child(self.transcript(cx))
            .child(self.reference_bar(cx))
            .child(self.editing_banner(cx))
            .child(self.composer(cx));
        if self.slash_menu.is_some() {
            panel = panel.child(self.slash_popup(cx));
        }
        if menu_open {
            panel = panel.child(self.model_menu(cx));
        }
        if self.history_menu {
            panel = panel.child(self.history_popup(cx));
        }
        if self.permission_menu {
            panel = panel.child(self.permission_popup(cx));
        }
        if self.permission_confirm {
            panel = panel.child(self.permission_confirm_modal(cx));
        }
        panel
    }
}

/// Sidebar-width markdown normally renders tables as multi-line columns that
/// are unreadable in a 400px panel. Convert pipe tables to compact bullet
/// rows so tool results remain scannable.
fn sidebar_markdown(markdown: &str) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut output = String::with_capacity(markdown.len());
    let mut index = 0;
    while index < lines.len() {
        if is_pipe_table_row(lines[index]) {
            let mut rows: Vec<Vec<String>> = Vec::new();
            while index < lines.len() && is_pipe_table_row(lines[index]) {
                rows.push(parse_pipe_row(lines[index]));
                index += 1;
            }
            if rows.len() >= 2 && rows[1].iter().all(|cell| is_table_separator(cell)) {
                output.push_str("**");
                output.push_str(&rows[0].join(" · "));
                output.push_str("**");
                output.push('\n');
                output.push('\n');
                for row in rows.iter().skip(2) {
                    if row.iter().all(|cell| is_table_separator(cell)) {
                        continue;
                    }
                    output.push_str("- ");
                    output.push_str(&row.join(" · "));
                    output.push('\n');
                }
            } else {
                for row in &rows {
                    output.push_str(&row.join(" · "));
                    output.push('\n');
                }
            }
            output.push('\n');
        } else {
            output.push_str(lines[index]);
            output.push('\n');
            index += 1;
        }
    }
    output
}

fn is_pipe_table_row(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.matches('|').count() >= 2
}

fn parse_pipe_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn is_table_separator(cell: &str) -> bool {
    !cell.is_empty() && cell.chars().all(|ch| matches!(ch, '-' | ':' | ' ')) && cell.contains('-')
}

/// JSON, paths and URLs can exceed the sidebar width without a natural break.
/// Insert soft breaks inside long unbroken runs only; normal prose keeps its
/// spaces so the text engine can wrap it at word boundaries.
fn wrap_long_lines(text: &str, width: usize) -> String {
    let width = width.max(8);
    let mut output = String::with_capacity(text.len() + text.len() / width);
    let mut run_width = 0;
    for ch in text.chars() {
        if ch == '\n' {
            output.push('\n');
            run_width = 0;
            continue;
        }
        if ch.is_whitespace() {
            output.push(ch);
            run_width = 0;
            continue;
        }
        let cells = if ch == '\t' {
            4
        } else if ch.is_ascii() {
            1
        } else {
            2
        };
        if run_width > 0 && run_width + cells > width {
            output.push('\n');
            run_width = 0;
        }
        output.push(ch);
        run_width += cells;
    }
    output
}

fn format_work_duration(duration_ms: u128) -> String {
    let total_seconds = duration_ms.div_ceil(1_000).max(1);
    let hours = total_seconds / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    if crate::i18n::is_zh() {
        if hours > 0 {
            format!("{hours} 小时 {minutes} 分")
        } else if minutes > 0 {
            format!("{minutes} 分 {seconds} 秒")
        } else {
            format!("{seconds} 秒")
        }
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds}s")
    } else {
        format!("{seconds}s")
    }
}

fn format_tool_duration(duration_ms: u128) -> String {
    if duration_ms < 1_000 {
        format!("{duration_ms}ms")
    } else if duration_ms < 10_000 {
        format!("{:.2}s", duration_ms as f64 / 1_000.0)
    } else {
        format!("{:.1}s", duration_ms as f64 / 1_000.0)
    }
}

fn format_completion_time(timestamp: Option<u64>) -> Option<String> {
    use chrono::TimeZone;
    let timestamp = timestamp?;
    let time = chrono::Local.timestamp_opt(timestamp as i64, 0).single()?;
    let now = chrono::Local::now();
    if time.date_naive() == now.date_naive() {
        Some(time.format("%H:%M").to_string())
    } else {
        Some(time.format("%m-%d %H:%M").to_string())
    }
}

fn copy_icon_button(
    id: String,
    text: String,
    label: &'static str,
    cx: &mut Context<AgentPanel>,
) -> Stateful<Div> {
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .size(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .tooltip(ui::tooltip(label))
        .hover(|style| style.bg(rgb(theme::colors().hover)))
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }))
        .child(ui::icon("copy", 10., theme::colors().faint))
}

fn tool_icon(name: &str) -> &'static str {
    match name {
        "search_papers"
        | "search_crossref"
        | "search_arxiv"
        | "search_semantic_scholar"
        | "web_search"
        | "grep"
        | "file_search" => "search",
        "fetch_url" | "web_fetch" | "workspace_page_read" | "workspace_page_act" => "globe",
        "library_list"
        | "library_get"
        | "library_stats"
        | "library_duplicates"
        | "library_merge"
        | "library_export"
        | "library_import"
        | "library_import_pdf"
        | "library_import_file"
        | "library_scan_dir"
        | "zotero_import"
        | "collection_list"
        | "collection_create"
        | "collection_update"
        | "collection_delete"
        | "collection_items"
        | "tag_list"
        | "tag_rename"
        | "tag_delete"
        | "reading_status_set"
        | "reading_status_list"
        | "relation_add"
        | "relation_remove"
        | "project_list"
        | "project_create"
        | "project_update"
        | "project_delete"
        | "project_items" => "library",
        "library_add_pdf" | "download" | "export_xlsx" | "export_pptx" | "present" => "download",
        "library_trash" => "trash",
        "note_read" | "note_write" | "read" | "file_read" => "file-text",
        "write" | "edit" | "apply_patch" | "file_write" => "pencil",
        "todo_write" => "check",
        "skill" | "skill_list" | "skill_read" => "book-open",
        "mcp_list"
        | "load_tools"
        | "list_mcp_resources"
        | "list_mcp_resource_templates"
        | "read_mcp_resource" => "network",
        "bash" | "pwsh" | "job_list" | "job_output" | "job_kill" => "code",
        _ if name.starts_with("mcp__") => "network",
        _ if name.starts_with("pdf_") => "file-text",
        _ => "settings",
    }
}

fn context_limit(agent_config: &config::AgentConfig) -> u64 {
    std::env::var("OPENLITERATURE_AGENT_COMPACT_TOKENS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value >= 500)
        .or_else(|| agent_config.active_context_limit())
        .unwrap_or(DEFAULT_CONTEXT_LIMIT)
}

/// Compact before the configured window is completely full. Keeping a tenth
/// of the window as headroom means the summary request plus the next assistant
/// turn still fit even when tool results are large.
fn compact_trigger(limit: u64) -> u64 {
    limit.saturating_sub(limit / 10).max(500)
}

fn parse_context_limit(raw: &str) -> Result<u64, String> {
    let text = raw
        .trim()
        .to_ascii_lowercase()
        .replace(',', "")
        .replace('_', "")
        .replace(' ', "");
    if text.is_empty() {
        return Err(tr!("请输入上下文长度", "Enter a context window").to_string());
    }
    let (digits, multiplier) = if let Some(digits) = text.strip_suffix('k') {
        (digits, 1_000u64)
    } else if let Some(digits) = text.strip_suffix('m') {
        (digits, 1_000_000u64)
    } else {
        (text.as_str(), 1u64)
    };
    let value = digits.parse::<u64>().map_err(|_| {
        tr!(
            "上下文长度必须是整数，如 128000 或 128k",
            "Context window must be an integer such as 128000 or 128k"
        )
        .to_string()
    })?;
    let value = value.saturating_mul(multiplier);
    if value < 1_000 {
        return Err(tr!(
            "上下文长度至少为 1000 tokens",
            "Context window must be at least 1000 tokens"
        )
        .to_string());
    }
    if value > 10_000_000 {
        return Err(tr!(
            "上下文长度不能超过 10,000,000 tokens",
            "Context window cannot exceed 10,000,000 tokens"
        )
        .to_string());
    }
    Ok(value)
}

fn estimate_messages_tokens(messages: &[ChatMessage]) -> u64 {
    let chars: usize = messages
        .iter()
        .map(|message| {
            message.content.chars().count()
                + message
                    .tool_calls
                    .iter()
                    .map(|call| call.name.chars().count() + call.arguments.chars().count())
                    .sum::<usize>()
        })
        .sum();
    (chars as u64 / 3).saturating_add(1_500)
}

fn plan_compaction(messages: &[ChatMessage]) -> Option<CompactionPlan> {
    if messages.len() < COMPACT_MIN_MESSAGES {
        return None;
    }
    let last_user = messages
        .iter()
        .rposition(|message| message.role == "user")?;
    let preferred = messages
        .len()
        .saturating_sub(COMPACT_KEEP_TAIL)
        .max(last_user + 1);
    let mut tail_start = preferred;
    while tail_start < messages.len() {
        let message = &messages[tail_start];
        let safe_start = message.role == "user"
            || (message.role == "assistant" && !message.tool_calls.is_empty());
        if safe_start {
            break;
        }
        tail_start += 1;
    }
    if tail_start >= messages.len() {
        return None;
    }
    let keep_tail = messages[tail_start..].to_vec();
    if keep_tail.is_empty() {
        return None;
    }

    let mut head_indices = Vec::new();
    if let Some(first_user) = messages[..tail_start]
        .iter()
        .position(|message| message.role == "user")
    {
        head_indices.push(first_user);
    }
    let users: Vec<usize> = messages[..tail_start]
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "user")
        .map(|(index, _)| index)
        .collect();
    for index in users.iter().rev().take(COMPACT_KEEP_USERS) {
        if !head_indices.contains(index) {
            head_indices.push(*index);
        }
    }
    head_indices.sort_unstable();
    let keep_head = head_indices
        .iter()
        .map(|index| messages[*index].clone())
        .collect::<Vec<_>>();
    let summarize = messages[..tail_start]
        .iter()
        .enumerate()
        .filter(|(index, _)| !head_indices.contains(index))
        .map(|(_, message)| message.clone())
        .collect::<Vec<_>>();
    if summarize.is_empty() {
        return None;
    }
    let old_tokens = estimate_messages_tokens(&messages[..tail_start]);
    Some(CompactionPlan {
        keep_head,
        keep_tail,
        summarize,
        old_tokens,
    })
}

fn compacted_messages(plan: &CompactionPlan, summary: &str) -> Vec<ChatMessage> {
    let mut messages = Vec::with_capacity(1 + plan.keep_head.len() + plan.keep_tail.len());
    messages.push(ChatMessage {
        role: "system".into(),
        content: format!("[此前对话的压缩摘要]\n{}", summary.trim()),
        ..ChatMessage::default()
    });
    messages.extend(plan.keep_head.iter().cloned());
    messages.extend(plan.keep_tail.iter().cloned());
    messages
}

fn render_compaction_transcript(messages: &[ChatMessage]) -> String {
    let mut output = String::new();
    for message in messages {
        match message.role.as_str() {
            "user" => {
                output.push_str("用户：");
                output.push_str(&truncate(&message.content, 1_500));
                output.push('\n');
            }
            "assistant" => {
                if !message.content.trim().is_empty() {
                    output.push_str("助手：");
                    output.push_str(&truncate(&message.content, 1_200));
                    output.push('\n');
                }
                for call in &message.tool_calls {
                    output.push_str("助手调用工具 ");
                    output.push_str(&call.name);
                    output.push('(');
                    output.push_str(&truncate(&call.arguments, 500));
                    output.push_str(")\n");
                }
            }
            "tool" => {
                output.push_str("工具结果：");
                output.push_str(&truncate(&message.content, 2_000));
                output.push('\n');
            }
            "system" => {
                output.push_str("系统：");
                output.push_str(&truncate(&message.content, 800));
                output.push('\n');
            }
            _ => {}
        }
    }
    let max_chars = 80_000;
    if output.chars().count() <= max_chars {
        return output;
    }
    let head: String = output.chars().take(50_000).collect();
    let tail: String = output
        .chars()
        .rev()
        .take(30_000)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("{head}\n\n…[中间内容省略]…\n\n{tail}")
}

fn compaction_prompt(transcript: &str) -> String {
    format!(
        r#"你是文献整理 agent 的上下文压缩器。请把下面的较早对话压缩成一份中文摘要（最多 1200 字），供后续继续完成任务。

摘要必须保留：
1. 用户的目标、偏好、范围和明确约束；
2. 已完成的检索、导入、元数据更新、笔记写入操作，尽量保留 item_id、key、标题、数量、标签；
3. 关键检索结论、重要元数据，以及失败、跳过或重复的原因；
4. 尚未完成的任务、下一步和需要向用户报告的事项；
5. 当前打开的条目（如果有）。

不要编造事实，不要输出寒暄或额外说明，只输出摘要正文。工具原始结果可以概括，但关键计数和条目标识必须保留。

较早对话：
{transcript}"#
    )
}

fn conversations_path() -> PathBuf {
    match crate::config::active_root() {
        Some(root) => crate::config::workspace_conversations_path(&root),
        None => crate::config::config_path().with_file_name("agent_conversations.json"),
    }
}

fn load_conversations() -> Vec<StoredConversation> {
    let Ok(text) = fs::read_to_string(conversations_path()) else {
        return Vec::new();
    };
    let mut conversations = serde_json::from_str::<ConversationStore>(&text)
        .map(|store| store.conversations)
        .unwrap_or_default();
    conversations.retain(|conversation| !conversation.messages.is_empty());
    conversations.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    conversations.truncate(HISTORY_LIMIT);
    conversations
}

fn save_conversations(conversations: &[StoredConversation]) -> std::io::Result<()> {
    let path = conversations_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let store = ConversationStore {
        conversations: conversations.to_vec(),
    };
    let data = serde_json::to_vec_pretty(&store)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, data)?;
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(&path)?;
    }
    fs::rename(temporary, path)
}

fn conversation_title(messages: &[ChatMessage]) -> String {
    let first = messages
        .iter()
        .find(|message| message.role == "user")
        .map(|message| message.content.trim())
        .unwrap_or_default();
    let line = first.lines().next().unwrap_or_default().trim();
    if line.is_empty() {
        tr!("新对话", "New chat").to_string()
    } else {
        truncate(line, 48)
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn relative_time(updated_at: u64) -> String {
    let elapsed = now_secs().saturating_sub(updated_at);
    match elapsed {
        0..=59 => tr!("刚刚", "just now").to_string(),
        60..=3599 => format!("{} {}", elapsed / 60, tr!("分钟前", "min ago")),
        3600..=86399 => format!("{} {}", elapsed / 3600, tr!("小时前", "h ago")),
        _ => format!("{} {}", elapsed / 86400, tr!("天前", "d ago")),
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut output: String = text.chars().take(max).collect();
    output.push('…');
    output
}

fn slash_query_at(value: &str, cursor: usize) -> Option<(std::ops::Range<usize>, String)> {
    if cursor > value.len() || !value.is_char_boundary(cursor) {
        return None;
    }
    let before = &value[..cursor];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, character)| character.is_whitespace())
        .map(|(index, character)| index + character.len_utf8())
        .unwrap_or(0);
    let token = &before[start..];
    if token.starts_with("//") || !token.starts_with('/') {
        return None;
    }
    let query = &token[1..];
    if query.chars().any(char::is_whitespace) || query.chars().count() > 60 {
        return None;
    }
    Some((start..cursor, query.to_string()))
}

fn filter_slash_items(items: &[SlashItem], query: &str) -> Vec<SlashItem> {
    let query = query.trim();
    let (kind, query) = if let Some(rest) = query.strip_prefix("skill:") {
        (Some(SlashKind::Skill), rest)
    } else if let Some(rest) = query.strip_prefix("mcp:") {
        (Some(SlashKind::Mcp), rest)
    } else {
        (None, query)
    };
    let needle = query.to_lowercase();
    items
        .iter()
        .filter(|item| kind.is_none_or(|kind| item.kind == kind))
        .filter(|item| {
            needle.is_empty()
                || item.name.to_lowercase().contains(&needle)
                || item.detail.to_lowercase().contains(&needle)
        })
        .take(20)
        .cloned()
        .collect()
}

fn is_mention_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '/')
}

/// Resolve `/name` gestures against the current catalogue. Longest names win,
/// so a skill called `read` does not shadow `/read-paper`. Both the plain form
/// and the disambiguating `skill:` / `mcp:` prefixes are accepted.
fn parse_slash_mentions(text: &str, catalog: &[SlashItem]) -> SlashSelections {
    #[derive(Clone)]
    struct Needle {
        kind: SlashKind,
        name: String,
        needle: String,
    }
    let mut needles = Vec::new();
    for item in catalog {
        let name = item.name.trim();
        if name.is_empty() {
            continue;
        }
        needles.push(Needle {
            kind: item.kind,
            name: name.to_string(),
            needle: format!("/{name}"),
        });
        let prefix = match item.kind {
            SlashKind::Skill => "skill",
            SlashKind::Mcp => "mcp",
        };
        needles.push(Needle {
            kind: item.kind,
            name: name.to_string(),
            needle: format!("/{prefix}:{name}"),
        });
    }
    needles.sort_by(|left, right| right.needle.len().cmp(&left.needle.len()));

    let mut selections = SlashSelections::default();
    let mut index = 0;
    while let Some(relative) = text[index..].find('/') {
        let position = index + relative;
        if position > 0
            && text[..position]
                .chars()
                .next_back()
                .is_some_and(is_mention_char)
        {
            index = position + 1;
            continue;
        }
        let rest = &text[position..];
        let mut matched = None;
        for needle in &needles {
            let Some(prefix) = rest.get(..needle.needle.len()) else {
                continue;
            };
            if !prefix.eq_ignore_ascii_case(&needle.needle) {
                continue;
            }
            let end = position + needle.needle.len();
            if text[end..]
                .chars()
                .next()
                .is_none_or(|character| !is_mention_char(character))
            {
                matched = Some(needle.clone());
                break;
            }
        }
        let Some(needle) = matched else {
            index = position + 1;
            continue;
        };
        let target = match needle.kind {
            SlashKind::Skill => &mut selections.skills,
            SlashKind::Mcp => &mut selections.mcps,
        };
        if !target
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&needle.name))
        {
            target.push(needle.name.clone());
        }
        index = position + needle.needle.len();
    }
    selections
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::ToolCall;

    #[test]
    fn selection_reference_token_carries_the_quote_and_page() {
        let reference = ReferenceTarget {
            path: "/tmp/paper.pdf".into(),
            name: "第 3 页 · 一句选中文字".to_string(),
            is_dir: false,
            selection: Some(SelectionReference {
                text: "The  model\nworks.".to_string(),
                title: "A Paper".to_string(),
                page: 3,
            }),
        };
        let token = reference.token().expect("selection token");
        assert_eq!(
            token.text().as_ref(),
            "「The model works.」（《A Paper》第 3 页）"
        );
        assert_eq!(token.label().as_ref(), "第 3 页 · 一句选中文字");
    }

    #[test]
    fn blank_selection_does_not_produce_a_token() {
        let reference = ReferenceTarget {
            path: "/tmp/paper.pdf".into(),
            name: "空".to_string(),
            is_dir: false,
            selection: Some(SelectionReference {
                text: " \n\t ".to_string(),
                title: "A Paper".to_string(),
                page: 1,
            }),
        };
        assert!(reference.token().is_none());
    }

    #[test]
    fn turns_markdown_tables_into_compact_rows() {
        let markdown = "前文\n\n| 标题 | 年份 | DOI |\n| --- | --- | --- |\n| BERT | 2019 | 10.1/x |\n| GPT | 2020 | 10.1/y |\n\n后文";
        let output = sidebar_markdown(markdown);
        assert!(output.contains("**标题 · 年份 · DOI**"));
        assert!(output.contains("- BERT · 2019 · 10.1/x"));
        assert!(output.contains("- GPT · 2020 · 10.1/y"));
        assert!(!output.contains("| ---"));
        assert!(output.contains("后文"));
    }

    #[test]
    fn token_estimate_grows_with_content() {
        let short = vec![ChatMessage::user("hello")];
        let long = vec![
            ChatMessage::user("x".repeat(3_000)),
            ChatMessage::assistant("y".repeat(3_000), vec![]),
        ];
        assert!(estimate_messages_tokens(&long) > estimate_messages_tokens(&short));
        assert!(estimate_messages_tokens(&long) >= 2_000);
    }

    #[test]
    fn compaction_plan_never_starts_tail_on_a_tool_result() {
        let messages = vec![
            ChatMessage::user("整理 LLM 经典论文"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_a".into(),
                    name: "search_papers".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_a", "results"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_b".into(),
                    name: "library_import".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_b", "imported"),
            ChatMessage::assistant("先导入第一批。", vec![]),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_c".into(),
                    name: "library_list".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_c", "9 items"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_d".into(),
                    name: "library_list".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_d", "30 items"),
        ];
        let plan = plan_compaction(&messages).expect("compaction plan");
        assert_eq!(plan.keep_head[0].content, "整理 LLM 经典论文");
        assert_eq!(plan.keep_tail[0].role, "assistant");
        assert!(!plan.keep_tail[0].tool_calls.is_empty());
        let available: HashSet<String> = plan
            .keep_tail
            .iter()
            .flat_map(|message| message.tool_calls.iter().map(|call| call.id.clone()))
            .collect();
        for message in &plan.keep_tail {
            if let Some(id) = &message.tool_call_id {
                assert!(available.contains(id), "orphan tool result {id}");
            }
        }
        assert!(!plan.summarize.is_empty());
        assert!(plan.old_tokens > 0);
    }

    #[test]
    fn compacted_messages_keep_summary_and_valid_tool_pairs() {
        let messages = vec![
            ChatMessage::user("整理 LLM 经典论文"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_a".into(),
                    name: "search_papers".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_a", "results"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_b".into(),
                    name: "library_import".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_b", "imported"),
            ChatMessage::assistant("先导入第一批。", vec![]),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_c".into(),
                    name: "library_list".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_c", "9 items"),
            ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_d".into(),
                    name: "library_list".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatMessage::tool("call_d", "30 items"),
        ];
        let plan = plan_compaction(&messages).expect("compaction plan");
        let compacted = compacted_messages(&plan, "已导入 30 篇，下一步补 DOI。");
        assert_eq!(compacted[0].role, "system");
        assert!(compacted[0].content.contains("30 篇"));
        assert!(compacted.len() < messages.len());
        let available: HashSet<String> = compacted
            .iter()
            .flat_map(|message| message.tool_calls.iter().map(|call| call.id.clone()))
            .collect();
        for message in &compacted {
            if let Some(id) = &message.tool_call_id {
                assert!(available.contains(id), "orphan tool result {id}");
            }
        }
    }

    #[test]
    fn parses_custom_context_window_values() {
        assert_eq!(parse_context_limit("128000").unwrap(), 128_000);
        assert_eq!(parse_context_limit("128k").unwrap(), 128_000);
        assert_eq!(parse_context_limit("1M").unwrap(), 1_000_000);
        assert_eq!(parse_context_limit("96,000").unwrap(), 96_000);
        assert_eq!(parse_context_limit(" 32_000 ").unwrap(), 32_000);
        assert!(parse_context_limit("999").is_err());
        assert!(parse_context_limit("abc").is_err());
        assert!(parse_context_limit("").is_err());
    }

    #[test]
    fn compaction_triggers_before_the_window_fills() {
        assert_eq!(compact_trigger(100_000), 90_000);
        assert_eq!(compact_trigger(8_000), 7_200);
        assert_eq!(compact_trigger(1_000), 900);
        assert!(compact_trigger(500) >= 500);
    }

    #[test]
    fn compaction_plan_requires_enough_history() {
        let messages = vec![
            ChatMessage::user("a"),
            ChatMessage::assistant("b", vec![]),
            ChatMessage::user("c"),
        ];
        assert!(plan_compaction(&messages).is_none());
    }

    fn slash_item(kind: SlashKind, name: &str) -> SlashItem {
        SlashItem {
            kind,
            name: name.to_string(),
            detail: String::new(),
            available: true,
        }
    }

    #[test]
    fn detects_slash_query_only_at_a_word_boundary() {
        let value = "please /re";
        assert_eq!(
            slash_query_at(value, value.len()),
            Some((7..10, "re".to_string()))
        );
        assert_eq!(slash_query_at("hello", 5), None);
        assert_eq!(slash_query_at("/a/b", 4), Some((0..4, "a/b".to_string())));
        assert_eq!(slash_query_at("https://example", 15), None);
    }

    #[test]
    fn resolves_longest_skill_and_mcp_mentions() {
        let catalog = vec![
            slash_item(SlashKind::Skill, "read"),
            slash_item(SlashKind::Skill, "read-paper"),
            slash_item(SlashKind::Mcp, "server-one"),
        ];
        let selections =
            parse_slash_mentions("/read-paper then /read and /mcp:server-one", &catalog);
        let skills: Vec<&str> = selections.skills.iter().map(String::as_str).collect();
        let servers: Vec<&str> = selections.mcps.iter().map(String::as_str).collect();
        assert_eq!(skills, ["read-paper", "read"]);
        assert_eq!(servers, ["server-one"]);

        let no_match = parse_slash_mentions("/read-paperX", &catalog);
        assert!(no_match.skills.is_empty());
        let repeated = parse_slash_mentions("/read /READ /read", &catalog);
        let skills: Vec<&str> = repeated.skills.iter().map(String::as_str).collect();
        assert_eq!(skills, ["read"]);
    }

    #[test]
    fn wrap_long_lines_breaks_only_unbroken_runs() {
        let prose = "two short words with spaces";
        assert_eq!(wrap_long_lines(prose, 18), prose);

        let url = format!("https://example.com/{}", "a".repeat(60));
        let wrapped = wrap_long_lines(&url, 18);
        assert!(wrapped.lines().count() > 1);
        assert!(
            wrapped.lines().all(|line| line.chars().count() <= 18),
            "an unbroken URL must be split"
        );
    }

    #[test]
    fn wrap_long_lines_counts_cjk_as_two_cells() {
        let wrapped = wrap_long_lines(&"汉".repeat(20), 10);
        assert_eq!(wrapped.lines().count(), 4);
        assert!(wrapped.lines().all(|line| line.chars().count() == 5));
    }

    #[test]
    fn old_saved_messages_default_to_no_timestamps() {
        let message: ChatMessage = serde_json::from_value(serde_json::json!({
            "role": "user",
            "content": "hello",
            "tool_calls": [],
            "tool_call_id": null
        }))
        .expect("old history remains readable");
        assert_eq!(message.created_at, None);
        assert_eq!(message.completed_at, None);
        assert_eq!(message.duration_ms, None);

        let message: ChatMessage = serde_json::from_value(serde_json::json!({
            "role": "assistant",
            "content": "done",
            "tool_calls": [],
            "tool_call_id": null,
            "created_at": 10,
            "completed_at": 15
        }))
        .expect("timed message");
        assert_eq!(message.created_at, Some(10));
        assert_eq!(message.completed_at, Some(15));
    }

    #[test]
    fn tool_durations_use_ms_below_one_second() {
        assert_eq!(format_tool_duration(12), "12ms");
        assert_eq!(format_tool_duration(999), "999ms");
        assert_eq!(format_tool_duration(1_234), "1.23s");
        assert_eq!(format_tool_duration(12_400), "12.4s");
    }

    #[test]
    fn tool_icons_cover_the_main_tool_families() {
        assert_eq!(tool_icon("search_papers"), "search");
        assert_eq!(tool_icon("library_get"), "library");
        assert_eq!(tool_icon("note_write"), "file-text");
        assert_eq!(tool_icon("bash"), "code");
        assert_eq!(tool_icon("mcp__server__tool"), "network");
        assert_eq!(tool_icon("pdf_read"), "file-text");
    }

    #[test]
    fn slash_filter_supports_kind_prefixes() {
        let catalog = vec![
            slash_item(SlashKind::Skill, "paper-reading"),
            slash_item(SlashKind::Mcp, "paper-search"),
        ];
        let skills = filter_slash_items(&catalog, "skill:paper");
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].kind, SlashKind::Skill);
        let mcp = filter_slash_items(&catalog, "mcp:paper");
        assert_eq!(mcp.len(), 1);
        assert_eq!(mcp[0].kind, SlashKind::Mcp);
        assert_eq!(filter_slash_items(&catalog, "zzz").len(), 0);
    }
}
