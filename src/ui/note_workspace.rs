//! Obsidian-style Markdown workspace with a live PDF page preview.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    Context, Entity, EventEmitter, Focusable, ImageSource, IntoElement, Render, SharedString,
    Subscription, Window, div, img, prelude::*, px, rems, rgb,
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
    Split,
    Read,
}

impl NoteMode {
    fn label(self) -> &'static str {
        match self {
            NoteMode::Edit => tr!("编辑", "Edit"),
            NoteMode::Split => tr!("分栏", "Split"),
            NoteMode::Read => tr!("阅读", "Read"),
        }
    }
}

pub struct NoteWorkspace {
    item_id: i64,
    item_title: String,
    folder: PathBuf,
    note_path: PathBuf,
    editor: Entity<TextareaState>,
    mode: NoteMode,
    show_pdf: bool,
    pdf_path: Option<PathBuf>,
    pdf_page: usize,
    pdf_page_count: usize,
    pdf_image: Option<PathBuf>,
    pdf_aspect: f32,
    pdf_loading: bool,
    pdf_error: Option<String>,
    dirty: bool,
    save_error: Option<String>,
    save_generation: u64,
    _editor_subscription: Subscription,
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
        let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(markdown));
        let pdf_path = item
            .attachments
            .iter()
            .find(|attachment| attachment.content_type.contains("pdf"))
            .and_then(|attachment| attachment.path.clone());
        let editor_subscription = cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.dirty = true;
                this.save_error = None;
                this.schedule_autosave(cx);
                cx.notify();
            }
        });
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let title = match note_path.file_name().and_then(|name| name.to_str()) {
            Some("notes.md") | None => item.title.clone(),
            Some(name) => name.to_string(),
        };

        Self {
            item_id: item.id,
            item_title: title,
            folder: item.folder.clone(),
            note_path,
            editor,
            mode: NoteMode::Split,
            show_pdf: pdf_path.is_some(),
            pdf_path,
            pdf_page: 0,
            pdf_page_count: 0,
            pdf_image: None,
            pdf_aspect: 0.773,
            pdf_loading: false,
            pdf_error: None,
            dirty: false,
            save_error: None,
            save_generation: 0,
            _editor_subscription: editor_subscription,
        }
    }

    pub fn ensure_pdf(&mut self, cx: &mut Context<Self>) {
        if self.pdf_path.is_some() && self.pdf_image.is_none() && !self.pdf_loading {
            self.load_pdf_page(0, cx);
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let markdown = self.editor.read(cx).value().to_string();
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

    fn load_pdf_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        let output = self.folder.join(".preview");
        self.pdf_loading = true;
        self.pdf_error = None;
        self.pdf_page = page;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::pdf::render_page(&pdf, page, &output) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pdf_loading = false;
                match result {
                    Ok(rendered) => {
                        this.pdf_page = rendered.page_index;
                        this.pdf_page_count = rendered.page_count;
                        this.pdf_aspect = rendered.width as f32 / rendered.height.max(1) as f32;
                        this.pdf_image = Some(rendered.png_path);
                    }
                    Err(error) => {
                        this.pdf_error = Some(format!("#{error}"));
                        this.pdf_page_count = 0;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_mode(&mut self, mode: NoteMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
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
                            .text_size(px(10.5))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p(px(2.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .children(
                        [NoteMode::Edit, NoteMode::Split, NoteMode::Read]
                            .into_iter()
                            .map(|mode| {
                                let active = self.mode == mode;
                                div()
                                    .id(gpui::ElementId::named_usize("note-mode", mode as usize))
                                    .h(px(22.))
                                    .px(px(9.))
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
                                    .text_size(px(10.))
                                    .text_color(rgb(if active {
                                        theme::colors().text_strong
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_mode(mode, cx);
                                    }))
                                    .child(mode.label())
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(px(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(saved_color))
                    .child(saved_label),
            )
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
                            .text_size(px(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("保存", "Save")),
                    ),
            )
            .child(
                div()
                    .id("note-toggle-pdf")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(if self.show_pdf {
                        rgb(theme::colors().active)
                    } else {
                        rgb(theme::colors().panel_alt)
                    })
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_pdf = !this.show_pdf;
                        cx.notify();
                    }))
                    .child(ui::icon("panel-right", 13., theme::colors().muted)),
            )
    }

    fn editor_pane(&self) -> impl IntoElement {
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::colors().bg))
            .child(
                Textarea::new(&self.editor)
                    .appearance(false)
                    .bordered(false)
                    .h_full()
                    .w_full()
                    .p(px(18.))
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .line_height(px(21.)),
            )
    }

    fn preview_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let markdown = preprocess_obsidian(&self.editor.read(cx).value());
        let folder = self.folder.clone();
        let dark = !theme::is_light_mode();
        let style = TextViewStyle {
            paragraph_gap: rems(0.65),
            heading_base_font_size: px(15.),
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
        })
        .p(px(22.));

        div()
            .id("note-preview-scroll")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().panel))
            .child(view)
    }

    fn pdf_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.pdf_page_count.max(1);
        let page_label = format!("{} / {}", self.pdf_page + 1, total);
        let mut body = div()
            .id("pdf-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(12.));
        if self.pdf_loading {
            body = body.child(
                div()
                    .py(px(24.))
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("正在渲染 PDF 页面…", "Rendering PDF page…")),
            );
        } else if let Some(error) = &self.pdf_error {
            body = body.child(
                div()
                    .py(px(24.))
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        } else if let Some(image) = &self.pdf_image {
            body = body.child(
                div()
                    .w_full()
                    .aspect_ratio(self.pdf_aspect)
                    .rounded_sm()
                    .overflow_hidden()
                    .bg(rgb(theme::colors().elevated))
                    .child(img(image.clone()).size_full()),
            );
        } else {
            body = body.child(
                div()
                    .py(px(24.))
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("没有 PDF 附件。", "No PDF attachment.")),
            );
        }

        div()
            .w(px(380.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_l_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon("file-text", 13., theme::colors().red))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text))
                            .child("PDF"),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("pdf-prev")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.pdf_page > 0 {
                                    let page = this.pdf_page - 1;
                                    this.load_pdf_page(page, cx);
                                }
                            }))
                            .child(ui::icon("chevron-left", 12., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(page_label),
                    )
                    .child(
                        div()
                            .id("pdf-next")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.pdf_page + 1 < this.pdf_page_count {
                                    let page = this.pdf_page + 1;
                                    this.load_pdf_page(page, cx);
                                }
                            }))
                            .child(ui::icon("chevron-right", 12., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .id("pdf-external")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(path) = &this.pdf_path {
                                    cx.open_with_system(path);
                                }
                            }))
                            .child(ui::icon("external-link", 12., theme::colors().faint)),
                    ),
            )
            .child(body)
    }
}

