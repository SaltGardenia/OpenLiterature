//! Obsidian-style Markdown tab with separate editing and reading views.

use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    AnyElement, ClickEvent, Context, CursorStyle, Entity, EventEmitter, Font, ImageSource,
    IntoElement, MouseButton, MouseDownEvent, Render, SharedString, Subscription, Window, div,
    prelude::*, px, rems, rgb, rgba,
};
use gpui_component::{
    highlighter::HighlightTheme,
    input::{InputEvent, Textarea, TextareaState},
    text::{TextView, TextViewStyle},
};

use crate::{data::model::Item, i18n::tr, theme, ui};

#[derive(Clone, Debug)]
pub enum NoteEvent {
    Closed,
    /// Open the split reading page for the note's library item.
    OpenReadingMode,
    Saved {
        item_id: i64,
        note_path: PathBuf,
        markdown: String,
    },
    Error(String),
}

impl EventEmitter<NoteEvent> for NoteWorkspace {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteMode {
    Edit,
    Read,
}

impl NoteMode {
    fn label(self) -> &'static str {
        match self {
            NoteMode::Edit => tr!("编辑", "Edit"),
            NoteMode::Read => tr!("阅读", "Read"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockKind {
    Paragraph,
    Heading(u8),
    ListItem,
    TaskItem,
    Quote,
    Code,
    Table,
    Rule,
}

#[derive(Clone, Debug)]
struct MarkdownBlock {
    kind: BlockKind,
    range: Range<usize>,
    source: String,
}

pub struct NoteWorkspace {
    item_id: i64,
    item_title: String,
    folder: PathBuf,
    note_path: PathBuf,
    markdown: String,
    blocks: Vec<MarkdownBlock>,
    active_editor: Entity<TextareaState>,
    active_block: Option<usize>,
    /// Document offset of the block being edited, kept while the reading view
    /// is open so toggling back resumes at the same place.
    last_active_offset: usize,
    mode: NoteMode,
    /// The right pane of the split reading page: a slim header instead of the
    /// full note toolbar, so the pane stays tied to the PDF. The header keeps a
    /// compact read/edit switch and autosave status.
    reading_only: bool,
    dirty: bool,
    save_error: Option<String>,
    save_generation: u64,
    _active_editor_subscription: Subscription,
}

impl NoteWorkspace {
    pub fn new(item: &Item, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let note_path = item
            .note_path
            .clone()
            .or_else(|| item.notes.iter().find_map(|note| note.path.clone()))
            .unwrap_or_else(|| item.folder.join("notes.md"));
        Self::new_at_path(item, note_path, window, cx)
    }

    /// Open a standalone Markdown file, used by templates. There is no library
    /// item behind it, so autosave writes straight back to the same path.
    pub fn new_file(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let markdown = fs::read_to_string(&path).unwrap_or_default();
        if !path.exists() {
            let _ = fs::write(&path, &markdown);
        }
        let blocks = parse_blocks(&markdown);
        let active_editor = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 24));
        let active_editor_subscription = Self::subscribe_active_editor(&active_editor, cx);
        let title = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("template")
            .to_string();
        Self {
            item_id: -1,
            item_title: title,
            folder: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            note_path: path,
            markdown,
            blocks,
            active_editor,
            active_block: None,
            last_active_offset: 0,
            mode: NoteMode::Read,
            reading_only: false,
            dirty: false,
            save_error: None,
            save_generation: 0,
            _active_editor_subscription: active_editor_subscription,
        }
    }

    pub fn new_at_path(
        item: &Item,
        note_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(parent) = note_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let markdown = fs::read_to_string(&note_path).unwrap_or_else(|_| default_note(item));
        let _ = fs::write(&note_path, &markdown);
        let blocks = parse_blocks(&markdown);
        let active_editor = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 24));
        let active_editor_subscription = Self::subscribe_active_editor(&active_editor, cx);
        let title = match note_path.file_name().and_then(|name| name.to_str()) {
            Some("notes.md") | None => item.title.clone(),
            Some(name) => name.to_string(),
        };

