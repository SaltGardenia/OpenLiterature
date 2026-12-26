//! Agent configuration page opened from the first Agent menu entry.
//!
//! Users pick between the built-in agent loop and a CLI agent installed on the
//! machine. For host agents the page verifies the binary, optionally injects the
//! literature tool set over MCP, and records the result. Nothing outside this
//! app's own workspace configuration is modified: the MCP server is handed to
//! the host CLI per turn.

use std::path::PathBuf;

use gpui::{Context, Div, ElementId, Render, WeakEntity, Window, div, prelude::*, px, rgb};

use crate::{
    agent::{
        config::{self as agent_config, AgentEngine},
        host, mcp_server,
        panel::AgentPanel,
        permissions::PermissionMode,
    },
    i18n::tr,
    theme, ui,
};

pub struct AgentConfigPage {
    root: PathBuf,
    panel: WeakEntity<AgentPanel>,
    config: agent_config::AgentConfig,
    infos: Vec<host::HostAgentInfo>,
    detecting: bool,
    setup_running: bool,
    setup_engine: Option<AgentEngine>,
    setup_steps: Vec<(bool, String)>,
    error: Option<String>,
    notice: Option<String>,
}

impl AgentConfigPage {
    pub fn new(root: PathBuf, panel: WeakEntity<AgentPanel>, cx: &mut Context<Self>) -> Self {
        let config = agent_config::load_agent();
        let mut page = Self {
            root,
            panel,
            config,
            infos: Vec::new(),
            detecting: true,
            setup_running: false,
            setup_engine: None,
            setup_steps: Vec::new(),
            error: None,
            notice: None,
        };
        page.detect_hosts(cx);
        page
    }

