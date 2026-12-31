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
    AnyElement, Bounds, ClipboardItem, Context, Entity, EventEmitter, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Render, Subscription, Task,
    Window, canvas, div, img, point, prelude::*, px, relative, rgb, rgba,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};

use crate::{
    config,
    data::{model::Item, translate},
    i18n::tr,
    pdf::{self, Annotation, AnnotationKind, AnnotationRect, AnnotationStyle, TextWord},
    pdf_ocr, theme, ui,
};

const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 4.0;
const DEFAULT_ZOOM: f32 = 1.4;
/// Zotero's default annotation palette.
const ANNOTATION_COLORS: [u32; 8] = [
    0xffd400, 0xff6666, 0x5fb236, 0x2ea8e5, 0xa28ae5, 0xe56eee, 0xf19837, 0xaaaaaa,
];

#[derive(Clone, Debug)]
pub enum PdfEvent {
    Closed,
    /// Open the split reading page for this PDF's library item.
    OpenReadingMode,
    /// The reader's current sentence selection changed. `None` clears the
    /// inline reference offered above the agent composer.
    SelectionChanged {
        text: Option<String>,
        page: Option<usize>,
        title: String,
        path: PathBuf,
    },
    /// The user asked the agent about the selected sentence.
    AskAi {
        text: String,
        page: usize,
        title: String,
        path: PathBuf,
    },
    /// The reader needs a translation service before it can translate.
    OpenTranslateSettings,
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
    Note,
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

#[derive(Clone, Debug)]
enum TranslationStatus {
    Loading,
    Ready(String),
    Failed { message: String, needs_setup: bool },
}

struct SelectionTranslation {
    page: usize,
    source: String,
    target: String,
    engine: String,
    show_original: bool,
    status: TranslationStatus,
}

pub struct PdfWorkspace {
    item_title: String,
    folder: PathBuf,
    pdf_path: PathBuf,
    /// Set when this reader is the left pane of the split reading page; the
    /// toolbar then omits the entry to another reading page.
    reading_mode: bool,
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
    selection_finished: bool,
    /// Last selection offered to the agent composer, so drag updates only
    /// notify the app when the text actually changes.
    published_selection: Option<String>,
    translation: Option<SelectionTranslation>,
    translation_task: Option<Task<()>>,
    selected_annotation: Option<u64>,
    selection_annotation_mode: AnnotationKind,
    annotations_open: bool,
    annotation_color_filter: Option<u32>,
    comment_editor: Entity<TextareaState>,
    _comment_subscription: Subscription,
    page_bounds: Rc<RefCell<HashMap<usize, PageBounds>>>,
    viewport_height: f32,
    scroll_handle: gpui::ScrollHandle,
    render_queue: VecDeque<usize>,
    rendering_page: Option<usize>,
    generation: u64,
    ocr_running: bool,
    notice: Option<String>,
}

impl PdfWorkspace {
    pub fn new(
        item: &Item,
        pdf_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
        let comment_editor = cx.new(|cx| TextareaState::new(window, cx));
        let comment_subscription =
            cx.subscribe(&comment_editor, |this, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Some(id) = this.selected_annotation else {
                    return;
                };
                let comment = this.comment_editor.read(cx).value().to_string();
                let mut changed = false;
                if let Some(annotation) = this.annotations.iter_mut().find(|item| item.id == id)
                    && annotation.comment != comment
                {
                    annotation.comment = comment;
                    changed = true;
                }
                if changed {
                    this.save_annotations();
                    cx.notify();
                }
            });
        let mut workspace = Self {
            item_title: item.title.clone(),
            folder: item.folder.clone(),
            pdf_path,
            reading_mode: false,
            pages,
            page: 0,
            mode: ReadMode::Page,
            zoom: DEFAULT_ZOOM,
            tool: Tool::Select,
            color: ANNOTATION_COLORS[0],
            style: AnnotationStyle::Medium,
            annotations,
            selection: None,
            selected_text: None,
            selection_finished: false,
            published_selection: None,
            translation: None,
            translation_task: None,
            selected_annotation: None,
            selection_annotation_mode: AnnotationKind::Highlight,
            annotations_open: false,
            annotation_color_filter: None,
            comment_editor,
            _comment_subscription: comment_subscription,
            page_bounds: page_bounds.clone(),
            viewport_height: 800.0,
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

    /// Left pane of the split reading page: the normal reader without the
    /// button that would open another reading page.
    pub fn new_reading(
        item: &Item,
        pdf_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::new(item, pdf_path, window, cx);
        workspace.enter_reading(cx);
        workspace
    }

    /// Move an already-open PDF tab into the split reading page. The page and
    /// annotations stay in memory, so annotating in one view cannot overwrite
    /// the other view's stale copy.
    pub fn enter_reading(&mut self, cx: &mut Context<Self>) {
        self.reading_mode = true;
        // A split pane is narrower than a full PDF tab; fit the page width.
        self.zoom = 1.0;
        cx.notify();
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
        self.deselect_annotation(cx);
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        self.clear_translation();
        self.publish_selection(cx);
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
        self.deselect_annotation(cx);
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        self.clear_translation();
        self.publish_selection(cx);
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
        self.deselect_annotation(cx);
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        self.clear_translation();
        self.publish_selection(cx);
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

    fn start_drag(
        &mut self,
        page: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if self.tool == Tool::Note {
            if let Some(id) = self.add_note_annotation(page, x, y) {
                self.select_annotation(id, window, cx);
            }
            return;
        }
        self.deselect_annotation(cx);
        self.clear_translation();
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
        self.selection_finished = false;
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
        self.selection_finished = false;
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        match self.tool {
            Tool::Select => {
                let Some(selection) = self.selection else {
                    return;
                };
                self.selected_text = self.build_selection_text(selection);
                self.selection_finished = true;
            }
            Tool::Highlight | Tool::Underline | Tool::Wavy => {
                let kind = match self.tool {
                    Tool::Underline => AnnotationKind::Underline,
                    Tool::Wavy => AnnotationKind::Wavy,
                    _ => AnnotationKind::Highlight,
                };
                let color = self.color;
                self.add_annotation_from_selection(kind, color, cx);
                return;
            }
            Tool::Note | Tool::Eraser => {}
        }
        self.publish_selection(cx);
        self.maybe_auto_translate(cx);
        cx.notify();
    }

    fn add_annotation_from_selection(
        &mut self,
        kind: AnnotationKind,
        color: u32,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let selection = self.selection?;
        let (start, end) = selection_range(selection);
        if start >= end {
            self.selection = None;
            self.selected_text = None;
            self.selection_finished = false;
            self.publish_selection(cx);
            cx.notify();
            return None;
        }
        let (rects, text) = {
            let view = self.pages.get(selection.page)?;
            (
                selection_rects(&view.chars, start, end),
                selection_text(&view.chars, start, end),
            )
        };
        if rects.is_empty() || text.is_empty() {
            self.selection = None;
            self.selected_text = None;
            self.selection_finished = false;
            self.publish_selection(cx);
            cx.notify();
            return None;
        }
        let id = self.push_annotation(selection.page, kind, rects, text, color);
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        self.publish_selection(cx);
        cx.notify();
        id
    }

    fn add_note_annotation(&mut self, page: usize, x: f32, y: f32) -> Option<u64> {
        let (page_width, page_height) = self.page_size(page);
        let width = (20.0 / page_width.max(1.0)).clamp(0.004, 0.08);
        let height = (20.0 / page_height.max(1.0)).clamp(0.004, 0.08);
        let rect = AnnotationRect {
            x: (x - width / 2.0).clamp(0.0, 1.0 - width),
            y: (y - height / 2.0).clamp(0.0, 1.0 - height),
            w: width,
            h: height,
        };
        let color = self.color;
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        let id = self.push_annotation(page, AnnotationKind::Note, vec![rect], String::new(), color);
        self.annotations_open = true;
        id
    }

    fn select_annotation(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_annotation == Some(id) {
            return;
        }
        let Some(comment) = self
            .annotations
            .iter()
            .find(|annotation| annotation.id == id)
            .map(|annotation| annotation.comment.clone())
        else {
            return;
        };
        self.selection = None;
        self.selected_text = None;
        self.selection_finished = false;
        self.selected_annotation = Some(id);
        self.publish_selection(cx);
        self.comment_editor.update(cx, |editor, cx| {
            editor.set_value(comment, window, cx);
        });
        cx.notify();
    }

    fn deselect_annotation(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_annotation.take() else {
            return;
        };
        let mut removed = false;
        if let Some(index) = self.annotations.iter().position(|annotation| {
            annotation.id == id
                && annotation.kind == AnnotationKind::Note
                && annotation.comment.trim().is_empty()
        }) {
            self.annotations.remove(index);
            removed = true;
        }
        if removed {
            self.save_annotations();
        }
        cx.notify();
    }

    fn delete_annotation(&mut self, id: u64, cx: &mut Context<Self>) {
        self.annotations.retain(|annotation| annotation.id != id);
        if self.selected_annotation == Some(id) {
            self.selected_annotation = None;
        }
        self.save_annotations();
        cx.notify();
    }

    fn set_annotation_color(&mut self, id: u64, color: u32, cx: &mut Context<Self>) {
        let mut changed = false;
        if let Some(annotation) = self.annotations.iter_mut().find(|item| item.id == id)
            && annotation.color != color
        {
            annotation.color = color;
            changed = true;
        }
        if changed {
            self.save_annotations();
            cx.notify();
        }
    }

    fn set_annotation_kind(&mut self, id: u64, kind: AnnotationKind, cx: &mut Context<Self>) {
        if kind == AnnotationKind::Note {
            return;
        }
        let mut changed = false;
        if let Some(annotation) = self.annotations.iter_mut().find(|item| item.id == id)
            && annotation.kind != kind
        {
            annotation.kind = kind;
            changed = true;
        }
        if changed {
            self.save_annotations();
            cx.notify();
        }
    }

    fn goto_annotation(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self
            .annotations
            .iter()
            .find(|annotation| annotation.id == id)
            .map(|annotation| annotation.page)
        else {
            return;
        };
        if self.page != page {
            self.goto_page(page, cx);
        }
        self.select_annotation(id, window, cx);
        self.scroll_to_annotation(id);
        cx.notify();
    }

    /// Bring an annotation to the middle of the reader, the way Zotero's
    /// annotation sidebar scrolls the PDF to the selected item.
    fn scroll_to_annotation(&self, id: u64) {
        let Some(annotation) = self.annotations.iter().find(|item| item.id == id) else {
            return;
        };
        let page_height = self.page_size(annotation.page).1;
        let viewport_height = f32::from(self.scroll_handle.bounds().size.height);
        if viewport_height <= 0.0 {
            return;
        }
        let anchor = match self.mode {
            ReadMode::Page => 20.0 + annotation.y * page_height,
            ReadMode::Scroll => {
                let mut offset = 20.0;
                for index in 0..annotation.page {
                    offset += self.page_size(index).1 + 24.0;
                }
                offset + annotation.y * page_height
            }
        };
        let target = px(viewport_height * 0.4 - anchor);
        let max_offset = self.scroll_handle.max_offset().y;
        let y = target.clamp(-max_offset, px(0.));
        let offset = self.scroll_handle.offset();
        self.scroll_handle.set_offset(point(offset.x, y));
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
            let id = self.annotations[index].id;
            self.annotations.remove(index);
            if self.selected_annotation == Some(id) {
                self.selected_annotation = None;
            }
            self.save_annotations();
        }
    }

    fn push_annotation(
        &mut self,
        page: usize,
        kind: AnnotationKind,
        rects: Vec<AnnotationRect>,
        text: String,
        color: u32,
    ) -> Option<u64> {
        let first = rects.first()?;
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
            color,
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
        Some(id)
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

    fn clear_translation(&mut self) {
        self.translation = None;
        self.translation_task = None;
    }

    fn copy_translation(&mut self, cx: &mut Context<Self>) {
        let Some(translation) = self.translation.as_ref() else {
            return;
        };
        let TranslationStatus::Ready(text) = &translation.status else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.notice = Some(tr!("已复制译文", "Copied translation").to_string());
        cx.notify();
    }

    fn translate_selection(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.selected_text.as_ref() else {
            return;
        };
        let source = selected
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if source.is_empty() {
            return;
        }
        let Some(page) = self.selection.map(|selection| selection.page) else {
            return;
        };
        let settings = config::load().translate;
        if let Err(error) = translate::validate(&settings) {
            self.notice = Some(format!("{error:#}"));
            self.clear_translation();
            cx.emit(PdfEvent::OpenTranslateSettings);
            cx.notify();
            return;
        }
        self.notice = None;
        let target = settings.target_lang.clone();
        let engine = translate::engine_label(&settings);
        self.translation = Some(SelectionTranslation {
            page,
            source: source.clone(),
            target: target.clone(),
            engine,
            show_original: settings.show_original,
            status: TranslationStatus::Loading,
        });
        cx.notify();
        self.translation_task = Some(cx.spawn(async move |this, cx| {
            let text = source.clone();
            let result = cx
                .background_executor()
                .spawn(async move { translate::translate(&settings, &text) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let matches = this
                    .translation
                    .as_ref()
                    .is_some_and(|translation| translation.source == source);
                if !matches {
                    return;
                }
                if let Some(translation) = this.translation.as_mut() {
                    translation.status = match result {
                        Ok(text) => TranslationStatus::Ready(text),
                        Err(error) => {
                            let message = format!("{error:#}");
                            let needs_setup = message.contains("尚未选择")
                                || message.contains("不存在")
                                || message.contains("停用")
                                || message.contains("已不在")
                                || message.contains("No translation service")
                                || message.contains("no longer")
                                || message.contains("API Key")
                                || message.contains("401");
                            TranslationStatus::Failed {
                                message,
                                needs_setup,
                            }
                        }
                    };
                }
                cx.notify();
            });
        }));
    }

    fn maybe_auto_translate(&mut self, cx: &mut Context<Self>) {
        if self.translation.is_some() {
            return;
        }
        let settings = config::load().translate;
        if settings.auto_translate {
            self.translate_selection(cx);
        }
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

    /// Publish the current sentence selection to the app so the agent composer
    /// can offer it as an inline reference. Only finished, non-empty
    /// selections are surfaced; clearing the selection clears the reference.
    fn publish_selection(&mut self, cx: &mut Context<Self>) {
        let text = self
            .selection_finished
            .then(|| self.selected_text.as_ref())
            .flatten()
            .map(|selected| {
                selected
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|text| !text.is_empty());
        if text == self.published_selection {
            return;
        }
        self.published_selection = text.clone();
        let page = text
            .as_ref()
            .and_then(|_| self.selection.map(|selection| selection.page + 1));
        cx.emit(PdfEvent::SelectionChanged {
            text,
            page,
            title: self.item_title.clone(),
            path: self.pdf_path.clone(),
        });
    }

    fn ask_ai_about_selection(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.selected_text.as_ref() else {
            return;
        };
        let text = selected
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            return;
        }
        let page = self
            .selection
            .map(|selection| selection.page + 1)
            .unwrap_or(self.page + 1);
        cx.emit(PdfEvent::AskAi {
            text,
            page,
            title: self.item_title.clone(),
            path: self.pdf_path.clone(),
        });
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
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().text))
                            .when(self.reading_mode, |label| label.hidden())
                            .child(tr!("返回", "Back")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(self.reading_mode, |header| header.hidden())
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
                                    .text_size(theme::ui_text(12.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(self.item_title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(file_name),
                            ),
                    ),
            )
            .when(self.reading_mode, |toolbar| toolbar.child(div().flex_1()))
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
                    .when(self.reading_mode, |group| group.hidden())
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
                                    .text_size(theme::ui_text(9.5))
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
                                    .text_size(theme::ui_text(9.5))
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
                            .text_size(theme::ui_text(9.))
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
                        .text_size(theme::ui_text(9.))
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
                                    .text_size(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("−"),
                            ),
                    )
                    .child(
                        div()
                            .min_w(px(38.))
                            .text_center()
                            .text_size(theme::ui_text(9.))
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
                                    .text_size(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("+"),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-zoom-reset")
                            .when(self.reading_mode, |reset| reset.hidden())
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
            .when(!self.reading_mode, |toolbar| {
                toolbar.child(
                    div()
                        .id("pdf-reading-mode")
                        .h(px(24.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded_sm()
                        .bg(rgba((theme::colors().accent << 8) | 0x18))
                        .border_1()
                        .border_color(rgba((theme::colors().accent << 8) | 0x45))
                        .cursor_pointer()
                        .hover(move |style| style.bg(rgba((theme::colors().accent << 8) | 0x28)))
                        .tooltip(ui::tooltip(tr!(
                            "左侧 PDF、右侧 Markdown 并排阅读",
                            "Read the PDF and Markdown side by side"
                        )))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(PdfEvent::OpenReadingMode);
                        }))
                        .child(ui::icon("columns", 12., theme::colors().accent))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().accent))
                                .child(tr!("阅读模式", "Reading")),
                        ),
                )
            })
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
                this.deselect_annotation(cx);
                this.selection = None;
                this.selected_text = None;
                this.selection_finished = false;
                this.publish_selection(cx);
                cx.notify();
            }))
            .child(
                div()
                    .text_size(theme::ui_text(11.))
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
            .min_h(px(34.))
            .flex()
            .items_center()
            .gap_1()
            .px(px(10.))
            .when(self.reading_mode, |bar| bar.flex_wrap().py(px(4.)))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(self.tool_button("pdf-tool-select", "T", Tool::Select, cx))
            .child(self.tool_button("pdf-tool-highlight", "▮", Tool::Highlight, cx))
            .child(self.tool_button("pdf-tool-underline", "U", Tool::Underline, cx))
            .child(self.tool_button("pdf-tool-wavy", "≈", Tool::Wavy, cx))
            .child(self.tool_button("pdf-tool-note", "✎", Tool::Note, cx))
            .child(self.tool_button("pdf-tool-eraser", "⌫", Tool::Eraser, cx))
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .bg(rgb(theme::colors().border_soft)),
            );
        for (index, color) in ANNOTATION_COLORS.iter().enumerate() {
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
                        if this.tool == Tool::Eraser {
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
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("线宽", "Width")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(style_label),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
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
                    .id("pdf-annotations-toggle")
                    .h(px(22.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if self.annotations_open {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .bg(rgb(if self.annotations_open {
                        theme::colors().active
                    } else {
                        theme::colors().panel
                    }))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .tooltip(ui::tooltip(tr!("显示/隐藏注释列表", "Toggle annotations")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.annotations_open = !this.annotations_open;
                        cx.notify();
                    }))
                    .child(ui::icon("panel-right", 10., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("注释", "Notes")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("{}", self.annotations.len())),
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
                            .text_size(theme::ui_text(9.))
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
        let selected = self.selected_annotation == Some(annotation.id);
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
                // Keep the wave in a short strip at the bottom of the glyph box.
                // Text-layer line boxes sit directly against each other, so a
                // wave placed below the box would overlap the next line; a wave
                // sized to the full box would climb into the letters.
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
                            let amplitude = (wave_height - thickness - 1.0).max(0.5) / 2.0;
                            let mid = f32::from(bounds.origin.y) + height
                                - amplitude
                                - thickness / 2.0
                                - 0.5;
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
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .h(px(wave_height)),
                );
            }
            AnnotationKind::Note => {
                layer = layer
                    .rounded(px(3.))
                    .bg(rgb(color))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon("pencil", 10., 0xffffff));
            }
        }
        if selected {
            layer = layer.border_1().border_color(rgb(theme::colors().accent));
        }
        let pointer = matches!(self.tool, Tool::Select | Tool::Eraser);
        layer = layer
            .when(pointer, |layer| layer.cursor_pointer())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    // Text tools keep the page as their pointer target, even
                    // when the press lands on an existing annotation. Zotero
                    // lets a note/highlight be placed over annotated text.
                    match this.tool {
                        Tool::Eraser => {
                            this.delete_annotation(annotation_id, cx);
                        }
                        Tool::Select => {
                            this.select_annotation(annotation_id, window, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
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
                Tool::Note => gpui::CursorStyle::Crosshair,
                _ => gpui::CursorStyle::IBeam,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.start_drag(index, event, window, cx);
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
                    .text_size(theme::ui_text(10.))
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
        page = page.child(self.page_popups(index, width, height, cx));
        div()
            .w_full()
            .min_w(px(width))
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
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_scroll()
            .track_scroll(&self.scroll_handle)
            .on_scroll(cx.listener(|this, _: &gpui::ScrollEvent, _, cx| {
                this.enqueue_scroll_window(cx);
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| {
                let factor = (1.0 + event.delta).clamp(0.8, 1.25);
                this.set_zoom(this.zoom * factor, cx);
                cx.stop_propagation();
            }))
            .bg(rgb(theme::colors().panel_alt))
            .py(px(20.));
        if self.mode == ReadMode::Page {
            body = body.child(self.page_view(self.page, cx));
        } else {
            // Keep a horizontally scrollable canvas that starts at the page's
            // left edge instead of letting `justify_center` overflow both
            // sides when the zoomed page is wider than the viewport.
            let max_width = self
                .pages
                .iter()
                .map(|view| view.width * self.zoom)
                .fold(0.0, f32::max);
            let mut list = div()
                .w_full()
                .min_w(px(max_width))
                .flex()
                .flex_col()
                .items_center()
                .gap_6();
            for index in 0..self.pages.len() {
                list = list.child(self.page_view(index, cx));
            }
            body = body.child(list);
        }
        body.into_any_element()
    }

    /// Choose a page-local vertical position for a popup. Zotero flips the
    /// popup above the annotation when the viewport bottom leaves no room, and
    /// keeps it inside the page even when the page itself is taller than the
    /// viewport.
    fn popup_top(
        &self,
        page_top: f32,
        page_height: f32,
        anchor_top: f32,
        anchor_bottom: f32,
        popup_height: f32,
    ) -> f32 {
        let below = anchor_bottom + 8.0;
        let above = anchor_top - popup_height - 8.0;
        let below_fits = page_top + below + popup_height <= self.viewport_height - 8.0;
        let above_fits = page_top + above >= 56.0;
        let preferred = if below_fits {
            below
        } else if above_fits {
            above
        } else {
            (self.viewport_height - page_top - popup_height) / 2.0
        };
        preferred.clamp(4.0, (page_height - popup_height - 4.0).max(4.0))
    }

    /// Zotero keeps its annotation popups attached to the page content rather
    /// than floating over the whole reader. Positioning them inside the page
    /// also keeps their hitboxes in the same coordinate space as the painted
    /// controls.
    fn page_popups(
        &self,
        index: usize,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layer = div().absolute().top_0().left_0();
        if let Some(translation) = self
            .translation
            .as_ref()
            .filter(|translation| translation.page == index)
            && let Some(selection) = self.selection.filter(|selection| selection.page == index)
            && let Some(view) = self.pages.get(index)
        {
            let (start, end) = selection_range(selection);
            let rects = selection_rects(&view.chars, start, end);
            if let Some(first) = rects.first() {
                let mut left = first.x;
                let mut top = first.y;
                let mut right = first.x + first.w;
                let mut bottom = first.y + first.h;
                for rect in rects.iter().skip(1) {
                    left = left.min(rect.x);
                    top = top.min(rect.y);
                    right = right.max(rect.x + rect.w);
                    bottom = bottom.max(rect.y + rect.h);
                }
                let popup_width = 430.0;
                let popup_height = if translation.show_original {
                    318.0
                } else {
                    276.0
                };
                let center_x = (left + right) / 2.0 * width;
                let popup_left =
                    (center_x - popup_width / 2.0).clamp(4.0, (width - popup_width - 4.0).max(4.0));
                let page_top = self
                    .page_bounds
                    .borrow()
                    .get(&index)
                    .map(|bounds| bounds.y)
                    .unwrap_or(0.0);
                let popup_top = self.popup_top(
                    page_top,
                    height,
                    top * height,
                    bottom * height,
                    popup_height,
                );
                return layer
                    .child(
                        div()
                            .absolute()
                            .left(px(popup_left))
                            .top(px(popup_top))
                            .child(self.translation_popup(translation, cx)),
                    )
                    .into_any_element();
            }
        }
        if let Some(annotation) = self
            .selected_annotation
            .and_then(|id| self.annotations.iter().find(|item| item.id == id))
            .filter(|annotation| annotation.page == index)
        {
            let popup_width = 340.0;
            let popup_height = if annotation.text.trim().is_empty() {
                236.0
            } else {
                300.0
            };
            let center_x = (annotation.x + annotation.w / 2.0) * width;
            let left =
                (center_x - popup_width / 2.0).clamp(4.0, (width - popup_width - 4.0).max(4.0));
            let page_top = self
                .page_bounds
                .borrow()
                .get(&index)
                .map(|bounds| bounds.y)
                .unwrap_or(0.0);
            let top = self.popup_top(
                page_top,
                height,
                annotation.y * height,
                (annotation.y + annotation.h) * height,
                popup_height,
            );
            return layer
                .child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .child(self.annotation_popup(cx)),
                )
                .into_any_element();
        }
        if self.tool != Tool::Select || !self.selection_finished || self.selected_text.is_none() {
            return layer.into_any_element();
        }
        let Some(selection) = self.selection.filter(|selection| selection.page == index) else {
            return layer.into_any_element();
        };
        let (start, end) = selection_range(selection);
        if start >= end {
            return layer.into_any_element();
        }
        let Some(view) = self.pages.get(index) else {
            return layer.into_any_element();
        };
        let rects = selection_rects(&view.chars, start, end);
        let Some(first) = rects.first() else {
            return layer.into_any_element();
        };
        let mut left = first.x;
        let mut top = first.y;
        let mut right = first.x + first.w;
        let mut bottom = first.y + first.h;
        for rect in rects.iter().skip(1) {
            left = left.min(rect.x);
            top = top.min(rect.y);
            right = right.max(rect.x + rect.w);
            bottom = bottom.max(rect.y + rect.h);
        }
        let popup_width = 400.0;
        let popup_height = 78.0;
        let center_x = (left + right) / 2.0 * width;
        let popup_left =
            (center_x - popup_width / 2.0).clamp(4.0, (width - popup_width - 4.0).max(4.0));
        let page_top = self
            .page_bounds
            .borrow()
            .get(&index)
            .map(|bounds| bounds.y)
            .unwrap_or(0.0);
        let popup_top = self.popup_top(
            page_top,
            height,
            top * height,
            bottom * height,
            popup_height,
        );
        layer
            .child(
                div()
                    .absolute()
                    .left(px(popup_left))
                    .top(px(popup_top))
                    .child(self.selection_popup(cx)),
            )
            .into_any_element()
    }

    fn selection_mode_button(
        &self,
        id: &'static str,
        label: &'static str,
        kind: AnnotationKind,
        active: AnnotationKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = kind == active;
        div()
            .id(id)
            .h(px(24.))
            .min_w(px(28.))
            .px(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .when(selected, |button| {
                button
                    .bg(rgba((theme::colors().accent << 8) | 0x22))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .hover(|style| style.bg(rgba((theme::colors().accent << 8) | 0x33)))
            })
            .when(!selected, |button| {
                button.hover(|style| style.bg(rgb(theme::colors().hover)))
            })
            .tooltip(ui::tooltip(Self::annotation_kind_label(kind)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selection_annotation_mode = kind;
                cx.notify();
            }))
            .child(
                div()
                    .text_size(theme::ui_text(11.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().text
                    }))
                    .child(label),
            )
            .into_any_element()
    }

    fn annotation_kind_label(kind: AnnotationKind) -> &'static str {
        match kind {
            AnnotationKind::Highlight => tr!("高亮", "Highlight"),
            AnnotationKind::Underline => tr!("下划线", "Underline"),
            AnnotationKind::Wavy => tr!("波浪线", "Wavy"),
            AnnotationKind::Note => tr!("便签", "Note"),
        }
    }

    fn annotation_kind_glyph(kind: AnnotationKind) -> &'static str {
        match kind {
            AnnotationKind::Highlight => "▮",
            AnnotationKind::Underline => "U",
            AnnotationKind::Wavy => "≈",
            AnnotationKind::Note => "✎",
        }
    }

    fn selection_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.selection_annotation_mode;
        let mut colors = div().flex().items_center().gap_1();
        for (index, color) in ANNOTATION_COLORS.iter().enumerate() {
            let color = *color;
            colors = colors.child(
                div()
                    .id(("pdf-selection-color", index))
                    .size(px(16.))
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(rgb(theme::colors().panel))
                    .hover(|style| style.border_color(rgb(theme::colors().text_strong)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_annotation_from_selection(mode, color, cx);
                    })),
            );
        }
        div()
            .w(px(400.))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|_, _: &MouseUpEvent, _, cx| cx.stop_propagation()),
            )
            .p(px(8.))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(colors)
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-selection-close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selection = None;
                                this.selected_text = None;
                                this.selection_finished = false;
                                this.publish_selection(cx);
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.selection_mode_button(
                        "pdf-selection-highlight",
                        "▮",
                        AnnotationKind::Highlight,
                        mode,
                        cx,
                    ))
                    .child(self.selection_mode_button(
                        "pdf-selection-underline",
                        "U",
                        AnnotationKind::Underline,
                        mode,
                        cx,
                    ))
                    .child(self.selection_mode_button(
                        "pdf-selection-wavy",
                        "≈",
                        AnnotationKind::Wavy,
                        mode,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-selection-translate")
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgba((theme::colors().accent << 8) | 0x22))
                            .hover(|style| style.opacity(0.9))
                            .tooltip(ui::tooltip(tr!(
                                "翻译选中文字",
                                "Translate the selected text"
                            )))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.translate_selection(cx);
                            }))
                            .child(ui::icon("globe", 10., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("翻译", "Translate")),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-selection-ask-ai")
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgba((theme::colors().accent << 8) | 0x22))
                            .hover(|style| style.opacity(0.9))
                            .tooltip(ui::tooltip(tr!(
                                "针对选中句子新建 Agent 对话",
                                "Ask the agent about this sentence"
                            )))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ask_ai_about_selection(cx);
                            }))
                            .child(ui::icon("sparkles", 10., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("问问 AI", "Ask AI")),
                            ),
                    )
                    .child(
                        div()
                            .id("pdf-selection-copy")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx)))
                            .child(ui::icon("copy", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("复制", "Copy")),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn translation_popup(
        &self,
        translation: &SelectionTranslation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = translate::target_label(&translation.target);
        let mut panel = div()
            .w(px(430.))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|_, _: &MouseUpEvent, _, cx| cx.stop_propagation()),
            )
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .rounded(px(8.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("globe", 12., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("划词翻译", "Selection translation")),
                    )
                    .child(ui::chip(&translation.engine, theme::colors().accent))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-translation-close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_translation();
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );
        if translation.show_original {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().panel))
                    .px(px(7.))
                    .py(px(5.))
                    .child(
                        div()
                            .text_size(theme::ui_text(7.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("原文", "SOURCE")),
                    )
                    .child(
                        div()
                            .max_h(px(50.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().muted))
                            .child(translation.source.clone()),
                    ),
            );
        }
        panel = panel.child(match &translation.status {
            TranslationStatus::Loading => div()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(4.))
                .bg(rgb(theme::colors().panel))
                .px(px(8.))
                .py(px(8.))
                .child(ui::icon("clock", 10., theme::colors().accent))
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("正在翻译…", "Translating…")),
                )
                .into_any_element(),
            TranslationStatus::Ready(text) => div()
                .id("pdf-translation-result")
                .max_h(px(150.))
                .overflow_y_scroll()
                .rounded(px(4.))
                .bg(rgb(theme::colors().panel))
                .px(px(8.))
                .py(px(6.))
                .text_size(theme::ui_text(10.))
                .line_height(theme::ui_text(15.))
                .text_color(rgb(theme::colors().text))
                .child(text.clone())
                .into_any_element(),
            TranslationStatus::Failed {
                message,
                needs_setup,
            } => div()
                .flex()
                .flex_col()
                .gap_2()
                .p(px(8.))
                .rounded(px(4.))
                .bg(rgb(theme::colors().warning_bg))
                .border_1()
                .border_color(rgb(theme::colors().warning_border))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(ui::icon("info", 10., theme::colors().orange))
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .line_height(theme::ui_text(13.))
                                .text_color(rgb(theme::colors().text))
                                .child(message.clone()),
                        ),
                )
                .when(*needs_setup, |style| {
                    style.child(
                        div().flex().justify_end().child(
                            div()
                                .id("pdf-translation-open-settings")
                                .h(px(22.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded(px(4.))
                                .bg(rgb(theme::colors().selection))
                                .border_1()
                                .border_color(rgb(theme::colors().accent))
                                .cursor_pointer()
                                .hover(|style| style.opacity(0.9))
                                .on_click(cx.listener(|_, _, _, _cx| {
                                    _cx.emit(PdfEvent::OpenTranslateSettings)
                                }))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(8.5))
                                        .text_color(rgb(theme::colors().accent))
                                        .child(tr!("打开翻译设置", "Open translation settings")),
                                ),
                        ),
                    )
                })
                .into_any_element(),
        });
        let ready = matches!(translation.status, TranslationStatus::Ready(_));
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(theme::ui_text(8.))
                        .text_color(rgb(theme::colors().faint))
                        .child(target),
                )
                .child(div().flex_1())
                .when(ready, |style| {
                    style.child(
                        div()
                            .id("pdf-translation-copy")
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_translation(cx)))
                            .child(ui::icon("copy", 9., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("复制", "Copy")),
                            ),
                    )
                })
                .child(
                    div()
                        .id("pdf-translation-retry")
                        .h(px(22.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| this.translate_selection(cx)))
                        .child(ui::icon("refresh", 9., theme::colors().muted))
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("重试", "Retry")),
                        ),
                ),
        );
        panel.into_any_element()
    }

    fn annotation_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self.selected_annotation else {
            return div().into_any_element();
        };
        let Some((kind, color, text, page)) = self
            .annotations
            .iter()
            .find(|annotation| annotation.id == id)
            .map(|annotation| {
                (
                    annotation.kind,
                    annotation.color,
                    annotation.text.clone(),
                    annotation.page,
                )
            })
        else {
            return div().into_any_element();
        };
        let mut colors = div().flex().items_center().gap_1();
        for (index, palette_color) in ANNOTATION_COLORS.iter().enumerate() {
            let palette_color = *palette_color;
            let selected = color == palette_color;
            colors = colors.child(
                div()
                    .id(("pdf-annotation-color", index))
                    .size(px(16.))
                    .rounded_full()
                    .bg(rgb(palette_color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(rgb(if selected {
                        theme::colors().text_strong
                    } else {
                        theme::colors().panel
                    }))
                    .hover(|style| style.border_color(rgb(theme::colors().muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_annotation_color(id, palette_color, cx);
                    })),
            );
        }
        let mut type_row = div().flex().items_center().gap_1();
        if kind != AnnotationKind::Note {
            for (button_id, label, annotation_kind) in [
                ("pdf-annotation-highlight", "▮", AnnotationKind::Highlight),
                ("pdf-annotation-underline", "U", AnnotationKind::Underline),
                ("pdf-annotation-wavy", "≈", AnnotationKind::Wavy),
            ] {
                let selected = kind == annotation_kind;
                type_row = type_row.child(
                    div()
                        .id(button_id)
                        .h(px(24.))
                        .min_w(px(28.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(selected, |button| {
                            button
                                .bg(rgba((theme::colors().accent << 8) | 0x22))
                                .border_1()
                                .border_color(rgb(theme::colors().accent))
                                .hover(|style| style.bg(rgba((theme::colors().accent << 8) | 0x33)))
                        })
                        .when(!selected, |button| {
                            button.hover(|style| style.bg(rgb(theme::colors().hover)))
                        })
                        .tooltip(ui::tooltip(Self::annotation_kind_label(annotation_kind)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_annotation_kind(id, annotation_kind, cx);
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(11.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(if selected {
                                    theme::colors().accent
                                } else {
                                    theme::colors().text
                                }))
                                .child(label),
                        ),
                );
            }
        }
        let comment_label = if kind == AnnotationKind::Note {
            tr!("便签内容", "Note")
        } else {
            tr!("备注", "Comment")
        };
        let mut popup = div()
            .w(px(340.))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|_, _: &MouseUpEvent, _, cx| cx.stop_propagation()),
            )
            .p(px(9.))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(color))
                            .child(Self::annotation_kind_glyph(kind)),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(format!(
                                "{} · {} {}",
                                Self::annotation_kind_label(kind),
                                tr!("第", "Page"),
                                page + 1
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-annotation-close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.deselect_annotation(cx);
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .child(colors);
        if kind != AnnotationKind::Note {
            popup = popup.child(type_row);
        }
        if !text.trim().is_empty() {
            popup = popup.child(
                div()
                    .max_h(px(56.))
                    .overflow_hidden()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().panel))
                    .px(px(6.))
                    .py(px(4.))
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().text))
                    .child(annotation_preview(&text, 240)),
            );
        }
        popup = popup
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(comment_label),
            )
            .child(
                div()
                    .h(px(74.))
                    .w_full()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .overflow_hidden()
                    .child(
                        Textarea::new(&self.comment_editor)
                            .appearance(false)
                            .bordered(false)
                            .h_full()
                            .w_full()
                            .p(px(5.))
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(15.)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(!text.trim().is_empty(), |row| {
                        row.child(
                            div()
                                .id("pdf-annotation-copy")
                                .h(px(22.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(annotation) =
                                        this.annotations.iter().find(|item| item.id == id)
                                    {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            annotation.text.clone(),
                                        ));
                                        this.notice = Some(
                                            tr!("已复制标注文字", "Copied annotation text")
                                                .to_string(),
                                        );
                                        cx.notify();
                                    }
                                }))
                                .child(ui::icon("copy", 10., theme::colors().muted))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.))
                                        .text_color(rgb(theme::colors().text))
                                        .child(tr!("复制文字", "Copy")),
                                ),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-annotation-delete")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_annotation(id, cx);
                            }))
                            .child(ui::icon("trash", 10., theme::colors().red))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().red))
                                    .child(tr!("删除", "Delete")),
                            ),
                    ),
            );
        popup.into_any_element()
    }

    fn annotation_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut visible = self
            .annotations
            .iter()
            .filter(|annotation| {
                self.annotation_color_filter
                    .is_none_or(|color| annotation.color == color)
            })
            .collect::<Vec<_>>();
        visible.sort_by(|a, b| {
            a.page
                .cmp(&b.page)
                .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        let visible_count = visible.len();
        let mut filters = div().flex().items_center().gap_1().child(
            div()
                .id("pdf-annotation-filter-all")
                .h(px(20.))
                .px(px(5.))
                .flex()
                .items_center()
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(rgb(if self.annotation_color_filter.is_none() {
                    theme::colors().accent
                } else {
                    theme::colors().border
                }))
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.annotation_color_filter = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("全部", "All")),
                ),
        );
        for (index, color) in ANNOTATION_COLORS.iter().enumerate() {
            let color = *color;
            let selected = self.annotation_color_filter == Some(color);
            filters = filters.child(
                div()
                    .id(("pdf-annotation-filter", index))
                    .size(px(15.))
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(rgb(if selected {
                        theme::colors().text_strong
                    } else {
                        theme::colors().panel
                    }))
                    .hover(|style| style.border_color(rgb(theme::colors().muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.annotation_color_filter =
                            if this.annotation_color_filter == Some(color) {
                                None
                            } else {
                                Some(color)
                            };
                        cx.notify();
                    })),
            );
        }
        let mut list = div()
            .id("pdf-annotation-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap_2();
        if visible.is_empty() {
            list = list.child(
                div()
                    .py(px(28.))
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("暂无注释", "No annotations yet")),
            );
        } else {
            for annotation in visible {
                list = list.child(self.annotation_card(annotation, cx));
            }
        }
        div()
            .w(px(268.))
            .h_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .h(px(38.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("注释", "Annotations")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("{}", visible_count)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-annotations-close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.annotations_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(filters),
            )
            .child(list)
            .into_any_element()
    }

    fn annotation_card(&self, annotation: &Annotation, cx: &mut Context<Self>) -> AnyElement {
        let id = annotation.id;
        let selected = self.selected_annotation == Some(id);
        let kind = annotation.kind;
        let color = annotation.color;
        let page = annotation.page + 1;
        let text = annotation.text.clone();
        let comment = annotation.comment.clone();
        let preview = if kind == AnnotationKind::Note {
            if comment.trim().is_empty() {
                tr!("空便签", "Empty note").to_string()
            } else {
                annotation_preview(&comment, 120)
            }
        } else {
            annotation_preview(&text, 120)
        };
        let comment_preview = if kind != AnnotationKind::Note && !comment.trim().is_empty() {
            Some(annotation_preview(&comment, 90))
        } else {
            None
        };
        div()
            .id(("pdf-annotation-card", id))
            .p(px(7.))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(6.))
            .cursor_pointer()
            .bg(rgb(if selected {
                theme::colors().active
            } else {
                theme::colors().panel_alt
            }))
            .border_1()
            .border_color(rgb(if selected {
                theme::colors().accent
            } else {
                theme::colors().border_soft
            }))
            .hover(|style| style.border_color(rgb(theme::colors().border)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.goto_annotation(id, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(color))
                            .child(Self::annotation_kind_glyph(kind)),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("{} {}", tr!("第", "P"), page)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(("pdf-annotation-card-delete", id))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_annotation(id, cx);
                            }))
                            .child(ui::icon("trash", 9., theme::colors().faint)),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().text))
                    .child(preview),
            )
            .when_some(comment_preview, |card, comment| {
                card.child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .line_height(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().muted))
                        .child(comment),
                )
            })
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
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(notice.clone()),
            )
            .into_any_element()
    }
}

impl Render for PdfWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.viewport_height = f32::from(window.viewport_size().height);
        let mut content = div()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .w_full()
            .flex()
            .child(self.body(cx));
        if self.annotations_open {
            content = content.child(self.annotation_sidebar(cx));
        }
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
            .child(content)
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

fn annotation_preview(text: &str, max: usize) -> String {
    let preview = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if preview.chars().count() > max {
        format!("{}…", preview.chars().take(max).collect::<String>())
    } else {
        preview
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