        Self {
            item_id: item.id,
            item_title: title,
            folder: item.folder.clone(),
            note_path,
            markdown,
            blocks,
            active_editor,
            active_block: None,
            last_active_offset: 0,
            mode: NoteMode::Read,
            reading_only: false,
            dirty: false,
            save_error: None,
            save_generation: 0,
            _active_editor_subscription: active_editor_subscription,
        }
    }

    /// Markdown pane of the split reading page. It starts in the rendered view
    /// with a slim header that can switch to editing in place.
    pub fn new_reading(
        item: &Item,
        note_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::new_at_path(item, note_path, window, cx);
        workspace.reading_only = true;
        workspace.mode = NoteMode::Read;
        workspace
    }

    fn subscribe_active_editor(
        editor: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(editor, |this, _, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let markdown = this.active_editor.read(cx).value().to_string();
            if this.update_active_block(markdown) {
                this.dirty = true;
                this.save_error = None;
                this.schedule_autosave(cx);
                cx.notify();
            }
        })
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.sync_active_block(cx);
        let markdown = self.markdown.clone();
        match fs::write(&self.note_path, &markdown) {
            Ok(()) => {
                self.dirty = false;
                self.save_error = None;
                cx.emit(NoteEvent::Saved {
                    item_id: self.item_id,
                    note_path: self.note_path.clone(),
                    markdown,
                });
            }
            Err(error) => {
                self.save_error = Some(format!("{}: {error}", tr!("保存失败", "Save failed")));
                cx.emit(NoteEvent::Error(
                    self.save_error.clone().unwrap_or_default(),
                ));
            }
        }
        cx.notify();
    }

    /// Toggle between Obsidian's live-preview editing mode and reading view.
    pub fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = match self.mode {
            NoteMode::Edit => NoteMode::Read,
            NoteMode::Read => NoteMode::Edit,
        };
        self.set_mode(mode, window, cx);
    }

    fn sync_active_block(&mut self, cx: &mut Context<Self>) {
        let markdown = self.active_editor.read(cx).value().to_string();
        self.update_active_block(markdown);
    }

    /// Replace the active block's source and keep every later block range in
    /// sync while the user types. Block boundaries are reparsed when focus
    /// moves, so new blank lines are only split into new blocks after the
    /// active block is committed.
    fn update_active_block(&mut self, source: String) -> bool {
        let Some(index) = self.active_block else {
            return false;
        };
        let Some(block) = self.blocks.get_mut(index) else {
            return false;
        };
        if block.source == source {
            return false;
        }
        let start = block.range.start;
        let old_len = block.range.len();
        self.markdown
            .replace_range(block.range.clone(), source.as_str());
        block.source = source.clone();
        block.range = start..start + source.len();
        block.kind = block_kind(&source);
        let delta = source.len() as isize - old_len as isize;
        for block in self.blocks.iter_mut().skip(index + 1) {
            block.range.start = shift_offset(block.range.start, delta);
            block.range.end = shift_offset(block.range.end, delta);
        }
        true
    }

    fn reparse_blocks(&mut self) {
        self.blocks = parse_blocks(&self.markdown);
    }

    /// Re-read the note when the reading page becomes active again so edits
    /// made in a separate note tab are reflected in the right pane.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.dirty {
            return;
        }
        let Ok(markdown) = fs::read_to_string(&self.note_path) else {
            return;
        };
        if markdown == self.markdown {
            return;
        }
        self.markdown = markdown;
        self.reparse_blocks();
        // An active editor holds the old block source; drop it when the file
        // changed underneath the reading pane so the next click reloads the
        // block from the new document instead of editing stale text.
        if self.mode == NoteMode::Edit {
            self.active_block = None;
        }
        cx.notify();
    }

    fn activate_block(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocks.is_empty() {
            self.blocks = parse_blocks(&self.markdown);
        }
        let index = index.min(self.blocks.len().saturating_sub(1));
        let Some(block) = self.blocks.get(index) else {
            return;
        };
        let source = block.source.clone();
        let start = block.range.start;
        self.active_block = Some(index);
        self.last_active_offset = start;
        self.active_editor.update(cx, |editor, cx| {
            editor.set_value(source, window, cx);
            editor.focus(window, cx);
        });
        cx.notify();
    }

    /// Commit the current block, reparse, then activate the block at the same
    /// document offset. This keeps clicks on rendered blocks stable even after
    /// the previous block changed size.
    fn switch_block(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_block == Some(index) {
            return;
        }
        let Some(target) = self.blocks.get(index) else {
            return;
        };
        let target_offset = target.range.start;
        self.sync_active_block(cx);
        self.reparse_blocks();
        let next = self.block_index_at(target_offset);
        self.activate_block(next, window, cx);
    }

    fn block_index_at(&self, offset: usize) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        self.blocks
            .iter()
            .position(|block| offset >= block.range.start && offset <= block.range.end)
            .or_else(|| {
                self.blocks
                    .iter()
                    .position(|block| block.range.start >= offset)
            })
            .unwrap_or(self.blocks.len() - 1)
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.dirty && this.save_generation == generation {
                    this.save(cx);
                }
            });
        })
        .detach();
    }

    fn set_mode(&mut self, mode: NoteMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        match mode {
            NoteMode::Read => {
                self.sync_active_block(cx);
                self.active_block = None;
                self.reparse_blocks();
                self.mode = NoteMode::Read;
                self.save(cx);
            }
            NoteMode::Edit => {
                self.reparse_blocks();
                self.active_block = None;
                self.mode = NoteMode::Edit;
                let index = self.block_index_at(self.last_active_offset);
                self.activate_block(index, window, cx);
            }
        }
        cx.notify();
    }

    /// Slim header for the Markdown pane of the split reading page. It matches
    /// the PDF toolbar height so both panes start content on the same line, and
    /// keeps a compact read/edit switch while the PDF stays visible.
    fn reading_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let file_name = self
            .note_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("notes.md")
            .to_string();
        let saved_label = if self.dirty {
            tr!("未保存", "Unsaved")
        } else {
            tr!("已保存", "Saved")
        };
        let saved_color = if self.dirty {
            theme::colors().yellow
        } else {
            theme::colors().faint
        };
        div()
            .h(px(42.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(ui::icon("file-text", 13., theme::colors().green))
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
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(saved_color))
                    .child(saved_label),
            )
            .child(self.mode_switch(cx))
    }

    /// Compact two-state switch shared by the normal note toolbar and the slim
    /// reading-page header.
    fn mode_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .p(px(2.))
            .rounded(px(5.))
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .children([NoteMode::Edit, NoteMode::Read].into_iter().map(|mode| {
                let active = self.mode == mode;
                div()
                    .id(gpui::ElementId::named_usize("note-mode", mode as usize))
                    .h(px(22.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(if active {
                        rgb(theme::colors().elevated)
                    } else {
                        rgb(theme::colors().panel_alt)
                    })
                    .border_1()
                    .border_color(if active {
                        rgb(theme::colors().border)
                    } else {
                        rgb(theme::colors().panel_alt)
                    })
                    .cursor_pointer()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(if active {
                        theme::colors().text_strong
                    } else {
                        theme::colors().muted
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_mode(mode, window, cx);
                    }))
                    .child(mode.label())
            }))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let saved_label = if self.dirty {
            tr!("未保存", "Unsaved")
        } else {
            tr!("已保存", "Saved")
        };
        let saved_color = if self.dirty {
            theme::colors().yellow
        } else {
            theme::colors().faint
        };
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
                    .id("note-back")
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save(cx);
                        cx.emit(NoteEvent::Closed);
                    }))
                    .child(ui::icon("arrow-left", 14., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("返回", "Back")),
                    ),
            )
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
                            .child(format!(
                                "{} · {}",
                                self.note_path
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("notes.md"),
                                self.folder
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("item")
                            )),
                    ),
            )
            .child(self.mode_switch(cx))
            .child(
                div()
                    .text_size(theme::ui_text(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(saved_color))
                    .child(saved_label),
            )
            .when(self.item_id > 0, |toolbar| {
                toolbar.child(
                    div()
                        .id("note-reading-mode")
                        .h(px(26.))
                        .px(px(8.))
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
                            cx.emit(NoteEvent::OpenReadingMode);
                        }))
                        .child(ui::icon("columns", 12., theme::colors().accent))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .text_color(rgb(theme::colors().accent))
                                .child(tr!("阅读模式", "Reading")),
                        ),
                )
            })
            .child(
                div()
                    .id("note-save")
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                    .child(ui::icon("save", 13., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("保存", "Save")),
                    ),
            )
    }

    fn editor_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().w_full().max_w(px(720.)).flex().flex_col();
        for (index, block) in self.blocks.iter().enumerate() {
            list = list.child(self.live_block(index, block, cx));
        }
        div()
            .id("note-live-preview")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(26.))
                    .py(px(24.))
                    .child(list),
            )
            .into_any_element()
    }

    fn live_block(
        &self,
        index: usize,
        block: &MarkdownBlock,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.active_block == Some(index);
        let (pt, pb) = block_padding(block.kind);
        let mut wrapper = div()
            .id(("note-live-block", index))
            .w_full()
            .flex()
            .flex_col()
            .pt(px(pt))
            .pb(px(pb))
            .cursor(CursorStyle::IBeam);
        if active {
            wrapper = wrapper
                .rounded(px(4.))
                .bg(rgba((theme::colors().accent << 8) | 0x0d));
            let (font, font_size) = active_block_font(block.kind);
            let editor = Textarea::new(&self.active_editor)
                .appearance(false)
                .bordered(false)
                .w_full()
                .p(px(2.))
                .font(font)
                .text_size(font_size)
                .line_height(theme::reading_line_height());
            return wrapper.child(editor).into_any_element();
        }

        let folder = self.folder.clone();
        let dark = !theme::is_light_mode();
        let style = TextViewStyle {
            paragraph_gap: rems(0.8),
            heading_base_font_size: theme::reading_font_size() + px(3.),
            highlight_theme: if dark {
                HighlightTheme::default_dark()
            } else {
                HighlightTheme::default_light()
            },
            is_dark: dark,
            ..Default::default()
        };
        let view = TextView::markdown(
            gpui::ElementId::Name(format!("note-live-{}-{index}", self.item_id).into()),
            SharedString::from(preprocess_obsidian(&block.source)),
        )
        .selectable(false)
        .text_size(theme::reading_font_size())
        .line_height(theme::reading_line_height())
        .style(style)
        .image_source(move |uri| relative_image_source(&folder, uri))
        // In reading view a click follows a link. While editing, a plain click
        // should only move the caret into the block, matching Obsidian's live
        // preview; the secondary modifier opens the link explicitly.
        .on_link_click(|url, event, _, cx| {
            let opens_link = match event {
                ClickEvent::Mouse(click) => click.down.modifiers.secondary(cx),
                ClickEvent::Keyboard(_) => true,
                ClickEvent::Touch(_) => false,
            };
            if opens_link {
                cx.open_url(url);
            }
        });
        wrapper
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.switch_block(index, window, cx);
                }),
            )
            .child(view)
            .into_any_element()
    }

    fn preview_pane(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let markdown = preprocess_obsidian(&self.markdown);
        let folder = self.folder.clone();
        let dark = !theme::is_light_mode();
        let style = TextViewStyle {
            paragraph_gap: rems(0.8),
            heading_base_font_size: theme::reading_font_size() + px(3.),
            highlight_theme: if dark {
                HighlightTheme::default_dark()
            } else {
                HighlightTheme::default_light()
            },
            is_dark: dark,
            ..Default::default()
        };
        let view = TextView::markdown(
            gpui::ElementId::named_usize("note-preview", self.item_id as usize),
            SharedString::from(markdown),
        )
        .selectable(true)
        .text_size(theme::reading_font_size())
        .line_height(theme::reading_line_height())
        .style(style)
        .image_source(move |uri| {
            let raw = uri.to_string();
            let path = PathBuf::from(&raw);
            let candidate = if path.is_absolute() {
                path
            } else {
                let direct = folder.join(&raw);
                if direct.exists() {
                    direct
                } else {
                    folder.join("images").join(&raw)
                }
            };
            ImageSource::from(candidate)
        });

        div()
            .id("note-preview-scroll")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(26.))
                    .py(px(24.))
                    .child(div().w_full().max_w(px(720.)).overflow_hidden().child(view)),
            )
    }
}

