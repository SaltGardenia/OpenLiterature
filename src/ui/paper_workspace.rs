//! A paper tab: LaTeX source on the left, the compiled PDF on the right.
//!
//! The page follows the TeXPin workflow: edit the `.tex` file and compile with
//! the local TeX toolchain, double-click the PDF to jump to the matching source
//! line, and jump from the caret back into the PDF. Everything below the UI is
//! handled by `crate::papers`.

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gpui::{
    Bounds, ClipboardItem, Context, Div, Entity, EventEmitter, IntoElement, MouseButton,
    MouseDownEvent, Pixels, Render, Subscription, Task, Window, div, img, prelude::*, px, relative,
    rgb, rgba,
};
use gpui_component::input::{InputEvent, Position, Textarea, TextareaState};

use crate::{
    i18n::tr,
    papers::{self, CompileResult, Engine, SyncPoint, Toolchain},
    pdf, theme, ui,
};

#[derive(Clone, Debug)]
pub enum PaperEvent {
    /// The `\title{…}` of the document, so the tab label follows the source.
    Title(String),
    /// An inverse-search hit in another file of the project; the app opens
    /// that file's paper tab and places the caret on the line.
    OpenSource {
        path: PathBuf,
        line: usize,
    },
    Error(String),
}

impl EventEmitter<PaperEvent> for PaperWorkspace {}

#[derive(Clone, Debug, PartialEq)]
enum CompilePhase {
    Idle,
    Running,
    Ok { ms: u128 },
    Failed,
}

/// One rendered preview page. Sizes are CSS pixels at 100% zoom, i.e. PDF
/// points.
struct PageImage {
    path: PathBuf,
    width: f32,
    height: f32,
}

pub struct PaperWorkspace {
    dir: PathBuf,
    tex_path: PathBuf,
    /// The project's entry file (`main.tex`), which is what we compile even
    /// when the tab edits an included chapter.
    main_tex: PathBuf,
    document_title: String,
    source: String,
    editor: Entity<TextareaState>,
    dirty: bool,
    save_error: Option<String>,
    save_generation: u64,
    toolchain: Toolchain,
    engine: Engine,
    phase: CompilePhase,
    log: String,
    show_log: bool,
    pdf_path: Option<PathBuf>,
    page_count: usize,
    page_index: usize,
    page: Option<PageImage>,
    rendering: bool,
    render_generation: u64,
    zoom: f32,
    /// When set, the preview keeps the page fitted to the pane width instead
    /// of using the manual zoom.
    fit_width: bool,
    /// Measured preview body width, so fit-to-width can track resizes.
    preview_width: Rc<Cell<f32>>,
    /// Window-space rectangle of the rendered page, captured during prepaint
    /// so double-clicks can be turned into page points.
    page_rect: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    /// Highlight drawn after a forward search: the page it belongs to.
    sync_marker: Option<(usize, SyncPoint)>,
    status_note: Option<String>,
    status_generation: u64,
    compile_task: Option<Task<()>>,
    render_task: Option<Task<()>>,
    _editor_subscription: Subscription,
}

