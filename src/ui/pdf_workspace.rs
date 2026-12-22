//! Dedicated PDF reading tab. Renders one page at a time, fitted to the tab
//! width, with page navigation in the toolbar.

use std::path::PathBuf;

use gpui::{Context, EventEmitter, IntoElement, Render, Window, div, img, prelude::*, px, rgb};

use crate::{data::model::Item, i18n::tr, theme, ui};

#[derive(Clone, Debug)]
pub enum PdfEvent {
    Closed,
}

impl EventEmitter<PdfEvent> for PdfWorkspace {}

pub struct PdfWorkspace {
    item_title: String,
    folder: PathBuf,
    pdf_path: PathBuf,
    page: usize,
    page_count: usize,
    image: Option<PathBuf>,
    aspect: f32,
    loading: bool,
    error: Option<String>,
}

impl PdfWorkspace {
    pub fn new(item: &Item, pdf_path: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut workspace = Self {
            item_title: item.title.clone(),
            folder: item.folder.clone(),
            pdf_path,
            page: 0,
            page_count: 0,
            image: None,
            aspect: 0.773,
            loading: false,
            error: None,
        };
        workspace.load_page(0, cx);
        workspace
    }

    fn load_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let pdf = self.pdf_path.clone();
        let output = self.folder.join(".preview");
        self.loading = true;
        self.error = None;
        self.page = page;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::pdf::render_page(&pdf, page, &output) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(rendered) => {
                        this.page = rendered.page_index;
                        this.page_count = rendered.page_count;
                        this.aspect = rendered.width as f32 / rendered.height.max(1) as f32;
                        this.image = Some(rendered.png_path);
                    }
                    Err(error) => {
                        this.error = Some(format!("{error:#}"));
                        this.page_count = 0;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.page_count.max(1);
        let page_label = format!("{} / {}", self.page + 1, total);
        let file_name = self
            .pdf_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("paper.pdf")
            .to_string();
        div()
            .h(px(42.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .id("pdf-back")
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(PdfEvent::Closed);
                    }))
                    .child(ui::icon("arrow-left", 14., theme::colors().muted))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("返回", "Back")),
                    ),
            )
            .child(ui::icon("file-text", 13., theme::colors().red))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(self.item_title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(file_name),
                    ),
            )
            .child(
                div()
                    .id("pdf-prev")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("上一页", "Previous page")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.page > 0 {
                            this.load_page(this.page - 1, cx);
                        }
                    }))
                    .child(ui::icon("chevron-left", 12., theme::colors().muted)),
            )
            .child(
                div()
                    .min_w(px(52.))
                    .text_center()
                    .text_size(px(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().muted))
                    .child(page_label),
            )
            .child(
                div()
                    .id("pdf-next")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("下一页", "Next page")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.page + 1 < this.page_count {
                            this.load_page(this.page + 1, cx);
                        }
                    }))
                    .child(ui::icon("chevron-right", 12., theme::colors().muted)),
            )
            .child(
                div()
                    .id("pdf-external")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!(
                        "用系统程序打开",
                        "Open with system viewer"
                    )))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.open_with_system(&this.pdf_path);
                    }))
                    .child(ui::icon("external-link", 12., theme::colors().faint)),
            )
    }

    fn body(&self) -> impl IntoElement {
        let mut body = div()
            .id("pdf-page-scroll")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().panel_alt))
            .p(px(22.));
        if self.loading {
            body = body.child(
                div()
                    .w_full()
                    .py(px(48.))
                    .text_center()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("正在渲染 PDF 页面…", "Rendering PDF page…")),
            );
        } else if let Some(error) = &self.error {
            body = body.child(
                div()
                    .w_full()
                    .py(px(48.))
                    .text_center()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        } else if let Some(image) = &self.image {
            let width = 860.;
            let page = div()
                .w_full()
                .max_w(px(width))
                .aspect_ratio(self.aspect)
                .rounded_sm()
                .overflow_hidden()
                .bg(rgb(theme::colors().panel))
                .shadow_lg()
                .child(img(image.clone()).size_full());
            body = body.child(div().w_full().flex().justify_center().child(page));
        }
        body
    }
}

impl Render for PdfWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .child(self.toolbar(cx))
            .child(self.body())
    }
}
