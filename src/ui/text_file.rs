//! A file opened as text, the way an editor does it.
//!
//! The specialised viewers claim PDFs, images, notes and office documents; every
//! other file the user opens — `.bib`, `.cls`, `.toml`, a plain `.txt` — lands
//! here with a code editor instead of being handed to the OS.

use std::{fs, path::PathBuf, time::Duration};

use gpui::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px, rgb,
};
use gpui_component::input::{Editor, EditorState, InputEvent};

use crate::{i18n::tr, theme};

pub struct TextFileView {
    path: PathBuf,
    name: String,
    editor: Entity<EditorState>,
    /// What the file holds on disk; a difference means unsaved edits.
    saved: String,
    status: Option<String>,
    save_generation: u64,
    /// Kept alive so the editor keeps reporting changes.
    _editor_events: Subscription,
}

impl TextFileView {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = fs::read_to_string(&path).unwrap_or_default();
        let language = language_for(&path);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .default_value(source.clone())
        });
        // Autosave: the tab is a file, so there is no separate save step unless
        // the user asks for one.
        // Ready to type the moment the tab opens, like an editor.
        let focus = editor.read(cx).focus_handle(cx).clone();
        window.focus(&focus, cx);
        let _editor_events = cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_autosave(cx);
                cx.notify();
            }
        });
        Self {
            path,
            name,
            editor,
            saved: source,
            status: None,
            save_generation: 0,
            _editor_events,
        }
    }

    pub fn dirty(&self, cx: &Context<Self>) -> bool {
        self.editor.read(cx).value() != self.saved.as_str()
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.save_generation == generation && this.dirty(cx) {
                    this.save(cx);
                }
            });
        })
        .detach();
    }

    /// Follow a move on disk, so later saves land in the new home.
    pub fn move_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        self.path = path;
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let content = self.editor.read(cx).value().to_string();
        match fs::write(&self.path, &content) {
            Ok(()) => {
                self.saved = content;
                self.status = None;
            }
            Err(error) => {
                self.status = Some(format!("{}: {error}", tr!("保存失败", "Save failed")));
            }
        }
        cx.notify();
    }
}

impl Render for TextFileView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors();
        let dirty = self.dirty(cx);
        let trail = match (&self.status, dirty) {
            (Some(status), _) => status.clone(),
            (None, true) => tr!("未保存", "Unsaved").to_string(),
            (None, false) => self.path.display().to_string(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors.bg))
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .border_b_1()
                    .border_color(rgb(colors.border))
                    .child(crate::ui::icon("file-text", 12., colors.accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(colors.text_strong))
                            .child(self.name.clone()),
                    )
                    .child(div().flex_1().min_w(px(0.)))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(if dirty { colors.accent } else { colors.faint }))
                            .child(trail),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .child(Editor::new(&self.editor).appearance(false).bordered(false)),
            )
    }
}

/// Syntax hint for the editor. Unknown extensions stay plain text, which is
/// what an editor shows before it learns the language.
fn language_for(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "tex" | "sty" | "cls" => "tex",
        "bib" => "bibtex",
        "md" | "markdown" => "markdown",
        "json" => "json",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "py" => "python",
        "html" | "htm" => "html",
        "css" => "css",
        "sh" | "bash" => "shell",
        _ => "text",
    }
}