impl PaperWorkspace {
    pub fn new(tex_path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = tex_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let source = fs::read_to_string(&tex_path).unwrap_or_default();
        let document_title = papers::document_title(&source)
            .or_else(|| {
                dir.file_name()
                    .map(|name| name.to_string_lossy().to_string())
            })
            .or_else(|| {
                tex_path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "main.tex".to_string());
        let toolchain = Toolchain::detect();
        let mut engine = toolchain.default_engine().unwrap_or(Engine::Latexmk);
        if engine == Engine::Latexmk
            && toolchain.latexmk.is_some()
            && Engine::is_xe_document(&source)
        {
            engine = Engine::LatexmkXe;
        }
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(source.clone())
                .auto_grow(1, 24)
        });
        let editor_subscription = cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let source = this.editor.read(cx).value().to_string();
            if source == this.source {
                return;
            }
            this.source = source;
            this.dirty = true;
            this.save_error = None;
            this.schedule_autosave(cx);
            cx.notify();
        });
        let main_tex = {
            let candidate = dir.join("main.tex");
            if candidate.is_file() {
                candidate
            } else {
                tex_path.clone()
            }
        };
        let pdf_path = main_tex
            .with_extension("pdf")
            .is_file()
            .then(|| main_tex.with_extension("pdf"));
        let mut workspace = Self {
            dir,
            tex_path,
            main_tex,
            document_title,
            source,
            editor,
            dirty: false,
            save_error: None,
            save_generation: 0,
            toolchain,
            engine,
            phase: CompilePhase::Idle,
            log: String::new(),
            show_log: false,
            pdf_path,
            page_count: 0,
            page_index: 0,
            page: None,
            rendering: false,
            render_generation: 0,
            zoom: 1.0,
            fit_width: true,
            preview_width: Rc::new(Cell::new(0.0)),
            page_rect: Rc::new(Cell::new(None)),
            sync_marker: None,
            status_note: None,
            status_generation: 0,
            compile_task: None,
            render_task: None,
            _editor_subscription: editor_subscription,
        };
        workspace.load_pdf(cx);
        workspace
    }

    pub fn title(&self) -> &str {
        &self.document_title
    }

    /// Place the caret on a 1-based source line and focus the editor.
    pub fn jump_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let line = line.saturating_sub(1) as u32;
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line, 0), window, cx);
            editor.focus(window, cx);
        });
        cx.notify();
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.dirty && this.save_generation == generation {
                    this.save(cx);
                }
            });
        })
        .detach();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let source = self.editor.read(cx).value().to_string();
        if source != self.source {
            self.source = source;
        }
        match fs::write(&self.tex_path, &self.source) {
            Ok(()) => {
                self.dirty = false;
                self.save_error = None;
                let title = papers::document_title(&self.source);
                if let Some(title) = title
                    && title != self.document_title
                {
                    self.document_title = title.clone();
                    cx.emit(PaperEvent::Title(title));
                }
            }
            Err(error) => {
                let message = format!("{}: {error}", tr!("保存失败", "Save failed"));
                self.save_error = Some(message.clone());
                cx.emit(PaperEvent::Error(message));
            }
        }
        cx.notify();
    }

    fn load_pdf(&mut self, cx: &mut Context<Self>) {
        let Some(pdf_path) = self.pdf_path.clone() else {
            self.page = None;
            self.page_count = 0;
            return;
        };
        match pdf::page_count(&pdf_path) {
            Ok(count) if count > 0 => {
                self.page_count = count;
                self.page_index = self.page_index.min(count - 1);
                self.render_page(cx);
            }
            _ => {
                self.page = None;
                self.page_count = 0;
            }
        }
    }

    fn render_page(&mut self, cx: &mut Context<Self>) {
        let Some(pdf_path) = self.pdf_path.clone() else {
            return;
        };
        self.render_generation = self.render_generation.wrapping_add(1);
        let generation = self.render_generation;
        let page_index = self.page_index;
        let cache_root = paper_preview_dir(&self.tex_path);
        let version = format!("g{generation}");
        let cache = cache_root.join(&version);
        let prune_root = cache_root.clone();
        let keep = version.clone();
        self.rendering = true;
        self.render_task = Some(cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    pdf::render_page_at(&pdf_path, page_index, &cache, 2.2).map(|rendered| {
                        PageImage {
                            path: rendered.png_path,
                            width: rendered.width as f32 / rendered.scale,
                            height: rendered.height as f32 / rendered.scale,
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.render_generation != generation {
                    return;
                }
                this.rendering = false;
                if let Ok(page) = rendered {
                    this.page = Some(page);
                    // The preview images are versioned so recompiling the same
                    // paper never reuses a cached path; old versions can go.
                    prune_preview_versions(&prune_root, &keep);
                }
                cx.notify();
            });
        }));
    }

    pub fn compile(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, CompilePhase::Running) {
            return;
        }
        if let Some(hint) = self.toolchain.install_hint() {
            self.set_status(hint, cx);
            return;
        }
        self.save(cx);
        if !self.toolchain.supports(self.engine)
            && let Some(engine) = self.toolchain.default_engine()
        {
            self.engine = engine;
        }
        self.phase = CompilePhase::Running;
        self.log = tr!("正在编译…", "Compiling…").to_string();
        cx.notify();
        let dir = self.dir.clone();
        let main_tex = self.main_tex.clone();
        let engine = self.engine;
        let toolchain = self.toolchain.clone();
        self.compile_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { papers::compile(&dir, &main_tex, engine, &toolchain) })
                .await;
            let _ = this.update(cx, |this, cx| this.apply_compile(result, cx));
        }));
    }

    fn apply_compile(&mut self, result: CompileResult, cx: &mut Context<Self>) {
        self.log = result.log.clone();
        if result.success {
            self.phase = CompilePhase::Ok {
                ms: result.elapsed_ms,
            };
            if let Some(pdf) = result.pdf.clone() {
                self.pdf_path = Some(pdf);
            }
            self.page_index = 0;
            self.load_pdf(cx);
        } else {
            self.phase = CompilePhase::Failed;
            self.show_log = true;
            let message = result
                .error_summary()
                .unwrap_or_else(|| tr!("编译失败", "Compilation failed").to_string());
            self.set_status(message, cx);
        }
        cx.notify();
    }

    fn set_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.status_generation = self.status_generation.wrapping_add(1);
        let generation = self.status_generation;
        self.status_note = Some(message);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(5000))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.status_generation == generation {
                    this.status_note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_engine(&mut self, cx: &mut Context<Self>) {
        let mut engine = self.engine.next();
        for _ in 0..4 {
            if self.toolchain.supports(engine) {
                break;
            }
            engine = engine.next();
        }
        self.engine = engine;
        cx.notify();
    }

    fn change_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.page_count == 0 {
            return;
        }
        let max = self.page_count.saturating_sub(1) as isize;
        let next = (self.page_index as isize + delta).clamp(0, max) as usize;
        if next == self.page_index {
            return;
        }
        self.page_index = next;
        self.render_page(cx);
        cx.notify();
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = (zoom * 10.0).round() / 10.0;
        self.zoom = self.zoom.clamp(0.4, 2.5);
        self.fit_width = false;
        cx.notify();
    }

    /// The zoom the preview actually uses: fit-to-width until the user picks a
    /// manual zoom.
    fn effective_zoom(&self) -> f32 {
        if self.fit_width
            && let Some(page) = &self.page
        {
            let width = self.preview_width.get();
            if width > 80.0 && page.width > 0.0 {
                return ((width - 36.0) / page.width).clamp(0.3, 2.5);
            }
        }
        self.zoom
    }

    /// Caret → PDF. Uses the editor's cursor row so the user can point at a
    /// paragraph and see it in the compiled page.
    fn forward_search(&mut self, cx: &mut Context<Self>) {
        let Some(_) = self.pdf_path else {
            self.set_status(
                tr!("还没有 PDF，请先编译", "No PDF yet — compile first").to_string(),
                cx,
            );
            return;
        };
        let position = self.editor.read(cx).cursor_position();
        let line = position.line as usize + 1;
        let column = position.character as usize;
        let pdf = self.main_tex.with_extension("pdf");
        match papers::forward_search(
            &self.toolchain,
            &self.dir,
            &pdf,
            &self.tex_path,
            line,
            column,
        ) {
            Some(hit) => {
                self.page_index = hit
                    .page
                    .saturating_sub(1)
                    .min(self.page_count.saturating_sub(1));
                self.sync_marker = Some((self.page_index, hit));
                self.render_page(cx);
                self.set_status(
                    tr!(
                        format!("已定位到第 {} 页", hit.page),
                        format!("Jumped to page {}", hit.page)
                    ),
                    cx,
                );
            }
            None => self.set_status(
                tr!(
                    "未找到同步位置，请带 SyncTeX 重新编译",
                    "No SyncTeX match — recompile with SyncTeX enabled"
                )
                .to_string(),
                cx,
            ),
        }
    }

    /// Double-click in the PDF → source line. The page rectangle is in window
    /// coordinates, so the click turns into PDF points by dropping the page
    /// origin and undoing the zoom.
    fn inverse_search(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((origin_x, origin_y, _, _)) = self.page_rect.get() else {
            return;
        };
        let zoom = self.effective_zoom();
        let x = (f32::from(event.position.x) - origin_x) / zoom;
        let y = (f32::from(event.position.y) - origin_y) / zoom;
        if x < 0.0 || y < 0.0 {
            return;
        }
        let page = self.page_index + 1;
        let pdf = self.main_tex.with_extension("pdf");
        let Some(hit) = papers::inverse_search(&self.toolchain, &self.dir, &pdf, page, x, y) else {
            self.set_status(
                tr!(
                    "未找到对应源码，请带 SyncTeX 重新编译",
                    "No source match — recompile with SyncTeX enabled"
                )
                .to_string(),
                cx,
            );
            return;
        };
        if hit.file != self.tex_path {
            cx.emit(PaperEvent::OpenSource {
                path: hit.file.clone(),
                line: hit.line,
            });
            return;
        }
        self.jump_to_line(hit.line, window, cx);
        self.set_status(
            tr!(
                format!("已定位到第 {} 行", hit.line),
                format!("Jumped to line {}", hit.line)
            ),
            cx,
        );
    }

    fn status_color(&self) -> u32 {
        match self.phase {
            CompilePhase::Ok { .. } => theme::colors().green,
            CompilePhase::Failed => theme::colors().red,
            CompilePhase::Running => theme::colors().accent,
            CompilePhase::Idle => theme::colors().muted,
        }
    }

    fn phase_label(&self) -> String {
        match self.phase {
            CompilePhase::Idle if self.pdf_path.is_some() => {
                tr!("PDF 已载入", "PDF ready").to_string()
            }
            CompilePhase::Idle => tr!("未编译", "Not compiled").to_string(),
            CompilePhase::Running => tr!("编译中…", "Compiling…").to_string(),
            CompilePhase::Ok { ms } => tr!(
                format!("编译成功 · {ms} ms"),
                format!("Compiled in {ms} ms")
            )
            .to_string(),
            CompilePhase::Failed => tr!("编译失败", "Compile failed").to_string(),
        }
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> Div {
        let dirty_label = if self.dirty {
            tr!("未保存", "Unsaved")
        } else {
            ""
        };
        let engine_label = self.engine.label();
        let zoom = format!("{}%", (self.effective_zoom() * 100.0).round() as i32);
        let phase_label = self.phase_label();
        let phase_color = self.status_color();
        let mut bar = div()
            .h(theme::TAB_BAR_H)
            .flex_shrink_0()
            .px(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(ui::icon("code", 13., theme::colors().accent))
            .child(
                div()
                    .max_w(px(280.))
                    .truncate()
                    .text_size(theme::ui_text(11.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(self.document_title.clone()),
            )
            .when(!dirty_label.is_empty(), |bar| {
                bar.child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(dirty_label),
                )
            })
            .when_some(self.save_error.clone(), |bar, error| {
                bar.child(
                    div()
                        .max_w(px(260.))
                        .truncate()
                        .text_size(theme::ui_text(9.5))
                        .text_color(rgb(theme::colors().red))
                        .child(error),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(phase_color))
                    .child(phase_label),
            )
            .child(
                div()
                    .id("paper-engine")
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .bg(rgb(theme::colors().panel))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("切换编译引擎", "Switch engine")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_engine(cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(engine_label),
                    ),
            )
            .child(
                div()
                    .id("paper-compile")
                    .h(px(24.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| this.compile(cx)))
                    .child(ui::icon("refresh", 11., 0xffffff))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(0xffffff))
                            .child(tr!("编译", "Compile")),
                    ),
            )
            .child(
                div()
                    .id("paper-logs")
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .when(self.show_log, |button| {
                        button.bg(rgb(theme::colors().active))
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_log = !this.show_log;
                        cx.notify();
                    }))
                    .child(ui::icon("file-text", 11., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("日志", "Log")),
                    ),
            )
            .child(
                div()
                    .id("paper-zoom-out")
                    .h(px(24.))
                    .w(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let zoom = this.effective_zoom() - 0.1;
                        this.set_zoom(zoom, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .text_color(rgb(theme::colors().text))
                            .child("−"),
                    ),
            )
            .child(
                div()
                    .id("paper-fit-width")
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .when(self.fit_width, |button| {
                        button.bg(rgb(theme::colors().active))
                    })
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("适合宽度", "Fit width")))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit_width = true;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if self.fit_width {
                                theme::colors().text
                            } else {
                                theme::colors().muted
                            }))
                            .child(tr!("适合", "Fit")),
                    ),
            )
            .child(
                div()
                    .w(px(36.))
                    .text_align(gpui::TextAlign::Center)
                    .text_size(theme::ui_text(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().muted))
                    .child(zoom),
            )
            .child(
                div()
                    .id("paper-zoom-in")
                    .h(px(24.))
                    .w(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let zoom = this.effective_zoom() + 0.1;
                        this.set_zoom(zoom, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .text_color(rgb(theme::colors().text))
                            .child("+"),
                    ),
            );
        if let Some(pdf) = self.pdf_path.clone() {
            bar = bar.child(
                div()
                    .id("paper-open-pdf")
                    .h(px(24.))
                    .w(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!(
                        "用系统应用打开 PDF",
                        "Open the PDF in the system viewer"
                    )))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.open_with_system(&pdf);
                    }))
                    .child(ui::icon("external-link", 12., theme::colors().muted)),
            );
        }
        bar
    }

    fn editor_pane(&mut self, cx: &mut Context<Self>) -> Div {
        let mut font = theme::sans_font();
        font.family = theme::MONO.into();
        let editor = Textarea::new(&self.editor)
            .appearance(false)
            .bordered(false)
            .w_full()
            .h(relative(1.))
            .font(font)
            .text_size(theme::ui_text(11.5))
            .line_height(theme::reading_line_height());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(
                                self.tex_path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "main.tex".to_string()),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-forward-search")
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!(
                                "跳到 PDF 中的对应位置",
                                "Jump to the matching spot in the PDF"
                            )))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.forward_search(cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("定位 PDF", "Find in PDF")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .mx(px(10.))
                    .mb(px(10.))
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .bg(rgb(theme::colors().panel))
                    .overflow_hidden()
                    .child(editor),
            )
    }

    fn preview_pane(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let page_label = if self.page_count == 0 {
            tr!("无预览", "No preview").to_string()
        } else {
            format!("{} / {}", self.page_index + 1, self.page_count)
        };
        let mut pane = div()
            .on_children_prepainted({
                let width = self.preview_width.clone();
                move |children: Vec<Bounds<Pixels>>, window, cx| {
                    // The body is the second child (after the pager header).
                    if let Some(bounds) = children.get(1) {
                        let measured = f32::from(bounds.size.width);
                        if measured > 80.0 && (width.get() - measured).abs() > 0.5 {
                            width.set(measured);
                            cx.notify(window.current_view());
                        }
                    }
                }
            })
            .id("paper-preview-pane")
            .w(relative(0.46))
            .min_w(px(260.))
            .flex()
            .flex_col()
            .h_full()
            .border_l_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("paper-prev-page")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.change_page(-1, cx)))
                            .child(ui::icon("chevron-left", 10., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .w(px(62.))
                            .text_align(gpui::TextAlign::Center)
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(page_label),
                    )
                    .child(
                        div()
                            .id("paper-next-page")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.change_page(1, cx)))
                            .child(ui::icon("chevron-right", 10., theme::colors().muted)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "双击 PDF 定位源码",
                                "Double-click the PDF to find source"
                            )),
                    ),
            );

        let mut body = div()
            .id("paper-preview-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_scroll()
            .bg(rgb(theme::colors().panel_alt))
            .py(px(16.));
        if let Some(page) = &self.page {
            let zoom = self.effective_zoom();
            let width = page.width * zoom;
            let height = page.height * zoom;
            let has_marker = self
                .sync_marker
                .as_ref()
                .is_some_and(|(index, _)| *index == self.page_index);
            let mut view = div()
                .relative()
                .w(px(width))
                .h(px(height))
                .rounded_sm()
                .overflow_hidden()
                .shadow_lg()
                .bg(rgb(0xffffff))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.inverse_search(event, window, cx);
                        }
                    }),
                )
                .child(img(page.path.clone()).w(px(width)).h(px(height)));
            if has_marker && let Some((_, marker)) = &self.sync_marker {
                view = view.child(
                    div()
                        .absolute()
                        .left(px(marker.x * zoom - 4.))
                        .top(px(marker.y * zoom - 4.))
                        .w(px(10.))
                        .h(px(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(theme::colors().accent))
                        .bg(rgba((theme::colors().accent << 8) | 0x33)),
                );
            }
            body = body.child(
                div()
                    .w_full()
                    .min_w(px(width + 32.))
                    .flex()
                    .justify_center()
                    .on_children_prepainted({
                        let rect = self.page_rect.clone();
                        move |children: Vec<Bounds<Pixels>>, _, _| {
                            if let Some(bounds) = children.first() {
                                rect.set(Some((
                                    f32::from(bounds.origin.x),
                                    f32::from(bounds.origin.y),
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                )));
                            }
                        }
                    })
                    .child(view),
            );
        } else {
            body = body.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().muted))
                            .child(if self.rendering {
                                tr!("正在渲染页面…", "Rendering page…").to_string()
                            } else if self.tex_path.with_extension("pdf").is_file() {
                                tr!("正在载入 PDF…", "Loading PDF…").to_string()
                            } else {
                                tr!("编译后在这里预览 PDF", "Compile to preview the PDF here")
                                    .to_string()
                            }),
                    ),
            );
        }
        pane = pane.child(body);
        if self.show_log {
            pane = pane.child(self.log_panel(cx));
        }
        if let Some(note) = self.status_note.clone() {
            pane = pane.child(
                div()
                    .flex_shrink_0()
                    .mx(px(10.))
                    .mb(px(8.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(theme::RADIUS_CHIP))
                    .bg(rgb(theme::colors().panel))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .text_size(theme::ui_text(9.))
                    .text_color(rgb(theme::colors().muted))
                    .child(note),
            );
        }
        pane
    }

    fn log_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let lines: Vec<&str> = self.log.lines().collect();
        let start = lines.len().saturating_sub(240);
        let tail = lines[start..].join("\n");
        let mut panel = div()
            .h(px(170.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(theme::colors().border_soft))
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .h(px(24.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(&tr!("编译日志", "COMPILE LOG")))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-copy-log")
                            .h(px(18.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.log.clone()));
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("复制", "Copy")),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-close-log")
                            .h(px(18.))
                            .w(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_log = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .id("paper-log-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(10.))
                    .py(px(6.))
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tail),
                    ),
            );
        if self.phase == CompilePhase::Failed {
            panel = panel.border_t_1().border_color(rgb(theme::colors().red));
        }
        panel
    }
}

impl Render for PaperWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("paper-workspace")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let modifiers = event.keystroke.modifiers;
                let with_command = modifiers.platform || modifiers.control;
                match event.keystroke.key.as_str() {
                    "enter" if with_command => {
                        this.compile(cx);
                        cx.stop_propagation();
                    }
                    "s" if with_command => {
                        this.save(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(self.editor_pane(cx))
                    .child(self.preview_pane(cx)),
            )
    }
}

/// Where rendered preview pages are cached. They stay out of the synced
/// workspace, like the PDF reader's page renders. The tab's source file is
/// part of the key so two project files never share a cache slot.
fn paper_preview_dir(tex: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in tex.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    crate::config::app_config_dir()
        .join("paper_previews")
        .join(format!("{hash:016x}"))
}

fn prune_preview_versions(root: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy() != keep {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
