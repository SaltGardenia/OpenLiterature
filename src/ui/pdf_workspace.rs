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
    pdf::{self, Annotation, AnnotationKind, AnnotationRect, AnnotationStyle, TextWord},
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

/// One character of a page's on-screen text layer, normalized to the page.
#[derive(Clone, Copy, Debug)]
struct CharBox {
    word: usize,
    text: char,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// A character-level text selection. Offsets address the gaps between
/// characters, so both ends can be 0..=chars.len(), like a DOM Range.
#[derive(Clone, Copy, Debug)]
struct TextSelection {
    page: usize,
    anchor: usize,
    focus: usize,
}

struct PageView {
    width: f32,
    height: f32,
    image: Option<PathBuf>,
    pixels: (u32, u32),
    words: Vec<TextWord>,
    chars: Vec<CharBox>,
    text_source: TextSource,
    rendered: bool,
    rendering: bool,
    error: Option<String>,
}

impl PageView {
    fn set_words(&mut self, words: Vec<TextWord>) {
        self.words = words;
        self.rebuild_chars();
    }

    /// Flatten word boxes into character boxes for hit-testing and selection.
    /// Text-layer words already carry real glyph boxes; OCR and legacy words
    /// get evenly divided boxes from their word rectangle.
    ///
    /// Extraction may merge a whole line into one `TextWord`, so word ids for
    /// double-click selection are rebuilt here from actual spaces and gaps.
    fn rebuild_chars(&mut self) {
        self.chars.clear();
        let mut cursor = WordCursor::default();
        for word in &self.words {
            if word.chars.is_empty() {
                let count = word.text.chars().count();
                if count == 0 {
                    continue;
                }
                let width = word.w / count as f32;
                for (offset, character) in word.text.chars().enumerate() {
                    cursor.push(
                        &mut self.chars,
                        character,
                        word.x + width * offset as f32,
                        word.y,
                        width,
                        word.h,
                    );
                }
                cursor.next_word();
                continue;
            }
            for character in &word.chars {
                let count = character.text.chars().count().max(1);
                let width = character.w / count as f32;
                for (offset, text) in character.text.chars().enumerate() {
                    if text == '\0' {
                        continue;
                    }
                    cursor.push(
                        &mut self.chars,
                        text,
                        character.x + width * offset as f32,
                        character.y,
                        width,
                        character.h,
                    );
                }
            }
            cursor.next_word();
        }
    }
}

/// Assigns word ids while flattening glyphs into characters. A new word starts
/// at whitespace or at a visual gap that would be rendered as a space.
#[derive(Default)]
struct WordCursor {
    group: usize,
    previous: Option<(char, f32, f32)>,
    after_space: bool,
}

impl WordCursor {
    fn push(&mut self, chars: &mut Vec<CharBox>, text: char, x: f32, y: f32, w: f32, h: f32) {
        if text.is_whitespace() {
            self.after_space = true;
        } else {
            let starts_word = self.after_space
                || self.previous.is_some_and(|(previous, end, height)| {
                    let gap = x - end;
                    gap > height.max(h) * 0.14 && pdf::space_between(previous, text)
                });
            if starts_word && !chars.is_empty() {
                self.group += 1;
            }
            self.after_space = false;
            self.previous = Some((text, x + w, h));
        }
        chars.push(CharBox {
            word: self.group,
            text,
            x,
            y,
            w,
            h,
        });
    }

