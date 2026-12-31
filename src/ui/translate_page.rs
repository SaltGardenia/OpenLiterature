//! PDF selection translation settings.
//!
//! The page mirrors the useful part of Zotero PDF Translate: pick one service,
//! one target language and a few reader behaviours. Agent providers are shown
//! as options only; nothing is preselected and the agent's active model is
//! never borrowed automatically.

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, Render, Task, Window, div, prelude::*, px, rgb,
};

use crate::{
    agent::config::{AgentConfig, ProviderConfig},
    config::{self, TranslateConfig},
    data::translate::{self, TARGET_LANGUAGES, TargetLanguage},
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Debug)]
pub enum TranslatePageEvent {
    /// Open the agent model settings so the user can add a provider.
    OpenModels,
}

#[derive(Clone, Debug)]
enum TestState {
    Idle,
    Running,
    Done(String),
    Failed(String),
}

#[derive(Clone, Copy)]
enum Toggle {
    Auto,
    Original,
}

pub struct TranslatePage {
    config: TranslateConfig,
    agent: AgentConfig,
    custom_prompt_input: Entity<TextInput>,
    test_input: Entity<TextInput>,
    test_state: TestState,
    notice: Option<(bool, String)>,
    test_task: Option<Task<()>>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl TranslatePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let config = config::load().translate;
        let agent = crate::agent::config::load_agent();
        let custom_prompt_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "可选：补充翻译要求，留空使用内置学术提示词",
                    "Optional extra instruction; leave empty for the built-in academic prompt"
                ),
                cx,
            )
        });
        custom_prompt_input.update(cx, |input, cx| {
            input.replace_content(&config.custom_prompt, cx)
        });
        let test_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "输入一句英文或中文，测试当前翻译服务…",
                    "Type a sentence to test the selected service…"
                ),
                cx,
            )
        });
        let subscription = cx.observe(&custom_prompt_input, |this: &mut Self, input, cx| {
            let value = input.read(cx).content().to_string();
            if this.config.custom_prompt != value {
                this.config.custom_prompt = value;
                this.persist();
                cx.notify();
            }
        });
        Self {
            config,
            agent,
            custom_prompt_input,
            test_input,
            test_state: TestState::Idle,
            notice: None,
            test_task: None,
            _subscriptions: vec![subscription],
        }
    }

    /// Re-read agent providers when the tab is focused or the user asks.
    pub fn refresh_agent(&mut self, cx: &mut Context<Self>) {
        self.agent = crate::agent::config::load_agent();
        cx.notify();
    }

    fn persist(&self) {
        let _ = config::save_translate(&self.config);
    }

    fn choose_agent(&mut self, provider_id: String, model: String, cx: &mut Context<Self>) {
        let name = self
            .agent
            .provider(&provider_id)
            .map(|provider| provider.name.clone())
            .unwrap_or_else(|| provider_id.clone());
        self.config.service = translate::SERVICE_AGENT.to_string();
        self.config.provider_id = provider_id;
        self.config.model = model.clone();
        self.notice = Some((
            true,
            tr!(
                format!("已选择 {name} · {model} 作为划词翻译模型"),
                format!("Using {name} · {model} for selection translation")
            )
            .to_string(),
        ));
        self.persist();
        cx.notify();
    }

    fn choose_google(&mut self, cx: &mut Context<Self>) {
        self.config.service = translate::SERVICE_GOOGLE.to_string();
        self.notice = Some((
            true,
            tr!(
                "已选择 Google 翻译免费接口；它不读取 Agent 的 API 配置",
                "Using the free Google Translate endpoint; it does not read agent API settings"
            )
            .to_string(),
        ));
        self.persist();
        cx.notify();
    }

    fn clear_service(&mut self, cx: &mut Context<Self>) {
        self.config.service.clear();
        self.config.provider_id.clear();
        self.config.model.clear();
        self.notice = Some((
            true,
            tr!(
                "已清除翻译服务。清除后不会自动回退到 Agent 当前模型。",
                "Translation service cleared. It will not fall back to the agent's active model."
            )
            .to_string(),
        ));
        self.persist();
        cx.notify();
    }

    fn set_target(&mut self, code: &str, cx: &mut Context<Self>) {
        if self.config.target_lang == code {
            return;
        }
        self.config.target_lang = code.to_string();
        self.persist();
        cx.notify();
    }

    fn toggle(&mut self, toggle: Toggle, cx: &mut Context<Self>) {
        match toggle {
            Toggle::Auto => self.config.auto_translate = !self.config.auto_translate,
            Toggle::Original => self.config.show_original = !self.config.show_original,
        }
        self.persist();
        cx.notify();
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        let text = self.test_input.read(cx).content().trim().to_string();
        if text.is_empty() {
            self.test_state = TestState::Failed(
                tr!("请先输入要测试的文字", "Enter some text to test first").to_string(),
            );
            cx.notify();
            return;
        }
        if let Err(error) = translate::validate(&self.config) {
            self.test_state = TestState::Failed(format!("{error:#}"));
            cx.notify();
            return;
        }
        self.persist();
        let settings = self.config.clone();
        self.test_state = TestState::Running;
        cx.notify();
        self.test_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { translate::translate(&settings, &text) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.test_state = match result {
                    Ok(text) => TestState::Done(text),
                    Err(error) => TestState::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        }));
    }

    fn selected_agent_model(&self) -> bool {
        self.config.service == translate::SERVICE_AGENT
    }

    fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.agent.provider(id)
    }

    fn configuration_note(&self) -> Option<(bool, String)> {
        match self.config.service.as_str() {
            "" => Some((
                false,
                tr!(
                    "尚未选择翻译服务。OpenLiterature 不会自动使用 Agent 当前模型，也不会在未选择时发起任何请求。",
                    "No translation service selected. OpenLiterature will not borrow the agent's active model or make any request until you choose one."
                )
                .to_string(),
            )),
            translate::SERVICE_AGENT => {
                if self.config.provider_id.is_empty() || self.config.model.is_empty() {
                    return Some((
                        false,
                        tr!("尚未点选具体的 Agent 模型", "Pick a specific agent model first")
                            .to_string(),
                    ));
                }
                let Some(provider) = self.provider(&self.config.provider_id) else {
                    return Some((
                        false,
                        tr!(
                            "所选供应商已不存在，请重新选择模型",
                            "The selected provider no longer exists; choose a model again"
                        )
                        .to_string(),
                    ));
                };
                if !provider.enabled {
                    return Some((
                        false,
                        tr!(
                            "所选供应商已停用，请重新选择模型",
                            "The selected provider is disabled; choose a model again"
                        )
                        .to_string(),
                    ));
                }
                if !provider.models.iter().any(|model| model == &self.config.model) {
                    return Some((
                        false,
                        tr!(
                            "所选模型已不在该供应商的模型列表中，请重新选择",
                            "The selected model is no longer offered; choose another one"
                        )
                        .to_string(),
                    ));
                }
                if !provider.model_enabled(&self.config.model) {
                    return Some((
                        false,
                        tr!(
                            "所选模型已停用，请重新选择或到模型设置中启用",
                            "The selected model is disabled; choose another or enable it in Settings → Models"
                        )
                        .to_string(),
                    ));
                }
                if provider.api_key.trim().is_empty() {
                    return Some((
                        true,
                        tr!(
                            "该供应商没有本机 API Key。若服务端不要求密钥可以继续，否则会返回鉴权错误。",
                            "This provider has no local API key. Requests may work for keyless servers, otherwise authentication will fail."
                        )
                        .to_string(),
                    ));
                }
                Some((
                    true,
                    tr!(
                        format!(
                            "已选择 {} · {}。API Key 从本机 agent_secrets.json 读取，不会写入工作区。",
                            provider.name, self.config.model
                        ),
                        format!(
                            "Using {} · {}. The API key is read from the local agent_secrets.json, never the workspace.",
                            provider.name, self.config.model
                        )
                    )
                    .to_string(),
                ))
            }
            translate::SERVICE_GOOGLE => Some((
                true,
                tr!(
                    "已选择 Google 翻译免费接口，无需 API Key；请求走「设置 → 网络」中的应用代理。",
                    "Using the free Google Translate endpoint without an API key; requests follow the app proxy in Settings → Network."
                )
                .to_string(),
            )),
            _ => Some((
                false,
                tr!(
                    "当前翻译服务不可识别，请重新选择",
                    "The configured service is not recognised; choose again"
                )
                .to_string(),
            )),
        }
    }

    fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(16.))
            .rounded(px(10.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
    }

    fn card_title(
        &self,
        icon: &'static str,
        title: &'static str,
        detail: &'static str,
        right: Option<AnyElement>,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .mt(px(1.))
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().panel_alt))
                    .child(ui::icon(icon, 11., theme::colors().accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .gap_1()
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
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            )
            .child(div().flex_1())
            .when_some(right, |style, right| style.child(right))
    }
}

