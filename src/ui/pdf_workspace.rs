//! Dedicated PDF reading tab: high-resolution rendering, page/scroll modes,
//! text layer + OCR selection, and persisted highlight/underline/wavy
//! annotations.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, EventEmitter, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Render, Window, canvas, div,
    img, point, prelude::*, px, relative, rgb, rgba,
};

use crate::{
    data::model::Item,
    i18n::tr,
    pdf::{self, Annotation, AnnotationKind, AnnotationStyle, TextWord},
    pdf_ocr, theme, ui,
};

const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 4.0;
const DEFAULT_ZOOM: f32 = 1.4;
const SELECTION_COLORS: [u32; 5] = [0xffd54a, 0x7bd88f, 0x6cb6ff, 0xff8fb3, 0xffae57];

#[derive(Clone, Debug)]
pub enum PdfEvent {
    Closed,
}

impl EventEmitter<PdfEvent> for PdfWorkspace {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadMode {
    Page,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Select,
    Highlight,
    Underline,
    Wavy,
    Eraser,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextSource {
    Unknown,
    TextLayer,
    Ocr,
}

struct PageView {
    width: f32,
    height: f32,
    image: Option<PathBuf>,
    pixels: (u32, u32),
    words: Vec<TextWord>,
    text_source: TextSource,
    rendered: bool,
    rendering: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct PageBounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug)]
struct DragSelection {
    page: usize,
    start: (f32, f32),
    current: (f32, f32),
}

struct SelectedText {
    page: usize,
    words: Vec<TextWord>,
    text: String,
}

pub struct PdfWorkspace {
    item_title: String,
    folder: PathBuf,
    pdf_path: PathBuf,
    pages: Vec<PageView>,
    page: usize,
    mode: ReadMode,
    zoom: f32,
    tool: Tool,
    color: u32,
    style: AnnotationStyle,
    annotations: Vec<Annotation>,
    selection: Option<DragSelection>,
    selected_text: Option<SelectedText>,
    page_bounds: Rc<RefCell<HashMap<usize, PageBounds>>>,
    scroll_handle: gpui::ScrollHandle,
    render_queue: VecDeque<usize>,
    rendering_page: Option<usize>,
    generation: u64,
    ocr_running: bool,
    notice: Option<String>,
}

impl PdfWorkspace {
    pub fn new(item: &Item, pdf_path: PathBuf, cx: &mut Context<Self>) -> Self {
        let sizes = pdf::page_sizes(&pdf_path).unwrap_or_else(|_| vec![(595.0, 842.0)]);
        let sizes = if sizes.is_empty() {
            vec![(595.0, 842.0)]
        } else {
            sizes
        };
        let pages = sizes
            .into_iter()
            .map(|(width, height)| PageView {
                width: width.max(1.0),
                height: height.max(1.0),
                image: None,
                pixels: (0, 0),
                words: Vec::new(),
                text_source: TextSource::Unknown,
                rendered: false,
                rendering: false,
                error: None,
            })
            .collect::<Vec<_>>();
        let annotations = pdf::load_annotations(&item.folder);
        let page_bounds = Rc::new(RefCell::new(HashMap::new()));
        let mut workspace = Self {
            item_title: item.title.clone(),
            folder: item.folder.clone(),
            pdf_path,
            pages,
            page: 0,
            mode: ReadMode::Page,
            zoom: DEFAULT_ZOOM,
            tool: Tool::Select,
            color: SELECTION_COLORS[0],
            style: AnnotationStyle::Medium,
            annotations,
            selection: None,
            selected_text: None,
            page_bounds: page_bounds.clone(),
            scroll_handle: gpui::ScrollHandle::new(),
            render_queue: VecDeque::new(),
            rendering_page: None,
            generation: 0,
            ocr_running: false,
            notice: None,
        };
        workspace.enqueue_page(0);
        workspace.pump_render(cx);
        workspace
    }