impl Render for NoteWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.mode {
            NoteMode::Edit => self.editor_pane(cx),
            NoteMode::Read => self.preview_pane(cx).into_any_element(),
        };

        let mut layout = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font());
        if self.reading_only {
            layout = layout.child(self.reading_header(cx));
        } else {
            layout = layout.child(self.toolbar(cx));
        }
        layout = layout.child(
            div()
                .flex()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .child(content),
        );
        if let Some(error) = &self.save_error {
            layout = layout.child(
                div()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .px(px(12.))
                    .bg(rgb(theme::colors().warning_bg))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        layout
    }
}

fn block_padding(kind: BlockKind) -> (f32, f32) {
    match kind {
        BlockKind::Heading(_) => (10.0, 2.0),
        BlockKind::Quote | BlockKind::Code | BlockKind::Table => (6.0, 6.0),
        BlockKind::Rule => (8.0, 8.0),
        BlockKind::ListItem | BlockKind::TaskItem => (1.0, 1.0),
        BlockKind::Paragraph => (3.0, 3.0),
    }
}

fn active_block_font(kind: BlockKind) -> (Font, gpui::Pixels) {
    let reading = theme::reading_font_size();
    match kind {
        BlockKind::Heading(level) => {
            let size = match level {
                1 => reading + px(12.),
                2 => reading + px(8.),
                3 => reading + px(5.),
                _ => reading + px(3.),
            };
            (theme::sans_font(), size)
        }
        BlockKind::Code => {
            let mut font = theme::sans_font();
            font.family = theme::MONO.into();
            (font, reading)
        }
        _ => (theme::sans_font(), reading),
    }
}

