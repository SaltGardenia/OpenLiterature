//! A general-purpose embedded browser tab.
//!
//! Unlike the fixed online-library pages, every browser tab owns its own web
//! view and address bar, so links from bookmarks and item pages can open new
//! workspace pages. The toolbar mirrors a desktop browser: back, forward,
//! reload, address, bookmark and "open in the default browser".

use std::{cell::RefCell, rc::Rc};

use gpui::{
    ClickEvent, Context, Div, EventEmitter, Focusable, Pixels, Point, Render, Window, div,
    prelude::*, px, rgb,
};

use crate::{
    bookmarks::BookmarkStore,
    i18n::tr,
    theme,
    ui::{
        self,
        text_input::TextInput,
        web_page::{PageMessage, WebPage, is_web_url, normalize_web_url},
    },
};

pub enum BrowserEvent {
    /// The page title or URL changed and the tab strip should follow.
    MetaChanged { title: String },
    /// The user pressed the star; the app owns the bookmark popup.
    Bookmark {
        url: String,
        title: String,
        anchor: Point<Pixels>,
    },
    /// The user pressed the import button on an Overleaf project page.
    OverleafImport {
        project_id: String,
        project_url: String,
        title: String,
    },
}

impl EventEmitter<BrowserEvent> for BrowserPage {}

pub struct BrowserPage {
    page: Option<WebPage>,
    url_input: gpui::Entity<TextInput>,
    current_url: String,
    title: String,
    error: Option<String>,
    visible: bool,
    bookmarks: Rc<RefCell<BookmarkStore>>,
}

impl BrowserPage {
    pub fn new(
        url: Option<&str>,
        bookmarks: Rc<RefCell<BookmarkStore>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = url
            .map(str::trim)
            .filter(|url| is_web_url(url))
            .map(ToOwned::to_owned);
        let page_url = initial.as_deref().unwrap_or("about:blank");
        let created = WebPage::new(
            window,
            cx,
            page_url,
            Some(ui::overleaf_page::SCRIPT),
            crate::net::web_proxy(),
        );
        let error = created.as_ref().err().map(|error| error.to_string());
        let page = created.ok();
        let input = cx.new(|cx| {
            TextInput::with_content(
                tr!("输入网址", "Enter a URL"),
                initial.clone().unwrap_or_default(),
                cx,
            )
        });
        if let Some(page) = &page {
            let messages = page.messages();
            cx.spawn(async move |this, cx| {
                while let Ok(raw) = messages.recv().await {
                    let Some(message) = PageMessage::parse(&raw) else {
                        continue;
                    };
                    let _ = this.update(cx, |this, cx| match message {
                        PageMessage::Location { url, title } => {
                            if !is_web_url(&url) {
                                return;
                            }
                            let changed_title = !title.trim().is_empty() && title != this.title;
                            if title.trim().is_empty() {
                                // Keep the previous title when a page clears it
                                // briefly during navigation.
                            } else {
                                this.title = title;
                            }
                            this.current_url = url.clone();
                            this.url_input.update(cx, |input, cx| {
                                if input.content() != url {
                                    input.replace_content(url, cx);
                                }
                            });
                            if changed_title {
                                cx.emit(BrowserEvent::MetaChanged {
                                    title: this.display_title(),
                                });
                            }
                            cx.notify();
                        }
                        PageMessage::OpenExternal { url } => {
                            if is_web_url(&url) {
                                cx.open_url(&url);
                            }
                        }
                        PageMessage::OverleafImport {
                            project_id,
                            project_url,
                            title,
                        } => {
                            cx.emit(BrowserEvent::OverleafImport {
                                project_id,
                                project_url,
                                title,
                            });
                        }
                        PageMessage::Import { .. } | PageMessage::AgentResult { .. } => {}
                    });
                }
            })
            .detach();
        }
        let title = initial
            .as_deref()
            .map(host_title)
            .unwrap_or_else(|| tr!("新标签页", "New tab").to_string());
        let browser = Self {
            page,
            url_input: input,
            current_url: initial.unwrap_or_default(),
            title,
            error,
            visible: true,
            bookmarks,
        };
        browser
    }

