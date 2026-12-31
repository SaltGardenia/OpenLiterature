//! Whole-document PDF translation settings.
//!
//! This page mirrors the useful parts of YouyaTranslate: translation provider,
//! target language, bilingual layout, reference handling and glossary. The
//! original page artwork is never edited; the generated PDFs are written next
//! to the source paper.

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, IntoElement, Render, Window, div, prelude::*,
    px, rgb,
};

use crate::{
    agent::config::{AgentConfig, ProviderConfig},
    coco_translate,
    config::{self, FullTranslateConfig},
    data::translate::{self, TARGET_LANGUAGES, TargetLanguage},
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FullTranslateSection {
    Youya,
    Coco,
}

#[derive(Clone, Debug)]
pub enum FullTranslatePageEvent {
    OpenModels,
}

#[derive(Clone, Copy)]
enum FullToggle {
    SkipReferences,
    AutoOpen,
}

struct CocoRefresh {
    signed_in: bool,
    plans: Option<coco_translate::Plans>,
    account: Option<coco_translate::Account>,
    error: Option<String>,
}

pub struct FullTranslatePage {
    config: FullTranslateConfig,
    agent: AgentConfig,
    prompt_input: Entity<TextInput>,
    glossary_input: Entity<TextInput>,
    notice: Option<(bool, String)>,
    section: FullTranslateSection,
    coco_signed_in: bool,
    coco_account: Option<coco_translate::Account>,
    coco_plans: Option<coco_translate::Plans>,
    coco_busy: bool,
    coco_login_pending: bool,
    coco_message: Option<(bool, String)>,
    coco_task: Option<gpui::Task<()>>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl FullTranslatePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let config = config::load().full_translate;
        let agent = crate::agent::config::load_agent();
        let prompt_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "可选：补充全文翻译要求，留空使用内置学术规范",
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
        let mut page = Self {
            config,
            agent,
            prompt_input,
            glossary_input,
            notice: None,
            section: FullTranslateSection::Youya,
            coco_signed_in: false,
            coco_account: None,
            coco_plans: None,
            coco_busy: false,
            coco_login_pending: false,
            coco_message: None,
            coco_task: None,
            _subscriptions: vec![prompt_subscription, glossary_subscription],
        };
        page.refresh_coco(cx);
        page
    }

    pub fn refresh_agent(&mut self, cx: &mut Context<Self>) {
        self.agent = crate::agent::config::load_agent();
        cx.notify();
    }

    pub fn show_youya(&mut self, cx: &mut Context<Self>) {
        self.set_section(FullTranslateSection::Youya, cx);
    }

    pub fn show_coco(&mut self, cx: &mut Context<Self>) {
        self.set_section(FullTranslateSection::Coco, cx);
    }

    fn persist(&self) {
        let _ = config::save_full_translate(&self.config);
    }

    fn set_section(&mut self, section: FullTranslateSection, cx: &mut Context<Self>) {
        if self.section == section {
            return;
        }
        self.section = section;
        cx.notify();
    }

    fn refresh_coco(&mut self, cx: &mut Context<Self>) {
        if self.coco_busy {
            return;
        }
        self.coco_busy = true;
        self.coco_message = None;
        cx.notify();
        self.coco_task = Some(cx.spawn(async move |this, cx| {
            let refresh = cx
                .background_executor()
                .spawn(async move {
                    let mut error = None;
                    let mut signed_in = false;
                    let mut account = None;
                    let mut client = match coco_translate::Client::from_stored() {
                        Ok(client) => client,
                        Err(failure) => {
                            error = Some(format!("{failure:#}"));
                            None
                        }
                    };
                    if client.is_some() {
                        signed_in = true;
                    }
                    let plans = match coco_translate::Client::public().fetch_plans() {
                        Ok(plans) => Some(plans),
                        Err(failure) => {
                            if error.is_none() {
                                error = Some(format!("{failure:#}"));
                            }
                            None
                        }
                    };
                    if let Some(client) = client.as_mut() {
                        match client.fetch_account() {
                            Ok(value) => account = Some(value),
                            Err(failure) => {
                                if error.is_none() {
                                    error = Some(format!("{failure:#}"));
                                }
                            }
                        }
                    }
                    CocoRefresh {
                        signed_in,
                        plans,
                        account,
                        error,
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.coco_busy = false;
                this.coco_signed_in = refresh.signed_in;
                this.coco_account = refresh.account;
                if refresh.plans.is_some() {
                    this.coco_plans = refresh.plans;
                }
                if let Some(error) = refresh.error {
                    this.coco_message = Some((false, error));
                }
                cx.notify();
            });
        }));
    }

    fn start_coco_login(&mut self, cx: &mut Context<Self>) {
        if self.coco_login_pending || self.coco_busy {
            return;
        }
        self.coco_login_pending = true;
        self.coco_message = Some((
            true,
            tr!(
                "已在浏览器打开椰子翻译授权页，完成登录后会自动返回。",
                "CocoTranslate authorization was opened in your browser and will return automatically."
            )
            .to_string(),
        ));
        cx.notify();
        let locale = coco_translate::locale_for_ui(crate::i18n::is_zh());
        self.coco_task = Some(cx.spawn(async move |this, cx| {
            let start = cx
                .background_executor()
                .spawn(async move { coco_translate::begin_login(locale) })
                .await;
            let start = match start {
                Ok(start) => start,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.coco_login_pending = false;
                        this.coco_message = Some((false, format!("{error:#}")));
                        cx.notify();
                    });
                    return;
                }
            };
            let url = start.url.clone();
            if this
                .update(cx, |this, cx| {
                    this.coco_login_pending = true;
                    cx.open_url(&url);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            let outcome = start.receiver.recv().await;
            let code = match outcome {
                Ok(coco_translate::LoginOutcome::Code(code)) => code,
                Ok(coco_translate::LoginOutcome::Denied(reason)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.coco_login_pending = false;
                        this.coco_message = Some((
                            false,
                            tr!(
                                format!("椰子翻译登录已取消：{reason}"),
                                format!("CocoTranslate login was cancelled: {reason}")
                            ),
                        ));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => {
                    let _ = this.update(cx, |this, cx| {
                        this.coco_login_pending = false;
                        this.coco_message = Some((
                            false,
                            tr!(
                                "椰子翻译登录等待超时，请重新点击登录。",
                                "CocoTranslate login timed out; click Sign in again."
                            )
                            .to_string(),
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            let verifier = start.verifier.clone();
            let refresh = cx
                .background_executor()
                .spawn(async move {
                    let tokens = coco_translate::exchange_code(&code, &verifier)?;
                    let mut client = coco_translate::Client::new(tokens);
                    client.save()?;
                    let plans = coco_translate::Client::public().fetch_plans().ok();
                    let account = client.fetch_account().ok();
                    Ok::<_, anyhow::Error>(CocoRefresh {
                        signed_in: true,
                        plans,
                        account,
                        error: None,
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.coco_login_pending = false;
                match refresh {
                    Ok(refresh) => {
                        this.coco_signed_in = true;
                        this.coco_account = refresh.account;
                        if refresh.plans.is_some() {
                            this.coco_plans = refresh.plans;
                        }
                        this.coco_message = Some((
                            true,
                            tr!("椰子翻译登录成功", "Signed in to CocoTranslate").to_string(),
                        ));
                    }
                    Err(error) => {
                        this.coco_message = Some((false, format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn logout_coco(&mut self, cx: &mut Context<Self>) {
        if self.coco_busy {
            return;
        }
        self.coco_message = Some((
            true,
            tr!("正在退出椰子翻译…", "Signing out of CocoTranslate…").to_string(),
        ));
        cx.notify();
        self.coco_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async {
                    if let Ok(Some(mut client)) = coco_translate::Client::from_stored() {
                        client.logout();
                    } else {
                        let _ = config::clear_coco_session();
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.coco_signed_in = false;
                this.coco_account = None;
                this.coco_message = Some((
                    true,
                    tr!("已退出椰子翻译", "Signed out of CocoTranslate").to_string(),
                ));
                cx.notify();
            });
        }));
    }

    fn choose_coco_model(&mut self, model: &str, cx: &mut Context<Self>) {
        if self.config.coco_model == model {
            return;
        }
        self.config.coco_model = model.to_string();
        self.persist();
        self.coco_message = Some((
            true,
            tr!(
                format!("椰子翻译模型已切换为 {model}"),
                format!("CocoTranslate now uses {model}")
            ),
        ));
        cx.notify();
    }

    fn set_coco_target(&mut self, code: &str, cx: &mut Context<Self>) {
        if self.config.coco_target_lang == code {
            return;
        }
        self.config.coco_target_lang = code.to_string();
        self.persist();
        cx.notify();
    }

    fn set_coco_output(&mut self, output: &str, cx: &mut Context<Self>) {
        if self.config.coco_output == output {
            return;
        }
        self.config.coco_output = output.to_string();
        self.persist();
        cx.notify();
    }

    fn toggle_coco_auto_open(&mut self, cx: &mut Context<Self>) {
        self.config.coco_auto_open = !self.config.coco_auto_open;
        self.persist();
        cx.notify();
    }

    fn effective_coco_model(&self) -> String {
        if !self.config.coco_model.trim().is_empty() {
            self.config.coco_model.clone()
        } else {
            self.coco_plans
                .as_ref()
                .map(coco_translate::Plans::default_model)
                .unwrap_or_else(|| "gpt-6-luna".to_string())
        }
    }

    fn coco_model_locked(&self, model: &coco_translate::Model) -> bool {
        if !self.coco_signed_in {
            return true;
        }
        if model.free_grant {
            return false;
        }
        let Some(account) = &self.coco_account else {
            return true;
        };
        let plan = account.plan_key();
        let Some(plans) = &self.coco_plans else {
            return true;
        };
        let tiers = plans
            .skus
            .iter()
            .find(|sku| sku.plan_key == plan)
            .map(|sku| sku.accessible_tiers.as_slice())
            .unwrap_or(&[]);
        !tiers.iter().any(|tier| tier == &model.quota_tier)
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
                format!("已选择 {name} · {model} 作为全文翻译模型"),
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
                "已清除翻译服务，全文翻译不会自动回退到 Agent 当前模型",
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
                    "尚未选择翻译服务，请先在下方点选一个模型或 Google 翻译。",
                    "Pick a translation model or Google Translate below."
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
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg))
            .child(self.sidebar(cx))
            .child(
                div()
                    .id("full-translate-content-scroll")
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1080.))
                            .flex_shrink_0()
                            .p(px(24.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(match self.section {
                                FullTranslateSection::Youya => self.youya_content(cx),
                                FullTranslateSection::Coco => self.coco_content(cx),
                            }),
                    ),
            )
    }
}

impl FullTranslatePage {
    fn youya_content(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.header(cx))
            .child(self.status_strip())
            .child(self.service_card(cx))
            .child(self.output_card(cx))
            .child(self.style_card())
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut column = div()
            .w(px(190.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(theme::colors().border_soft))
            .bg(rgb(theme::colors().panel))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap_2();
        column = column
            .child(
                div()
                    .px(px(6.))
                    .pb(px(6.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::section_label(tr!("全文翻译", "FULL TRANSLATION")))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .line_height(theme::ui_text(12.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "选择翻译模式并配置对应服务",
                                "Choose a translation mode and configure its service"
                            )),
                    ),
            )
            .child(self.sidebar_item(
                FullTranslateSection::Youya,
                "book-open",
                tr!("有鸭译", "YouyaTranslate"),
                tr!(
                    "本地排版 · 双语 / 纯译",
                    "Local layout · bilingual / translated"
                ),
                None,
                cx,
            ))
            .child(self.sidebar_item(
                FullTranslateSection::Coco,
                "sparkles",
                tr!("椰子翻译", "CocoTranslate"),
                tr!("云端 AI 精译", "Cloud AI translation"),
                Some(if self.coco_signed_in {
                    (
                        tr!("已登录", "SIGNED IN").to_string(),
                        theme::colors().green,
                    )
                } else {
                    (
                        tr!("未登录", "SIGNED OUT").to_string(),
                        theme::colors().orange,
                    )
                }),
                cx,
            ));
        column
    }

    fn sidebar_item(
        &self,
        section: FullTranslateSection,
        icon: &'static str,
        title: &'static str,
        detail: &'static str,
        status: Option<(String, u32)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.section == section;
        let mut item = div()
            .id(match section {
                FullTranslateSection::Youya => "full-translate-sidebar-youya",
                FullTranslateSection::Coco => "full-translate-sidebar-coco",
            })
            .p(px(9.))
            .flex()
            .items_start()
            .gap_2()
            .rounded(px(7.))
            .cursor_pointer()
            .bg(rgb(if active {
                theme::colors().selection
            } else {
                theme::colors().panel
            }))
            .border_1()
            .border_color(rgb(if active {
                theme::colors().accent
            } else {
                theme::colors().border_soft
            }))
            .when(active, |element| {
                element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
            })
            .when(!active, |element| {
                element.hover(|style| style.bg(rgb(theme::colors().hover)))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.set_section(section, cx)))
            .child(
                div()
                    .mt(px(1.))
                    .size(px(20.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().panel_alt))
                    .child(ui::icon(
                        icon,
                        11.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .line_height(theme::ui_text(11.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            );
        if let Some((label, color)) = status {
            item = item.child(
                div()
                    .text_size(theme::ui_text(7.))
                    .font_family(theme::MONO)
                    .text_color(rgb(color))
                    .child(label),
            );
        }
        item
    }

    fn coco_content(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.coco_header(cx))
            .child(self.coco_status_strip())
            .child(self.coco_account_card(cx))
            .child(self.coco_settings_card(cx))
            .child(self.coco_output_card(cx))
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
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("YOUYATRANSLATE"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("全文翻译", "Full translation")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "有鸭译保留原文页面，在右侧或下一页生成译文；条目页的「获取全文翻译」可启动任务。默认不选择任何服务，必须由你明确点选。",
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
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("刷新模型", "Refresh models")),
                            ),
                    ),
            )
    }

    fn coco_header(&self, cx: &mut Context<Self>) -> Div {
        let (label, color) = if self.coco_signed_in {
            (
                tr!("已登录椰子翻译", "COCOTRANSLATE SIGNED IN").to_string(),
                theme::colors().green,
            )
        } else {
            (
                tr!("未登录椰子翻译", "COCOTRANSLATE SIGNED OUT").to_string(),
                theme::colors().orange,
            )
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
                            .child("COCOTRANSLATE"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("椰子翻译", "CocoTranslate")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "云端 AI 精译，上传 PDF 后生成双语对照与纯译文；按椰子翻译账户的模型和额度计费。",
                                "Cloud AI translation that turns a PDF into bilingual and translated-only versions; billing follows the CocoTranslate model and plan."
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
                            .id("coco-open-web")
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
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url("https://cocotranslate.com");
                            }))
                            .child(ui::icon("external-link", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("打开官网", "Open website")),
                            ),
                    ),
            )
    }

    fn coco_status_strip(&self) -> Div {
        let mut strip = div().w_full().flex().flex_col().gap_2();
        if self.coco_busy || self.coco_login_pending {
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
                    .child(ui::icon("refresh", 11., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(if self.coco_login_pending {
                                tr!(
                                    "正在等待浏览器完成登录…",
                                    "Waiting for the browser to finish signing in…"
                                )
                            } else {
                                tr!(
                                    "正在读取椰子翻译账户…",
                                    "Loading the CocoTranslate account…"
                                )
                            }),
                    ),
            );
        }
        if let Some((ok, message)) = &self.coco_message {
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(if *ok {
                        theme::colors().panel_alt
                    } else {
                        theme::colors().warning_bg
                    }))
                    .border_1()
                    .border_color(rgb(if *ok {
                        theme::colors().border_soft
                    } else {
                        theme::colors().warning_border
                    }))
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
                            .flex_1()
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().text))
                            .child(message.clone()),
                    ),
            );
        }
        strip
    }

    fn coco_account_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = self.card().child(self.card_title(
            "sparkles",
            tr!("账户与额度", "Account and quota"),
            tr!(
                "登录椰子翻译后即可使用云端 AI 精译；登录信息只保存在本机 agent_secrets.json。",
                "Sign in to CocoTranslate to use cloud AI translation; the session is stored only in the local agent_secrets.json."
            ),
            None,
        ));
        if !self.coco_signed_in {
            card = card.child(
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
                    .child(ui::icon("globe", 18., theme::colors().muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_basis(px(180.))
                            .flex_grow(1.)
                            .flex_shrink(1.)
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("尚未登录", "Not signed in")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .line_height(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "点击登录后会在浏览器打开 cocotranslate.com 授权页，完成后自动返回应用。",
                                        "Sign in opens cocotranslate.com in your browser and returns to the app automatically."
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("coco-login")
                            .ml(px(30.))
                            .flex_shrink_0()
                            .h(px(28.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().selection))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .opacity(if self.coco_login_pending { 0.55 } else { 1.0 })
                            .on_click(cx.listener(|this, _, _, cx| this.start_coco_login(cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(if self.coco_login_pending {
                                        tr!("等待登录…", "Waiting…")
                                    } else {
                                        tr!("登录椰子翻译", "Sign in to CocoTranslate")
                                    }),
                            ),
                    ),
            );
        } else {
            let account = self.coco_account.as_ref();
            let name = account
                .map(coco_translate::Account::display_name)
                .unwrap_or("CocoTranslate");
            let plan = account
                .map(coco_translate::Account::plan_key)
                .unwrap_or("free");
            let active = account.is_some_and(coco_translate::Account::is_active);
            let email = account
                .and_then(|account| account.profile.email.as_deref())
                .unwrap_or("");
            let row = div()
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
                        .size(px(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(15.))
                        .bg(rgb(theme::colors().selection))
                        .child(
                            div()
                                .text_size(theme::ui_text(12.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(theme::colors().accent))
                                .child(
                                    name.chars()
                                        .next()
                                        .unwrap_or('C')
                                        .to_uppercase()
                                        .to_string(),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_basis(px(180.))
                        .flex_grow(1.)
                        .flex_shrink(1.)
                        .min_w(px(0.))
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(theme::ui_text(10.5))
                                        .font_weight(theme::semibold())
                                        .text_color(rgb(theme::colors().text_strong))
                                        .child(name.to_string()),
                                )
                                .child(ui::chip(
                                    &plan.to_uppercase(),
                                    if active {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().faint
                                    },
                                ))
                                .when(!email.is_empty(), |style| {
                                    style.child(
                                        div()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(8.))
                                            .font_family(theme::MONO)
                                            .text_color(rgb(theme::colors().faint))
                                            .child(email.to_string()),
                                    )
                                }),
                        )
                        .child(self.coco_usage_line()),
                )
                .child(
                    div()
                        .id("coco-refresh-account")
                        .ml(px(30.))
                        .flex_shrink_0()
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_coco(cx)))
                        .child(ui::icon("refresh", 9., theme::colors().muted))
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().muted))
                                .child(tr!("刷新", "Refresh")),
                        ),
                )
                .child(
                    div()
                        .id("coco-logout")
                        .flex_shrink_0()
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| this.logout_coco(cx)))
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().muted))
                                .child(tr!("退出登录", "Sign out")),
                        ),
                );
            card = card.child(row);
        }
        card
    }

    fn coco_usage_line(&self) -> Div {
        let Some(account) = &self.coco_account else {
            return div()
                .text_size(theme::ui_text(8.))
                .text_color(rgb(theme::colors().faint))
                .child(tr!("额度信息暂不可用", "Usage is unavailable"));
        };
        if account.usage.buckets.is_empty() {
            return div()
                .text_size(theme::ui_text(8.))
                .text_color(rgb(theme::colors().faint))
                .child(tr!("暂无本月用量记录", "No usage recorded this month"));
        }
        let mut line = div().flex().items_center().gap_2().flex_wrap();
        for bucket in &account.usage.buckets {
            let label = match bucket.quota {
                Some(quota) => format!("{} · {} / {}", bucket.tier, bucket.used, quota),
                None => format!("{} · {} / ∞", bucket.tier, bucket.used),
            };
            line = line.child(
                div()
                    .text_size(theme::ui_text(7.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(label),
            );
        }
        line
    }

    fn coco_settings_card(&self, cx: &mut Context<Self>) -> Div {
        let mut languages = div().flex().items_center().gap_1().flex_wrap();
        for (code, label) in [
            ("zh-CN", "简体中文"),
            ("zh-TW", "繁體中文（台灣）"),
            ("zh-HK", "繁體中文（香港）"),
            ("en", "English"),
            ("ja", "日本語"),
            ("ko", "한국어"),
            ("de", "Deutsch"),
            ("fr", "Français"),
            ("es", "Español"),
            ("ru", "Русский"),
            ("pt", "Português"),
            ("pt-BR", "Português (Brasil)"),
            ("it", "Italiano"),
        ] {
            let active = self.config.coco_target_lang == code;
            languages = languages.child(
                div()
                    .id(format!("coco-target-{code}"))
                    .h(px(25.))
                    .px(px(8.))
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_coco_target(code, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }

        let selected = self.effective_coco_model();
        let mut models = div().flex().items_center().gap_1().flex_wrap();
        if let Some(plans) = &self.coco_plans {
            for model in &plans.showcase_models {
                let locked = self.coco_model_locked(model);
                let active = model.model_id == selected && !locked;
                let id = model.model_id.clone();
                let needs = if !self.coco_signed_in {
                    tr!("登录后可选", "sign in first").to_string()
                } else if locked {
                    if model.quota_tier == "TOP" {
                        "需 Max".to_string()
                    } else {
                        "需 Pro".to_string()
                    }
                } else {
                    String::new()
                };
                let mut chip = div()
                    .id(format!("coco-model-{}", model.model_id))
                    .h(px(27.))
                    .px(px(8.))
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
                    .opacity(if locked { 0.55 } else { 1.0 })
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if locked {
                            this.coco_message = Some((
                                false,
                                tr!(
                                    "该模型需要登录或升级椰子翻译套餐后才能使用",
                                    "Sign in or upgrade your CocoTranslate plan to use this model"
                                )
                                .to_string(),
                            ));
                            cx.notify();
                        } else {
                            this.choose_coco_model(&id, cx);
                        }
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
                            .child(model.display_name.clone()),
                    );
                if model.free_grant {
                    chip = chip.child(ui::chip("FREE", theme::colors().green));
                }
                if !needs.is_empty() {
                    chip = chip.child(
                        div()
                            .text_size(theme::ui_text(7.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(needs),
                    );
                }
                if model.availability.as_deref() == Some("maintenance") {
                    chip = chip.child(
                        div()
                            .text_size(theme::ui_text(7.5))
                            .text_color(rgb(theme::colors().orange))
                            .child(tr!("维护中", "maintenance")),
                    );
                }
                models = models.child(chip);
            }
        } else {
            models = models.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(if self.coco_busy {
                        tr!("正在加载模型…", "Loading models…")
                    } else {
                        tr!("无法读取模型列表", "Could not load models")
                    }),
            );
        }

        self.card()
            .child(self.card_title(
                "sparkles",
                tr!("翻译设置", "Translation settings"),
                tr!(
                    "目标语言和模型用于椰子翻译；术语表使用账户网页端已启用的条目。",
                    "These settings drive CocoTranslate; glossaries come from the ones enabled in your account."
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
                    .child(languages),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::section_label(tr!("模型", "MODEL")))
                    .child(models),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "模型可用性由椰子翻译账户与套餐决定；切换只影响之后启动的任务。",
                        "Model availability follows your CocoTranslate account and plan; changes affect future jobs only."
                    )),
            )
    }

    fn coco_output_card(&self, cx: &mut Context<Self>) -> Div {
        let mut outputs = div().flex().items_center().gap_1().flex_wrap();
        for (value, label) in [
            ("both", tr!("双语对照 + 纯译", "Bilingual + translated")),
            ("dual", tr!("仅双语对照", "Bilingual only")),
            ("mono", tr!("仅纯译", "Translated only")),
        ] {
            let active = self.config.coco_output == value;
            outputs = outputs.child(
                div()
                    .id(format!("coco-output-{value}"))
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_coco_output(value, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }
        let auto_open = self.config.coco_auto_open;
        self.card()
            .child(self.card_title(
                "columns",
                tr!("输出与限制", "Output and limits"),
                tr!(
                    "文件保存为原文件名 + -dual.pdf / -mono.pdf；原 PDF 不会被覆盖。",
                    "Files are saved as the original name + -dual.pdf / -mono.pdf; the source PDF is never overwritten."
                ),
                None,
            ))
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
                    .child(
                        div()
                            .id("coco-auto-open")
                            .h(px(25.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(4.))
                            .bg(rgb(if auto_open {
                                theme::colors().selection
                            } else {
                                theme::colors().panel_alt
                            }))
                            .border_1()
                            .border_color(rgb(if auto_open {
                                theme::colors().accent
                            } else {
                                theme::colors().border_soft
                            }))
                            .cursor_pointer()
                            .when(auto_open, |element| {
                                element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                            })
                            .when(!auto_open, |element| {
                                element.hover(|style| style.bg(rgb(theme::colors().hover)))
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_coco_auto_open(cx)))
                            .when(auto_open, |style| {
                                style.child(ui::icon("check", 9., theme::colors().accent))
                            })
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(if auto_open {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(tr!("完成后打开译文", "Open result when done")),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "椰子翻译单次最多 150 页 / 100 MB。术语表、套餐和用量详情请在椰子翻译官网管理。",
                        "CocoTranslate accepts up to 150 pages / 100 MB per task. Manage glossaries, plans and usage on the CocoTranslate website."
                    )),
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
                "Agent models are listed as options only. Nothing is selected by default."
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
                            .id("full-translate-open-models")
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
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(FullTranslatePageEvent::OpenModels)
                            }))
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
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .text_size(theme::ui_text(8.))
                            .line_height(theme::ui_text(12.))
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
                                        .text_size(theme::ui_text(8.5))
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
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layout(value, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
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
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_output(value, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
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
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(toggle, cx)))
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
                    .text_size(theme::ui_text(8.))
                    .line_height(theme::ui_text(12.))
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
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(label.to_uppercase()),
                )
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
                    .text_size(theme::ui_text(8.))
                    .line_height(theme::ui_text(12.))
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