fn relative_image_source(folder: &Path, uri: &gpui::SharedUri) -> ImageSource {
    let raw = uri.to_string();
    let path = PathBuf::from(&raw);
    let candidate = if path.is_absolute() {
        path
    } else {
        let direct = folder.join(&raw);
        if direct.exists() {
            direct
        } else {
            folder.join("images").join(&raw)
        }
    };
    ImageSource::from(candidate)
}

fn shift_offset(value: usize, delta: isize) -> usize {
    if delta >= 0 {
        value.saturating_add(delta as usize)
    } else {
        value.saturating_sub(delta.unsigned_abs())
    }
}

fn block_kind(source: &str) -> BlockKind {
    parse_blocks(source)
        .first()
        .map(|block| block.kind)
        .unwrap_or(BlockKind::Paragraph)
}

fn parse_blocks(markdown: &str) -> Vec<MarkdownBlock> {
    let lines = source_lines(markdown);
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let (start, _, text) = lines[index];
        let trimmed = text.trim_start();
        if trimmed.trim().is_empty() {
            index += 1;
            continue;
        }

        if let Some((fence, fence_len)) = opening_fence(trimmed) {
            let mut end_index = index + 1;
            while end_index < lines.len() {
                if closing_fence(lines[end_index].2.trim_start(), fence, fence_len) {
                    end_index += 1;
                    break;
                }
                end_index += 1;
            }
            let last = (end_index - 1).max(index);
            blocks.push(block_from(markdown, BlockKind::Code, start..lines[last].1));
            index = end_index;
            continue;
        }

        if let Some(level) = heading_level(trimmed) {
            blocks.push(block_from(
                markdown,
                BlockKind::Heading(level),
                start..lines[index].1,
            ));
            index += 1;
            continue;
        }

        if is_rule(trimmed) {
            blocks.push(block_from(markdown, BlockKind::Rule, start..lines[index].1));
            index += 1;
            continue;
        }

        if trimmed.starts_with('|') {
            let mut end_index = index + 1;
            while end_index < lines.len() && lines[end_index].2.trim_start().starts_with('|') {
                end_index += 1;
            }
            blocks.push(block_from(
                markdown,
                BlockKind::Table,
                start..lines[end_index - 1].1,
            ));
            index = end_index;
            continue;
        }

        if trimmed.starts_with('>') {
            let mut end_index = index + 1;
            while end_index < lines.len() && lines[end_index].2.trim_start().starts_with('>') {
                end_index += 1;
            }
            blocks.push(block_from(
                markdown,
                BlockKind::Quote,
                start..lines[end_index - 1].1,
            ));
            index = end_index;
            continue;
        }

        if let Some(content) = list_item_content(trimmed) {
            let kind = if is_task_item(content) {
                BlockKind::TaskItem
            } else {
                BlockKind::ListItem
            };
            let mut end_index = index + 1;
            while end_index < lines.len() {
                let next = lines[end_index].2;
                if next.trim().is_empty()
                    || (list_item_content(next.trim_start()).is_none() && is_special_start(next))
                {
                    break;
                }
                end_index += 1;
            }
            blocks.push(block_from(markdown, kind, start..lines[end_index - 1].1));
            index = end_index;
            continue;
        }

        let mut end_index = index + 1;
        while end_index < lines.len() {
            let next = lines[end_index].2;
            if next.trim().is_empty() || is_special_start(next) {
                break;
            }
            end_index += 1;
        }
        blocks.push(block_from(
            markdown,
            BlockKind::Paragraph,
            start..lines[end_index - 1].1,
        ));
        index = end_index;
    }

    if blocks.is_empty() {
        blocks.push(MarkdownBlock {
            kind: BlockKind::Paragraph,
            range: 0..0,
            source: String::new(),
        });
    }
    blocks
}