    fn detect_hosts(&mut self, cx: &mut Context<Self>) {
        self.detecting = true;
        cx.spawn(async move |this, cx| {
            let infos = cx
                .background_executor()
                .spawn(async {
                    AgentEngine::HOSTS
                        .iter()
                        .map(|engine| host::detect(*engine, true))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.infos = infos;
                this.detecting = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn info(&self, engine: AgentEngine) -> Option<&host::HostAgentInfo> {
        self.infos.iter().find(|info| info.engine == engine)
    }

    fn selected_engine(&self) -> AgentEngine {
        self.config.engine
    }

    fn select_engine(&mut self, engine: AgentEngine, cx: &mut Context<Self>) {
        if self.setup_running || self.config.engine == engine {
            return;
        }
        self.config.engine = engine;
        self.error = None;
        self.notice = None;
        self.setup_steps.clear();
        self.save(cx);
    }

    fn set_include_tools(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.host_agent.include_library_tools == enabled {
            return;
        }
        self.config.host_agent.include_library_tools = enabled;
        // The last one-click run verified a specific tool set; changing the
        // switch requires running it again before claiming the setup is valid.
        self.config.host_agent.configured = false;
        self.config.host_agent.configured_engine = None;
        self.setup_steps.clear();
        self.notice = None;
        self.save(cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        match self.persist_selection() {
            Ok(()) => {
                if let Some(panel) = self.panel.upgrade() {
                    panel.update(cx, |panel, cx| panel.reload_agent_config(cx));
                }
            }
            Err(error) => {
                self.error = Some(tr!(
                    format!("保存 Agent 配置失败：{error:#}"),
                    format!("Could not save agent settings: {error:#}")
                ));
            }
        }
        cx.notify();
    }

    /// Write only the engine selection and host-tool switch. Providers and
    /// models may have changed in the Settings tab since this page opened, so a
    /// full AgentConfig write would clobber them.
    fn persist_selection(&mut self) -> anyhow::Result<()> {
        let mut latest = agent_config::load_agent();
        latest.engine = self.config.engine;
        latest.host_agent = self.config.host_agent.clone();
        agent_config::save_agent(&latest)?;
        self.config = latest;
        Ok(())
    }

    fn run_setup(&mut self, cx: &mut Context<Self>) {
        let engine = self.config.engine;
        if !engine.is_host() || self.setup_running {
            return;
        }
        self.setup_running = true;
        self.setup_engine = Some(engine);
        self.setup_steps.clear();
        self.error = None;
        self.notice = None;
        let root = self.root.clone();
        let include_tools = self.config.host_agent.include_library_tools;
        cx.spawn(async move |this, cx| {
            let root_for_check = root.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let info = host::detect(engine, true);
                    let mut steps = Vec::new();
                    if !info.available() {
                        steps.push((
                            false,
                            info.error
                                .clone()
                                .unwrap_or_else(|| "主机 Agent 不可用".to_string()),
                        ));
                        return (info, steps, Err(()));
                    }
                    let version = info.version.clone().unwrap_or_default();
                    steps.push((
                        true,
                        tr!(
                            format!("已检测到 {} v{version}", info.label()),
                            format!("Detected {} v{version}", info.label())
                        ),
                    ));
                    steps.push((
                        true,
                        tr!(
                            format!(
                                "可执行文件：{}",
                                info.path
                                    .as_ref()
                                    .map(|path| path.display().to_string())
                                    .unwrap_or_default()
                            ),
                            format!(
                                "Executable: {}",
                                info.path
                                    .as_ref()
                                    .map(|path| path.display().to_string())
                                    .unwrap_or_default()
                            )
                        ),
                    ));
                    if include_tools {
                        match mcp_server::self_check(
                            &root_for_check,
                            PermissionMode::WorkspaceWrite,
                        ) {
                            Ok(count) => {
                                steps.push((
                                    true,
                                    tr!(
                                        format!("文献库 MCP 工具 {count} 个可用"),
                                        format!("{count} library MCP tools available")
                                    ),
                                ));
                            }
                            Err(error) => {
                                steps.push((
                                    false,
                                    tr!(
                                        format!("文献库工具自检失败：{error}"),
                                        format!("Library tool self-check failed: {error}")
                                    ),
                                ));
                                return (info, steps, Err(()));
                            }
                        }
                    } else {
                        steps.push((
                            true,
                            tr!(
                                "未启用文献库工具：主机 Agent 只使用自己的工具",
                                "Library tools are off; the host agent uses its own tools"
                            )
                            .to_string(),
                        ));
                    }
                    steps.push((
                        true,
                        tr!(
                            format!("已启用 {}", info.label()),
                            format!("{} is now the active agent", info.label())
                        ),
                    ));
                    (info, steps, Ok(()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (info, steps, result) = outcome;
                if let Some(existing) = this
                    .infos
                    .iter_mut()
                    .find(|existing| existing.engine == engine)
                {
                    *existing = info.clone();
                } else {
                    this.infos.push(info.clone());
                }
                this.setup_steps = steps;
                this.setup_running = false;
                this.setup_engine = None;
                if result.is_ok() && info.available() {
                    this.config.engine = engine;
                    this.config.host_agent.mark_configured(engine);
                    match this.persist_selection() {
                        Ok(()) => {
                            this.notice = Some(tr!(
                                format!(
                                    "{} 配置完成，可以直接在右侧 Agent 面板对话。",
                                    engine.label()
                                ),
                                format!(
                                    "{} is configured; chat with it in the Agent panel.",
                                    engine.label()
                                )
                            ));
                            if let Some(panel) = this.panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.reload_agent_config(cx));
                            }
                        }
                        Err(error) => {
                            this.error = Some(tr!(
                                format!("保存 Agent 配置失败：{error:#}"),
                                format!("Could not save agent settings: {error:#}")
                            ));
                        }
                    }
                } else if let Some(error) = info.error {
                    this.error = Some(error);
                } else if this.error.is_none() {
                    this.error = Some(
                        tr!(
                            "配置未完成，请查看下方步骤。",
                            "Setup did not finish; see the steps below."
                        )
                        .to_string(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_engine_card(&self, engine: AgentEngine, cx: &mut Context<Self>) -> Div {
        let selected = self.selected_engine() == engine;
        let info = self.info(engine);
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p(px(14.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(if selected {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .bg(rgb(if selected {
                theme::colors().selection
            } else {
                theme::colors().elevated
            }));
        let mut header = div()
            .id(ElementId::Name(format!("agent-engine-{:?}", engine).into()))
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_engine(engine, cx);
            }))
            .child(ui::icon(
                if engine.is_host() { "plug" } else { "sparkles" },
                14.,
                if selected {
                    theme::colors().accent
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .text_size(theme::ui_text(12.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(engine.label()),
            );
        if selected {
            header = header.child(
                div()
                    .h(px(18.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().accent))
                    .text_size(theme::ui_text(8.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().bg))
                    .child(tr!("当前", "ACTIVE")),
            );
        }
        header = header.child(div().flex_1());
        if engine.is_host() {
            let (label, color) = match info {
                Some(info) if info.available() => (
                    info.version
                        .as_deref()
                        .map(|version| format!("v{version}"))
                        .unwrap_or_else(|| tr!("已安装", "Installed").to_string()),
                    theme::colors().green,
                ),
                Some(_) => (
                    tr!("未检测到", "Not found").to_string(),
                    theme::colors().yellow,
                ),
                None if self.detecting => (
                    tr!("检测中…", "Detecting…").to_string(),
                    theme::colors().faint,
                ),
                None => (
                    tr!("未检测", "Not checked").to_string(),
                    theme::colors().faint,
                ),
            };
            header = header.child(
                div()
                    .text_size(theme::ui_text(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(color))
                    .child(label),
            );
        }
        card = card.child(header).child(
            div()
                .text_size(theme::ui_text(9.5))
                .line_height(theme::ui_text(15.))
                .text_color(rgb(theme::colors().muted))
                .child(engine.description()),
        );
        if engine.is_host()
            && let Some(info) = info
        {
            if let Some(path) = &info.path {
                card = card.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(path.display().to_string()),
                );
            }
            if let Some(error) = &info.error {
                card = card.child(
                    div()
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(rgb(theme::colors().warning_bg))
                        .border_1()
                        .border_color(rgb(theme::colors().warning_border))
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().red))
                        .child(error.clone()),
                );
            }
        }
        card
    }

    fn render_host_setup(&self, cx: &mut Context<Self>) -> Div {
        let engine = self.selected_engine();
        if !engine.is_host() {
            return div();
        }
        let include = self.config.host_agent.include_library_tools;
        let configured = self.config.host_agent.configured_for(engine);
        let mut section = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(14.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("文献库工具", "Library tools")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "开启后，主机 Agent 通过 MCP 调用与内置 Agent 相同的检索、阅读、导入、写入与引用工具；权限仍跟随对话输入框左下角的模式。",
                                "When on, the host agent gets the same search, read, import, write and citation tools over MCP. Permissions still follow the composer's mode."
                            )),
                    ),
            )
            .child(
                div()
                    .id("agent-config-tools-toggle")
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(rgb(theme::colors().elevated))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let enabled = !this.config.host_agent.include_library_tools;
                        this.set_include_tools(enabled, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("加入 OpenLiterature 文献库工具", "Add OpenLiterature library tools")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .h(px(18.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(4.))
                            .bg(rgb(if include {
                                theme::colors().accent
                            } else {
                                theme::colors().active
                            }))
                            .text_size(theme::ui_text(8.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(if include {
                                theme::colors().bg
                            } else {
                                theme::colors().faint
                            }))
                            .child(if include {
                                tr!("已开启", "ON")
                            } else {
                                tr!("已关闭", "OFF")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("agent-config-setup")
                            .h(px(30.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(rgb(if self.setup_running {
                                theme::colors().active
                            } else {
                                theme::colors().accent
                            }))
                            .when(!self.setup_running, |button| {
                                button.cursor_pointer().hover(|style| style.opacity(0.9))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_setup(cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(if self.setup_running {
                                        theme::colors().faint
                                    } else {
                                        theme::colors().bg
                                    }))
                                    .child(if self.setup_running {
                                        tr!("正在配置…", "Configuring…")
                                    } else if configured {
                                        tr!("重新检测并配置", "Check and configure again")
                                    } else {
                                        tr!("一键完成配置", "One-click setup")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if configured {
                                theme::colors().green
                            } else {
                                theme::colors().faint
                            }))
                            .child(if configured {
                                tr!("已在本机验证", "Verified on this machine")
                            } else {
                                tr!("修改只保存在本应用，不改动主机 Agent 的全局配置", "Only this app is changed; the host agent's global config stays untouched")
                            }),
                    ),
            );
        if !self.setup_steps.is_empty() {
            let mut steps = div().flex().flex_col().gap_1().pt(px(4.));
            for (ok, step) in &self.setup_steps {
                steps = steps.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(ui::icon(
                            if *ok { "check" } else { "x" },
                            10.,
                            if *ok {
                                theme::colors().green
                            } else {
                                theme::colors().red
                            },
                        ))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .line_height(theme::ui_text(14.))
                                .text_color(rgb(theme::colors().muted))
                                .child(step.clone()),
                        ),
                );
            }
            section = section.child(steps);
        }
        section
    }
}

impl Render for AgentConfigPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let mut status = div().flex().flex_col().gap_2();
        if let Some(notice) = &self.notice {
            status = status.child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().selection))
                    .p(px(9.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().accent))
                    .child(notice.clone()),
            );
        }
        if let Some(error) = &self.error {
            status = status.child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .p(px(9.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        let mut cards = div().flex().flex_col().gap_2();
        cards = cards.child(self.render_engine_card(AgentEngine::Builtin, cx));
        for engine in AgentEngine::HOSTS {
            cards = cards.child(self.render_engine_card(engine, cx));
        }
        div()
            .id("agent-config-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .w_full()
                    .max_w(px(880.))
                    .flex_shrink_0()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(status)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(16.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("选择 Agent", "Choose an agent")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!(
                                        "内置 Agent 使用本应用配置的模型；主机 Agent 使用你已经安装并登录的 CLI。",
                                        "The built-in agent uses models configured here; a host agent uses the CLI you already installed and signed in."
                                    )),
                            ),
                    )
                    .child(cards)
                    .child(self.render_host_setup(cx))
                    .child(
                        div()
                            .pt(px(8.))
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "主机 Agent 仅在你发送消息时启动；对话记录仍保存在当前书库。未检测到 CLI 时，请先在终端安装并登录后点击“重新检测并配置”。",
                                "Host agents start only when you send a message; transcripts stay in this library. If no CLI is found, install and sign in from a terminal, then run the setup again."
                            )),
                    ),
            )
    }
}