    fn render_scale(&self) -> f32 {
        (self.zoom * 2.0).clamp(2.0, 5.0)
    }

    fn enqueue_page(&mut self, page: usize) {
        if page >= self.pages.len() || self.pages[page].rendering {
            return;
        }
        if !self.render_queue.contains(&page) {
            self.render_queue.push_back(page);
        }
    }

    /// Scroll mode renders lazily: only the pages around the viewport are
    /// queued, so a 300-page PDF does not start hundreds of renders at once.
    fn enqueue_scroll_window(&mut self, cx: &mut Context<Self>) {
        if self.mode != ReadMode::Scroll || self.pages.is_empty() {
            return;
        }
        let offset = f32::from(self.scroll_handle.offset().y).max(0.0);
        let mut top = 20.0;
        let mut start = 0;
        for (index, view) in self.pages.iter().enumerate() {
            let height = view.height * self.zoom;
            if top + height >= offset {
                start = index;
                break;
            }
            top += height + 24.0;
            start = index + 1;
        }
        let start = start.min(self.pages.len() - 1);
        self.page = start;
        let end = (start + 4).min(self.pages.len());
        self.render_queue
            .retain(|page| *page >= start && *page < end);
        for index in start..end {
            self.enqueue_page(index);
        }
        for (index, view) in self.pages.iter_mut().enumerate() {
            if (index + 6 < start || index > end + 6) && index != self.page {
                view.image = None;
                view.rendered = false;
            }
        }
        self.pump_render(cx);
    }