impl Render for NoteWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut content = div()
            .flex()
            .flex_1()
            .min_h(px(0.))
            .flex_row()
            .overflow_hidden();
        match self.mode {
            NoteMode::Edit => {
                content = content.child(self.editor_pane());
            }
            NoteMode::Read => {
                content = content.child(self.preview_pane(cx));
            }
            NoteMode::Split => {
                // The PDF panel already occupies a fixed slice. Three panes in
                // a tab that also has the library sidebar and AI panel open
                // would make every column too narrow, so in split mode the PDF
                // pairs with the editor instead of the rendered preview.
                content = content.child(self.editor_pane());
                if !(self.show_pdf && self.pdf_path.is_some()) {
                    content = content
                        .child(div().w(px(1.)).h_full().bg(rgb(theme::colors().border)))
                        .child(self.preview_pane(cx));
                }
            }
        }
        if self.show_pdf && self.pdf_path.is_some() {
            content = content
                .child(div().w(px(1.)).h_full().bg(rgb(theme::colors().border)))
                .child(self.pdf_pane(cx));
        }

        let mut layout = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .child(self.toolbar(cx))
            .child(content);
        if let Some(error) = &self.save_error {
            layout = layout.child(
                div()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .px(px(12.))
                    .bg(rgb(theme::colors().warning_bg))
                    .text_size(px(10.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        layout
    }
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