fn block_from(markdown: &str, kind: BlockKind, range: Range<usize>) -> MarkdownBlock {
    MarkdownBlock {
        kind,
        source: markdown[range.clone()].to_string(),
        range,
    }
}

fn source_lines(markdown: &str) -> Vec<(usize, usize, &str)> {
    let bytes = markdown.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'\n' {
            continue;
        }
        let mut end = index;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        lines.push((start, end, &markdown[start..end]));
        start = index + 1;
    }
    if start < markdown.len() || markdown.is_empty() {
        lines.push((start, markdown.len(), &markdown[start..]));
    }
    lines
}

fn opening_fence(line: &str) -> Option<(char, usize)> {
    let fence = line.chars().next()?;
    if fence != '`' && fence != '~' {
        return None;
    }
    let len = line.chars().take_while(|ch| *ch == fence).count();
    (len >= 3).then_some((fence, len))
}

fn closing_fence(line: &str, fence: char, len: usize) -> bool {
    let count = line.chars().take_while(|ch| *ch == fence).count();
    count >= len && line[count..].trim().is_empty()
}

fn heading_level(line: &str) -> Option<u8> {
    let count = line.chars().take_while(|ch| *ch == '#').count();
    if (1..=6).contains(&count) && line[count..].starts_with(' ') {
        Some(count as u8)
    } else {
        None
    }
}

