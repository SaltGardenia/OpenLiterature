//! Whole-document PDF translation settings.
//!
//! This page mirrors the useful parts of YouyaTranslate: translation provider,
//! target language, bilingual layout, reference handling and glossary. The
//! original page artwork is never edited; the generated PDFs are written next
//! to the source paper.

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, Render, Window, div, prelude::*, px, rgb,
};

use crate::{
    agent::config::{AgentConfig, ProviderConfig},
    config::{self, FullTranslateConfig},
    data::translate::{self, TARGET_LANGUAGES, TargetLanguage},
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Debug)]
pub enum FullTranslatePageEvent {
    OpenModels,
}

#[derive(Clone, Copy)]
enum FullToggle {
    SkipReferences,
    AutoOpen,
}

pub struct FullTranslatePage {
    config: FullTranslateConfig,
    agent: AgentConfig,
    prompt_input: Entity<TextInput>,
    glossary_input: Entity<TextInput>,
    notice: Option<(bool, String)>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl FullTranslatePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let config = config::load().full_translate;
        let agent = crate::agent::config::load_agent();
        let prompt_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "可选：补充全篇翻译要求，留空使用内置学术规范",
                    "Optional whole-paper instruction; leave empty for the built-in academic rules"
                ),
                cx,
            )
        });
        prompt_input.update(cx, |input, cx| {
            input.replace_content(&config.custom_prompt, cx)
        });
        let glossary_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "术语表：Transformer=变换器；ablation=消融，用分号分隔",
                    "Glossary: Transformer=transformer; ablation=ablation, separated by semicolons"
                ),
                cx,
            )
        });
        glossary_input.update(cx, |input, cx| input.replace_content(&config.glossary, cx));
        let prompt_subscription = cx.observe(&prompt_input, |this: &mut Self, input, cx| {
            let value = input.read(cx).content().to_string();
            if this.config.custom_prompt != value {
                this.config.custom_prompt = value;
                this.persist();
                cx.notify();
            }
        });
        let glossary_subscription = cx.observe(&glossary_input, |this: &mut Self, input, cx| {
            let value = input.read(cx).content().to_string();
            if this.config.glossary != value {
                this.config.glossary = value;
                this.persist();
                cx.notify();
            }
        });
        Self {
            config,
            agent,
            prompt_input,
            glossary_input,
            notice: None,
            _subscriptions: vec![prompt_subscription, glossary_subscription],
        }
    }

    pub fn refresh_agent(&mut self, cx: &mut Context<Self>) {
        self.agent = crate::agent::config::load_agent();
        cx.notify();
    }

    fn persist(&self) {
        let _ = config::save_full_translate(&self.config);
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
                format!("已选择 {name} · {model} 作为全篇翻译模型"),
                format!("Using {name} · {model} for whole-document translation")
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
                "已选择 Google 翻译免费接口；长文会分段发送",
                "Using the free Google Translate endpoint; long documents are sent in chunks"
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
                "已清除翻译服务，全篇翻译不会自动回退到 Agent 当前模型",
                "Service cleared. Whole-document translation will not fall back to the agent's active model."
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

    fn set_layout(&mut self, layout: &str, cx: &mut Context<Self>) {
        if self.config.layout == layout {
            return;
        }
        self.config.layout = layout.to_string();
        self.persist();
        cx.notify();
    }

    fn set_output(&mut self, output: &str, cx: &mut Context<Self>) {
        if self.config.output == output {
            return;
        }
        self.config.output = output.to_string();
        self.persist();
        cx.notify();
    }

    fn toggle(&mut self, toggle: FullToggle, cx: &mut Context<Self>) {
        match toggle {
            FullToggle::SkipReferences => {
                self.config.skip_references = !self.config.skip_references
            }
            FullToggle::AutoOpen => self.config.auto_open = !self.config.auto_open,
        }
        self.persist();
        cx.notify();
    }

    fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.agent.provider(id)
    }

    fn selected_agent_model(&self) -> bool {
        self.config.service == translate::SERVICE_AGENT
    }

    fn configuration_note(&self) -> Option<(bool, String)> {
        match self.config.service.as_str() {
            "" => Some((
                false,
                tr!(
                    "尚未选择翻译服务。点击条目页「获取翻译 → 有鸭译」前，请先在下方点选一个 Agent 模型或 Google 翻译。",
                    "No translation service selected. Before using Get translation → YouyaTranslate on an item, pick an agent model or Google Translate below."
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
                if provider.api_key.trim().is_empty() {
                    return Some((
                        true,
                        tr!(
                            "该供应商没有本机 API Key。若服务端不要求密钥可以继续，否则翻译会返回鉴权错误。",
                            "This provider has no local API key. Keyless servers may work; otherwise translation will fail authentication."
                        )
                        .to_string(),
                    ));
                }
                Some((
                    true,
                    tr!(
                        format!(
                            "已选择 {} · {}。待翻译文本会发送到该模型，API Key 只从本机读取。",
                            provider.name, self.config.model
                        ),
                        format!(
                            "Using {} · {}. Text is sent to this model; the API key is read locally.",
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
                    "Using the free Google Translate endpoint without an API key; requests follow the app proxy."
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
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .line_height(px(13.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            )
            .child(div().flex_1())
            .when_some(right, |style, right| style.child(right))
    }
}

impl Drop for FullTranslatePage {
    fn drop(&mut self) {
        self.persist();
    }
}

impl EventEmitter<FullTranslatePageEvent> for FullTranslatePage {}

impl Render for FullTranslatePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("full-translate-page")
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
                    .child(self.output_card(cx))
                    .child(self.style_card()),
            )
    }
}

impl FullTranslatePage {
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
                    .min_w(px(420.))
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("YOUYATRANSLATE"),
                    )
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("全篇翻译", "Whole-document translation")),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .line_height(px(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "有鸭译保留原文页面，在右侧或下一页生成译文；条目页的「获取翻译」可启动任务。默认不选择任何服务，必须由你明确点选。",
                                "YouyaTranslate keeps the original page and lays out the translation beside it or on the next page. Start from Get translation on an item. No service is selected by default."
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
                            .id("full-translate-refresh-models")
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
                                    .text_size(px(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("刷新模型", "Refresh models")),
                            ),
                    ),
            )
    }

    fn status_strip(&self) -> Div {
        let mut strip = div().flex().flex_col().gap_2();
        if let Some((ok, message)) = self.configuration_note() {
            strip = strip.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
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
                    .child(ui::icon(
                        "info",
                        11.,
                        if ok {
                            theme::colors().muted
                        } else {
                            theme::colors().orange
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(9.))
                            .line_height(px(14.))
                            .text_color(rgb(theme::colors().text))
                            .child(message),
                    ),
            );
        }
        if let Some((ok, message)) = &self.notice {
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon(
                        if *ok { "check" } else { "info" },
                        11.,
                        if *ok {
                            theme::colors().accent
                        } else {
                            theme::colors().orange
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(9.))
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
                "Agent models are listed as options only. Nothing is selected by default."
            ),
            None,
        ));
        let mut providers = div().flex().flex_col().gap_2();
        let enabled = self
            .agent
            .providers
            .iter()
            .filter(|provider| provider.enabled)
            .collect::<Vec<_>>();
        if enabled.is_empty() {
            providers = providers.child(
                div()
                    .flex()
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
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("还没有可用的 Agent 模型", "No agent models configured")),
                            )
                            .child(
                                div()
                                    .text_size(px(8.5))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "先在 Agent → 模型 中添加供应商和模型，再回到这里选择。",
                                        "Add a provider and model under Agent → Models, then return here."
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("full-translate-open-models")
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
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(FullTranslatePageEvent::OpenModels)
                            }))
                            .child(
                                div()
                                    .text_size(px(9.))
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
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(theme::semibold())
                        .text_color(rgb(theme::colors().text_strong))
                        .child(provider.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(8.))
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
                        .text_size(px(8.5))
                        .text_color(rgb(theme::colors().faint))
                        .child(tr!("该供应商还没有模型", "This provider has no models")),
                );
            }
            for model in &provider.models {
                let active = selected_here && &self.config.model == model;
                let provider_id = provider.id.clone();
                let model_id = model.clone();
                models = models.child(
                    div()
                        .id(format!("full-translate-model-{}-{}", provider.id, model))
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
                                .text_size(px(8.5))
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
            .id("full-translate-google")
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
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("Google 翻译 · 免费接口", "Google Translate · free endpoint")),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "无需 API Key，长文按段发送；需要可访问 Google 的网络。",
                                "No API key. Long documents are sent in chunks and Google must be reachable."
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
                            .text_size(px(8.))
                            .line_height(px(12.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "切换服务只影响之后启动的任务；不会在启动应用或打开 PDF 时自动翻译。",
                                "Changing the service affects future jobs only; nothing is translated on launch or when a PDF opens."
                            )),
                    )
                    .child(div().flex_1())
                    .when(!self.config.service.is_empty(), |style| {
                        style.child(
                            div()
                                .id("full-translate-clear-service")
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
                                        .text_size(px(8.5))
                                        .text_color(rgb(theme::colors().muted))
                                        .child(tr!("清除选择", "Clear selection")),
                                ),
                        )
                    }),
            );
        card
    }

    fn output_card(&self, cx: &mut Context<Self>) -> Div {
        let mut targets = div().flex().items_center().gap_1().flex_wrap();
        for language in TARGET_LANGUAGES {
            let active = self.config.target_lang == language.code;
            let code = language.code;
            targets = targets.child(
                div()
                    .id(format!("full-translate-target-{}", language.code))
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
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_target(code, cx)))
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(Self::language_name(language)),
                    ),
            );
        }
        let mut layouts = div().flex().items_center().gap_1().flex_wrap();
        for (value, label) in [
            ("side", tr!("左右分栏", "Side by side")),
            ("alternate", tr!("逐页交替", "Page by page")),
        ] {
            let active = self.config.layout == value;
            layouts = layouts.child(
                div()
                    .id(format!("full-translate-layout-{value}"))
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
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layout(value, cx)))
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }
        let mut outputs = div().flex().items_center().gap_1().flex_wrap();
        for (value, label) in [
            ("both", tr!("双语 + 纯译", "Bilingual + translated")),
            ("bilingual", tr!("仅双语", "Bilingual only")),
            ("mono", tr!("仅纯译", "Translated only")),
        ] {
            let active = self.config.output == value;
            outputs = outputs.child(
                div()
                    .id(format!("full-translate-output-{value}"))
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
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_output(value, cx)))
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }
        let mut toggles = div().flex().items_center().gap_1().flex_wrap();
        for (id, label, active, toggle) in [
            (
                "full-translate-skip-refs",
                tr!("跳过参考文献", "Skip references"),
                self.config.skip_references,
                FullToggle::SkipReferences,
            ),
            (
                "full-translate-auto-open",
                tr!("完成后打开译文", "Open result when done"),
                self.config.auto_open,
                FullToggle::AutoOpen,
            ),
        ] {
            toggles = toggles.child(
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
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(toggle, cx)))
                    .when(active, |style| {
                        style.child(ui::icon("check", 9., theme::colors().accent))
                    })
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(label),
                    ),
            );
        }
        self.card()
            .child(self.card_title(
                "columns",
                tr!("输出与版式", "Output and layout"),
                tr!(
                    "译文写入条目文件夹；文件名以「[有鸭译]」开头，不会覆盖原 PDF。",
                    "Results are written to the item folder with a “[有鸭译]” prefix; the original PDF is never overwritten."
                ),
                None,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::section_label(tr!("目标语言", "TARGET")))
                    .child(targets),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::section_label(tr!("对照版式", "LAYOUT")))
                    .child(layouts),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::section_label(tr!("输出文件", "FILES")))
                    .child(outputs),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::section_label(tr!("选项", "OPTIONS")))
                    .child(toggles),
            )
            .child(
                div()
                    .text_size(px(8.))
                    .line_height(px(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "左右分栏适合宽屏阅读；逐页交替适合平板或小窗口。参考文献页默认保留原文。",
                        "Side by side suits wide screens; page by page suits tablets and small windows. Reference pages stay in the original language by default."
                    )),
            )
    }

    fn style_card(&self) -> Div {
        let field = |label: &'static str, input: Entity<TextInput>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(72.))
                        .flex_shrink_0()
                        .text_size(px(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(label.to_uppercase()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(280.))
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .bg(rgb(theme::colors().bg))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .child(input),
                )
        };
        self.card()
            .child(self.card_title(
                "book-open",
                tr!("学术翻译风格", "Academic translation style"),
                tr!(
                    "全篇共享一份术语表与提示词，帮助保持译名和行文一致。",
                    "One glossary and prompt for the whole paper keep terminology and tone consistent."
                ),
                None,
            ))
            .child(field(
                tr!("翻译提示词", "PROMPT"),
                self.prompt_input.clone(),
            ))
            .child(field(
                tr!("术语表", "GLOSSARY"),
                self.glossary_input.clone(),
            ))
            .child(
                div()
                    .text_size(px(8.))
                    .line_height(px(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "术语表每项写成「原文=译名」，用分号或换行分隔。翻译时会把整页文本发给所选服务；未发表或保密文稿请先确认数据使用要求。",
                        "Write each glossary entry as source=target, separated by semicolons or newlines. Page text is sent to the selected service; check data-use requirements before translating confidential work."
                    )),
            )
    }

    fn language_name(language: &TargetLanguage) -> &'static str {
        if crate::i18n::is_zh() {
            language.zh
        } else {
            language.en
        }
    }
}