    /// Reports the native import outcome back to the injected Overleaf button.
    pub fn set_overleaf_import_result(&mut self, ok: bool, message: &str, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.evaluate_script(&ui::web_page::overleaf_result_script(ok, message));
        }
        cx.notify();
    }

    /// Whether this tab is currently showing an Overleaf page. Used to reuse
    /// the existing tab when the user opens Overleaf from the menu.
    pub fn is_overleaf_page(&self) -> bool {
        url::Url::parse(&self.current_url)
            .ok()
            .and_then(|url| {
                url.host_str().map(|host| {
                    let host = host.to_ascii_lowercase();
                    host == "overleaf.com" || host.ends_with(".overleaf.com")
                })
            })
            .unwrap_or(false)
    }

    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() {
            title.to_string()
        } else if is_web_url(&self.current_url) {
            host_title(&self.current_url)
        } else {
            tr!("新标签页", "New tab").to_string()
        }
    }

    pub fn navigate_to(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some(url) = normalize_web_url(url) else {
            self.error =
                Some(tr!("请输入有效的 http(s) 网址", "Enter a valid http(s) URL").to_string());
            cx.notify();
            return;
        };
        if let Some(page) = &self.page {
            page.navigate(&url);
        }
        self.current_url = url.clone();
        self.title = host_title(&url);
        self.url_input
            .update(cx, |input, cx| input.replace_content(url, cx));
        self.error = None;
        cx.emit(BrowserEvent::MetaChanged {
            title: self.display_title(),
        });
        cx.notify();
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if let Some(page) = &self.page {
            page.set_visible(visible);
        }
    }

    pub fn focus_url(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.url_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn navigate(&mut self, cx: &mut Context<Self>) {
        let raw = self.url_input.read(cx).content().trim().to_string();
        self.navigate_to(&raw, cx);
    }

    fn bookmarked(&self) -> bool {
        !self.current_url.is_empty() && self.bookmarks.borrow().contains_url(&self.current_url)
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        icon_name: &'static str,
        tooltip: &'static str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .tooltip(ui::tooltip(tooltip))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(ui::icon(icon_name, 12., theme::colors().muted))
    }

    fn render_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let url_focused = self.url_input.read(cx).focus_handle(cx).is_focused(window);
        let bookmarked = self.bookmarked();
        let input = self.url_input.clone();
        let focus_input = input.clone();
        let url = self.current_url.clone();
        div()
            .h(theme::TAB_BAR_H)
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .px(px(8.))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(self.toolbar_button(
                "browser-back",
                "arrow-left",
                tr!("后退", "Back"),
                cx,
                |this, _, _| {
                    if let Some(page) = &this.page {
                        page.go_back();
                    }
                },
            ))
            .child(self.toolbar_button(
                "browser-forward",
                "arrow-right",
                tr!("前进", "Forward"),
                cx,
                |this, _, _| {
                    if let Some(page) = &this.page {
                        page.go_forward();
                    }
                },
            ))
            .child(self.toolbar_button(
                "browser-reload",
                "refresh",
                tr!("刷新", "Refresh"),
                cx,
                |this, _, _| {
                    if let Some(page) = &this.page {
                        page.reload();
                    }
                },
            ))
            .child(
                div()
                    .id("browser-url-bar")
                    .ml(px(4.))
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(8.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(if url_focused {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let focus = focus_input.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }))
                    .child(ui::icon(
                        "globe",
                        11.,
                        if url_focused {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(div().flex_1().min_w(px(0.)).child(input)),
            )
            .child(self.toolbar_button(
                "browser-url-go",
                "arrow-right",
                tr!("前往", "Go"),
                cx,
                |this, _, cx| this.navigate(cx),
            ))
            .child(
                div()
                    .id("browser-bookmark")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(if bookmarked {
                        tr!("编辑书签", "Edit bookmark")
                    } else {
                        tr!("添加书签", "Add bookmark")
                    }))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if this.current_url.is_empty() {
                            return;
                        }
                        cx.emit(BrowserEvent::Bookmark {
                            url: this.current_url.clone(),
                            title: this.display_title(),
                            anchor: event.position(),
                        });
                    }))
                    .child(ui::icon(
                        if bookmarked { "star-filled" } else { "star" },
                        12.,
                        if bookmarked {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    )),
            )
            .child(self.toolbar_button(
                "browser-open-external",
                "external-link",
                tr!("在默认浏览器中打开", "Open in default browser"),
                cx,
                move |_, _, cx| {
                    if is_web_url(&url) {
                        cx.open_url(&url);
                    }
                },
            ))
    }
}

impl Render for BrowserPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut container = div()
            .id("browser-page")
            .occlude()
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "return") {
                    this.navigate(cx);
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg))
            .child(self.render_toolbar(window, cx));
        if let Some(error) = &self.error {
            container = container.child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(theme::ui_text(9.))
                    .text_color(rgb(theme::colors().red))
                    .bg(rgb(theme::colors().warning_bg))
                    .child(error.clone()),
            );
        }
        match &self.page {
            Some(page) => container
                .child(page.element(self.visible))
                .into_any_element(),
            None => container
                .child(self.render_load_error(cx))
                .into_any_element(),
        }
    }
}

impl BrowserPage {
    fn render_load_error(&self, cx: &mut Context<Self>) -> Div {
        let url = self.current_url.clone();
        let mut panel = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(ui::icon("globe", 34., theme::colors().faint))
            .child(
                div()
                    .text_size(theme::ui_text(12.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(tr!(
                        "内嵌浏览器启动失败",
                        "The embedded browser could not start"
                    )),
            )
            .child(
                div()
                    .max_w(px(420.))
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(self.error.clone().unwrap_or_else(|| {
                        tr!(
                            "请重试或使用默认浏览器打开。",
                            "Try again or use the default browser."
                        )
                        .to_string()
                    })),
            );
        if is_web_url(&url) {
            panel = panel.child(
                div()
                    .id("browser-error-external")
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("在默认浏览器中打开", "Open in default browser")),
                    ),
            );
        }
        panel
    }
}

fn host_title(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| url.to_string())
}