fn is_rule(line: &str) -> bool {
    let compact = line
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>();
    let mut chars = compact.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    compact.len() >= 3 && matches!(first, '-' | '*' | '_') && chars.all(|ch| ch == first)
}

fn list_item_content(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some(rest);
        }
    }
    let digits = trimmed.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &trimmed[digits..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

fn is_task_item(content: &str) -> bool {
    let trimmed = content.trim_start();
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0] == b'['
        && matches!(bytes[1], b' ' | b'x' | b'X')
        && bytes[2] == b']'
        && trimmed.get(3..).is_some_and(|rest| rest.starts_with(' '))
}

fn is_special_start(line: &str) -> bool {
    let trimmed = line.trim_start();
    opening_fence(trimmed).is_some()
        || heading_level(trimmed).is_some()
        || is_rule(trimmed)
        || trimmed.starts_with('|')
        || trimmed.starts_with('>')
        || list_item_content(trimmed).is_some()
}

fn default_note(item: &Item) -> String {
    format!(
        "# {}\n\n> [!info] 文献信息\n> **类型**：{}\n> **年份**：{}\n\n## 摘要\n\n{}\n\n## 阅读笔记\n\n- \n\n## 我的思考\n\n- \n\n---\n\n#论文 #待读\n",
        item.title,
        item.type_label(),
        item.year_label(),
        if item.abstract_note.is_empty() {
            "（暂无摘要）"
        } else {
            item.abstract_note.as_str()
        }
    )
}