    fn next_word(&mut self) {
        self.group += 1;
        self.previous = None;
        self.after_space = false;
    }
}

#[derive(Clone, Copy, Debug)]
struct PageBounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

struct SelectedText {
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
    selection: Option<TextSelection>,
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
                chars: Vec::new(),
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
                                view.set_words(words);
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
            self.erase_annotation_at(page, x, y);
            cx.notify();
            return;
        }
        let Some(view) = self.pages.get(page) else {
            return;
        };
        let offset = caret_offset(&view.chars, x, y);
        let (anchor, focus) = if event.click_count >= 3 {
            line_range(&view.chars, offset)
        } else if event.click_count == 2 {
            word_range(&view.chars, offset)
        } else if event.modifiers.shift {
            match self.selection.filter(|selection| selection.page == page) {
                Some(selection) => (selection.anchor, offset),
                None => (offset, offset),
            }
        } else {
            (offset, offset)
        };
        let selection = TextSelection {
            page,
            anchor,
            focus,
        };
        self.selection = Some(selection);
        self.selected_text = if self.tool == Tool::Select {
            self.build_selection_text(selection)
        } else {
            None
        };
        cx.notify();
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(page) = self.selection.as_ref().map(|selection| selection.page) else {
            return;
        };
        if !event.dragging() {
            return;
        }
        let Some((x, y)) = self.local_point(page, event.position) else {
            return;
        };
        let Some(offset) = self
            .pages
            .get(page)
            .map(|view| caret_offset(&view.chars, x, y))
        else {
            return;
        };
        if let Some(selection) = self.selection.as_mut() {
            // Keep a word/line selection from collapsing on the small pointer
            // movement that often follows a double or triple click.
            let (start, end) = selection_range(*selection);
            if offset < start || offset > end {
                selection.focus = offset;
            }
        }
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            return;
        };
        let (start, end) = selection_range(selection);
        match self.tool {
            Tool::Select => {
                self.selected_text = self.build_selection_text(selection);
            }
            Tool::Highlight | Tool::Underline | Tool::Wavy => {
                if start >= end {
                    self.selection = None;
                    cx.notify();
                    return;
                }
                let Some(view) = self.pages.get(selection.page) else {
                    return;
                };
                let mut rects = selection_rects(&view.chars, start, end);
                if rects.is_empty() {
                    self.selection = None;
                    cx.notify();
                    return;
                }
                let text = selection_text(&view.chars, start, end);
                let kind = match self.tool {
                    Tool::Underline => AnnotationKind::Underline,
                    Tool::Wavy => AnnotationKind::Wavy,
                    _ => AnnotationKind::Highlight,
                };
                if kind != AnnotationKind::Highlight {
                    let line_height = (12.0 / self.page_size(selection.page).1.max(1.0)).max(0.001);
                    for rect in &mut rects {
                        let height = line_height.min(rect.h.max(0.001));
                        rect.y = (rect.y + rect.h - height).clamp(0.0, 1.0);
                        rect.h = height;
                    }
                }
                self.push_annotation(selection.page, kind, rects, text);
                self.selection = None;
                self.selected_text = None;
            }
            Tool::Eraser => {}
        }
        cx.notify();
    }

    fn build_selection_text(&self, selection: TextSelection) -> Option<SelectedText> {
        let view = self.pages.get(selection.page)?;
        let (start, end) = selection_range(selection);
        if start >= end {
            return None;
        }
        let text = selection_text(&view.chars, start, end);
        if text.is_empty() {
            return None;
        }
        Some(SelectedText { text })
    }

    fn erase_annotation_at(&mut self, page: usize, x: f32, y: f32) {
        let index = self.annotations.iter().position(|annotation| {
            annotation.page == page
                && pdf::annotation_rects(annotation).iter().any(|rect| {
                    x >= rect.x - 0.004
                        && x <= rect.x + rect.w + 0.004
                        && y >= rect.y - 0.004
                        && y <= rect.y + rect.h + 0.004
                })
        });
        if let Some(index) = index {
            self.annotations.remove(index);
            self.save_annotations();
        }
    }

    fn push_annotation(
        &mut self,
        page: usize,
        kind: AnnotationKind,
        rects: Vec<AnnotationRect>,
        text: String,
    ) {
        let Some(first) = rects.first() else {
            return;
        };
        let mut x = first.x;
        let mut y = first.y;
        let mut right = first.x + first.w;
        let mut bottom = first.y + first.h;
        for rect in rects.iter().skip(1) {
            x = x.min(rect.x);
            y = y.min(rect.y);
            right = right.max(rect.x + rect.w);
            bottom = bottom.max(rect.y + rect.h);
        }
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
            w: (right - x).clamp(0.0, 1.0),
            h: (bottom - y).clamp(0.0, 1.0),
            rects,
            text,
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
                            view.set_words(
                                words
                                    .into_iter()
                                    .map(|word| {
                                        TextWord::from_box(
                                            word.text, word.x, word.y, word.w, word.h,
                                        )
                                    })
                                    .collect(),
                            );
                            view.text_source = TextSource::Ocr;
                            this.notice = Some(
                                tr!(
                                    "OCR 识别完成，拖动光标选字即可复制",
                                    "OCR finished — drag across text to copy"
                                )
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

    fn annotation_view(
        &self,
        annotation: &Annotation,
        rect: AnnotationRect,
        rect_index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            .id(gpui::ElementId::named_usize(
                format!("pdf-annotation-{}", annotation.id),
                rect_index,
            ))
            .absolute()
            .left(relative(rect.x))
            .top(relative(rect.y))
            .w(relative(rect.w))
            .h(relative(rect.h));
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
                Tool::Eraser => gpui::CursorStyle::PointingHand,
                _ => gpui::CursorStyle::IBeam,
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
            for (rect_index, rect) in pdf::annotation_rects(annotation).into_iter().enumerate() {
                page = page.child(self.annotation_view(annotation, rect, rect_index, cx));
            }
        }
        if let Some(selection) = self.selection
            && selection.page == index
        {
            let (start, end) = selection_range(selection);
            for rect in selection_rects(&view.chars, start, end) {
                page = page.child(
                    div()
                        .absolute()
                        .left(relative(rect.x))
                        .top(relative(rect.y))
                        .w(relative(rect.w))
                        .h(relative(rect.h))
                        .rounded(px(1.))
                        .bg(rgba((theme::colors().accent << 8) | 0x44)),
                );
            }
            if let Some(caret) = caret_rect(&view.chars, selection.focus) {
                page = page.child(
                    div()
                        .absolute()
                        .left(relative(caret.x))
                        .top(relative(caret.y))
                        .w(px(1.5))
                        .h(relative(caret.h))
                        .bg(rgb(theme::colors().accent)),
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
            .occlude()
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
                                this.selection = None;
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
            .occlude()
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

fn selection_range(selection: TextSelection) -> (usize, usize) {
    if selection.anchor <= selection.focus {
        (selection.anchor, selection.focus)
    } else {
        (selection.focus, selection.anchor)
    }
}

/// A line break in the character stream is a change of baseline. The tolerance
/// keeps superscripts, subscripts and mixed font sizes on the same line.
fn is_line_break(previous: &CharBox, next: &CharBox) -> bool {
    (next.y - previous.y).abs() > previous.h.max(next.h) * 0.5
}

/// Nearest character to a page point, following Zotero's selection model: the
/// caret goes after the character when the pointer is past its midpoint.
fn caret_offset(chars: &[CharBox], x: f32, y: f32) -> usize {
    if chars.is_empty() {
        return 0;
    }
    let mut nearest = 0;
    let mut best = f32::INFINITY;
    for (index, character) in chars.iter().enumerate() {
        let dx = if x < character.x {
            character.x - x
        } else if x > character.x + character.w {
            x - (character.x + character.w)
        } else {
            0.0
        };
        let dy = if y < character.y {
            character.y - y
        } else if y > character.y + character.h {
            y - (character.y + character.h)
        } else {
            0.0
        };
        let distance = dx * dx + dy * dy;
        if distance < best {
            best = distance;
            nearest = index;
        }
    }
    let character = &chars[nearest];
    if x > character.x + character.w / 2.0 {
        nearest + 1
    } else {
        nearest
    }
}

fn trim_whitespace_range(chars: &[CharBox], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && chars[start].text.is_whitespace() {
        start += 1;
    }
    while end > start && chars[end - 1].text.is_whitespace() {
        end -= 1;
    }
    (start, end)
}

/// Double-click selection: all characters belonging to the nearest word.
fn word_range(chars: &[CharBox], offset: usize) -> (usize, usize) {
    if chars.is_empty() {
        return (0, 0);
    }
    let index = offset.min(chars.len() - 1);
    let word = chars[index].word;
    let mut start = index;
    while start > 0 && chars[start - 1].word == word {
        start -= 1;
    }
    let mut end = index + 1;
    while end < chars.len() && chars[end].word == word {
        end += 1;
    }
    trim_whitespace_range(chars, start, end)
}

/// Triple-click selection: the visual line around the caret.
fn line_range(chars: &[CharBox], offset: usize) -> (usize, usize) {
    if chars.is_empty() {
        return (0, 0);
    }
    let index = offset.min(chars.len() - 1);
    let mut start = index;
    while start > 0 && !is_line_break(&chars[start - 1], &chars[start]) {
        start -= 1;
    }
    let mut end = index + 1;
    while end < chars.len() && !is_line_break(&chars[end - 1], &chars[end]) {
        end += 1;
    }
    trim_whitespace_range(chars, start, end)
}

/// One rectangle per visual line covered by the selection, like the
/// `getRectsFromChars` line grouping in Zotero's reader.
fn selection_rects(chars: &[CharBox], start: usize, end: usize) -> Vec<AnnotationRect> {
    let end = end.min(chars.len());
    let start = start.min(end);
    let mut rects = Vec::new();
    let mut current: Option<AnnotationRect> = None;
    let mut previous: Option<&CharBox> = None;
    for character in &chars[start..end] {
        if previous.is_some_and(|previous| is_line_break(previous, character))
            && let Some(rect) = current.take()
        {
            rects.push(rect);
        }
        current = Some(match current {
            Some(rect) => {
                let left = rect.x.min(character.x);
                let top = rect.y.min(character.y);
                let right = (rect.x + rect.w).max(character.x + character.w);
                let bottom = (rect.y + rect.h).max(character.y + character.h);
                AnnotationRect {
                    x: left,
                    y: top,
                    w: right - left,
                    h: bottom - top,
                }
            }
            None => AnnotationRect {
                x: character.x,
                y: character.y,
                w: character.w,
                h: character.h,
            },
        });
        previous = Some(character);
    }
    if let Some(rect) = current {
        rects.push(rect);
    }
    rects
}

fn caret_rect(chars: &[CharBox], offset: usize) -> Option<AnnotationRect> {
    let at_end = offset >= chars.len();
    let character = if at_end {
        chars.last()?
    } else {
        &chars[offset]
    };
    Some(AnnotationRect {
        x: if at_end {
            character.x + character.w
        } else {
            character.x
        },
        y: character.y,
        w: 0.0,
        h: character.h,
    })
}

/// Copy the selected character flow. Spaces are synthesized for visual gaps
/// between characters/words, and line changes become newlines.
fn selection_text(chars: &[CharBox], start: usize, end: usize) -> String {
    let end = end.min(chars.len());
    let start = start.min(end);
    let mut text = String::new();
    let mut previous: Option<&CharBox> = None;
    for character in &chars[start..end] {
        if let Some(previous) = previous {
            if is_line_break(previous, character) {
                text.push('\n');
            } else if !previous.text.is_whitespace() && !character.text.is_whitespace() {
                let gap = character.x - (previous.x + previous.w);
                let threshold = previous.h.max(character.h) * 0.14;
                if gap > threshold && pdf::space_between(previous.text, character.text) {
                    text.push(' ');
                }
            }
        }
        text.push(character.text);
        previous = Some(character);
    }
    text.trim()
        .split('\n')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(word: usize, text: char, x: f32, y: f32, w: f32) -> CharBox {
        CharBox {
            word,
            text,
            x,
            y,
            w,
            h: 0.05,
        }
    }

    fn sample() -> Vec<CharBox> {
        vec![
            character(0, 'H', 0.10, 0.10, 0.02),
            character(0, 'i', 0.12, 0.10, 0.01),
            character(1, 'a', 0.14, 0.10, 0.02),
            character(2, 'n', 0.10, 0.16, 0.02),
            character(2, 'o', 0.12, 0.16, 0.02),
        ]
    }

    #[test]
    fn word_cursor_splits_spaces_and_visual_gaps() {
        let mut chars = Vec::new();
        let mut cursor = WordCursor::default();
        for (text, x, w) in [
            ('H', 0.10, 0.02),
            ('i', 0.12, 0.01),
            (' ', 0.13, 0.01),
            ('a', 0.14, 0.02),
            ('b', 0.16, 0.01),
            ('c', 0.22, 0.02),
        ] {
            cursor.push(&mut chars, text, x, 0.1, w, 0.05);
        }
        assert_eq!(word_range(&chars, 0), (0, 2));
        assert_eq!(word_range(&chars, 3), (3, 5));
        assert_eq!(word_range(&chars, 5), (5, 6));
    }

    #[test]
    fn caret_uses_character_midpoints() {
        let chars = sample();
        assert_eq!(caret_offset(&chars, 0.105, 0.12), 0);
        assert_eq!(caret_offset(&chars, 0.155, 0.12), 3);
        assert_eq!(caret_offset(&chars, 0.19, 0.12), 3);
        assert_eq!(caret_offset(&chars, 0.30, 0.90), 5);
        assert_eq!(caret_offset(&[], 0.5, 0.5), 0);
    }

    #[test]
    fn word_and_line_ranges_follow_the_character_flow() {
        let chars = sample();
        assert_eq!(word_range(&chars, 1), (0, 2));
        assert_eq!(word_range(&chars, 2), (2, 3));
        assert_eq!(line_range(&chars, 1), (0, 3));
        assert_eq!(line_range(&chars, 4), (3, 5));
    }

    #[test]
    fn selection_text_keeps_word_spaces_and_line_breaks() {
        let chars = sample();
        assert_eq!(selection_text(&chars, 0, 2), "Hi");
        assert_eq!(selection_text(&chars, 1, 4), "i a\nn");
        assert_eq!(selection_text(&chars, 0, 5), "Hi a\nno");
    }

    #[test]
    fn selection_rects_split_per_line() {
        let chars = sample();
        let rects = selection_rects(&chars, 1, 5);
        assert_eq!(rects.len(), 2);
        assert!((rects[0].x - 0.12).abs() < 1e-6);
        assert!((rects[0].w - 0.04).abs() < 1e-6);
        assert!((rects[1].x - 0.10).abs() < 1e-6);
        assert!((rects[1].w - 0.04).abs() < 1e-6);
    }

    #[test]
    fn caret_rect_tracks_both_ends_of_the_flow() {
        let chars = sample();
        let start = caret_rect(&chars, 0).unwrap();
        assert!((start.x - 0.10).abs() < 1e-6);
        let end = caret_rect(&chars, chars.len()).unwrap();
        assert!((end.x - 0.14).abs() < 1e-6);
        assert!((end.y - 0.16).abs() < 1e-6);
    }
}