    fn pump_render(&mut self, cx: &mut Context<Self>) {
        if self.rendering_page.is_some() {
            return;
        }
        let Some(page) = self.render_queue.pop_front() else {
            return;
        };
        if page >= self.pages.len() {
            return;
        }
        self.pages[page].rendering = true;
        self.rendering_page = Some(page);
        let pdf_path = self.pdf_path.clone();
        let output = self.folder.join(".preview");
        let prune_dir = output.clone();
        let scale = self.render_scale();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let rendered = pdf::render_page_at(&pdf_path, page, &output, scale)?;
                    let words = pdf::extract_text(&pdf_path, page).unwrap_or_default();
                    anyhow::Ok((rendered, words))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.rendering_page = None;
                if let Some(view) = this.pages.get_mut(page) {
                    view.rendering = false;
                    if generation == this.generation {
                        match result {
                            Ok((rendered, words)) => {
                                view.width = rendered.width as f32 / rendered.scale;
                                view.height = rendered.height as f32 / rendered.scale;
                                view.pixels = (rendered.width, rendered.height);
                                pdf::prune_page_renders(&prune_dir, page, &rendered.png_path);
                                view.image = Some(rendered.png_path);
                                view.text_source = if words.is_empty() {
                                    TextSource::Unknown
                                } else {
                                    TextSource::TextLayer
                                };
                                view.words = words;
                                view.rendered = true;
                                view.error = None;
                            }
                            Err(error) => {
                                view.error = Some(format!("{error:#}"));
                            }
                        }
                    } else {
                        this.enqueue_page(page);
                    }
                }
                cx.notify();
                this.pump_render(cx);
            });
        })
        .detach();
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = ((zoom * 10.0).round() / 10.0).clamp(ZOOM_MIN, ZOOM_MAX);
        if (zoom - self.zoom).abs() < 0.01 {
            return;
        }
        self.zoom = zoom;
        self.generation = self.generation.wrapping_add(1);
        self.render_queue.clear();
        self.selection = None;
        self.selected_text = None;
        if self.mode == ReadMode::Page {
            self.enqueue_page(self.page);
        } else {
            self.enqueue_scroll_window(cx);
        }
        self.pump_render(cx);
        cx.notify();
    }

    fn set_mode(&mut self, mode: ReadMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.selection = None;
        self.selected_text = None;
        self.scroll_handle.set_offset(point(px(0.), px(0.)));
        if mode == ReadMode::Scroll {
            self.enqueue_scroll_window(cx);
        } else {
            self.enqueue_page(self.page);
        }
        self.pump_render(cx);
        cx.notify();
    }

    fn goto_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if page >= self.pages.len() {
            return;
        }
        self.page = page;
        self.selection = None;
        self.selected_text = None;
        self.scroll_handle.set_offset(point(px(0.), px(0.)));
        self.enqueue_page(page);
        self.pump_render(cx);
        cx.notify();
    }

    fn page_size(&self, page: usize) -> (f32, f32) {
        self.pages
            .get(page)
            .map(|view| (view.width * self.zoom, view.height * self.zoom))
            .unwrap_or((595.0 * self.zoom, 842.0 * self.zoom))
    }

    fn local_point(&self, page: usize, position: gpui::Point<Pixels>) -> Option<(f32, f32)> {
        let bounds = self.page_bounds.borrow().get(&page).copied()?;
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return None;
        }
        Some((
            ((f32::from(position.x) - bounds.x) / bounds.width).clamp(0.0, 1.0),
            ((f32::from(position.y) - bounds.y) / bounds.height).clamp(0.0, 1.0),
        ))
    }

    fn start_drag(&mut self, page: usize, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some((x, y)) = self.local_point(page, event.position) else {
            return;
        };
        if self.tool == Tool::Eraser {
            let index = self.annotations.iter().position(|annotation| {
                annotation.page == page
                    && x >= annotation.x - 0.004
                    && x <= annotation.x + annotation.w + 0.004
                    && y >= annotation.y - 0.004
                    && y <= annotation.y + annotation.h + 0.004
            });
            if let Some(index) = index {
                self.annotations.remove(index);
                self.save_annotations();
                cx.notify();
            }
            return;
        }
        self.selection = Some(DragSelection {
            page,
            start: (x, y),
            current: (x, y),
        });
        self.selected_text = None;
        cx.notify();
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(page) = self.selection.as_ref().map(|selection| selection.page) else {
            return;
        };
        if !event.dragging() {
            return;
        }
        if let Some((x, y)) = self.local_point(page, event.position) {
            if let Some(selection) = self.selection.as_mut() {
                selection.current = (x, y);
            }
            cx.notify();
        }
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.take() else {
            return;
        };
        let (x, y, w, h) = normalized_rect(selection.start, selection.current);
        if w < 0.002 || h < 0.002 {
            return;
        }
        match self.tool {
            Tool::Select => {
                let words = self.pages[selection.page].words.clone();
                let matched = words
                    .into_iter()
                    .filter(|word| overlaps(word, x, y, w, h))
                    .collect::<Vec<_>>();
                let text = join_words(&matched);
                self.selected_text = Some(SelectedText {
                    page: selection.page,
                    words: matched,
                    text,
                });
            }
            Tool::Highlight => {
                self.push_annotation(selection.page, AnnotationKind::Highlight, x, y, w, h);
            }
            Tool::Underline | Tool::Wavy => {
                let line_height = 12.0 / self.page_size(selection.page).1.max(1.0);
                let kind = if self.tool == Tool::Underline {
                    AnnotationKind::Underline
                } else {
                    AnnotationKind::Wavy
                };
                self.push_annotation(
                    selection.page,
                    kind,
                    x,
                    (y + h - line_height).max(0.0),
                    w,
                    line_height,
                );
            }
            Tool::Eraser => {}
        }
        cx.notify();
    }

    fn push_annotation(
        &mut self,
        page: usize,
        kind: AnnotationKind,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0)
            .max(
                self.annotations
                    .iter()
                    .map(|annotation| annotation.id)
                    .max()
                    .unwrap_or(0)
                    + 1,
            );
        self.annotations.push(Annotation {
            id,
            page,
            kind,
            style: self.style,
            color: self.color,
            x,
            y,
            w,
            h,
            text: String::new(),
            comment: String::new(),
            created: String::new(),
        });
        self.save_annotations();
    }

    fn save_annotations(&self) {
        let _ = pdf::save_annotations(&self.folder, &self.annotations);
    }

    fn run_ocr(&mut self, cx: &mut Context<Self>) {
        if self.ocr_running {
            return;
        }
        let Some(view) = self.pages.get(self.page) else {
            return;
        };
        let Some(image) = view.image.clone() else {
            self.notice = Some(
                tr!(
                    "请等待页面渲染完成后再识别",
                    "Wait for the page to finish rendering"
                )
                .to_string(),
            );
            cx.notify();
            return;
        };
        let (width, height) = view.pixels;
        self.ocr_running = true;
        self.notice = None;
        cx.notify();
        let page = self.page;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { pdf_ocr::ocr_png(&image, width, height) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.ocr_running = false;
                if let Some(view) = this.pages.get_mut(page) {
                    match result {
                        Ok(words) if !words.is_empty() => {
                            view.words = words
                                .into_iter()
                                .map(|word| TextWord {
                                    text: word.text,
                                    x: word.x,
                                    y: word.y,
                                    w: word.w,
                                    h: word.h,
                                })
                                .collect();
                            view.text_source = TextSource::Ocr;
                            this.notice = Some(
                                tr!("OCR 识别完成，拖选即可复制", "OCR finished — drag to copy")
                                    .to_string(),
                            );
                        }
                        Ok(_) => {
                            this.notice =
                                Some(tr!("OCR 没有识别到文字", "OCR found no text").to_string());
                        }
                        Err(error) => {
                            this.notice = Some(format!("{error:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.selected_text.as_ref() else {
            return;
        };
        if selected.text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selected.text.clone()));
        self.notice = Some(tr!("已复制选中文字", "Copied selected text").to_string());
        cx.notify();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.pages.len().max(1);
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
                    .flex()
                    .items_center()
                    .gap_1()
                    .p(px(2.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .id("pdf-mode-page")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(self.mode == ReadMode::Page, |button| {
                                button.bg(rgb(theme::colors().active))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_mode(ReadMode::Page, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(rgb(if self.mode == ReadMode::Page {
                                        theme::colors().text_strong
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(tr!("单页", "Page")),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-mode-scroll")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(self.mode == ReadMode::Scroll, |button| {
                                button.bg(rgb(theme::colors().active))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_mode(ReadMode::Scroll, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(rgb(if self.mode == ReadMode::Scroll {
                                        theme::colors().text_strong
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(tr!("滚动", "Scroll")),
                            ),
                    ),
            )
            .when(self.mode == ReadMode::Page, |toolbar| {
                toolbar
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
                                    this.goto_page(this.page - 1, cx);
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
                            .child(page_label.clone()),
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
                                if this.page + 1 < this.pages.len() {
                                    this.goto_page(this.page + 1, cx);
                                }
                            }))
                            .child(ui::icon("chevron-right", 12., theme::colors().muted)),
                    )
            })
            .when(self.mode == ReadMode::Scroll, |toolbar| {
                toolbar.child(
                    div()
                        .text_size(px(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().muted))
                        .child(page_label),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p(px(2.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .id("pdf-zoom-out")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let zoom = this.zoom - 0.2;
                                this.set_zoom(zoom, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("−"),
                            ),
                    )
                    .child(
                        div()
                            .min_w(px(38.))
                            .text_center()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("{:.0}%", self.zoom * 100.0)),
                    )
                    .child(
                        div()
                            .id("pdf-zoom-in")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let zoom = this.zoom + 0.2;
                                this.set_zoom(zoom, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("+"),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-zoom-reset")
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .tooltip(ui::tooltip(tr!("重置缩放", "Reset zoom")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_zoom(DEFAULT_ZOOM, cx);
                            }))
                            .child(ui::icon("refresh", 11., theme::colors().muted)),
                    ),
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
            .into_any_element()
    }

    fn tool_button(
        &self,
        id: &'static str,
        label: &'static str,
        tool: Tool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.tool == tool;
        div()
            .id(id)
            .h(px(24.))
            .min_w(px(26.))
            .px(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .when(active, |button| {
                button
                    .bg(rgba((theme::colors().accent << 8) | 0x22))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
            })
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tool = tool;
                this.selection = None;
                this.selected_text = None;
                cx.notify();
            }))
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().text
                    }))
                    .child(label),
            )
            .into_any_element()
    }

    fn tools_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let style_label = self.style.label();
        let mut bar = div()
            .h(px(34.))
            .flex()
            .items_center()
            .gap_1()
            .px(px(10.))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(self.tool_button("pdf-tool-select", "T", Tool::Select, cx))
            .child(self.tool_button("pdf-tool-highlight", "▮", Tool::Highlight, cx))
            .child(self.tool_button("pdf-tool-underline", "U", Tool::Underline, cx))
            .child(self.tool_button("pdf-tool-wavy", "≈", Tool::Wavy, cx))
            .child(self.tool_button("pdf-tool-eraser", "⌫", Tool::Eraser, cx))
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .bg(rgb(theme::colors().border_soft)),
            );
        for (index, color) in SELECTION_COLORS.iter().enumerate() {
            let color = *color;
            let active = self.color == color;
            bar = bar.child(
                div()
                    .id(("pdf-color", index))
                    .size(px(16.))
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(rgb(if active {
                        theme::colors().text_strong
                    } else {
                        theme::colors().panel
                    }))
                    .hover(|style| style.border_color(rgb(theme::colors().muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = color;
                        if this.tool == Tool::Select || this.tool == Tool::Eraser {
                            this.tool = Tool::Highlight;
                        }
                        cx.notify();
                    })),
            );
        }
        bar = bar
            .child(
                div()
                    .id("pdf-style")
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .tooltip(ui::tooltip(tr!("切换线宽", "Cycle line width")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.style = this.style.cycle();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("线宽", "Width")),
                    )
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(style_label),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(
                        match self.pages.get(self.page).map(|view| view.text_source) {
                            Some(TextSource::TextLayer) => tr!("文本层", "TEXT LAYER"),
                            Some(TextSource::Ocr) => tr!("OCR 文本", "OCR TEXT"),
                            _ => tr!("无文本层", "NO TEXT LAYER"),
                        },
                    ),
            )
            .child(
                div()
                    .id("pdf-ocr")
                    .h(px(22.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .tooltip(ui::tooltip(tr!(
                        "识别当前页文字（Windows 本机 OCR）",
                        "OCR the current page (Windows OCR)"
                    )))
                    .on_click(cx.listener(|this, _, _, cx| this.run_ocr(cx)))
                    .child(ui::icon("sparkles", 10., theme::colors().muted))
                    .child(
                        div()
                            .text_size(px(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(if self.ocr_running {
                                tr!("识别中…", "OCR…")
                            } else {
                                tr!("OCR", "OCR")
                            }),
                    ),
            );
        bar.into_any_element()
    }

    fn annotation_view(&self, annotation: &Annotation, cx: &mut Context<Self>) -> AnyElement {
        let kind = annotation.kind;
        let color = annotation.color;
        let style = annotation.style;
        let annotation_id = annotation.id;
        let thickness = match style {
            AnnotationStyle::Thin => 1.5,
            AnnotationStyle::Medium => 2.5,
            AnnotationStyle::Thick => 4.0,
        };
        let mut layer = div()
            .id(("pdf-annotation", annotation.id))
            .absolute()
            .left(relative(annotation.x))
            .top(relative(annotation.y))
            .w(relative(annotation.w))
            .h(relative(annotation.h));
        match kind {
            AnnotationKind::Highlight => {
                layer = layer.rounded(px(2.)).bg(rgba((color << 8) | 0x66));
            }
            AnnotationKind::Underline => {
                layer = layer.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .h(px(thickness))
                        .bg(rgb(color))
                        .when(style == AnnotationStyle::Thick, |line| line.rounded_full()),
                );
            }
            AnnotationKind::Wavy => {
                let wave_height = (thickness * 2.2).max(4.0);
                layer = layer.child(
                    canvas(
                        |bounds, _, _| bounds,
                        move |bounds, _, window, _| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            if width <= 0.0 || height <= 0.0 {
                                return;
                            }
                            let mid = f32::from(bounds.origin.y) + height / 2.0;
                            let amplitude = (height / 2.0).min(3.5);
                            let period = (wave_height * 2.0).max(7.0);
                            let mut path = PathBuilder::stroke(px(thickness));
                            let mut x = 0.0;
                            let mut up = true;
                            path.move_to(point(bounds.origin.x, px(mid)));
                            while x < width {
                                x = (x + period / 2.0).min(width);
                                let offset = if up { -amplitude } else { amplitude };
                                path.line_to(point(bounds.origin.x + px(x), px(mid + offset)));
                                up = !up;
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(color));
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                );
            }
        }
        if self.tool == Tool::Eraser {
            layer = layer.cursor_pointer().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.annotations.retain(|item| item.id != annotation_id);
                    this.save_annotations();
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        }
        layer.into_any_element()
    }

    fn page_view(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let (width, height) = self.page_size(index);
        let view = &self.pages[index];
        let mut page = div()
            .id(("pdf-page", index))
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h(px(height))
            .rounded_sm()
            .overflow_hidden()
            .bg(rgb(theme::colors().panel))
            .shadow_lg()
            .cursor(match self.tool {
                Tool::Select => gpui::CursorStyle::IBeam,
                Tool::Eraser => gpui::CursorStyle::PointingHand,
                _ => gpui::CursorStyle::Crosshair,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_drag(index, event, cx);
                }),
            );
        if let Some(image) = &view.image {
            page = page.child(img(image.clone()).size_full());
        } else {
            page = page.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(if let Some(error) = &view.error {
                        error.clone()
                    } else {
                        tr!("正在渲染页面…", "Rendering page…").to_string()
                    }),
            );
        }
        for annotation in self
            .annotations
            .iter()
            .filter(|annotation| annotation.page == index)
        {
            page = page.child(self.annotation_view(annotation, cx));
        }
        if let Some(selection) = self.selection
            && selection.page == index
        {
            let (x, y, w, h) = normalized_rect(selection.start, selection.current);
            page = page.child(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .w(relative(w))
                    .h(relative(h))
                    .bg(rgba((theme::colors().accent << 8) | 0x24))
                    .border_1()
                    .border_color(rgb(theme::colors().accent)),
            );
        }
        if let Some(selected) = &self.selected_text
            && selected.page == index
        {
            for word in &selected.words {
                page = page.child(
                    div()
                        .absolute()
                        .left(relative(word.x))
                        .top(relative(word.y))
                        .w(relative(word.w))
                        .h(relative(word.h))
                        .rounded(px(1.))
                        .bg(rgba((theme::colors().accent << 8) | 0x44)),
                );
            }
        }
        div()
            .w_full()
            .flex()
            .justify_center()
            .on_children_prepainted({
                let bounds = self.page_bounds.clone();
                move |children: Vec<Bounds<Pixels>>, _, _| {
                    if let Some(rect) = children.first() {
                        bounds.borrow_mut().insert(
                            index,
                            PageBounds {
                                x: f32::from(rect.origin.x),
                                y: f32::from(rect.origin.y),
                                width: f32::from(rect.size.width),
                                height: f32::from(rect.size.height),
                            },
                        );
                    }
                }
            })
            .child(page)
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div()
            .id("pdf-body")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_scroll()
            .track_scroll(&self.scroll_handle)
            .on_scroll(cx.listener(|this, _: &gpui::ScrollEvent, _, cx| {
                this.enqueue_scroll_window(cx);
                cx.notify();
            }))
            .bg(rgb(theme::colors().panel_alt))
            .py(px(20.));
        if self.mode == ReadMode::Page {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(self.page_view(self.page, cx)),
            );
        } else {
            let mut list = div().w_full().flex().flex_col().items_center().gap_6();
            for index in 0..self.pages.len() {
                list = list.child(self.page_view(index, cx));
            }
            body = body.child(list);
        }
        body.into_any_element()
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(selected) = &self.selected_text else {
            return div().into_any_element();
        };
        let preview = selected.text.trim().replace('\n', " ");
        let preview = if preview.chars().count() > 120 {
            format!("{}…", preview.chars().take(120).collect::<String>())
        } else if preview.is_empty() {
            tr!("未选中文字（可尝试 OCR）", "No text selected (try OCR)").to_string()
        } else {
            preview
        };
        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .bottom(px(14.))
            .flex()
            .justify_center()
            .child(
                div()
                    .max_w(px(620.))
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .shadow_lg()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(preview),
                    )
                    .child(
                        div()
                            .id("pdf-copy-selection")
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .bg(rgb(theme::colors().active))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx)))
                            .child(ui::icon("copy", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("复制", "Copy")),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-close-selection")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected_text = None;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .into_any_element()
    }

    fn notice_bar(&self) -> AnyElement {
        let Some(notice) = &self.notice else {
            return div().into_any_element();
        };
        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .bottom(px(58.))
            .flex()
            .justify_center()
            .child(
                div()
                    .max_w(px(560.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .shadow_lg()
                    .text_size(px(9.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(notice.clone()),
            )
            .into_any_element()
    }
}

impl Render for PdfWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .child(self.toolbar(cx))
            .child(self.tools_bar(cx))
            .child(self.body(cx))
            .child(self.selection_bar(cx))
            .child(self.notice_bar())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.drag_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_drag(cx);
                }),
            )
    }
}

fn normalized_rect(start: (f32, f32), current: (f32, f32)) -> (f32, f32, f32, f32) {
    let x = start.0.min(current.0);
    let y = start.1.min(current.1);
    let w = (start.0 - current.0).abs();
    let h = (start.1 - current.1).abs();
    (x, y, w, h)
}

fn overlaps(word: &TextWord, x: f32, y: f32, w: f32, h: f32) -> bool {
    let left = word.x.max(x);
    let top = word.y.max(y);
    let right = (word.x + word.w).min(x + w);
    let bottom = (word.y + word.h).min(y + h);
    if right <= left || bottom <= top {
        return false;
    }
    let overlap = (right - left) * (bottom - top);
    let area = word.w.max(1e-5) * word.h.max(1e-5);
    let center_inside = word.x + word.w / 2.0 >= x
        && word.x + word.w / 2.0 <= x + w
        && word.y + word.h / 2.0 >= y
        && word.y + word.h / 2.0 <= y + h;
    overlap / area > 0.35 || center_inside
}

fn join_words(words: &[TextWord]) -> String {
    let mut sorted = words.to_vec();
    sorted.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut text = String::new();
    let mut last: Option<&TextWord> = None;
    for word in &sorted {
        if let Some(previous) = last {
            let line_changed = (word.y - previous.y).abs() > previous.h * 0.6;
            if line_changed {
                text.push('\n');
            } else {
                let left = previous.text.chars().last().unwrap_or(' ');
                let right = word.text.chars().next().unwrap_or(' ');
                if word.x - (previous.x + previous.w) > previous.h * 0.08
                    && pdf::space_between(left, right)
                {
                    text.push(' ');
                }
            }
        }
        text.push_str(&word.text);
        last = Some(word);
    }
    text.trim().to_string()
}
