//! Agent configuration page opened from the first Agent menu entry.
//!
//! Users pick between the built-in agent loop, the two native CLI integrations
//! (Claude Code, Codex) and every ACP-compatible platform from the reference
//! catalog. The page verifies the binary, optionally injects the literature
//! tool set over MCP, and records the result. Nothing outside this app's own
//! workspace configuration is modified: the MCP server is handed to the host
//! agent per turn (native config flags or ACP `session/new`).

use std::path::PathBuf;

use gpui::{Context, Div, ElementId, Render, WeakEntity, Window, div, prelude::*, px, rgb};

use crate::{
    agent::{
        config::{self as agent_config, AgentEngine},
        host,
        panel::AgentPanel,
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
                    let engines: Vec<AgentEngine> = AgentEngine::all()
                        .into_iter()
                        .filter(|engine| engine.is_host())
                        .collect();
                    // Each probe spawns a host process, so run them side by
                    // side instead of serializing 17 version checks.
                    std::thread::scope(|scope| {
                        let handles: Vec<_> = engines
                            .into_iter()
                            .map(|engine| scope.spawn(move || host::detect(engine, true)))
                            .collect();
                        handles
                            .into_iter()
                            .filter_map(|handle| handle.join().ok())
                            .collect::<Vec<_>>()
                    })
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
            let outcome = cx
                .background_executor()
                .spawn(async move { host::setup(engine, &root, include_tools) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(existing) = this
                    .infos
                    .iter_mut()
                    .find(|existing| existing.engine == engine)
                {
                    *existing = outcome.info.clone();
                } else {
                    this.infos.push(outcome.info.clone());
                }
                this.setup_steps = outcome.steps;
                this.setup_running = false;
                this.setup_engine = None;
                if outcome.ok {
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
                } else if let Some(error) = outcome.info.error {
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

    /// Status pill for one engine card.
    fn status(&self, engine: AgentEngine) -> Option<(String, u32)> {
        if !engine.is_host() {
            return None;
        }
        match self.info(engine) {
            Some(info) if info.available() => Some((
                info.version
                    .as_deref()
                    .filter(|version| !version.is_empty())
                    .map(|version| format!("v{version}"))
                    .unwrap_or_else(|| tr!("已安装", "Installed").to_string()),
                theme::colors().green,
            )),
            Some(info) if info.needs_adapter() => Some((
                tr!("需要适配器", "Adapter needed").to_string(),
                theme::colors().yellow,
            )),
            Some(_) => Some((
                tr!("未检测到", "Not found").to_string(),
                theme::colors().yellow,
            )),
            None if self.detecting => Some((
                tr!("检测中…", "Detecting…").to_string(),
                theme::colors().faint,
            )),
            None => None,
        }
    }

    fn render_engine_card(&self, engine: AgentEngine, cx: &mut Context<Self>) -> Div {
        let selected = self.selected_engine() == engine;
        let info = self.info(engine);
        let mut card = div()
            .w(px(410.))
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
            .id(ElementId::Name(
                format!("agent-engine-{}", engine.key()).into(),
            ))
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
        if let Some((label, color)) = self.status(engine) {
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
        if !engine.is_host() {
            return card;
        }
        if let Some(info) = info {
            if let Some(path) = &info.path {
                card = card.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(path.display().to_string()),
                );
            }
            // Only the selected card expands the detailed diagnostics; a grid
            // of 17 cards would otherwise be dominated by error boxes.
            if selected
                && let Some(acp) = &info.acp_path
                && info.path.as_ref() != Some(acp)
            {
                card = card.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format!("ACP: {}", acp.display())),
                );
            }
            if selected && let Some(error) = &info.error {
                card = card.child(
                    div()
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(rgb(theme::colors().warning_bg))
                        .border_1()
                        .border_color(rgb(theme::colors().warning_border))
                        .text_size(theme::ui_text(9.))
                        .line_height(theme::ui_text(14.))
                        .text_color(rgb(theme::colors().red))
                        .child(error.clone()),
                );
            }
        }
        if selected && !info.is_some_and(|info| info.available()) {
            card = card.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        format!("安装：{}", engine.install_hint()),
                        format!("Install: {}", engine.install_hint())
                    )),
            );
        }
        if selected && let Some(login) = engine.login_command() {
            card = card.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(format!("登录：{login}"), format!("Sign in: {login}"))),
            );
        }
        card
    }

    fn render_group(
        &self,
        title: &'static str,
        subtitle: &'static str,
        engines: Vec<AgentEngine>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut grid = div().flex().flex_wrap().gap_2();
        for engine in engines {
            grid = grid.child(self.render_engine_card(engine, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(subtitle),
                    ),
            )
            .child(grid)
    }

    fn render_host_setup(&self, cx: &mut Context<Self>) -> Div {
        let engine = self.selected_engine();
        if !engine.is_host() {
            return div();
        }
        let include = self.config.host_agent.include_library_tools;
        let configured = self.config.host_agent.configured_for(engine);
        let can_install = engine
            .acp_template()
            .is_some_and(|template| template.install_command.is_some());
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
                            .child(tr!(
                                format!("{} 配置", engine.label()),
                                format!("{} setup", engine.label())
                            )),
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
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!(
                                "加入 OpenLiterature 文献库工具",
                                "Add OpenLiterature library tools"
                            )),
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
                    .flex_col()
                    .gap_1()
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
                                        button
                                            .cursor_pointer()
                                            .hover(|style| style.opacity(0.9))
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
                                    } else if can_install {
                                        tr!(
                                            "会先补齐缺失的 ACP 适配器（npm），再完成握手与工具自检",
                                            "Installs the missing ACP adapter (npm), then runs the handshake and tool self-check"
                                        )
                                    } else {
                                        tr!(
                                            "只改本应用配置；主机 Agent 的全局配置保持不变",
                                            "Only this app is changed; the host agent's global config stays untouched"
                                        )
                                    }),
                            ),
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
        let builtin = self.render_group(
            tr!("内置 Agent", "Built-in"),
            tr!(
                "使用本应用配置的模型与工具循环",
                "Uses the models configured in this app"
            ),
            vec![AgentEngine::Builtin],
            cx,
        );
        let native = self.render_group(
            tr!("主机原生 CLI", "Native host CLIs"),
            tr!(
                "直接调用已登录的 Claude Code / Codex，无需适配器",
                "Calls a signed-in Claude Code / Codex directly, no adapter"
            ),
            AgentEngine::native_hosts().collect(),
            cx,
        );
        let acp = self.render_group(
            tr!("ACP 兼容 Agent", "ACP-compatible agents"),
            tr!(
                "与参考项目一致的 15 个平台，统一通过 Agent Client Protocol 调用",
                "The reference catalog's 15 platforms, all through the Agent Client Protocol"
            ),
            AgentEngine::acp_hosts().collect(),
            cx,
        );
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
                    .child(builtin)
                    .child(native)
                    .child(acp)
                    .child(self.render_host_setup(cx))
                    .child(
                        div()
                            .pt(px(8.))
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "主机 Agent 仅在你发送消息时启动；对话记录仍保存在当前书库。工作区内修改模式下，主机 Agent 自带的写入与命令工具会被拒绝，请通过文献库工具修改书库。",
                                "Host agents start only when you send a message; transcripts stay in this library. In workspace-write mode the agent's own write and shell tools are rejected; library changes go through the MCP tools."
                            )),
                    ),
            )
    }
}