/// Convert a few Obsidian conveniences into CommonMark that the renderer
/// understands: wiki image embeds and callout headers.
fn preprocess_obsidian(markdown: &str) -> String {
    let mut output = String::with_capacity(markdown.len());
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("> [!") {
            if let Some((_, title)) = rest.split_once(']') {
                output.push_str("> **");
                output.push_str(title.trim());
                output.push_str("**\n");
                continue;
            }
        }
        let mut rest = line;
        while let Some(start) = rest.find("![[") {
            output.push_str(&rest[..start]);
            let after = &rest[start + 3..];
            if let Some(end) = after.find("]]") {
                let target = after[..end].split('|').next().unwrap_or_default();
                let label = Path::new(target)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(target);
                output.push_str(&format!("![{label}]({target})"));
                rest = &after[end + 2..];
            } else {
                output.push_str(&rest[start..]);
                rest = "";
            }
        }
        output.push_str(&link_wiki_notes(rest));
        output.push('\n');
    }
    output
}

fn link_wiki_notes(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("]]") {
            let target = &after[..end];
            let (name, label) = target
                .split_once('|')
                .map(|(name, label)| (name, label))
                .unwrap_or((target, target));
            output.push_str(&format!("[{label}](#{name})"));
            rest = &after[end + 2..];
        } else {
            output.push_str(&rest[start..]);
            rest = "";
        }
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cover_rendered_markdown_structures() {
        let markdown = "# Title\n\nFirst line\ncontinues here.\n\n- [ ] task one\n- [x] task two\n- bullet\n\n```rust\nfn main() {}\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let blocks = parse_blocks(markdown);
        assert_eq!(
            blocks.iter().map(|block| block.kind).collect::<Vec<_>>(),
            vec![
                BlockKind::Heading(1),
                BlockKind::Paragraph,
                BlockKind::TaskItem,
                BlockKind::Code,
                BlockKind::Table,
            ]
        );
        assert_eq!(blocks[0].source, "# Title");
        assert_eq!(blocks[1].source, "First line\ncontinues here.");
        assert_eq!(blocks[2].source, "- [ ] task one\n- [x] task two\n- bullet");
        assert_eq!(blocks[3].source, "```rust\nfn main() {}\n```");
        for block in blocks {
            assert_eq!(&markdown[block.range.clone()], block.source);
        }
    }

    #[test]
    fn empty_documents_still_have_an_editable_block() {
        let blocks = parse_blocks("");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].range, 0..0);
        assert_eq!(blocks[0].kind, BlockKind::Paragraph);
    }

    #[test]
    fn block_offsets_shift_with_edits() {
        assert_eq!(shift_offset(10, 5), 15);
        assert_eq!(shift_offset(10, -5), 5);
        assert_eq!(shift_offset(2, -5), 0);
    }

    #[test]
    fn editing_a_block_changes_the_document_text() {
        let markdown = "# Title\n\nBody";
        let mut blocks = parse_blocks(markdown);
        let first = &mut blocks[0];
        first.source = "# New title".to_string();
        first.range.end = first.range.start + first.source.len();
        let mut document = markdown.to_string();
        document.replace_range(0..7, "# New title");
        assert_eq!(document, "# New title\n\nBody");
        let reparsed = parse_blocks(&document);
        assert_eq!(reparsed[0].source, "# New title");
        assert_eq!(reparsed[1].source, "Body");
    }
}