impl Drop for TranslatePage {
    fn drop(&mut self) {
        self.persist();
    }
}

impl EventEmitter<TranslatePageEvent> for TranslatePage {}

impl Render for TranslatePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .id("translate-page")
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
                    .max_w(px(1080.))
                    .flex_shrink_0()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.header(cx))
                    .child(self.status_strip())
                    .child(self.service_card(cx))
                    .child(self.language_card(cx))
                    .child(self.behaviour_card(cx))
                    .child(self.test_card(cx)),
            )
    }
}

impl TranslatePage {
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let (label, color) = match self.config.service.as_str() {
            translate::SERVICE_AGENT => (
                tr!("AGENT 模型", "AGENT MODEL").to_string(),
                theme::colors().accent,
            ),
            translate::SERVICE_GOOGLE => (
                tr!("GOOGLE 翻译", "GOOGLE TRANSLATE").to_string(),
                theme::colors().accent,
            ),
            _ => (
                tr!("未选择服务", "NO SERVICE").to_string(),
                theme::colors().faint,
            ),
        };
        div()
            .flex()
            .items_end()
            .gap_4()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("PDF TRANSLATE"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("划词翻译", "Selection translation")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "在 PDF 中选中文字，点击浮动工具条上的「翻译」即可查看结果。默认不选择任何服务，也不会自动调用 Agent 的当前模型。",
                                "Select text in a PDF and click Translate on the floating toolbar. No service is selected by default, and the agent's active model is never called automatically."
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::chip(&label, color))
                    .child(
                        div()
                            .id("translate-refresh-models")
                            .h(px(27.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().panel))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_agent(cx)))
                            .child(ui::icon("refresh", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("刷新模型", "Refresh models")),
                            ),
                    ),
            )
    }

    fn status_strip(&self) -> Div {
        let mut strip = div().w_full().flex().flex_col().gap_2();
        if let Some((ok, message)) = self.configuration_note() {
            strip = strip.child(
                div()
                    .relative()
                    .w_full()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(if ok {
                        theme::colors().panel_alt
                    } else {
                        theme::colors().warning_bg
                    }))
                    .border_1()
                    .border_color(rgb(if ok {
                        theme::colors().border_soft
                    } else {
                        theme::colors().warning_border
                    }))
                    .child(div().absolute().left(px(9.)).top(px(9.)).child(ui::icon(
                        "info",
                        11.,
                        if ok {
                            theme::colors().muted
                        } else {
                            theme::colors().orange
                        },
                    )))
                    .child(
                        div()
                            .w_full()
                            .pl(px(19.))
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(14.))
                            .text_color(rgb(theme::colors().text))
                            .child(message),
                    ),
            );
        }
        if let Some((ok, message)) = &self.notice {
            strip = strip.child(
                div()
                    .relative()
                    .w_full()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(div().absolute().left(px(9.)).top(px(9.)).child(ui::icon(
                        if *ok { "check" } else { "info" },
                        11.,
                        if *ok {
                            theme::colors().accent
                        } else {
                            theme::colors().orange
                        },
                    )))
                    .child(
                        div()
                            .w_full()
                            .pl(px(19.))
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(message.clone()),
                    ),
            );
        }
        strip
    }

    fn service_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = self.card().child(self.card_title(
            "globe",
            tr!("翻译服务", "Translation service"),
            tr!(
                "只展示 Agent 已配置的模型，供你明确点选；默认全部未选中。",
                "Agent providers are listed as options only. Nothing is selected by default."
            ),
            None,
        ));
        let mut providers = div().flex().flex_col().gap_2();
        let enabled = self
            .agent
            .providers
            .iter()
            .filter(|provider| provider.enabled && provider.enabled_models().next().is_some())
            .collect::<Vec<_>>();
        if enabled.is_empty() {
            providers = providers.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .p(px(12.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_basis(px(160.))
                            .flex_grow(1.)
                            .flex_shrink(1.)
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("还没有可用的 Agent 模型", "No agent models configured")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "先在 Agent → 模型 中添加供应商和模型，再回到这里选择。",
                                        "Add a provider and model under Agent → Models, then return here."
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("translate-open-models-empty")
                            .ml(px(30.))
                            .flex_shrink_0()
                            .h(px(26.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().selection))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TranslatePageEvent::OpenModels)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("打开模型设置", "Open model settings")),
                            ),
                    ),
            );
        }
        for provider in enabled {
            let selected_here =
                self.selected_agent_model() && self.config.provider_id == provider.id;
            let mut header = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w(px(0.))
                        .text_size(theme::ui_text(10.))
                        .font_weight(theme::semibold())
                        .text_color(rgb(theme::colors().text_strong))
                        .child(provider.name.clone()),
                )
                .child(
                    div()
                        .max_w(px(320.))
                        .min_w(px(0.))
                        .truncate()
                        .text_size(theme::ui_text(8.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(provider.base_url.clone()),
                )
                .child(div().flex_1());
            if selected_here {
                header = header.child(ui::chip(
                    tr!("当前选择", "SELECTED"),
                    theme::colors().accent,
                ));
            }
            if provider.api_key.trim().is_empty() {
                header = header.child(ui::chip(
                    tr!("无 API KEY", "NO API KEY"),
                    theme::colors().orange,
                ));
            }
            let mut models = div().flex().items_center().gap_1().flex_wrap();
            if provider.models.is_empty() {
                models = models.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("该供应商还没有模型", "This provider has no models")),
                );
            }
            for model in provider.enabled_models() {
                let active = selected_here && &self.config.model == model;
                let provider_id = provider.id.clone();
                let model_id = model.clone();
                models = models.child(
                    div()
                        .id(format!("translate-model-{}-{}", provider.id, model))
                        .h(px(25.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(4.))
                        .bg(rgb(if active {
                            theme::colors().selection
                        } else {
                            theme::colors().bg
                        }))
                        .border_1()
                        .border_color(rgb(if active {
                            theme::colors().accent
                        } else {
                            theme::colors().border_soft
                        }))
                        .cursor_pointer()
                        .hover(|style| style.border_color(rgb(theme::colors().accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_agent(provider_id.clone(), model_id.clone(), cx);
                        }))
                        .when(active, |style| {
                            style.child(ui::icon("check", 9., theme::colors().accent))
                        })
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(if active {
                                    theme::colors().accent
                                } else {
                                    theme::colors().text
                                }))
                                .child(model.clone()),
                        ),
                );
            }
            providers = providers.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(11.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(if selected_here {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .child(header)
                    .child(models),
            );
        }

        let google_active = self.config.service == translate::SERVICE_GOOGLE;
        let google = div()
            .id("translate-service-google")
            .flex()
            .items_center()
            .gap_3()
            .p(px(11.))
            .rounded(px(7.))
            .bg(rgb(if google_active {
                theme::colors().selection
            } else {
                theme::colors().panel_alt
            }))
            .border_1()
            .border_color(rgb(if google_active {
                theme::colors().accent
            } else {
                theme::colors().border_soft
            }))
            .cursor_pointer()
            .hover(|style| style.border_color(rgb(theme::colors().accent)))
            .on_click(cx.listener(|this, _, _, cx| this.choose_google(cx)))
            .child(ui::icon(
                "globe",
                14.,
                if google_active {
                    theme::colors().accent
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("Google 翻译 · 免费接口", "Google Translate · free endpoint")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "无需 API Key，适合快速翻译；请求受网络与代理设置影响。",
                                "No API key required. Requests depend on your network and proxy settings."
                            )),
                    ),
            )
            .child(div().flex_1())
            .when(google_active, |style| {
                style.child(ui::icon("check", 12., theme::colors().accent))
            });

        card = card
            .child(ui::section_label(tr!("AGENT 模型", "AGENT MODELS")))
            .child(providers)
            .child(ui::section_label(tr!("内置服务", "BUILT-IN")))
            .child(google)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .text_size(theme::ui_text(8.))
                            .line_height(theme::ui_text(12.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "切换服务只影响后续翻译；已选内容不会在应用启动或打开 PDF 时自动发送。",
                                "Changing the service affects future translations only; selections are never sent on launch or when a PDF opens."
                            )),
                    )
                    .child(div().flex_1())
                    .when(!self.config.service.is_empty(), |style| {
                        style.child(
                            div()
                                .id("translate-clear-service")
                                .h(px(23.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(|this, _, _, cx| this.clear_service(cx)))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(8.5))
                                        .text_color(rgb(theme::colors().muted))
                                        .child(tr!("清除选择", "Clear selection")),
                                ),
                        )
                    }),
            );
        card
    }

    fn language_card(&self, cx: &mut Context<Self>) -> Div {
        let mut chips = div().flex().items_center().gap_1().flex_wrap();
        for language in TARGET_LANGUAGES {
            let active = self.config.target_lang == language.code;
            let code = language.code;
            chips = chips.child(
                div()
                    .id(format!("translate-target-{}", language.code))
                    .h(px(26.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(if active {
                        theme::colors().selection
                    } else {
                        theme::colors().panel_alt
                    }))
                    .border_1()
                    .border_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_target(code, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(Self::language_name(language)),
                    ),
            );
        }
        self.card()
            .child(self.card_title(
                "book-open",
                tr!("目标语言", "Target language"),
                tr!(
                    "源语言自动检测；选中的语言会随设置保存。",
                    "The source language is detected automatically; the target is saved with these settings."
                ),
                None,
            ))
            .child(chips)
    }

    fn language_name(language: &TargetLanguage) -> &'static str {
        if crate::i18n::is_zh() {
            language.zh
        } else {
            language.en
        }
    }

    fn behaviour_card(&self, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str,
                      label: &'static str,
                      active: bool,
                      action: Toggle,
                      cx: &mut Context<Self>| {
            div()
                .id(id)
                .h(px(25.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(4.))
                .bg(rgb(if active {
                    theme::colors().selection
                } else {
                    theme::colors().panel_alt
                }))
                .border_1()
                .border_color(rgb(if active {
                    theme::colors().accent
                } else {
                    theme::colors().border_soft
                }))
                .cursor_pointer()
                .when(active, |element| {
                    element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                })
                .when(!active, |element| {
                    element.hover(|style| style.bg(rgb(theme::colors().hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(action, cx)))
                .when(active, |style| {
                    style.child(ui::icon("check", 9., theme::colors().accent))
                })
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        }))
                        .child(label),
                )
                .into_any_element()
        };
        let mut toggles = div()
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .child(toggle(
                "translate-auto",
                tr!("选中即翻译", "Translate on selection"),
                self.config.auto_translate,
                Toggle::Auto,
                cx,
            ))
            .child(toggle(
                "translate-show-original",
                tr!("显示原文", "Show source text"),
                self.config.show_original,
                Toggle::Original,
                cx,
            ));
        if self.selected_agent_model() {
            toggles = toggles.child(
                div()
                    .ml(px(4.))
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(27.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(self.custom_prompt_input.clone()),
            );
        }
        self.card()
            .child(self.card_title(
                "settings",
                tr!("阅读器行为", "Reader behaviour"),
                tr!(
                    "默认关闭自动翻译；只有点击「翻译」或主动开启后才会发起请求。",
                    "Automatic translation is off by default; requests run only after you click Translate or enable it here."
                ),
                None,
            ))
            .child(toggles)
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "自定义提示词仅用于 Agent 模型。翻译结果会保留公式、引用标记与专有名词，并显示在 PDF 选区旁的弹窗中。",
                        "The custom instruction applies to agent models only. Results preserve formulas, citation markers and proper nouns, and appear next to the PDF selection."
                    )),
            )
    }

    fn test_card(&self, cx: &mut Context<Self>) -> Div {
        let mut result = div().flex().flex_col().gap_1();
        match &self.test_state {
            TestState::Idle => {
                result = result.child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!(
                            "测试会使用当前选择发起一次真实的翻译请求。",
                            "Testing sends one real request with the current selection."
                        )),
                );
            }
            TestState::Running => {
                result = result.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ui::icon("clock", 10., theme::colors().accent))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().muted))
                                .child(tr!("正在翻译…", "Translating…")),
                        ),
                );
            }
            TestState::Done(text) => {
                result = result.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ui::icon("check", 10., theme::colors().accent))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().muted))
                                .child(format!(
                                    "{} · {}",
                                    translate::target_label(&self.config.target_lang),
                                    translate::engine_label(&self.config)
                                )),
                        ),
                );
                result = result.child(
                    div()
                        .p(px(9.))
                        .rounded(px(5.))
                        .bg(rgb(theme::colors().panel_alt))
                        .text_size(theme::ui_text(10.))
                        .line_height(theme::ui_text(15.))
                        .text_color(rgb(theme::colors().text))
                        .child(text.clone()),
                );
            }
            TestState::Failed(error) => {
                result = result.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .p(px(9.))
                        .rounded(px(5.))
                        .bg(rgb(theme::colors().warning_bg))
                        .border_1()
                        .border_color(rgb(theme::colors().warning_border))
                        .child(ui::icon("info", 10., theme::colors().orange))
                        .child(
                            div()
                                .flex_1()
                                .text_size(theme::ui_text(9.))
                                .line_height(theme::ui_text(14.))
                                .text_color(rgb(theme::colors().text))
                                .child(error.clone()),
                        ),
                );
            }
        }
        self.card()
            .child(self.card_title(
                "sparkles",
                tr!("测试翻译", "Test translation"),
                tr!(
                    "确认所选服务、密钥与网络是否可用；不会保存测试文字。",
                    "Check that the selected service, key and network work. Test text is not saved."
                ),
                None,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(28.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(self.test_input.clone()),
                    )
                    .child(
                        div()
                            .id("translate-test-button")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().selection))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, _, cx| this.run_test(cx)))
                            .child(ui::icon("globe", 10., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("测试", "Test")),
                            ),
                    ),
            )
            .child(result)
    }
}
