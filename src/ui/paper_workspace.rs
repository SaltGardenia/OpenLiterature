//! A paper tab: LaTeX source on the left, the compiled PDF on the right.
//!
//! The page follows the TeXPin workflow: edit the `.tex` file and compile with
//! the local TeX toolchain, double-click the PDF to jump to the matching source
//! line, and jump from the caret back into the PDF. Everything below the UI is
//! handled by `crate::papers`.

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::LazyLock,
    time::Duration,
};

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, Div, ElementId, Entity, EventEmitter, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Render, Stateful, Subscription, Task,
    Window, div, img, prelude::*, px, relative, rgb, rgba,
};
use gpui_component::input::{Editor, EditorState, InputEvent, Position, Textarea, TextareaState};
use regex::Regex;

use super::text_input::TextInput;

use crate::{
    i18n::tr,
    papers::{
        self, CompileResult, Engine, SyncPoint, Toolchain,
        math::MathImage,
        tex::{self, BlockKind, Inline, InlineStyle, TexBlock},
    },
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
    /// Send an annotation or selected sentence to the agent conversation.
    AskAi {
        text: String,
        page: usize,
        title: String,
        path: PathBuf,
    },
}

impl EventEmitter<PaperEvent> for PaperWorkspace {}

#[derive(Clone, Debug, PartialEq)]
enum CompilePhase {
    Idle,
    Running,
    Ok { ms: u128 },
    Failed,
}

/// How the paper page divides its space between source and PDF, mirroring
/// Overleaf's layout menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaperLayout {
    Split,
    Editor,
    Pdf,
}

impl PaperLayout {
    fn label(self) -> &'static str {
        match self {
            Self::Split => tr!("拆分视图", "Split view"),
            Self::Editor => tr!("仅编辑器", "Editor only"),
            Self::Pdf => tr!("仅 PDF", "PDF only"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Split => "columns",
            Self::Editor => "code",
            Self::Pdf => "file-text",
        }
    }
}

/// Source editor vs. the rendered rich-text document inside the editor pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaperViewMode {
    Source,
    Rich,
}

impl PaperViewMode {
    fn label(self) -> &'static str {
        match self {
            Self::Source => tr!("源码", "Source"),
            Self::Rich => tr!("富文本", "Rich text"),
        }
    }
}

/// How tracked revisions are displayed in the rich view.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RevisionView {
    All,
    Compact,
    Off,
}

impl RevisionView {
    fn label(self) -> &'static str {
        match self {
            Self::All => tr!("全部", "All"),
            Self::Compact => tr!("简洁", "Compact"),
            Self::Off => tr!("无标记", "Off"),
        }
    }
}

/// A one-click LaTeX insert offered by the editor toolbar, mirroring the
/// Overleaf toolbar: prose formatting, math, links, labels, citations,
/// figures and tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LatexInsert {
    Bold,
    Italic,
    Math,
    Link,
    Comment,
    Label,
    Citation,
    Figure,
    Table,
}

impl LatexInsert {
    fn label(self) -> &'static str {
        match self {
            Self::Bold => tr!("加粗", "Bold"),
            Self::Italic => tr!("斜体", "Italic"),
            Self::Math => tr!("行内公式", "Inline math"),
            Self::Link => tr!("超链接", "Hyperlink"),
            Self::Comment => tr!("注释", "Comment"),
            Self::Label => tr!("标签", "Label"),
            Self::Citation => tr!("引用", "Citation"),
            Self::Figure => tr!("图片", "Figure"),
            Self::Table => tr!("表格", "Table"),
        }
    }

    /// Build the LaTeX template with the caret marker at the place where the
    /// author should continue typing. A selection is wrapped for emphasis and
    /// math, used as link text or as the citation key, and otherwise replaced.
    fn template(self, selected: &str) -> String {
        match self {
            Self::Bold => format!("\\textbf{{{selected}{SNIPPET_CARET}}}"),
            Self::Italic => format!("\\textit{{{selected}{SNIPPET_CARET}}}"),
            Self::Math => format!("${selected}{SNIPPET_CARET}$"),
            Self::Link if selected.is_empty() => format!("\\href{{{SNIPPET_CARET}}}{{}}"),
            Self::Link => format!("\\href{{{SNIPPET_CARET}}}{{{selected}}}"),
            Self::Comment if selected.is_empty() => format!("% {SNIPPET_CARET}"),
            Self::Comment => {
                let mut template = String::new();
                for (index, line) in selected.split('\n').enumerate() {
                    if index > 0 {
                        template.push('\n');
                    }
                    template.push_str("% ");
                    template.push_str(line);
                }
                template.push('\n');
                template.push(SNIPPET_CARET);
                template
            }
            Self::Label => format!("\\label{{{SNIPPET_CARET}}}"),
            Self::Citation if selected.is_empty() => format!("\\cite{{{SNIPPET_CARET}}}"),
            Self::Citation => format!("\\cite{{{selected}}}{SNIPPET_CARET}"),
            Self::Figure => format!(
                "\\begin{{figure}}[htbp]\n  \\centering\n  \\includegraphics[width=0.8\\linewidth]{{{SNIPPET_CARET}}}\n  \\caption{{}}\n  \\label{{fig:}}\n\\end{{figure}}"
            ),
            Self::Table => format!(
                "\\begin{{table}}[htbp]\n  \\centering\n  \\caption{{}}\n  \\label{{tab:}}\n  \\begin{{tabular}}{{lcr}}\n    \\hline\n    Header 1 & Header 2 & Header 3 \\\\\n    \\hline\n    {SNIPPET_CARET} &  &  \\\\\n    \\hline\n  \\end{{tabular}}\n\\end{{table}}"
            ),
        }
    }
}

/// Where the insert toolbar writes: the full source editor or the inline
/// editor of the rich-view block that is currently open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LatexInsertTarget {
    Source,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InsertMenuKind {
    Symbols,
    Citations,
}

/// Matches the toolbar's symbol palette. The glyph is shown in the menu and
/// the command is inserted into inline math.
const LATEX_SYMBOLS: &[(&str, &str)] = &[
    ("α", "\\alpha"),
    ("β", "\\beta"),
    ("γ", "\\gamma"),
    ("δ", "\\delta"),
    ("ε", "\\epsilon"),
    ("θ", "\\theta"),
    ("λ", "\\lambda"),
    ("μ", "\\mu"),
    ("π", "\\pi"),
    ("σ", "\\sigma"),
    ("φ", "\\phi"),
    ("ω", "\\omega"),
    ("∑", "\\sum"),
    ("∏", "\\prod"),
    ("∫", "\\int"),
    ("∂", "\\partial"),
    ("∇", "\\nabla"),
    ("∞", "\\infty"),
    ("≤", "\\leq"),
    ("≥", "\\geq"),
    ("≠", "\\neq"),
    ("≈", "\\approx"),
    ("×", "\\times"),
    ("±", "\\pm"),
    ("→", "\\rightarrow"),
    ("←", "\\leftarrow"),
    ("⇒", "\\Rightarrow"),
    ("∈", "\\in"),
    ("⊂", "\\subset"),
    ("∀", "\\forall"),
];

/// Private-use marker that survives text transformations and is removed only
/// when the snippet is written into the editor. It never appears in a document.
const SNIPPET_CARET: char = '\u{e000}';

fn circled(number: usize) -> String {
    const DIGITS: [&str; 20] = [
        "①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩", "⑪", "⑫", "⑬", "⑭", "⑮", "⑯", "⑰", "⑱",
        "⑲", "⑳",
    ];
    if (1..=20).contains(&number) {
        DIGITS[number - 1].to_string()
    } else {
        format!("({number})")
    }
}

/// Open conflict-resolution session after a push detected external edits.
struct MergeSession {
    theirs: String,
    outcome: papers::merge::MergeOutcome,
    choices: Vec<papers::merge::Resolution>,
    manual_editor: Option<Entity<TextareaState>>,
    manual_subscription: Option<Subscription>,
}

/// One rendered preview page. Sizes are CSS pixels at 100% zoom, i.e. PDF
/// points.
struct PageImage {
    path: PathBuf,
    width: f32,
    height: f32,
}

struct PdfThemePreset {
    name: &'static str,
    tint: u32,
    alpha: u8,
    surround: u32,
}

/// Ten light and ten dark reading themes. The tint is painted over the rendered
/// page because GPUI images cannot be filtered directly.
const PDF_THEMES: [PdfThemePreset; 20] = [
    PdfThemePreset {
        name: "跟随界面",
        tint: 0x000000,
        alpha: 0,
        surround: 0,
    },
    PdfThemePreset {
        name: "暖纸",
        tint: 0xf4e8d0,
        alpha: 30,
        surround: 0xfaf3e4,
    },
    PdfThemePreset {
        name: "象牙",
        tint: 0xfff6e0,
        alpha: 26,
        surround: 0xfffaf0,
    },
    PdfThemePreset {
        name: "沙色",
        tint: 0xe8d9bd,
        alpha: 34,
        surround: 0xf1e6d2,
    },
    PdfThemePreset {
        name: "淡灰",
        tint: 0xe6e6e6,
        alpha: 30,
        surround: 0xf2f2f2,
    },
    PdfThemePreset {
        name: "薄荷",
        tint: 0xdff0e6,
        alpha: 30,
        surround: 0xedf7f1,
    },
    PdfThemePreset {
        name: "雾蓝",
        tint: 0xdfe8f5,
        alpha: 30,
        surround: 0xedf3fa,
    },
    PdfThemePreset {
        name: "薰衣草",
        tint: 0xe8e0f2,
        alpha: 30,
        surround: 0xf4eff9,
    },
    PdfThemePreset {
        name: "玫瑰",
        tint: 0xf5e2e2,
        alpha: 30,
        surround: 0xfaf0f0,
    },
    PdfThemePreset {
        name: "青瓷",
        tint: 0xd9ecec,
        alpha: 30,
        surround: 0xeaf5f5,
    },
    PdfThemePreset {
        name: "炭黑",
        tint: 0x101010,
        alpha: 200,
        surround: 0x1a1a1a,
    },
    PdfThemePreset {
        name: "石墨",
        tint: 0x1c1f24,
        alpha: 196,
        surround: 0x23262b,
    },
    PdfThemePreset {
        name: "深蓝",
        tint: 0x0f1b2d,
        alpha: 196,
        surround: 0x17243a,
    },
    PdfThemePreset {
        name: "墨绿",
        tint: 0x10201a,
        alpha: 196,
        surround: 0x18291f,
    },
    PdfThemePreset {
        name: "酒红",
        tint: 0x241016,
        alpha: 196,
        surround: 0x2c1920,
    },
    PdfThemePreset {
        name: "深紫",
        tint: 0x1c1024,
        alpha: 196,
        surround: 0x241830,
    },
    PdfThemePreset {
        name: "棕褐",
        tint: 0x241c14,
        alpha: 196,
        surround: 0x2c2419,
    },
    PdfThemePreset {
        name: "午夜",
        tint: 0x0b0b12,
        alpha: 202,
        surround: 0x121219,
    },
    PdfThemePreset {
        name: "灰蓝",
        tint: 0x161c22,
        alpha: 196,
        surround: 0x1d252c,
    },
    PdfThemePreset {
        name: "墨黑",
        tint: 0x000000,
        alpha: 210,
        surround: 0x0d0d0d,
    },
];

const PDF_PAPERS: [(&str, u32); 12] = [
    ("白", 0xffffff),
    ("米", 0xfbf4e6),
    ("象牙", 0xfff8ea),
    ("浅灰", 0xf0f0f0),
    ("薄荷", 0xeaf5ee),
    ("雾蓝", 0xeaf1f8),
    ("炭", 0x1b1b1b),
    ("石墨", 0x24282d),
    ("藏青", 0x152033),
    ("墨绿", 0x152820),
    ("酒红", 0x2a161c),
    ("纯黑", 0x0a0a0a),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutlineMode {
    Wheel,
    Timeline,
}

impl OutlineMode {
    fn label(self) -> &'static str {
        match self {
            Self::Wheel => tr!("滚轮", "Wheel"),
            Self::Timeline => tr!("时间线", "Timeline"),
        }
    }
}

#[derive(Clone, Debug)]
struct OutlineEntry {
    level: u8,
    title: String,
    line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewSizing {
    /// Beside the editor in the split layout.
    Side,
    /// Alone in the PDF-only layout.
    Full,
    /// Sharing the PDF area with the reference pane.
    Flex,
}

#[derive(Clone, Debug)]
struct PageSelection {
    page: usize,
    start: usize,
    end: usize,
    text: String,
    rects: Vec<(f32, f32, f32, f32)>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct PaperViewPrefs {
    theme: usize,
    paper: usize,
    notes_font_scale: f32,
    pdf_split: f32,
}

impl Default for PaperViewPrefs {
    fn default() -> Self {
        Self {
            theme: 0,
            paper: 0,
            notes_font_scale: 1.0,
            pdf_split: 0.5,
        }
    }
}

fn paper_view_prefs_path() -> std::path::PathBuf {
    crate::config::app_config_dir().join("paper_view.json")
}

fn load_paper_view_prefs() -> PaperViewPrefs {
    std::fs::read_to_string(paper_view_prefs_path())
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

/// Secondary PDF pane used as a reference while writing.
struct ReferencePane {
    page_index: usize,
    page: Option<PageImage>,
    rendering: bool,
    zoom: f32,
    fit_width: bool,
    generation: u64,
    task: Option<Task<()>>,
}

impl ReferencePane {
    fn new(window_width: Rc<Cell<Option<f32>>>) -> Self {
        let _ = window_width;
        Self {
            page_index: 0,
            page: None,
            rendering: false,
            zoom: 1.0,
            fit_width: true,
            generation: 0,
            task: None,
        }
    }
}

pub struct PaperWorkspace {
    dir: PathBuf,
    tex_path: PathBuf,
    /// The project's entry file (`main.tex`), which is what we compile even
    /// when the tab edits an included chapter.
    main_tex: PathBuf,
    document_title: String,
    source: String,
    editor: Entity<EditorState>,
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
    /// Bumped per compile so cached page images never mix builds.
    pdf_version: u64,
    reference: ReferencePane,
    reference_width: Rc<Cell<f32>>,
    /// Fraction of the PDF area used by the reference pane.
    pdf_split: f32,
    pdf_drag: Option<(f32, f32)>,
    pdf_area_width: Rc<Cell<f32>>,
    show_reference: bool,
    pdf_search_open: bool,
    pdf_search_input: Entity<TextInput>,
    pdf_search_query: String,
    pdf_search_hits: Vec<(usize, Vec<crate::pdf::TextWord>)>,
    pdf_search_index: usize,
    pdf_searching: bool,
    pdf_search_task: Option<Task<()>>,
    pdf_outline_open: bool,
    pdf_outline_mode: OutlineMode,
    outline_entries: Vec<OutlineEntry>,
    pdf_theme: usize,
    pdf_paper: usize,
    pdf_appearance_open: bool,
    page_words: Vec<crate::pdf::TextWord>,
    selection_drag: Option<(usize, usize)>,
    selection_box: bool,
    box_drag: Option<(f32, f32, f32, f32)>,
    selection: Option<PageSelection>,
    comment_editor: Option<Entity<TextareaState>>,
    comment_subscription: Option<Subscription>,
    notes: Vec<papers::annotations::PaperNote>,
    notes_panel_open: bool,
    notes_font_scale: f32,
    notes_panel_width: f32,
    notes_drag: Option<(f32, f32)>,
    editing_note: Option<u64>,
    note_editor: Option<Entity<TextareaState>>,
    note_editor_subscription: Option<Subscription>,
    page_slider_rect: Rc<Cell<Option<(f32, f32)>>>,
    page_slider_drag: bool,
    history_panel_open: bool,
    history_lines: Vec<String>,
    zoom: f32,
    /// When set, the preview keeps the page fitted to the pane width instead
    /// of using the manual zoom.
    fit_width: bool,
    /// Source/PDF layout chosen from the 布局 menu.
    layout: PaperLayout,
    /// Whether the editor pane shows the source or the rich-text document.
    view_mode: PaperViewMode,
    /// Block currently open in the inline source editor, if any.
    editing_block: Option<usize>,
    block_editor: Option<Entity<TextareaState>>,
    block_editor_subscription: Option<Subscription>,
    /// Content last written to or read from the .tex file.
    disk_source: String,
    merge_session: Option<MergeSession>,
    /// Source as of the last load or push, used for tracked revisions.
    baseline_source: String,
    baseline_blocks: Vec<TexBlock>,
    revision_plan: papers::revision::RevisionPlan,
    revision_view: RevisionView,
    /// Block whose revision details are expanded.
    revision_open: Option<usize>,
    /// Block highlighted after an inverse search from the PDF.
    focused_block: Option<usize>,
    rich_blocks: Vec<TexBlock>,
    math_images: HashMap<String, Option<MathImage>>,
    math_pending: HashSet<String>,
    math_task: Option<Task<()>>,
    rich_source_open: HashSet<String>,
    layout_menu_open: bool,
    engine_menu_open: bool,
    /// The paper page's origin and the engine chip's rectangle in window
    /// space, captured during prepaint so the engine dropdown can sit under
    /// its button while still being painted by the page root.
    page_origin: Rc<Cell<Option<(f32, f32)>>>,
    engine_anchor: Rc<Cell<Option<(f32, f32, f32)>>>,
    /// Open insert-toolbar dropdown, plus the target it was opened for and the
    /// window-space rectangles of the two menu buttons.
    insert_menu: Option<InsertMenuKind>,
    insert_target: LatexInsertTarget,
    symbol_anchor: Rc<Cell<Option<(f32, f32, f32)>>>,
    citation_anchor: Rc<Cell<Option<(f32, f32, f32)>>>,
    citation_keys: Vec<String>,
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
        let baseline_source = source.clone();
        let baseline_blocks = tex::parse_blocks(&baseline_source);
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
            EditorState::new(window, cx)
                .language("tex")
                .default_value(source.clone())
        });
        let notes = papers::annotations::load(&tex_path);
        let view_prefs = load_paper_view_prefs();
        let pdf_search_input = cx.new(|cx| TextInput::new(tr!("搜索 PDF", "Search PDF"), cx));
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
            pdf_version: 0,
            reference: ReferencePane::new(Rc::new(Cell::new(None))),
            reference_width: Rc::new(Cell::new(0.0)),
            pdf_split: view_prefs.pdf_split.clamp(0.18, 0.82),
            pdf_drag: None,
            pdf_area_width: Rc::new(Cell::new(0.0)),
            show_reference: true,
            pdf_search_open: false,
            pdf_search_input,
            pdf_search_query: String::new(),
            pdf_search_hits: Vec::new(),
            pdf_search_index: 0,
            pdf_searching: false,
            pdf_search_task: None,
            pdf_outline_open: false,
            pdf_outline_mode: OutlineMode::Wheel,
            outline_entries: Vec::new(),
            pdf_theme: view_prefs.theme.min(PDF_THEMES.len() - 1),
            pdf_paper: view_prefs.paper.min(PDF_PAPERS.len() - 1),
            pdf_appearance_open: false,
            page_words: Vec::new(),
            selection_drag: None,
            selection_box: false,
            box_drag: None,
            selection: None,
            comment_editor: None,
            comment_subscription: None,
            notes,
            notes_panel_open: false,
            notes_font_scale: view_prefs.notes_font_scale.clamp(0.8, 1.6),
            notes_panel_width: 286.0,
            notes_drag: None,
            editing_note: None,
            note_editor: None,
            note_editor_subscription: None,
            page_slider_rect: Rc::new(Cell::new(None)),
            page_slider_drag: false,
            history_panel_open: false,
            history_lines: Vec::new(),
            zoom: 1.0,
            fit_width: true,
            layout: PaperLayout::Split,
            view_mode: PaperViewMode::Source,
            editing_block: None,
            block_editor: None,
            block_editor_subscription: None,
            disk_source: baseline_source.clone(),
            merge_session: None,
            baseline_source,
            baseline_blocks,
            revision_plan: papers::revision::RevisionPlan::default(),
            revision_view: RevisionView::All,
            revision_open: None,
            focused_block: None,
            rich_blocks: Vec::new(),
            math_images: HashMap::new(),
            math_pending: HashSet::new(),
            math_task: None,
            rich_source_open: HashSet::new(),
            layout_menu_open: false,
            engine_menu_open: false,
            page_origin: Rc::new(Cell::new(None)),
            engine_anchor: Rc::new(Cell::new(None)),
            insert_menu: None,
            insert_target: LatexInsertTarget::Source,
            symbol_anchor: Rc::new(Cell::new(None)),
            citation_anchor: Rc::new(Cell::new(None)),
            citation_keys: Vec::new(),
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
        workspace.load_reference(cx);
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
        let disk = fs::read_to_string(&self.tex_path).unwrap_or_default();
        if disk != self.disk_source && disk != self.source {
            let message = tr!(
                "文件已被外部修改，请用富文本的「推送」合并",
                "The file changed on disk; use Push in the rich view to merge"
            )
            .to_string();
            self.save_error = Some(message.clone());
            cx.emit(PaperEvent::Error(message));
            cx.notify();
            return;
        }
        match fs::write(&self.tex_path, &self.source) {
            Ok(()) => {
                self.dirty = false;
                self.save_error = None;
                self.disk_source = self.source.clone();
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

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// Replace the in-memory document with the file on disk. Used after an
    /// Overleaf sync pulled changes; open editors would otherwise keep the
    /// pre-sync source and overwrite those edits on the next save.
    pub fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(disk) = fs::read_to_string(&self.tex_path) else {
            return;
        };
        if disk == self.source && disk == self.disk_source {
            return;
        }
        self.save_generation = self.save_generation.wrapping_add(1);
        self.source = disk.clone();
        self.disk_source = disk.clone();
        self.baseline_source = disk.clone();
        self.baseline_blocks = tex::parse_blocks(&self.baseline_source);
        self.dirty = false;
        self.save_error = None;
        self.merge_session = None;
        self.editing_block = None;
        self.block_editor = None;
        self.document_title =
            papers::document_title(&self.source).unwrap_or_else(|| self.document_title.clone());
        self.editor
            .update(cx, |editor, cx| editor.set_value(disk, window, cx));
        self.rebuild_rich(cx);
        self.compile(cx);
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
                self.relocate_notes(cx);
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
        let cache = paper_preview_dir(&self.tex_path).join(format!("v{}", self.pdf_version));
        let theme_index = self.pdf_theme.min(PDF_THEMES.len() - 1);
        let paper_index = self.pdf_paper.min(PDF_PAPERS.len() - 1);
        let paper_dark = paper_index >= 6;
        let invert = theme_index >= 10 || paper_dark;
        let tint = if paper_dark {
            PDF_PAPERS[paper_index].1
        } else {
            PDF_THEMES[theme_index].tint
        };
        self.rendering = true;
        self.page_words.clear();
        self.selection = None;
        self.selection_drag = None;
        self.render_task = Some(cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    let page =
                        pdf::render_page_at(&pdf_path, page_index, &cache, 2.2).map(|rendered| {
                            let mut path = rendered.png_path;
                            if theme_index >= 10 {
                                let themed = cache.join(format!(
                                    "page-{}-dark-t{theme_index}.png",
                                    page_index + 1
                                ));
                                if let Some(generated) =
                                    papers::pdf_theme::themed_page(&path, &themed, tint, true)
                                {
                                    path = generated;
                                }
                            }
                            PageImage {
                                path,
                                width: rendered.width as f32 / rendered.scale,
                                height: rendered.height as f32 / rendered.scale,
                            }
                        });
                    let words = pdf::extract_text(&pdf_path, page_index).unwrap_or_default();
                    (page, words)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.render_generation != generation {
                    return;
                }
                this.rendering = false;
                let (page, words) = rendered;
                if let Ok(page) = page {
                    this.page = Some(page);
                }
                this.page_words = words;
                this.mark_orphans_on_page();
                cx.notify();
            });
        }));
    }

    fn reference_effective_zoom(&self) -> f32 {
        let some_page = self.reference.page.as_ref();
        if !self.reference.fit_width {
            return self.reference.zoom;
        }
        let Some(page) = some_page else {
            return self.reference.zoom;
        };
        let available = self.reference_width.get() - 28.0;
        if available > 60.0 && page.width > 1.0 {
            (available / page.width).clamp(0.35, 3.0)
        } else {
            self.reference.zoom
        }
    }

    fn load_reference(&mut self, cx: &mut Context<Self>) {
        if self.pdf_path.is_none() || self.page_count == 0 {
            self.reference.page = None;
            self.reference.rendering = false;
            return;
        }
        self.reference.page_index = self
            .reference
            .page_index
            .min(self.page_count.saturating_sub(1));
        self.render_reference(cx);
    }

    fn refresh_outline(&mut self) {
        let blocks = tex::parse_blocks(&self.source);
        self.outline_entries.clear();
        for block in blocks {
            if let BlockKind::Section { level, title } = &block.kind {
                let line = self.source[..block.span.start.min(self.source.len())]
                    .bytes()
                    .filter(|byte| *byte == b'\n')
                    .count()
                    + 1;
                self.outline_entries.push(OutlineEntry {
                    level: *level,
                    title: inline_plain(title),
                    line,
                });
            }
        }
    }

    fn jump_to_outline(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        let Some(point) =
            papers::forward_search(&self.toolchain, &self.dir, &pdf, &self.main_tex, line, 0)
        else {
            self.set_status(
                tr!("SyncTeX 未找到对应页", "SyncTeX found no page").to_string(),
                cx,
            );
            return;
        };
        self.page_index = (point.page as usize)
            .saturating_sub(1)
            .min(self.page_count.saturating_sub(1));
        self.render_page(cx);
        cx.notify();
    }

    fn run_pdf_search(&mut self, cx: &mut Context<Self>) {
        let query = self.pdf_search_input.read(cx).content().trim().to_string();
        self.pdf_search_query = query.clone();
        self.pdf_search_hits.clear();
        self.pdf_search_index = 0;
        if query.is_empty() {
            cx.notify();
            return;
        }
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        let pages = self.page_count;
        if pages == 0 {
            return;
        }
        self.pdf_searching = true;
        cx.notify();
        self.pdf_search_task = Some(cx.spawn(async move |this, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move {
                    let mut hits = Vec::new();
                    for page in 0..pages {
                        if let Ok(found) = pdf::find_quotes(&pdf, page, &query) {
                            for words in found {
                                hits.push((page, words));
                            }
                        }
                    }
                    hits
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pdf_searching = false;
                this.pdf_search_hits = hits;
                this.pdf_search_index = 0;
                if let Some((page, _)) = this.pdf_search_hits.first().cloned() {
                    this.page_index = page;
                    this.render_page(cx);
                } else {
                    this.set_status(tr!("没有找到匹配内容", "No matches").to_string(), cx);
                }
                cx.notify();
            });
        }));
    }

    fn step_pdf_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.pdf_search_hits.is_empty() {
            self.run_pdf_search(cx);
            return;
        }
        let count = self.pdf_search_hits.len();
        self.pdf_search_index = if forward {
            (self.pdf_search_index + 1) % count
        } else {
            (self.pdf_search_index + count - 1) % count
        };
        let page = self.pdf_search_hits[self.pdf_search_index].0;
        if page != self.page_index {
            self.page_index = page;
            self.render_page(cx);
        }
        cx.notify();
    }

    fn render_reference(&mut self, cx: &mut Context<Self>) {
        let Some(pdf_path) = self.pdf_path.clone() else {
            return;
        };
        if self.page_count == 0 {
            return;
        }
        self.reference.generation = self.reference.generation.wrapping_add(1);
        let generation = self.reference.generation;
        let page_index = self.reference.page_index;
        let cache = paper_preview_dir(&self.tex_path).join(format!("v{}", self.pdf_version));
        let theme_index = self.pdf_theme.min(PDF_THEMES.len() - 1);
        let paper_index = self.pdf_paper.min(PDF_PAPERS.len() - 1);
        let paper_dark = paper_index >= 6;
        let invert = theme_index >= 10 || paper_dark;
        let tint = if paper_dark {
            PDF_PAPERS[paper_index].1
        } else {
            PDF_THEMES[theme_index].tint
        };
        self.reference.rendering = true;
        self.reference.task = Some(cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    pdf::render_page_at(&pdf_path, page_index, &cache, 2.2).map(|rendered| {
                        let mut path = rendered.png_path;
                        if theme_index >= 10 {
                            let themed = cache
                                .join(format!("page-{}-dark-t{theme_index}.png", page_index + 1));
                            if let Some(generated) =
                                papers::pdf_theme::themed_page(&path, &themed, tint, true)
                            {
                                path = generated;
                            }
                        }
                        PageImage {
                            path,
                            width: rendered.width as f32 / rendered.scale,
                            height: rendered.height as f32 / rendered.scale,
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.reference.generation != generation {
                    return;
                }
                this.reference.rendering = false;
                if let Ok(page) = rendered {
                    this.reference.page = Some(page);
                }
                cx.notify();
            });
        }));
    }

    fn change_reference_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.page_count == 0 {
            return;
        }
        let next = (self.reference.page_index as isize + delta)
            .clamp(0, self.page_count.saturating_sub(1) as isize) as usize;
        if next == self.reference.page_index {
            return;
        }
        self.reference.page_index = next;
        self.render_reference(cx);
        cx.notify();
    }

    /// Double-clicking the reference pane brings the main pane to the same page.
    fn sync_primary_to_reference(&mut self, cx: &mut Context<Self>) {
        if self.reference.page_index == self.page_index {
            return;
        }
        self.page_index = self.reference.page_index;
        self.render_page(cx);
        cx.notify();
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
            self.pdf_version = self.pdf_version.wrapping_add(1);
            let keep = format!("v{}", self.pdf_version);
            prune_preview_versions(&paper_preview_dir(&self.tex_path), &keep);
            self.reference.page = None;
            self.load_pdf(cx);
            self.load_reference(cx);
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

    fn save_paper_view_prefs(&self) {
        let prefs = PaperViewPrefs {
            theme: self.pdf_theme,
            paper: self.pdf_paper,
            notes_font_scale: self.notes_font_scale,
            pdf_split: self.pdf_split,
        };
        if let Ok(data) = serde_json::to_string_pretty(&prefs)
            && let Some(parent) = paper_view_prefs_path().parent()
        {
            let _ = std::fs::create_dir_all(parent);
            let _ = std::fs::write(paper_view_prefs_path(), data);
        }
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

    fn select_engine(&mut self, engine: Engine, cx: &mut Context<Self>) {
        if !self.toolchain.supports(engine) {
            return;
        }
        self.engine = engine;
        self.engine_menu_open = false;
        cx.notify();
    }

    fn set_layout(&mut self, layout: PaperLayout, cx: &mut Context<Self>) {
        self.layout = layout;
        self.layout_menu_open = false;
        cx.notify();
    }

    fn set_page_from_slider(&mut self, position_x: f32, cx: &mut Context<Self>) {
        let Some((origin, width)) = self.page_slider_rect.get() else {
            return;
        };
        if width <= 1.0 || self.page_count <= 1 {
            return;
        }
        let fraction = ((position_x - origin) / width).clamp(0.0, 1.0);
        let page = (fraction * (self.page_count - 1) as f32).round() as usize;
        if page != self.page_index {
            self.page_index = page;
            self.render_page(cx);
        }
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
    fn page_point(&self, position: gpui::Point<Pixels>) -> Option<(f32, f32)> {
        let (origin_x, origin_y, _, _) = self.page_rect.get()?;
        let zoom = self.effective_zoom();
        let x = (f32::from(position.x) - origin_x) / zoom;
        let y = (f32::from(position.y) - origin_y) / zoom;
        (x >= 0.0 && y >= 0.0).then_some((x, y))
    }

    fn start_selection(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.page_words.is_empty() {
            return;
        }
        let Some((x, y)) = self.page_point(event.position) else {
            return;
        };
        let Some(page) = &self.page else {
            return;
        };
        let chars = papers::selection::flatten(&self.page_words);
        let Some(index) = papers::selection::nearest(&chars, x / page.width, y / page.height)
        else {
            return;
        };
        self.selection = None;
        self.selection_drag = Some((index, index));
        cx.notify();
    }

    fn drag_selection(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((x0, y0, _, _)) = self.box_drag {
            let Some((x, y)) = self.page_point(event.position) else {
                return;
            };
            let Some(page) = &self.page else {
                return;
            };
            let next = (x0, y0, x / page.width, y / page.height);
            if self.box_drag != Some(next) {
                self.box_drag = Some(next);
                cx.notify();
            }
            return;
        }
        let Some((start, _)) = self.selection_drag else {
            return;
        };
        if self.page_words.is_empty() {
            return;
        }
        let Some((x, y)) = self.page_point(event.position) else {
            return;
        };
        let Some(page) = &self.page else {
            return;
        };
        let chars = papers::selection::flatten(&self.page_words);
        let Some(index) = papers::selection::nearest(&chars, x / page.width, y / page.height)
        else {
            return;
        };
        let next = (start, index);
        if self.selection_drag != Some(next) {
            self.selection_drag = Some(next);
            cx.notify();
        }
    }

    fn finish_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((x0, y0, x1, y1)) = self.box_drag.take() {
            if self.page_words.is_empty() || (x0 - x1).abs() < 0.002 || (y0 - y1).abs() < 0.002 {
                cx.notify();
                return;
            }
            let chars = papers::selection::flatten(&self.page_words);
            let (text, rects) = papers::selection::boxed(&chars, x0, y0, x1, y1);
            if text.trim().is_empty() {
                cx.notify();
                return;
            }
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_value("", window, cx);
                state
            });
            state.update(cx, |state, cx| state.focus(window, cx));
            self.comment_editor = Some(state);
            self.selection = Some(PageSelection {
                page: self.page_index,
                start: 0,
                end: 0,
                text,
                rects,
            });
            cx.notify();
            return;
        }
        let Some((start, end)) = self.selection_drag.take() else {
            return;
        };
        if start == end || self.page_words.is_empty() {
            cx.notify();
            return;
        }
        let chars = papers::selection::flatten(&self.page_words);
        let (text, rects) = papers::selection::range(&chars, start, end);
        if text.trim().is_empty() {
            cx.notify();
            return;
        }
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_value("", window, cx);
            state
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        self.comment_editor = Some(state);
        self.selection = Some(PageSelection {
            page: self.page_index,
            start: start.min(end),
            end: start.max(end),
            text,
            rects,
        });
        cx.notify();
    }

    fn cancel_selection(&mut self, cx: &mut Context<Self>) {
        self.selection = None;
        self.selection_drag = None;
        self.box_drag = None;
        self.comment_editor = None;
        self.comment_subscription = None;
        cx.notify();
    }

    fn mark_orphans_on_page(&mut self) {
        let text: String = self
            .page_words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<String>()
            .chars()
            .filter(|character| !character.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        for note in self
            .notes
            .iter_mut()
            .filter(|note| note.page == self.page_index)
        {
            let needle: String = note
                .quote
                .chars()
                .filter(|character| !character.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            if !needle.is_empty() {
                note.orphaned = !text.contains(&needle);
            }
        }
    }

    /// Search other pages for annotations whose quote moved after a recompile.
    fn relocate_notes(&mut self, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        if self.page_count == 0 {
            return;
        }
        let notes = self.notes.clone();
        let pages = self.page_count;
        cx.spawn(async move |this, cx| {
            let relocated = cx
                .background_executor()
                .spawn(async move {
                    let mut moved = Vec::new();
                    for note in notes {
                        if note.quote.trim().is_empty() {
                            continue;
                        }
                        let found = (0..pages).find_map(|page| {
                            if page == note.page {
                                return None;
                            }
                            pdf::find_quote(&pdf, page, &note.quote)
                                .ok()
                                .filter(|words| !words.is_empty())
                                .map(|words| (page, words))
                        });
                        if let Some((page, words)) = found {
                            moved.push((note.id, page, words));
                        }
                    }
                    moved
                })
                .await;
            if relocated.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for (id, page, words) in relocated {
                    if let Some(note) = this.notes.iter_mut().find(|note| note.id == id) {
                        note.page = page;
                        note.orphaned = false;
                        note.rects = words
                            .iter()
                            .map(|word| papers::annotations::NoteRect {
                                x: word.x,
                                y: word.y,
                                w: word.w,
                                h: word.h,
                            })
                            .collect();
                    }
                }
                let _ = papers::annotations::save(&this.tex_path, &this.notes);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_selection_note(&mut self, attach: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.clone() else {
            return;
        };
        let note = self
            .comment_editor
            .as_ref()
            .map(|editor| editor.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let source_line = self.pdf_path.as_ref().and_then(|_| {
            let rect = selection.rects.first()?;
            let page = self.page.as_ref()?;
            let pdf = self.main_tex.with_extension("pdf");
            papers::inverse_search(
                &self.toolchain,
                &self.dir,
                &pdf,
                selection.page + 1,
                (rect.0 + rect.2 / 2.0) * page.width,
                (rect.1 + rect.3 / 2.0) * page.height,
            )
            .map(|source| source.line)
        });
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let note_entry = papers::annotations::PaperNote {
            id: papers::annotations::next_id(&self.notes),
            page: selection.page,
            quote: selection.text.clone(),
            note: note.clone(),
            rects: selection
                .rects
                .iter()
                .map(|(x, y, w, h)| papers::annotations::NoteRect {
                    x: *x,
                    y: *y,
                    w: *w,
                    h: *h,
                })
                .collect(),
            color: theme::colors().yellow,
            source_line,
            created,
            orphaned: false,
        };
        self.notes.push(note_entry);
        if let Err(error) = papers::annotations::save(&self.tex_path, &self.notes) {
            self.set_status(
                format!(
                    "{}: {error}",
                    tr!("保存批注失败", "Saving annotation failed")
                ),
                cx,
            );
        } else {
            self.set_status(tr!("批注已保存", "Annotation saved").to_string(), cx);
        }
        if attach {
            let mut text = selection.text.clone();
            if !note.is_empty() {
                text.push_str("\n\n");
                text.push_str(&note);
            }
            cx.emit(PaperEvent::AskAi {
                text,
                page: selection.page + 1,
                title: self.document_title.clone(),
                path: self.main_tex.with_extension("pdf"),
            });
        }
        let _ = window;
        self.selection = None;
        self.selection_drag = None;
        self.comment_editor = None;
        self.comment_subscription = None;
        self.notes_panel_open = true;
        cx.notify();
    }

    fn inverse_search(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.show_reference && self.reference.page_index != self.page_index {
            self.reference.page_index = self.page_index;
            self.render_reference(cx);
        }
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
        let offset = papers::line_start_offset(&self.source, hit.line);
        self.focused_block = self
            .rich_blocks
            .iter()
            .position(|block| block.span.start <= offset && block.span.end >= offset);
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
                    .on_children_prepainted({
                        let anchor = self.engine_anchor.clone();
                        move |children: Vec<Bounds<Pixels>>, _, _| {
                            if let Some(bounds) = children.first() {
                                anchor.set(Some((
                                    f32::from(bounds.origin.x),
                                    f32::from(bounds.origin.y),
                                    f32::from(bounds.size.width),
                                )));
                            }
                        }
                    })
                    .child(
                        div()
                            .id("paper-engine")
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(theme::RADIUS_CONTROL))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(if self.engine_menu_open {
                                theme::colors().active
                            } else {
                                theme::colors().panel
                            }))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!("选择编译引擎", "Choose compile engine")))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.engine_menu_open = !this.engine_menu_open;
                                this.layout_menu_open = false;
                                this.insert_menu = None;
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(engine_label),
                            )
                            .child(ui::icon("chevron-down", 8., theme::colors().faint)),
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
        bar = bar.child(
            div()
                .id("paper-layout")
                .h(px(24.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(theme::RADIUS_CONTROL))
                .border_1()
                .border_color(rgb(theme::colors().border))
                .bg(rgb(if self.layout_menu_open {
                    theme::colors().active
                } else {
                    theme::colors().panel
                }))
                .cursor_pointer()
                .tooltip(ui::tooltip(tr!("布局选项", "Layout options")))
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.layout_menu_open = !this.layout_menu_open;
                    this.engine_menu_open = false;
                    this.insert_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(ui::icon("columns", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .text_color(rgb(theme::colors().text))
                        .child(tr!("布局", "Layout")),
                )
                .child(ui::icon("chevron-down", 8., theme::colors().faint)),
        );
        bar
    }

    fn set_view_mode(&mut self, mode: PaperViewMode, cx: &mut Context<Self>) {
        if self.view_mode == mode {
            return;
        }
        self.view_mode = mode;
        self.insert_menu = None;
        if mode == PaperViewMode::Rich {
            self.rebuild_rich(cx);
        }
        cx.notify();
    }

    fn rebuild_rich(&mut self, cx: &mut Context<Self>) {
        self.rich_blocks = tex::parse_blocks(&self.source);
        self.refresh_outline();
        self.revision_plan = papers::revision::plan(
            &self.rich_blocks,
            &self.baseline_blocks,
            &self.source,
            &self.baseline_source,
        );
        if self
            .revision_open
            .is_some_and(|index| index >= self.rich_blocks.len())
        {
            self.revision_open = None;
        }
        self.ensure_math(cx);
    }

    /// Write the document back, merging any edits another tool saved on disk.
    fn push_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let disk = fs::read_to_string(&self.tex_path).unwrap_or_default();
        if disk != self.disk_source && disk != self.source {
            let outcome = papers::merge::merge(&self.disk_source, &self.source, &disk);
            if !outcome.conflicts.is_empty() {
                self.open_merge_session(disk, outcome, cx);
                return;
            }
            self.finish_push(outcome.merged, disk, 0, window, cx);
        } else {
            self.finish_push(self.source.clone(), disk, 0, window, cx);
        }
    }

    /// Reflow prose to one sentence per line, then save and refresh the PDF.
    fn tidy_tex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tidied = papers::tidy::tidy(&self.source);
        if tidied == self.source {
            self.set_status(
                tr!("已经是一句一行", "Already one sentence per line").to_string(),
                cx,
            );
            return;
        }
        self.replace_source_range(0, self.source.len(), &tidied, window, cx);
        self.save(cx);
        self.compile(cx);
    }

    fn open_merge_session(
        &mut self,
        theirs: String,
        outcome: papers::merge::MergeOutcome,
        cx: &mut Context<Self>,
    ) {
        let choices = vec![papers::merge::Resolution::Ours; outcome.conflicts.len()];
        self.merge_session = Some(MergeSession {
            theirs,
            outcome,
            choices,
            manual_editor: None,
            manual_subscription: None,
        });
        cx.notify();
    }

    fn finish_push(
        &mut self,
        merged: String,
        expected_disk: String,
        attempt: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disk = fs::read_to_string(&self.tex_path).unwrap_or_default();
        if attempt < 2 && disk != expected_disk && disk != merged {
            let outcome = papers::merge::merge(&self.disk_source, &merged, &disk);
            if !outcome.conflicts.is_empty() {
                self.open_merge_session(disk, outcome, cx);
                return;
            }
            return self.finish_push(outcome.merged, disk, attempt + 1, window, cx);
        }
        if let Err(error) = fs::write(&self.tex_path, &merged) {
            let message = format!("{}: {error}", tr!("保存失败", "Save failed"));
            self.save_error = Some(message.clone());
            cx.emit(PaperEvent::Error(message));
            cx.notify();
            return;
        }
        let changed = self
            .revision_plan
            .blocks
            .iter()
            .filter(|entry| entry.is_some())
            .count();
        let added: usize = self
            .revision_plan
            .blocks
            .iter()
            .flatten()
            .map(|entry| entry.added)
            .sum();
        let removed: usize = self
            .revision_plan
            .blocks
            .iter()
            .flatten()
            .map(|entry| entry.removed)
            .sum();
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let entry =
            format!("## {stamp} 推送\n\n- 修订段落：{changed}\n- 字符：+{added} −{removed}\n");
        let _ = papers::history::append(&self.dir, &entry);
        if self.history_panel_open {
            self.history_lines = papers::history::recent(&self.dir, 160);
        }
        self.source = merged.clone();
        self.disk_source = merged.clone();
        self.baseline_source = merged.clone();
        self.baseline_blocks = tex::parse_blocks(&self.baseline_source);
        self.dirty = false;
        self.save_error = None;
        self.revision_open = None;
        self.merge_session = None;
        self.editor
            .update(cx, |editor, cx| editor.set_value(merged, window, cx));
        self.rebuild_rich(cx);
        self.compile(cx);
        cx.notify();
    }

    fn set_merge_choice(
        &mut self,
        index: usize,
        resolution: papers::merge::Resolution,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = &mut self.merge_session {
            if let Some(choice) = session.choices.get_mut(index) {
                *choice = resolution;
            }
        }
        cx.notify();
    }

    fn toggle_merge_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, has_editor)) = self.merge_session.as_ref().map(|session| {
            (
                session.outcome.merged.clone(),
                session.manual_editor.is_some(),
            )
        }) else {
            return;
        };
        if has_editor {
            if let Some(session) = &mut self.merge_session {
                session.manual_editor = None;
                session.manual_subscription = None;
            }
        } else {
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_value(text, window, cx);
                state
            });
            state.update(cx, |state, cx| state.focus(window, cx));
            let subscription = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            if let Some(session) = &mut self.merge_session {
                session.manual_editor = Some(state);
                session.manual_subscription = Some(subscription);
            }
        }
        cx.notify();
    }

    fn apply_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.merge_session else {
            return;
        };
        let merged = match &session.manual_editor {
            Some(editor) => editor.read(cx).value().to_string(),
            None => papers::merge::resolve(
                &session.outcome.merged,
                &session.outcome.conflicts,
                &session.choices,
            ),
        };
        let theirs = session.theirs.clone();
        self.finish_push(merged, theirs, 0, window, cx);
    }

    fn dismiss_merge(&mut self, cx: &mut Context<Self>) {
        self.merge_session = None;
        cx.notify();
    }

    fn ensure_math(&mut self, cx: &mut Context<Self>) {
        let mut requests: Vec<(String, String, bool)> = Vec::new();
        let mut keys = HashSet::new();
        for block in &self.rich_blocks {
            match &block.kind {
                BlockKind::Paragraph { runs } => collect_math(runs, &mut requests, &mut keys),
                BlockKind::Section { title, .. } => collect_math(title, &mut requests, &mut keys),
                BlockKind::DisplayMath { latex, .. } => {
                    push_math(latex, true, &mut requests, &mut keys);
                }
                BlockKind::List { items, .. } => {
                    for item in items {
                        collect_math(item, &mut requests, &mut keys);
                    }
                }
                BlockKind::Figure {
                    caption: Some(caption),
                    ..
                }
                | BlockKind::Table {
                    caption: Some(caption),
                    ..
                } => collect_math(caption, &mut requests, &mut keys),
                _ => {}
            }
        }
        let mut pending = Vec::new();
        for (key, latex, display) in requests {
            if self.math_images.contains_key(&key) || self.math_pending.contains(&key) {
                continue;
            }
            self.math_pending.insert(key.clone());
            pending.push((key, latex, display));
        }
        if pending.is_empty() {
            return;
        }
        let color = theme::colors().text;
        self.math_task = Some(cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    pending
                        .into_iter()
                        .map(|(key, latex, display)| {
                            (key, papers::math::render_math(&latex, display, color))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for (key, image) in results {
                    this.math_pending.remove(&key);
                    this.math_images.insert(key, image);
                }
                cx.notify();
            });
        }));
    }

    /// Shift-double-click a rich block to locate it in the PDF.
    fn jump_block_to_pdf(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(block) = self.rich_blocks.get(index) else {
            return;
        };
        let line = self.source[..block.span.start.min(self.source.len())]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        let Some(pdf) = self.pdf_path.clone() else {
            self.set_status(
                tr!("还没有 PDF，请先编译", "No PDF yet — compile first").to_string(),
                cx,
            );
            return;
        };
        match papers::forward_search(&self.toolchain, &self.dir, &pdf, &self.tex_path, line, 0) {
            Some(hit) => {
                self.page_index =
                    (hit.page.saturating_sub(1)).min(self.page_count.saturating_sub(1));
                self.render_page(cx);
                cx.notify();
            }
            None => self.set_status(
                tr!("SyncTeX 未找到对应页", "SyncTeX found no page").to_string(),
                cx,
            ),
        }
    }

    /// Turn a rich block into an inline source editor. The draft keeps the
    /// block's raw LaTeX so every edit maps back to the document without a
    /// lossy rich-text round trip.
    fn begin_block_edit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(block) = self.rich_blocks.get(index) else {
            return;
        };
        if matches!(
            block.kind,
            BlockKind::Preamble | BlockKind::Comment | BlockKind::Command { .. }
        ) {
            return;
        }
        let source = block.source(&self.source).to_string();
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_value(source, window, cx);
            state
        });
        let subscription = cx.subscribe(&state, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.save_error = None;
                cx.notify();
            }
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        self.block_editor = Some(state);
        self.block_editor_subscription = Some(subscription);
        self.editing_block = Some(index);
        cx.notify();
    }

    fn cancel_block_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_block = None;
        self.block_editor = None;
        self.block_editor_subscription = None;
        self.insert_menu = None;
        cx.notify();
    }

    fn commit_block_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(index), Some(editor)) = (self.editing_block, self.block_editor.clone()) else {
            return;
        };
        let value = editor.read(cx).value().to_string();
        let Some(block) = self.rich_blocks.get(index).cloned() else {
            self.cancel_block_edit(cx);
            return;
        };
        self.editing_block = None;
        self.block_editor = None;
        self.block_editor_subscription = None;
        self.replace_source_range(block.span.start, block.span.end, &value, window, cx);
    }

    /// Apply a source replacement from the rich view, then mirror it into the
    /// code editor so both modes stay on the same document.
    fn replace_source_range(
        &mut self,
        start: usize,
        end: usize,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = clamp_boundary(&self.source, start);
        let end = clamp_boundary(&self.source, end.max(start));
        self.source.replace_range(start..end, replacement);
        let source = self.source.clone();
        self.editor
            .update(cx, |editor, cx| editor.set_value(source, window, cx));
        self.dirty = true;
        self.save_error = None;
        self.rebuild_rich(cx);
        cx.notify();
    }

    fn split_block_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(index), Some(editor)) = (self.editing_block, self.block_editor.clone()) else {
            return;
        };
        let value = editor.read(cx).value().to_string();
        let position = editor.read(cx).cursor_position();
        let offset =
            line_column_offset(&value, position.line as usize, position.character as usize);
        let (before, after) = value.split_at(offset.min(value.len()));
        let replacement = format!("{}\n\n{}", before.trim_end(), after.trim_start());
        let Some(block) = self.rich_blocks.get(index).cloned() else {
            return;
        };
        self.editing_block = None;
        self.block_editor = None;
        self.block_editor_subscription = None;
        self.replace_source_range(block.span.start, block.span.end, &replacement, window, cx);
    }

    fn merge_block_with_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(index), Some(editor)) = (self.editing_block, self.block_editor.clone()) else {
            return;
        };
        let value = editor.read(cx).value().to_string();
        let Some(current) = self.rich_blocks.get(index).cloned() else {
            return;
        };
        let Some(next) = self.rich_blocks.get(index + 1).cloned() else {
            return;
        };
        if matches!(next.kind, BlockKind::Preamble | BlockKind::Command { .. }) {
            return;
        }
        let next_text = next.source(&self.source).trim().to_string();
        let joined = format!("{} {}", value.trim_end(), next_text);
        self.editing_block = None;
        self.block_editor = None;
        self.block_editor_subscription = None;
        self.replace_source_range(current.span.start, next.span.end, &joined, window, cx);
    }

    fn merge_block_with_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(index), Some(editor)) = (self.editing_block, self.block_editor.clone()) else {
            return;
        };
        if index == 0 {
            return;
        }
        let value = editor.read(cx).value().to_string();
        let Some(previous) = self.rich_blocks.get(index - 1).cloned() else {
            return;
        };
        let Some(current) = self.rich_blocks.get(index).cloned() else {
            return;
        };
        if matches!(
            previous.kind,
            BlockKind::Preamble | BlockKind::Command { .. }
        ) {
            return;
        }
        let previous_text = previous.source(&self.source).trim_end().to_string();
        let joined = format!("{} {}", previous_text, value.trim_start());
        self.editing_block = None;
        self.block_editor = None;
        self.block_editor_subscription = None;
        self.replace_source_range(previous.span.start, current.span.end, &joined, window, cx);
    }

    /// Enter at the end of a heading starts the paragraph below it.
    fn enter_after_heading(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Some(index), Some(editor)) = (self.editing_block, self.block_editor.clone()) else {
            return false;
        };
        if !matches!(
            self.rich_blocks.get(index).map(|block| &block.kind),
            Some(BlockKind::Section { .. })
        ) {
            return false;
        }
        let value = editor.read(cx).value().to_string();
        let position = editor.read(cx).cursor_position();
        let lines: Vec<&str> = value.split('\n').collect();
        let last = lines.len().saturating_sub(1);
        let at_end = position.line as usize == last
            && position.character as usize
                >= lines
                    .get(last)
                    .map(|line| line.chars().count())
                    .unwrap_or(0);
        if !at_end {
            return false;
        }
        self.commit_block_edit(window, cx);
        self.insert_paragraph(Some(index), window, cx);
        true
    }

    fn wrap_block_selection(
        &mut self,
        prefix: &str,
        suffix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.block_editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let selected = editor.selected_value().to_string();
            let text = format!("{prefix}{selected}{suffix}");
            editor.replace(text, window, cx);
        });
        cx.notify();
    }

    fn latex_target_selection(&self, target: LatexInsertTarget, cx: &gpui::App) -> String {
        match target {
            LatexInsertTarget::Source => self.editor.read(cx).selected_value().to_string(),
            LatexInsertTarget::Block => self
                .block_editor
                .as_ref()
                .map(|editor| editor.read(cx).selected_value().to_string())
                .unwrap_or_default(),
        }
    }

    fn insert_latex(
        &mut self,
        target: LatexInsertTarget,
        insert: LatexInsert,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.latex_target_selection(target, cx);
        let template = insert.template(&selected);
        self.write_latex_template(target, template, window, cx);
    }

    fn insert_latex_symbol(
        &mut self,
        target: LatexInsertTarget,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A symbol button is useful even outside math mode, so wrap the
        // command in inline math and leave the caret inside it.
        let template = format!("${command}{SNIPPET_CARET}$");
        self.write_latex_template(target, template, window, cx);
    }

    fn insert_latex_citation(
        &mut self,
        target: LatexInsertTarget,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let template = format!("\\cite{{{key}}}{SNIPPET_CARET}");
        self.write_latex_template(target, template, window, cx);
    }

    fn write_latex_template(
        &mut self,
        target: LatexInsertTarget,
        template: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_menu = None;
        match target {
            LatexInsertTarget::Source => {
                let editor = self.editor.clone();
                editor.update(cx, |editor, cx| {
                    write_editor_snippet(editor, &template, window, cx);
                });
            }
            LatexInsertTarget::Block => {
                let Some(editor) = self.block_editor.clone() else {
                    cx.notify();
                    return;
                };
                editor.update(cx, |editor, cx| {
                    write_textarea_snippet(editor, &template, window, cx);
                });
            }
        }
        cx.notify();
    }

    fn open_insert_menu(
        &mut self,
        kind: InsertMenuKind,
        target: LatexInsertTarget,
        cx: &mut Context<Self>,
    ) {
        if self.insert_menu == Some(kind) {
            self.insert_menu = None;
        } else {
            if kind == InsertMenuKind::Citations {
                self.citation_keys = collect_citation_keys(&self.dir, &self.source);
            }
            self.insert_menu = Some(kind);
            self.insert_target = target;
        }
        self.engine_menu_open = false;
        self.layout_menu_open = false;
        cx.notify();
    }

    fn merge_previous_at_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.block_editor.clone() else {
            return;
        };
        let position = editor.read(cx).cursor_position();
        if position.line == 0 && position.character == 0 {
            self.merge_block_with_previous(window, cx);
        }
    }

    fn merge_next_at_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.block_editor.clone() else {
            return;
        };
        let value = editor.read(cx).value().to_string();
        let position = editor.read(cx).cursor_position();
        let offset =
            line_column_offset(&value, position.line as usize, position.character as usize);
        if offset >= value.len() {
            self.merge_block_with_next(window, cx);
        }
    }

    /// Insert an editable paragraph after `after` (or before `\end{document}`).
    fn insert_paragraph(
        &mut self,
        after: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = after
            .and_then(|index| self.rich_blocks.get(index))
            .map(|block| block.span.end)
            .unwrap_or_else(|| {
                self.source
                    .find("\\end{document}")
                    .unwrap_or(self.source.len())
            });
        self.replace_source_range(position, position, "\n\n\\noindent\n\n", window, cx);
        let marker = position + 2;
        let target = self
            .rich_blocks
            .iter()
            .position(|block| {
                block.span.start <= marker
                    && block.span.end >= marker
                    && matches!(block.kind, BlockKind::Paragraph { .. })
            })
            .or_else(|| {
                self.rich_blocks
                    .iter()
                    .position(|block| matches!(block.kind, BlockKind::Paragraph { .. }))
            });
        if let Some(target) = target {
            self.begin_block_edit(target, window, cx);
        }
    }

    fn paragraph_number(&self, index: usize) -> usize {
        let mut number = 0;
        for (position, block) in self.rich_blocks.iter().enumerate() {
            if matches!(block.kind, BlockKind::Paragraph { .. }) {
                number += 1;
            }
            if position == index {
                break;
            }
        }
        number.max(1)
    }

    fn revision_badge(
        &self,
        index: usize,
        revision: &papers::revision::BlockRevision,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let number = matches!(
            self.rich_blocks.get(index).map(|block| &block.kind),
            Some(BlockKind::Paragraph { .. })
        )
        .then(|| circled(self.paragraph_number(index)));
        let label = match self.revision_view {
            RevisionView::Off => String::new(),
            RevisionView::Compact => number.unwrap_or_default(),
            RevisionView::All => {
                if revision.formatting_only {
                    format!("{} Aa", number.unwrap_or_default())
                } else if revision.removed == 0 && revision.added > 0 {
                    format!("{} +{}", number.unwrap_or_default(), revision.added)
                } else {
                    let merged = self
                        .revision_plan
                        .deleted
                        .iter()
                        .any(|(before, _)| *before == index);
                    format!(
                        "{} −{} +{}{}",
                        number.unwrap_or_default(),
                        revision.removed,
                        revision.added,
                        if merged { " ¶" } else { "" }
                    )
                }
            }
        };
        let open = self.revision_open == Some(index);
        div()
            .id(ElementId::Name(format!("paper-revision-{index}").into()))
            .flex_shrink_0()
            .h(px(18.))
            .px(px(6.))
            .flex()
            .items_center()
            .rounded(px(theme::RADIUS_CHIP))
            .cursor_pointer()
            .bg(rgb(if open {
                theme::colors().selection
            } else {
                theme::colors().panel_alt
            }))
            .when(open, |chip| {
                chip.hover(|style| style.bg(rgb(theme::colors().selection)))
            })
            .when(!open, |chip| {
                chip.hover(|style| style.bg(rgb(theme::colors().hover)))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.revision_open = (this.revision_open != Some(index)).then_some(index);
                cx.notify();
            }))
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(theme::ui_text(8.))
                    .text_color(rgb(theme::colors().muted))
                    .child(label),
            )
    }

    fn baseline_text(&self, revision: &papers::revision::BlockRevision) -> String {
        self.baseline_blocks
            .get(revision.baseline)
            .map(|block| block.source(&self.baseline_source).to_string())
            .unwrap_or_default()
    }

    fn revision_detail_card(
        &self,
        index: usize,
        revision: &papers::revision::BlockRevision,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .w_full()
            .mb(px(10.))
            .p(px(9.))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(theme::RADIUS_CONTROL))
            .bg(rgb(theme::colors().warning_bg))
            .border_1()
            .border_color(rgb(theme::colors().warning_border))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(if revision.formatting_only {
                                tr!("仅格式变化", "Formatting only").to_string()
                            } else {
                                tr!(
                                    format!("−{} +{} 字符", revision.removed, revision.added),
                                    format!("−{} +{} characters", revision.removed, revision.added)
                                )
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-revision-revert")
                            .h(px(19.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .bg(rgb(theme::colors().panel))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.revert_block(index, window, cx)
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().red))
                                    .child(tr!("还原此段", "Revert paragraph")),
                            ),
                    ),
            )
            .child({
                let baseline = self.baseline_text(revision);
                let current = self
                    .rich_blocks
                    .get(index)
                    .map(|block| block.source(&self.source).to_string())
                    .unwrap_or_default();
                let hunks = papers::revision::hunks(&baseline, &current);
                let mut list = div().w_full().flex().flex_col().gap_1();
                for (hunk_index, hunk) in hunks.iter().take(8).enumerate() {
                    let before: String = hunk.before.chars().take(60).collect();
                    let after: String = hunk.after.chars().take(60).collect();
                    list = list.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .font_family(theme::MONO)
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(format!("−{}  +{}", before.trim(), after.trim())),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("paper-revert-hunk-{index}-{hunk_index}").into(),
                                    ))
                                    .h(px(18.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.revert_revision_hunk(index, hunk_index, window, cx)
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.))
                                            .text_color(rgb(theme::colors().red))
                                            .child(tr!("还原", "Revert")),
                                    ),
                            ),
                    );
                }
                list
            })
            .child(
                div()
                    .id(ElementId::Name(
                        format!("paper-revision-source-{index}").into(),
                    ))
                    .w_full()
                    .max_h(px(120.))
                    .overflow_y_scroll()
                    .font_family(theme::MONO)
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().muted))
                    .child(self.baseline_text(revision)),
            )
    }

    fn deleted_revision_card(
        &self,
        revision: &papers::revision::BlockRevision,
        cx: &mut Context<Self>,
    ) -> Div {
        let before = self
            .revision_plan
            .deleted
            .iter()
            .find(|(_, value)| value == revision)
            .map(|(before, _)| *before)
            .unwrap_or(0);
        let baseline_index = revision.baseline;
        div()
            .w_full()
            .mb(px(8.))
            .p(px(8.))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(theme::RADIUS_CONTROL))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .bg(rgb(theme::colors().panel_alt))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("已删除的段落", "Deleted paragraph")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(ElementId::Name(format!("paper-restore-{before}").into()))
                            .h(px(18.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.restore_deleted_block(baseline_index, before, window, cx)
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("恢复", "Restore")),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(theme::colors().faint))
                    .child(self.baseline_text(revision)),
            )
    }

    fn revert_revision_hunk(
        &mut self,
        index: usize,
        hunk_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.rich_blocks.get(index).cloned() else {
            return;
        };
        let Some(revision) = self.revision_plan.blocks.get(index).and_then(Clone::clone) else {
            return;
        };
        let baseline = self.baseline_text(&revision);
        let current = block.source(&self.source).to_string();
        let hunks = papers::revision::hunks(&baseline, &current);
        let Some(hunk) = hunks.get(hunk_index) else {
            return;
        };
        let reverted = papers::revision::revert_hunk(&current, &baseline, hunk);
        self.replace_source_range(block.span.start, block.span.end, &reverted, window, cx);
    }

    fn revert_block(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(block) = self.rich_blocks.get(index).cloned() else {
            return;
        };
        let Some(revision) = self.revision_plan.blocks.get(index).and_then(Clone::clone) else {
            return;
        };
        let text = self.baseline_text(&revision);
        self.revision_open = None;
        self.replace_source_range(block.span.start, block.span.end, &text, window, cx);
    }

    fn restore_deleted_block(
        &mut self,
        baseline_index: usize,
        before: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.baseline_blocks.get(baseline_index) else {
            return;
        };
        let text = format!(
            "{}

",
            block.source(&self.baseline_source).trim()
        );
        let position = self
            .rich_blocks
            .get(before)
            .map(|block| block.span.start)
            .unwrap_or_else(|| {
                self.source
                    .find("\\end{document}")
                    .unwrap_or(self.source.len())
            });
        self.replace_source_range(position, position, &text, window, cx);
    }

    fn insert_between_button(&self, after: usize, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .h(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id(ElementId::Name(format!("paper-insert-{after}").into()))
                    .h(px(12.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_CHIP))
                    .cursor_pointer()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .hover(|style| {
                        style
                            .bg(rgb(theme::colors().hover))
                            .text_color(rgb(theme::colors().accent))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_paragraph(Some(after), window, cx)
                    }))
                    .child("+"),
            )
    }

    /// The Overleaf-style insert row that sits directly above a LaTeX editing
    /// surface. Each button writes at the caret; formatting buttons wrap the
    /// selection instead of replacing it.
    fn latex_insert_bar(&self, target: LatexInsertTarget, cx: &mut Context<Self>) -> Div {
        let text = theme::colors().text;
        let mut bar = div()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(1.))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .bg(rgb(theme::colors().panel));

        let mut bold_font = theme::sans_font();
        bold_font.weight = theme::semibold();
        let mut italic_font = theme::sans_font();
        italic_font.style = gpui::FontStyle::Italic;
        italic_font.weight = theme::medium();

        bar = bar
            .child(
                self.latex_insert_button(
                    "bold",
                    target,
                    LatexInsert::Bold,
                    tr!("加粗 (⌘/Ctrl+B)", "Bold (⌘/Ctrl+B)").to_string(),
                    div()
                        .font(bold_font)
                        .text_size(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().text_strong))
                        .child("B")
                        .into_any_element(),
                    cx,
                ),
            )
            .child(
                self.latex_insert_button(
                    "italic",
                    target,
                    LatexInsert::Italic,
                    tr!("斜体 (⌘/Ctrl+I)", "Italic (⌘/Ctrl+I)").to_string(),
                    div()
                        .font(italic_font)
                        .text_size(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().text_strong))
                        .child("I")
                        .into_any_element(),
                    cx,
                ),
            )
            .child(latex_toolbar_separator())
            .child(
                self.latex_insert_button(
                    "math",
                    target,
                    LatexInsert::Math,
                    tr!("行内公式 (⌘/Ctrl+M)", "Inline math (⌘/Ctrl+M)").to_string(),
                    div()
                        .font_family(theme::MONO)
                        .text_size(theme::ui_text(13.5))
                        .text_color(rgb(text))
                        .child("∑")
                        .into_any_element(),
                    cx,
                ),
            )
            .child(
                self.latex_menu_button(
                    "symbols",
                    target,
                    InsertMenuKind::Symbols,
                    self.symbol_anchor.clone(),
                    tr!("插入数学符号", "Insert math symbol").to_string(),
                    div()
                        .font_family(theme::MONO)
                        .text_size(theme::ui_text(14.))
                        .text_color(rgb(text))
                        .child("Ω")
                        .into_any_element(),
                    cx,
                ),
            )
            .child(latex_toolbar_separator())
            .child(self.latex_insert_button(
                "link",
                target,
                LatexInsert::Link,
                LatexInsert::Link.label().to_string(),
                ui::icon("link", 14., text).into_any_element(),
                cx,
            ))
            .child(self.latex_insert_button(
                "comment",
                target,
                LatexInsert::Comment,
                LatexInsert::Comment.label().to_string(),
                ui::icon("message-plus", 14., text).into_any_element(),
                cx,
            ))
            .child(self.latex_insert_button(
                "label",
                target,
                LatexInsert::Label,
                LatexInsert::Label.label().to_string(),
                ui::icon("tag", 14., text).into_any_element(),
                cx,
            ))
            .child(latex_toolbar_separator())
            .child(self.latex_menu_button(
                "citation",
                target,
                InsertMenuKind::Citations,
                self.citation_anchor.clone(),
                tr!("插入引用", "Insert citation").to_string(),
                ui::icon("book-open", 14., text).into_any_element(),
                cx,
            ))
            .child(self.latex_insert_button(
                "figure",
                target,
                LatexInsert::Figure,
                LatexInsert::Figure.label().to_string(),
                ui::icon("image-plus", 14., text).into_any_element(),
                cx,
            ))
            .child(self.latex_insert_button(
                "table",
                target,
                LatexInsert::Table,
                LatexInsert::Table.label().to_string(),
                ui::icon("table", 14., text).into_any_element(),
                cx,
            ));
        bar
    }

    fn latex_insert_button(
        &self,
        id: &str,
        target: LatexInsertTarget,
        insert: LatexInsert,
        tooltip: String,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(ElementId::Name(format!("paper-latex-{id}").into()))
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .cursor_pointer()
            .tooltip(ui::tooltip(tooltip))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.insert_latex(target, insert, window, cx);
            }))
            .child(content)
    }

    fn latex_menu_button(
        &self,
        id: &str,
        target: LatexInsertTarget,
        kind: InsertMenuKind,
        anchor: Rc<Cell<Option<(f32, f32, f32)>>>,
        tooltip: String,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .on_children_prepainted(move |children: Vec<Bounds<Pixels>>, _, _| {
                if let Some(bounds) = children.first() {
                    anchor.set(Some((
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                    )));
                }
            })
            .child(
                div()
                    .id(ElementId::Name(format!("paper-latex-{id}").into()))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tooltip))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_insert_menu(kind, target, cx);
                    }))
                    .child(content),
            )
    }

    fn block_editor_card(&self, index: usize, block: &TexBlock, cx: &mut Context<Self>) -> Div {
        let label = match &block.kind {
            BlockKind::Section { .. } => tr!("编辑标题", "Edit heading"),
            BlockKind::DisplayMath { .. } => tr!("编辑公式", "Edit formula"),
            BlockKind::Figure { .. } => tr!("编辑图片", "Edit figure"),
            BlockKind::Table { .. } => tr!("编辑表格", "Edit table"),
            BlockKind::List { .. } => tr!("编辑列表", "Edit list"),
            _ => tr!("编辑段落", "Edit paragraph"),
        };
        let mut actions = div().flex().items_center().gap_1();
        if index > 0 {
            actions = actions.child(self.editor_action(
                "merge-prev",
                tr!("与上一段合并", "Merge up"),
                cx.listener(|this, _, window, cx| this.merge_block_with_previous(window, cx)),
            ));
        }
        actions = actions
            .child(self.editor_action(
                "split",
                tr!("在光标处拆分", "Split at caret"),
                cx.listener(|this, _, window, cx| this.split_block_at_cursor(window, cx)),
            ))
            .child(self.editor_action(
                "merge-next",
                tr!("与下一段合并", "Merge down"),
                cx.listener(|this, _, window, cx| this.merge_block_with_next(window, cx)),
            ))
            .child(self.editor_action(
                "cancel",
                tr!("取消", "Cancel"),
                cx.listener(|this, _, _, cx| this.cancel_block_edit(cx)),
            ))
            .child(
                div()
                    .id("paper-block-save")
                    .h(px(20.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_CHIP))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, window, cx| this.commit_block_edit(window, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("保存", "Save")),
                    ),
            );
        let mut card = div().w_full().flex().flex_col().gap_1().py(px(8.)).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().muted))
                        .child(label),
                )
                .child(div().flex_1())
                .child(actions),
        );
        card = card.child(self.latex_insert_bar(LatexInsertTarget::Block, cx));
        if let Some(editor) = &self.block_editor {
            card = card.child(
                div()
                    .w_full()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .bg(rgb(theme::colors().panel))
                    .p(px(6.))
                    .child(
                        Textarea::new(editor)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .min_h(px(72.))
                            .font_family(theme::MONO)
                            .text_size(theme::ui_text(10.5)),
                    ),
            );
        }
        card.child(
            div()
                .text_size(theme::ui_text(8.))
                .text_color(rgb(theme::colors().faint))
                .child(tr!(
                    "⌘/Ctrl + Enter 保存 · Esc 取消",
                    "⌘/Ctrl + Enter saves · Esc cancels"
                )),
        )
    }

    fn editor_action(
        &self,
        id: &str,
        label: &'static str,
        listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(ElementId::Name(format!("paper-editor-{id}").into()))
            .h(px(20.))
            .px(px(7.))
            .flex()
            .items_center()
            .rounded(px(theme::RADIUS_CHIP))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(listener)
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(label),
            )
    }

    fn pdf_area(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let split = self.pdf_split;
        div()
            .on_children_prepainted({
                let width = self.pdf_area_width.clone();
                move |children: Vec<Bounds<Pixels>>, _, _| {
                    let total: f32 = children
                        .iter()
                        .map(|bounds| f32::from(bounds.size.width))
                        .sum();
                    if total > 120.0 {
                        width.set(total);
                    }
                }
            })
            .id("paper-pdf-area")
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.update_pdf_split(f32::from(event.position.x), cx);
            }))
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .child(self.reference_pane(split, cx))
            .child(self.pdf_divider(cx))
            .child(self.preview_pane(PreviewSizing::Flex, cx))
    }

    fn update_pdf_split(&mut self, position_x: f32, cx: &mut Context<Self>) {
        let Some((start_x, start_split)) = self.pdf_drag else {
            return;
        };
        let total = self.pdf_area_width.get();
        if total <= 1.0 {
            return;
        }
        let delta = (position_x - start_x) / total;
        self.pdf_split = (start_split + delta).clamp(0.18, 0.82);
        cx.notify();
    }

    fn update_notes_resize(&mut self, position_x: f32, cx: &mut Context<Self>) {
        let Some((start_x, start_width)) = self.notes_drag else {
            return;
        };
        let delta = position_x - start_x;
        self.notes_panel_width = (start_width - delta).clamp(220.0, 520.0);
        cx.notify();
    }

    fn pdf_divider(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("paper-pdf-divider")
            .occlude()
            .w(px(6.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .flex()
            .items_center()
            .justify_center()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.pdf_drag = Some((f32::from(event.position.x), this.pdf_split));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.update_pdf_split(f32::from(event.position.x), cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pdf_drag = None;
                    this.save_paper_view_prefs();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(28.))
                    .rounded_full()
                    .bg(rgb(theme::colors().border_soft)),
            )
    }

    fn reference_pane(&mut self, split: f32, cx: &mut Context<Self>) -> Div {
        let page_label = if self.page_count == 0 {
            tr!("无预览", "No preview").to_string()
        } else {
            format!("{} / {}", self.reference.page_index + 1, self.page_count)
        };
        let zoom_label = format!("{:.0}%", self.reference_effective_zoom() * 100.0);
        let mut pane = div()
            .w(relative(split))
            .min_w(px(180.))
            .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| {
                let factor = (1.0 + event.delta).clamp(0.8, 1.25);
                this.reference.fit_width = false;
                this.reference.zoom = (this.reference.zoom * factor).clamp(0.35, 3.0);
                cx.stop_propagation();
                cx.notify();
            }))
            .flex()
            .flex_col()
            .h_full()
            .border_r_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("参考", "Reference")),
                    )
                    .child(
                        div()
                            .id("paper-ref-prev")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.change_reference_page(-1, cx)),
                            )
                            .child(ui::icon("chevron-left", 10., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .text_align(gpui::TextAlign::Center)
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(page_label),
                    )
                    .child(
                        div()
                            .id("paper-ref-next")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.change_reference_page(1, cx)),
                            )
                            .child(ui::icon("chevron-right", 10., theme::colors().muted)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-ref-zoom-out")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reference.fit_width = false;
                                this.reference.zoom =
                                    (this.reference_effective_zoom() / 1.15).clamp(0.35, 3.0);
                                cx.notify();
                            }))
                            .child(ui::icon("minus", 10., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .id("paper-ref-zoom-label")
                            .h(px(20.))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reference.fit_width = false;
                                this.reference.zoom = if this.reference_effective_zoom() > 1.1 {
                                    1.0
                                } else {
                                    1.2
                                };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .font_family(theme::MONO)
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(zoom_label),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-ref-zoom-in")
                            .h(px(20.))
                            .w(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reference.fit_width = false;
                                this.reference.zoom =
                                    (this.reference_effective_zoom() * 1.15).clamp(0.35, 3.0);
                                cx.notify();
                            }))
                            .child(ui::icon("plus", 10., theme::colors().muted)),
                    ),
            );
        let mut body = div()
            .on_children_prepainted({
                let width = self.reference_width.clone();
                move |children: Vec<Bounds<Pixels>>, window, cx| {
                    if let Some(bounds) = children.first() {
                        let measured = f32::from(bounds.size.width);
                        if measured > 60.0 && (width.get() - measured).abs() > 0.5 {
                            width.set(measured);
                            cx.notify(window.current_view());
                        }
                    }
                }
            })
            .id("paper-ref-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_scroll()
            .bg(rgb(theme::colors().panel_alt))
            .py(px(12.));
        if let Some(page) = &self.reference.page {
            let zoom = self.reference_effective_zoom();
            let width = page.width * zoom;
            let height = page.height * zoom;
            let view = div()
                .relative()
                .w(px(width))
                .h(px(height))
                .rounded_sm()
                .overflow_hidden()
                .shadow_lg()
                .bg(rgb(PDF_PAPERS[self.pdf_paper.min(PDF_PAPERS.len() - 1)].1))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.click_count >= 2 {
                            this.sync_primary_to_reference(cx);
                        }
                    }),
                )
                .child(img(page.path.clone()).w(px(width)).h(px(height)));
            body = body.child(
                div()
                    .w_full()
                    .min_w(px(width + 24.))
                    .flex()
                    .justify_center()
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
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().muted))
                            .child(if self.reference.rendering {
                                tr!("正在渲染页面…", "Rendering page…").to_string()
                            } else {
                                tr!("编译后在这里参考 PDF", "Compile to open a reference PDF")
                                    .to_string()
                            }),
                    ),
            );
        }
        pane = pane.child(body);
        pane
    }

    fn editor_pane(&mut self, cx: &mut Context<Self>) -> Div {
        let mut mode_switch = div()
            .h(px(20.))
            .p(px(2.))
            .flex()
            .items_center()
            .gap(px(2.))
            .rounded(px(5.))
            .bg(rgb(theme::colors().panel_alt));
        for mode in [PaperViewMode::Source, PaperViewMode::Rich] {
            let selected = self.view_mode == mode;
            mode_switch = mode_switch.child(
                div()
                    .id(match mode {
                        PaperViewMode::Source => "paper-mode-source",
                        PaperViewMode::Rich => "paper-mode-rich",
                    })
                    .h(px(16.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(if selected {
                        rgb(theme::colors().elevated)
                    } else {
                        rgba(0x00000000)
                    })
                    .when(selected, |button| button.shadow_sm())
                    .hover(|style| style.bg(rgb(theme::colors().elevated)).shadow_sm())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view_mode(mode, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if selected {
                                theme::colors().text_strong
                            } else {
                                theme::colors().muted
                            }))
                            .child(mode.label()),
                    ),
            );
        }

        let editor = Editor::new(&self.editor)
            .appearance(false)
            .bordered(false)
            .w_full()
            .h(relative(1.))
            .font_family(theme::MONO)
            .text_size(theme::ui_text(11.5));
        let mut header = div()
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
            .child(mode_switch)
            .when(self.view_mode == PaperViewMode::Rich, |header| {
                header
                    .child(
                        div()
                            .id("paper-tidy")
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!(
                                "一句一行并刷新 PDF",
                                "One sentence per line, refresh PDF"
                            )))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, window, cx| this.tidy_tex(window, cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("梳理", "Tidy")),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-push-edits")
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!(
                                "写回源文件并重新编译",
                                "Write back and compile"
                            )))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.push_edits(window, cx)),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("推送", "Push")),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-insert-paragraph")
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let after = (!this.rich_blocks.is_empty())
                                    .then(|| this.rich_blocks.len() - 1);
                                this.insert_paragraph(after, window, cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("＋ 段落", "+ Paragraph")),
                            ),
                    )
                    .child({
                        let mut selector = div()
                            .h(px(20.))
                            .p(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().panel_alt));
                        for view in [RevisionView::All, RevisionView::Compact, RevisionView::Off] {
                            let selected = self.revision_view == view;
                            selector = selector.child(
                                div()
                                    .id(match view {
                                        RevisionView::All => "paper-revision-all",
                                        RevisionView::Compact => "paper-revision-compact",
                                        RevisionView::Off => "paper-revision-off",
                                    })
                                    .h(px(16.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .bg(if selected {
                                        rgb(theme::colors().elevated)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .when(selected, |button| button.shadow_sm())
                                    .hover(|style| {
                                        style.bg(rgb(theme::colors().elevated)).shadow_sm()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.revision_view = view;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.))
                                            .text_color(rgb(if selected {
                                                theme::colors().text_strong
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(view.label()),
                                    ),
                            );
                        }
                        selector
                    })
            })
            .when(self.view_mode == PaperViewMode::Source, |header| {
                header.child(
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
                )
            });

        let body = match self.view_mode {
            PaperViewMode::Source => div()
                .flex_1()
                .min_h(px(0.))
                .mx(px(10.))
                .mb(px(10.))
                .flex()
                .flex_col()
                .rounded(px(theme::RADIUS_CONTROL))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .bg(rgb(theme::colors().panel))
                .overflow_hidden()
                .child(self.latex_insert_bar(LatexInsertTarget::Source, cx))
                .child(div().flex_1().min_h(px(0.)).child(editor))
                .into_any_element(),
            PaperViewMode::Rich => self.rich_body(cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(header)
            .child(body)
    }

    fn rich_body(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = div().w_full().max_w(px(760.)).flex().flex_col();
        if self.rich_blocks.is_empty() {
            column = column.child(
                div()
                    .w_full()
                    .py(px(40.))
                    .flex()
                    .justify_center()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("正在解析文档…", "Parsing document…")),
            );
        }
        for (index, block) in self.rich_blocks.iter().enumerate() {
            if matches!(block.kind, BlockKind::Comment) {
                continue;
            }
            if self.revision_view != RevisionView::Off {
                for (before, revision) in &self.revision_plan.deleted {
                    if *before == index {
                        column = column.child(self.deleted_revision_card(revision, cx));
                    }
                }
            }
            if self.editing_block == Some(index) {
                column = column.child(self.block_editor_card(index, block, cx));
                continue;
            }
            let content = div()
                .flex_1()
                .min_w(px(0.))
                .child(self.rich_block(index, block, cx));
            let mut row = div()
                .w_full()
                .flex()
                .items_start()
                .gap_2()
                .when(self.focused_block == Some(index), |row| {
                    row.rounded(px(5.)).bg(rgb(theme::colors().selection))
                })
                .child(content);
            if let Some(revision) = self.revision_plan.blocks.get(index).and_then(Clone::clone) {
                row = row.child(self.revision_badge(index, &revision, cx));
            }
            column = column.child(
                div()
                    .w_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if event.click_count >= 2 {
                                if event.modifiers.shift {
                                    this.jump_block_to_pdf(index, cx);
                                } else {
                                    this.begin_block_edit(index, window, cx);
                                }
                            }
                        }),
                    )
                    .child(row),
            );
            if self.revision_open == Some(index) {
                if let Some(revision) = self.revision_plan.blocks.get(index).and_then(Clone::clone)
                {
                    column = column.child(self.revision_detail_card(index, &revision, cx));
                }
            }
            if self.editing_block.is_none()
                && !matches!(block.kind, BlockKind::Command { .. } | BlockKind::Preamble)
                && index + 1 < self.rich_blocks.len()
            {
                column = column.child(self.insert_between_button(index, cx));
            }
        }
        if self.revision_view != RevisionView::Off {
            for (before, revision) in &self.revision_plan.deleted {
                if *before >= self.rich_blocks.len() {
                    column = column.child(self.deleted_revision_card(revision, cx));
                }
            }
        }
        div()
            .id("paper-rich-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(28.))
                    .py(px(26.))
                    .child(column),
            )
    }

    fn rich_block(&self, index: usize, block: &TexBlock, cx: &mut Context<Self>) -> AnyElement {
        let size = theme::reading_font_size();
        match &block.kind {
            BlockKind::Preamble => div()
                .w_full()
                .pb(px(10.))
                .child(
                    div()
                        .h(px(20.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(theme::RADIUS_CHIP))
                        .bg(rgb(theme::colors().panel_alt))
                        .child(ui::icon("file-text", 10., theme::colors().faint))
                        .child(
                            div()
                                .font_family(theme::MONO)
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().faint))
                                .child(tr!(
                                    format!(
                                        "导言区 · {} 行",
                                        block.source(&self.source).lines().count()
                                    ),
                                    format!(
                                        "Preamble · {} lines",
                                        block.source(&self.source).lines().count()
                                    )
                                )),
                        ),
                )
                .into_any_element(),
            BlockKind::Section { level, title } => {
                let heading = match level {
                    1 => size + px(8.),
                    2 => size + px(4.),
                    3 => size + px(1.),
                    _ => size,
                };
                let plain = inline_plain(title);
                div()
                    .id(ElementId::Name(format!("paper-heading-{index}").into()))
                    .w_full()
                    .pt(if *level <= 2 { px(16.) } else { px(10.) })
                    .pb(px(6.))
                    .child(
                        div()
                            .text_size(heading)
                            .line_height(heading + px(6.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(plain),
                    )
                    .into_any_element()
            }
            BlockKind::Paragraph { runs } => div()
                .w_full()
                .pb(px(10.))
                .child(self.rich_runs(runs, size, theme::colors().text, false, cx))
                .into_any_element(),
            BlockKind::DisplayMath { latex, env } => self
                .display_math_block(index, env, latex, cx)
                .into_any_element(),
            BlockKind::Figure {
                images,
                caption,
                label,
            } => self
                .figure_block(images, caption.as_deref(), label.as_deref(), cx)
                .into_any_element(),
            BlockKind::Table { caption, label } => {
                let mut card = div().w_full().flex().flex_col().gap_1().pb(px(12.));
                if let Some(caption) = caption {
                    card = card.child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(inline_plain(caption)),
                    );
                }
                if let Some(label) = label {
                    card = card.child(self.label_chip(label));
                }
                card.child(self.source_card(
                    &format!("block-{}", block.span.start),
                    block.source(&self.source),
                ))
                .into_any_element()
            }
            BlockKind::List { ordered, items } => {
                let mut list = div().w_full().flex().flex_col().gap_1().pb(px(10.));
                for (item_index, item) in items.iter().enumerate() {
                    let bullet = if *ordered {
                        format!("{}.", item_index + 1)
                    } else {
                        "•".to_string()
                    };
                    list = list.child(
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .min_w(px(16.))
                                    .text_size(size)
                                    .line_height(theme::reading_line_height())
                                    .text_color(rgb(theme::colors().muted))
                                    .child(bullet),
                            )
                            .child(self.rich_runs(item, size, theme::colors().text, false, cx)),
                    );
                }
                list.into_any_element()
            }
            BlockKind::Environment { name } => {
                let mut card = div().w_full().flex().flex_col().gap_1().pb(px(12.));
                card = card.child(
                    div()
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(rgb(theme::colors().panel_alt))
                        .child(
                            div()
                                .font_family(theme::MONO)
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().muted))
                                .child(format!("\\begin{{{name}}}")),
                        ),
                );
                card.child(self.source_card(
                    &format!("block-{}", block.span.start),
                    block.source(&self.source),
                ))
                .into_any_element()
            }
            BlockKind::Command { name } => div()
                .w_full()
                .pb(px(6.))
                .child(
                    div()
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(rgb(theme::colors().panel_alt))
                        .child(
                            div()
                                .font_family(theme::MONO)
                                .text_size(theme::ui_text(8.5))
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("\\{name}")),
                        ),
                )
                .into_any_element(),
            BlockKind::Comment => div()
                .w_full()
                .pb(px(4.))
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .line_height(theme::ui_text(13.))
                        .text_color(rgb(theme::colors().faint))
                        .child(
                            block
                                .source(&self.source)
                                .trim_start_matches('%')
                                .trim()
                                .to_string(),
                        ),
                )
                .into_any_element(),
        }
    }

    fn rich_runs(
        &self,
        runs: &[Inline],
        size: Pixels,
        color: u32,
        force_bold: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut flow = div().w_full().flex().flex_wrap().items_center();
        let line_height = theme::reading_line_height();
        for run in runs {
            match run {
                Inline::Text { text, style } => {
                    for (chunk, is_space) in flow_tokens(text) {
                        if is_space {
                            flow = flow.child(div().flex_shrink_0().w(px(f32::from(size) * 0.3)));
                            continue;
                        }
                        let mut font = theme::sans_font();
                        if style.bold || force_bold {
                            font.weight = theme::semibold();
                        }
                        if style.italic {
                            font.style = gpui::FontStyle::Italic;
                        }
                        if style.mono {
                            font.family = theme::MONO.into();
                        }
                        let displayed = if style.small_caps {
                            chunk.to_uppercase()
                        } else {
                            chunk
                        };
                        flow = flow.child(
                            div()
                                .flex_shrink_0()
                                .font(font)
                                .text_size(size)
                                .line_height(line_height)
                                .text_color(rgb(color))
                                .child(displayed),
                        );
                    }
                }
                Inline::Math { latex } => {
                    let key = math_key(latex, false);
                    let image = self.math_images.get(&key).and_then(|image| image.clone());
                    if let Some(image) = image {
                        let height = f32::from(size) * 1.4;
                        let width = image.point_width() / image.point_height() * height;
                        flow = flow.child(
                            img(image.path)
                                .flex_shrink_0()
                                .mx(px(1.))
                                .w(px(width))
                                .h(px(height)),
                        );
                    } else {
                        flow = flow.child(
                            div()
                                .flex_shrink_0()
                                .mx(px(2.))
                                .font_family(theme::MONO)
                                .text_size(size - px(1.))
                                .text_color(rgb(theme::colors().accent))
                                .child(format!("${latex}$")),
                        );
                    }
                }
                Inline::Cite { keys } => {
                    flow = flow.child(
                        div()
                            .flex_shrink_0()
                            .mx(px(2.))
                            .h(px(f32::from(size) * 1.5))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .rounded(px(3.))
                            .bg(rgba((theme::colors().accent << 8) | 0x16))
                            .font_family(theme::MONO)
                            .text_size(size - px(2.))
                            .text_color(rgb(theme::colors().accent))
                            .child(format!("[{keys}]")),
                    );
                }
                Inline::Ref { target } => {
                    flow = flow.child(
                        div()
                            .flex_shrink_0()
                            .mx(px(2.))
                            .h(px(f32::from(size) * 1.5))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .rounded(px(3.))
                            .bg(rgb(theme::colors().panel_alt))
                            .font_family(theme::MONO)
                            .text_size(size - px(2.))
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("({target})")),
                    );
                }
                Inline::Footnote(inner) => {
                    flow = flow.child(
                        div()
                            .flex_shrink_0()
                            .mx(px(2.))
                            .text_size(size - px(2.))
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("（注：{}）", inline_plain(inner))),
                    );
                }
                Inline::LineBreak => {
                    flow = flow.child(div().flex_basis(relative(1.)).h(px(0.)));
                }
            }
        }
        let _ = cx;
        flow
    }

    fn display_math_block(
        &self,
        index: usize,
        env: &str,
        latex: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = math_key(latex, true);
        let open = self.rich_source_open.contains(&key);
        let mut card = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .py(px(10.))
            .child(div().w_full().flex().justify_center().when_some(
                self.math_images.get(&key).and_then(|image| image.clone()),
                |body, image| {
                    let max_width = 620.0;
                    let scale = (max_width / image.point_width()).min(1.25);
                    body.child(
                        img(image.path.clone())
                            .w(px(image.point_width() * scale))
                            .h(px(image.point_height() * scale)),
                    )
                },
            ));
        if self.math_images.get(&key).is_none() {
            card = card.child(
                div()
                    .font_family(theme::MONO)
                    .text_size(theme::ui_text(9.))
                    .text_color(rgb(theme::colors().muted))
                    .child(latex.to_string()),
            );
        }
        card = card.child(
            div()
                .id(ElementId::Name(format!("paper-math-source-{index}").into()))
                .h(px(18.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(px(theme::RADIUS_CHIP))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click({
                    let key = key.clone();
                    cx.listener(move |this, _, _, cx| {
                        if !this.rich_source_open.remove(&key) {
                            this.rich_source_open.insert(key.clone());
                        }
                        cx.notify();
                    })
                })
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(theme::colors().muted))
                        .child(if open {
                            tr!("收起源码", "Hide source")
                        } else {
                            tr!("编辑公式", "Edit formula")
                        }),
                ),
        );
        if open {
            card = card.child(self.label_chip(env));
            card = card.child(self.source_card(&format!("math-{index}"), latex));
        }
        card
    }

    fn figure_block(
        &self,
        images: &[PathBuf],
        caption: Option<&[Inline]>,
        label: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut card = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .pb(px(14.));
        for image in images {
            let path = figure_thumbnail(&self.dir, image)
                .or_else(|| resolve_figure_path(&self.dir, image));
            match path {
                Some(path) if is_thumbnail_path(&path) => {
                    if let Ok((width, height)) = image::image_dimensions(&path) {
                        let max_width = 620.0;
                        let max_height = 420.0;
                        let scale = (max_width / width as f32)
                            .min(max_height / height as f32)
                            .min(1.0);
                        card = card.child(
                            img(path)
                                .rounded_sm()
                                .shadow_sm()
                                .w(px(width as f32 * scale))
                                .h(px(height as f32 * scale)),
                        );
                    }
                }
                Some(path) => {
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(theme::RADIUS_CONTROL))
                            .bg(rgb(theme::colors().panel_alt))
                            .child(ui::icon("file-text", 12., theme::colors().muted))
                            .child(
                                div()
                                    .font_family(theme::MONO)
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(
                                        path.file_name()
                                            .map(|name| name.to_string_lossy().to_string())
                                            .unwrap_or_default(),
                                    ),
                            ),
                    );
                }
                None => {
                    card = card.child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().red))
                            .child(tr!(
                                format!("找不到插图：{}", image.display()),
                                format!("Missing figure: {}", image.display())
                            )),
                    );
                }
            }
        }
        if let Some(caption) = caption {
            card = card.child(
                div()
                    .max_w(px(620.))
                    .flex()
                    .justify_center()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().muted))
                    .child(inline_plain(caption)),
            );
        }
        if let Some(label) = label {
            card = card.child(self.label_chip(label));
        }
        let _ = cx;
        card
    }

    fn label_chip(&self, label: &str) -> Div {
        div()
            .h(px(16.))
            .px(px(5.))
            .flex()
            .items_center()
            .rounded(px(3.))
            .bg(rgb(theme::colors().panel_alt))
            .font_family(theme::MONO)
            .text_size(theme::ui_text(8.))
            .text_color(rgb(theme::colors().faint))
            .child(label.to_string())
    }

    fn source_card(&self, key: &str, source: &str) -> impl IntoElement {
        div()
            .id(ElementId::Name(format!("paper-source-{key}").into()))
            .w_full()
            .max_h(px(320.))
            .overflow_y_scroll()
            .p(px(10.))
            .rounded(px(theme::RADIUS_CONTROL))
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .font_family(theme::MONO)
            .text_size(theme::ui_text(8.5))
            .line_height(theme::ui_text(13.))
            .text_color(rgb(theme::colors().muted))
            .child(source.to_string())
    }

    fn preview_pane(&mut self, sizing: PreviewSizing, cx: &mut Context<Self>) -> impl IntoElement {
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
            .when(sizing == PreviewSizing::Full, |pane| pane.w_full())
            .when(sizing == PreviewSizing::Side, |pane| {
                pane.w(relative(0.46)).min_w(px(260.))
            })
            .when(sizing == PreviewSizing::Flex, |pane| {
                pane.flex_1().min_w(px(220.))
            })
            .relative()
            .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| {
                let factor = (1.0 + event.delta).clamp(0.8, 1.25);
                this.fit_width = false;
                this.zoom = (this.zoom * factor).clamp(0.35, 3.0);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.update_notes_resize(f32::from(event.position.x), cx);
            }))
            .flex()
            .flex_col()
            .h_full()
            .when(sizing != PreviewSizing::Flex, |pane| {
                pane.border_l_1()
                    .border_color(rgb(theme::colors().border_soft))
            })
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
                    .when(
                        self.page_count > 1 && self.layout != PaperLayout::Split,
                        |header| {
                            let progress = if self.page_count > 1 {
                                self.page_index as f32 / (self.page_count - 1) as f32
                            } else {
                                0.0
                            };
                            header.child(
                                div()
                                    .on_children_prepainted({
                                        let rect = self.page_slider_rect.clone();
                                        move |children: Vec<Bounds<Pixels>>, _, _| {
                                            if let Some(bounds) = children.first() {
                                                rect.set(Some((
                                                    f32::from(bounds.origin.x),
                                                    f32::from(bounds.size.width),
                                                )));
                                            }
                                        }
                                    })
                                    .id("paper-page-slider")
                                    .w(px(84.))
                                    .h(px(16.))
                                    .relative()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                            this.page_slider_drag = true;
                                            this.set_page_from_slider(
                                                f32::from(event.position.x),
                                                cx,
                                            );
                                        }),
                                    )
                                    .on_mouse_move(cx.listener(
                                        |this, event: &MouseMoveEvent, _, cx| {
                                            if this.page_slider_drag {
                                                this.set_page_from_slider(
                                                    f32::from(event.position.x),
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.page_slider_drag = false;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(0.))
                                            .right(px(0.))
                                            .top(px(6.))
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(rgb(theme::colors().border_soft)),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(progress * 78.))
                                            .top(px(3.))
                                            .w(px(8.))
                                            .h(px(9.))
                                            .rounded_full()
                                            .bg(rgb(theme::colors().accent)),
                                    ),
                            )
                        },
                    )
                    .child(div().flex_1())
                    .when(self.pdf_search_open, |header| {
                        let count = if self.pdf_searching {
                            tr!("搜索中…", "Searching…").to_string()
                        } else if self.pdf_search_hits.is_empty() {
                            "0".to_string()
                        } else {
                            format!(
                                "{}/{}",
                                self.pdf_search_index + 1,
                                self.pdf_search_hits.len()
                            )
                        };
                        header
                            .child(
                                div()
                                    .w(px(156.))
                                    .h(px(22.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border_soft))
                                    .bg(rgb(theme::colors().panel))
                                    .child(self.pdf_search_input.clone()),
                            )
                            .child(
                                div()
                                    .w(px(48.))
                                    .text_align(gpui::TextAlign::Center)
                                    .text_size(theme::ui_text(8.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(count),
                            )
                            .child(
                                div()
                                    .id("paper-search-prev")
                                    .h(px(20.))
                                    .w(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.step_pdf_search(false, cx)
                                        }),
                                    )
                                    .child(ui::icon("chevron-left", 10., theme::colors().muted)),
                            )
                            .child(
                                div()
                                    .id("paper-search-next")
                                    .h(px(20.))
                                    .w(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.step_pdf_search(true, cx)
                                        }),
                                    )
                                    .child(ui::icon("chevron-right", 10., theme::colors().muted)),
                            )
                            .child(
                                div()
                                    .id("paper-search-close")
                                    .h(px(20.))
                                    .w(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pdf_search_open = false;
                                        this.pdf_search_query.clear();
                                        this.pdf_search_hits.clear();
                                        cx.notify();
                                    }))
                                    .child(ui::icon("x", 10., theme::colors().muted)),
                            )
                    })
                    .when(true, |header| {
                        header
                            .when(
                                !self.pdf_search_open && self.layout != PaperLayout::Pdf,
                                |header| {
                                    header.child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child(tr!(
                                                "双击 PDF 定位源码",
                                                "Double-click the PDF to find source"
                                            )),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .id("paper-box-select")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .when(self.selection_box, |button| {
                                        button
                                            .bg(rgb(theme::colors().selection))
                                            .hover(|style| style.bg(rgb(theme::colors().selection)))
                                    })
                                    .when(!self.selection_box, |button| {
                                        button.hover(|style| style.bg(rgb(theme::colors().hover)))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selection_box = !this.selection_box;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(if self.selection_box {
                                                theme::colors().accent
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(tr!("框选", "Box")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-history-toggle")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.history_panel_open = !this.history_panel_open;
                                        if this.history_panel_open {
                                            this.history_lines =
                                                papers::history::recent(&this.dir, 160);
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(tr!("历史", "History")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-notes-toggle")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.notes_panel_open = !this.notes_panel_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(if self.notes.is_empty() {
                                                tr!("批注", "Notes").to_string()
                                            } else {
                                                format!(
                                                    "{} {}",
                                                    tr!("批注", "Notes"),
                                                    self.notes.len()
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-appearance-toggle")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pdf_appearance_open = !this.pdf_appearance_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(tr!("阅读", "Reading")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-outline-toggle")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pdf_outline_open = !this.pdf_outline_open;
                                        if this.pdf_outline_open {
                                            this.refresh_outline();
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(tr!("目录", "Outline")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-search-open")
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pdf_search_open = true;
                                        cx.notify();
                                    }))
                                    .child(ui::icon("search", 11., theme::colors().muted)),
                            )
                    }),
            );

        let mut body = div()
            .id("paper-preview-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_scroll()
            .bg(if self.pdf_theme > 0 {
                rgb(PDF_THEMES[self.pdf_theme.min(PDF_THEMES.len() - 1)].surround)
            } else {
                rgb(theme::colors().panel_alt)
            })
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
                .bg(rgb(PDF_PAPERS[self.pdf_paper.min(PDF_PAPERS.len() - 1)].1))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.inverse_search(event, window, cx);
                        } else {
                            this.start_selection(event, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.drag_selection(event, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.inverse_search(event, window, cx);
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.finish_selection(window, cx)),
                )
                .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                    if !(event.modifiers.platform || event.modifiers.control) {
                        return;
                    }
                    let delta = f32::from(event.delta.pixel_delta(px(1.)).y);
                    if delta.abs() < 0.1 {
                        return;
                    }
                    this.fit_width = false;
                    this.zoom =
                        (this.zoom * if delta > 0.0 { 1.08 } else { 0.92 }).clamp(0.35, 3.0);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(img(page.path.clone()).w(px(width)).h(px(height)));
            let theme = &PDF_THEMES[self.pdf_theme.min(PDF_THEMES.len() - 1)];
            if theme.alpha > 0 && self.pdf_theme < 10 && self.pdf_paper < 6 {
                view = view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba((theme.tint << 8) | u32::from(theme.alpha))),
                );
            }
            if self.pdf_paper > 0 && self.pdf_paper < 6 {
                view = view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba((PDF_PAPERS[self.pdf_paper].1 << 8) | 0x24)),
                );
            }
            for (note_index, note) in self
                .notes
                .iter()
                .enumerate()
                .filter(|(_, note)| note.page == self.page_index)
            {
                for rect in &note.rects {
                    view = view.child(
                        div()
                            .absolute()
                            .left(px(rect.x * page.width * zoom))
                            .top(px(rect.y * page.height * zoom))
                            .w(px(rect.w * page.width * zoom))
                            .h(px(rect.h * page.height * zoom))
                            .bg(rgba((theme::colors().yellow << 8) | 0x33))
                            .border_1()
                            .border_color(rgba((theme::colors().yellow << 8) | 0x88)),
                    );
                }
                if let Some(rect) = note.rects.first() {
                    view = view.child(
                        div()
                            .id(ElementId::Name(
                                format!("paper-note-badge-{}", note.id).into(),
                            ))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notes_panel_open = true;
                                cx.notify();
                            }))
                            .absolute()
                            .left(px(rect.x * page.width * zoom - 8.))
                            .top(px(rect.y * page.height * zoom - 8.))
                            .w(px(14.))
                            .h(px(14.))
                            .rounded_full()
                            .bg(rgb(theme::colors().yellow))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(8.))
                            .text_color(rgb(0x222222))
                            .child((note_index + 1).to_string()),
                    );
                }
            }
            let live_selection = self
                .selection
                .as_ref()
                .filter(|selection| selection.page == self.page_index);
            let drag_rects = self
                .selection_drag
                .filter(|(start, end)| start != end)
                .and_then(|(start, end)| {
                    if self.page_words.is_empty() {
                        return None;
                    }
                    let chars = papers::selection::flatten(&self.page_words);
                    Some(papers::selection::range(&chars, start, end).1)
                });
            let selection_rects = live_selection
                .map(|selection| selection.rects.as_slice())
                .or(drag_rects.as_deref())
                .unwrap_or(&[]);
            for (x, y, w, h) in selection_rects {
                view = view.child(
                    div()
                        .absolute()
                        .left(px(x * page.width * zoom))
                        .top(px(y * page.height * zoom))
                        .w(px(w * page.width * zoom))
                        .h(px(h * page.height * zoom))
                        .bg(rgba((theme::colors().accent << 8) | 0x55)),
                );
            }
            if let Some((x0, y0, x1, y1)) = self.box_drag {
                let left = x0.min(x1) * page.width * zoom;
                let top = y0.min(y1) * page.height * zoom;
                let width = (x0 - x1).abs() * page.width * zoom;
                let height = (y0 - y1).abs() * page.height * zoom;
                view = view.child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .border_1()
                        .border_color(rgb(theme::colors().accent))
                        .bg(rgba((theme::colors().accent << 8) | 0x22)),
                );
            }
            if let Some((hit_page, words)) = self.pdf_search_hits.get(self.pdf_search_index)
                && *hit_page == self.page_index
            {
                for word in words {
                    view = view.child(
                        div()
                            .absolute()
                            .left(px(word.x * page.width * zoom))
                            .top(px(word.y * page.height * zoom))
                            .w(px(word.w * page.width * zoom))
                            .h(px(word.h * page.height * zoom))
                            .bg(rgba((theme::colors().yellow << 8) | 0x66)),
                    );
                }
            }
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
        if self.pdf_outline_open {
            pane = pane.relative().child(self.pdf_outline_panel(cx));
        }
        if self.pdf_appearance_open {
            pane = pane.relative().child(self.pdf_appearance_panel(cx));
        }
        if self.selection.is_some() {
            pane = pane.child(self.selection_popup(cx));
        }
        if self.notes_panel_open {
            pane = pane.child(self.notes_panel(cx));
        }
        if self.history_panel_open {
            pane = pane.child(self.history_panel(cx));
        }
        if self.editing_note.is_some() {
            pane = pane.child(self.note_editor_overlay(cx));
        }
        if self.show_log {
            pane = pane.child(self.log_panel(cx));
        }
        pane
    }

    fn selection_popup(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(selection) = &self.selection else {
            return div();
        };
        let quote = selection.text.clone();
        let page = selection.page + 1;
        let mut card = div()
            .absolute()
            .left(px(16.))
            .bottom(px(16.))
            .w(px(360.))
            .flex()
            .flex_col()
            .gap_2()
            .p(px(10.))
            .rounded(px(theme::RADIUS_CARD))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().elevated))
            .shadow_lg()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                format!("第 {page} 页 · 添加批注"),
                                format!("Page {page} · Add annotation")
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-note-cancel")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_selection(cx)))
                            .child(ui::icon("x", 10., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(64.))
                    .overflow_hidden()
                    .rounded(px(theme::RADIUS_CHIP))
                    .bg(rgb(theme::colors().panel_alt))
                    .p(px(6.))
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().text))
                    .child(quote),
            );
        if let Some(editor) = &self.comment_editor {
            card = card.child(
                div()
                    .w_full()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .bg(rgb(theme::colors().panel))
                    .p(px(6.))
                    .child(
                        Textarea::new(editor)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .min_h(px(64.))
                            .text_size(theme::ui_text(9.5)),
                    ),
            );
        }
        card.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("paper-note-attach")
                        .h(px(22.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::RADIUS_CHIP))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_selection_note(true, window, cx)
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().accent))
                                .child(tr!("附加到 Agent", "Attach to Agent")),
                        ),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("paper-note-save")
                        .h(px(22.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::RADIUS_CHIP))
                        .bg(rgb(theme::colors().accent))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_selection_note(false, window, cx)
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().bg))
                                .child(tr!("保存批注", "Save annotation")),
                        ),
                ),
        )
    }

    fn begin_note_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.notes.iter().find(|note| note.id == id) else {
            return;
        };
        let text = note.note.clone();
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_value(text, window, cx);
            state
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        self.note_editor = Some(state);
        self.note_editor_subscription = None;
        self.editing_note = Some(id);
        cx.notify();
    }

    fn save_note_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(editor)) = (self.editing_note, self.note_editor.clone()) else {
            return;
        };
        let text = editor.read(cx).value().trim().to_string();
        if let Some(note) = self.notes.iter_mut().find(|note| note.id == id) {
            note.note = text;
        }
        if let Err(error) = papers::annotations::save(&self.tex_path, &self.notes) {
            self.set_status(
                format!(
                    "{}: {error}",
                    tr!("保存批注失败", "Saving annotation failed")
                ),
                cx,
            );
        }
        self.editing_note = None;
        self.note_editor = None;
        self.note_editor_subscription = None;
        cx.notify();
    }

    fn cancel_note_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_note = None;
        self.note_editor = None;
        self.note_editor_subscription = None;
        cx.notify();
    }

    fn note_editor_overlay(&mut self, cx: &mut Context<Self>) -> Div {
        let mut card = div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000060))
            .child(
                div()
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(12.))
                    .rounded(px(theme::RADIUS_CARD))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .bg(rgb(theme::colors().panel))
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("编辑批注", "Edit annotation")),
                    ),
            );
        if let Some(editor) = &self.note_editor {
            card = card.child(
                div()
                    .w_full()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .bg(rgb(theme::colors().panel_alt))
                    .p(px(6.))
                    .child(
                        Textarea::new(editor)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .min_h(px(120.))
                            .text_size(theme::ui_text(9.5)),
                    ),
            );
        }
        card.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    div()
                        .id("paper-note-edit-cancel")
                        .h(px(22.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::RADIUS_CHIP))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_note_edit(cx)))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().muted))
                                .child(tr!("取消", "Cancel")),
                        ),
                )
                .child(
                    div()
                        .id("paper-note-edit-save")
                        .h(px(22.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::RADIUS_CHIP))
                        .bg(rgb(theme::colors().accent))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, _, cx| this.save_note_edit(cx)))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().bg))
                                .child(tr!("保存", "Save")),
                        ),
                ),
        )
    }

    fn remove_note(&mut self, id: u64, cx: &mut Context<Self>) {
        self.notes.retain(|note| note.id != id);
        if let Err(error) = papers::annotations::save(&self.tex_path, &self.notes) {
            self.set_status(
                format!(
                    "{}: {error}",
                    tr!("保存批注失败", "Saving annotation failed")
                ),
                cx,
            );
        }
        cx.notify();
    }

    fn history_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let mut lines = div().w_full().flex().flex_col().gap_1();
        if self.history_lines.is_empty() {
            lines = lines.child(
                div()
                    .p(px(10.))
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("还没有写作历史", "No writing history yet")),
            );
        }
        for (index, line) in self.history_lines.iter().enumerate() {
            let heading = line.starts_with('#');
            lines = lines.child(
                div()
                    .id(ElementId::Name(format!("paper-history-{index}").into()))
                    .w_full()
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .text_size(theme::ui_text(if heading { 8.5 } else { 8. }))
                    .line_height(theme::ui_text(12.))
                    .text_color(rgb(if heading {
                        theme::colors().text_strong
                    } else {
                        theme::colors().muted
                    }))
                    .child(line.trim_start_matches('#').trim().to_string()),
            );
        }
        div()
            .absolute()
            .right(px(8.))
            .top(px(34.))
            .bottom(px(8.))
            .w(px(320.))
            .flex()
            .flex_col()
            .rounded(px(theme::RADIUS_CARD))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().elevated))
            .shadow_lg()
            .child(
                div()
                    .w_full()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("写作历史", "Writing history")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-history-close")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history_panel_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 10., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .id("paper-history-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .p(px(8.))
                    .child(lines),
            )
    }

    fn notes_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let mut list = div().w_full().flex().flex_col().gap_1();
        if self.notes.is_empty() {
            list = list.child(
                div()
                    .p(px(10.))
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("还没有批注", "No annotations yet")),
            );
        }
        for note in &self.notes {
            let id = note.id;
            let page = note.page;
            let quote = note.quote.clone();
            let body = note.note.clone();
            let ai_quote = quote.clone();
            let ai_body = body.clone();
            let orphaned = note.orphaned;
            list = list.child(
                div()
                    .id(ElementId::Name(format!("paper-note-{id}").into()))
                    .w_full()
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .bg(rgb(theme::colors().panel_alt))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if page < this.page_count {
                            this.page_index = page;
                            this.render_page(cx);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(8. * self.notes_font_scale))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().accent))
                                    .child(format!("第 {} 页", page + 1)),
                            )
                            .when(orphaned, |row| {
                                row.child(
                                    div()
                                        .text_size(theme::ui_text(8.))
                                        .text_color(rgb(theme::colors().red))
                                        .child(tr!("原文已移动", "Text moved")),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id(ElementId::Name(format!("paper-note-ai-{id}").into()))
                                    .h(px(17.))
                                    .px(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let mut text = ai_quote.clone();
                                        if !ai_body.is_empty() {
                                            text.push_str("\n\n");
                                            text.push_str(&ai_body);
                                        }
                                        cx.emit(PaperEvent::AskAi {
                                            text,
                                            page: page + 1,
                                            title: this.document_title.clone(),
                                            path: this.main_tex.with_extension("pdf"),
                                        });
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(7.5))
                                            .text_color(rgb(theme::colors().accent))
                                            .child("AI"),
                                    ),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("paper-note-edit-{id}").into()))
                                    .h(px(17.))
                                    .w(px(17.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.begin_note_edit(id, window, cx)
                                    }))
                                    .child(ui::icon("pencil", 9., theme::colors().faint)),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("paper-note-del-{id}").into()))
                                    .h(px(17.))
                                    .w(px(17.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.remove_note(id, cx)),
                                    )
                                    .child(ui::icon("trash", 9., theme::colors().faint)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(theme::ui_text(8.5 * self.notes_font_scale))
                            .line_height(theme::ui_text(12. * self.notes_font_scale))
                            .text_color(rgb(theme::colors().text))
                            .child(quote),
                    )
                    .when(!body.is_empty(), |card| {
                        card.child(
                            div()
                                .w_full()
                                .text_size(theme::ui_text(8.5 * self.notes_font_scale))
                                .line_height(theme::ui_text(12. * self.notes_font_scale))
                                .text_color(rgb(theme::colors().muted))
                                .child(body),
                        )
                    }),
            );
        }
        div()
            .absolute()
            .right(px(8.))
            .top(px(34.))
            .bottom(px(8.))
            .w(px(self.notes_panel_width))
            .relative()
            .flex()
            .flex_col()
            .rounded(px(theme::RADIUS_CARD))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().elevated))
            .shadow_lg()
            .child(
                div()
                    .id("paper-notes-resize")
                    .occlude()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(px(6.))
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.notes_drag =
                                Some((f32::from(event.position.x), this.notes_panel_width));
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.update_notes_resize(f32::from(event.position.x), cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.notes_drag = None;
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!(
                                format!("批注 · {}", self.notes.len()),
                                format!("Annotations · {}", self.notes.len())
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-notes-smaller")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notes_font_scale =
                                    (this.notes_font_scale - 0.1).clamp(0.8, 1.6);
                                this.save_paper_view_prefs();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child("A-"),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-notes-larger")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notes_font_scale =
                                    (this.notes_font_scale + 0.1).clamp(0.8, 1.6);
                                this.save_paper_view_prefs();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child("A+"),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-notes-close")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notes_panel_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 10., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .id("paper-notes-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .p(px(8.))
                    .child(list),
            )
    }

    fn pdf_appearance_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let mut themes = div().w_full().flex().flex_wrap().gap_1();
        for (index, preset) in PDF_THEMES.iter().enumerate() {
            let selected = self.pdf_theme == index;
            themes = themes.child(
                div()
                    .id(ElementId::Name(format!("paper-theme-{index}").into()))
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(theme::RADIUS_CHIP))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pdf_theme = index;
                        this.save_paper_view_prefs();
                        this.render_page(cx);
                        this.render_reference(cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(10.))
                            .h(px(10.))
                            .rounded_full()
                            .bg(rgb(if index == 0 {
                                theme::colors().panel
                            } else if index > 9 {
                                preset.tint
                            } else {
                                preset.surround
                            })),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .text_color(rgb(theme::colors().muted))
                            .child(preset.name),
                    ),
            );
        }
        let mut papers = div().w_full().flex().flex_wrap().gap_1();
        for (index, (name, color)) in PDF_PAPERS.iter().enumerate() {
            let selected = self.pdf_paper == index;
            papers = papers.child(
                div()
                    .id(ElementId::Name(format!("paper-bg-{index}").into()))
                    .w(px(26.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_CHIP))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pdf_paper = index;
                        this.save_paper_view_prefs();
                        this.render_page(cx);
                        this.render_reference(cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(14.))
                            .h(px(14.))
                            .rounded_full()
                            .bg(rgb(*color))
                            .border_1()
                            .border_color(rgb(theme::colors().border_soft)),
                    )
                    .tooltip(ui::tooltip(*name)),
            );
        }
        div()
            .absolute()
            .right(px(8.))
            .top(px(34.))
            .w(px(320.))
            .flex()
            .flex_col()
            .gap_2()
            .p(px(10.))
            .rounded(px(theme::RADIUS_CARD))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().elevated))
            .shadow_lg()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("PDF 阅读主题", "PDF reading theme")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-appearance-close")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pdf_appearance_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 10., theme::colors().muted)),
                    ),
            )
            .child(themes)
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("纸张背景", "Paper background")),
            )
            .child(papers)
    }

    fn pdf_outline_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let mode = self.pdf_outline_mode;
        let mut entries = div().w_full().flex().flex_col();
        if self.outline_entries.is_empty() {
            entries = entries.child(
                div()
                    .p(px(10.))
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("文档里还没有章节", "No sections yet")),
            );
        }
        for entry in &self.outline_entries {
            let line = entry.line;
            let indent = f32::from(entry.level.saturating_sub(1)) * 10.0;
            let mut row = div()
                .id(ElementId::Name(format!("paper-outline-{line}").into()))
                .w_full()
                .h(px(22.))
                .pl(px(8. + indent))
                .pr(px(8.))
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.jump_to_outline(line, cx)));
            if mode == OutlineMode::Timeline {
                row = row.child(
                    div().w(px(8.)).flex().justify_center().child(
                        div()
                            .w(px(5.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(rgb(theme::colors().accent)),
                    ),
                );
            }
            entries = entries.child(
                row.child(
                    div()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_size(theme::ui_text(8.5))
                        .text_color(rgb(if entry.level <= 1 {
                            theme::colors().text_strong
                        } else {
                            theme::colors().muted
                        }))
                        .child(entry.title.clone()),
                ),
            );
        }
        div()
            .absolute()
            .left(px(8.))
            .top(px(34.))
            .w(px(230.))
            .max_h(relative(0.72))
            .flex()
            .flex_col()
            .rounded(px(theme::RADIUS_CARD))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().elevated))
            .shadow_lg()
            .child(
                div()
                    .w_full()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("目录", "Outline")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("paper-outline-mode")
                            .h(px(19.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pdf_outline_mode = match this.pdf_outline_mode {
                                    OutlineMode::Wheel => OutlineMode::Timeline,
                                    OutlineMode::Timeline => OutlineMode::Wheel,
                                };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(mode.label()),
                            ),
                    )
                    .child(
                        div()
                            .id("paper-outline-close")
                            .h(px(19.))
                            .w(px(19.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_CHIP))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pdf_outline_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 10., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .id("paper-outline-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .py(px(4.))
                    .child(entries),
            )
    }

    /// Small toast at the page's bottom-right corner, independent of which
    /// panes are visible.
    fn status_toast(&self) -> Option<Div> {
        let note = self.status_note.clone()?;
        Some(
            div()
                .absolute()
                .right(px(12.))
                .bottom(px(12.))
                .max_w(px(360.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(theme::RADIUS_CHIP))
                .bg(rgb(theme::colors().elevated))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .shadow_lg()
                .text_size(theme::ui_text(9.))
                .line_height(theme::ui_text(13.))
                .text_color(rgb(theme::colors().muted))
                .child(note),
        )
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

    /// Full-size transparent backdrop plus an anchored dropdown panel. The
    /// overlay is a child of the page root so it paints above the editor and
    /// preview instead of being clipped by them.
    fn menu_overlay(&self, panel: impl IntoElement, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("paper-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.engine_menu_open = false;
                        this.layout_menu_open = false;
                        this.insert_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    })),
            )
            .child(panel)
    }

    fn menu_shell(&self, id: &'static str) -> Stateful<Div> {
        div()
            .id(id)
            .occlude()
            .absolute()
            .py(px(4.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
    }

    fn engine_menu_overlay(&self, cx: &mut Context<Self>) -> Div {
        const WIDTH: f32 = 196.0;
        let (left, top) = match (self.engine_anchor.get(), self.page_origin.get()) {
            (Some((ax, ay, aw)), Some((ox, oy))) => {
                let right = ax + aw - ox;
                ((right - WIDTH).max(8.), ay - oy + 27.)
            }
            _ => (8., f32::from(theme::TAB_BAR_H) + 6.),
        };
        let mut panel = self
            .menu_shell("paper-engine-menu")
            .left(px(left))
            .top(px(top))
            .w(px(WIDTH))
            .child(
                div()
                    .px(px(10.))
                    .pt(px(4.))
                    .pb(px(5.))
                    .child(ui::section_label(&tr!("编译引擎", "COMPILER"))),
            );
        for engine in [
            Engine::Latexmk,
            Engine::LatexmkXe,
            Engine::XeLatex,
            Engine::PdfLatex,
        ] {
            let supported = self.toolchain.supports(engine);
            let selected = self.engine == engine;
            let label = engine.label();
            let mut item = div()
                .id(ElementId::Name(
                    format!("paper-engine-{}", engine.label()).into(),
                ))
                .h(px(28.))
                .mx(px(4.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(theme::RADIUS_CONTROL));
            if supported {
                item = item
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_engine(engine, cx)));
            } else {
                item = item.opacity(0.45);
            }
            item = item.child(
                div()
                    .w(px(12.))
                    .flex()
                    .justify_center()
                    .when(selected, |slot| {
                        slot.child(ui::icon("check", 10., theme::colors().accent))
                    }),
            );
            item = item.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(theme::ui_text(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(if selected {
                        theme::colors().text_strong
                    } else {
                        theme::colors().text
                    }))
                    .child(label),
            );
            panel = panel.child(item);
        }
        self.menu_overlay(panel, cx)
    }

    fn layout_menu_overlay(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = self
            .menu_shell("paper-layout-menu")
            .right(px(10.))
            .top(px(f32::from(theme::TAB_BAR_H) + 6.))
            .w(px(210.))
            .child(
                div()
                    .px(px(10.))
                    .pt(px(4.))
                    .pb(px(5.))
                    .child(ui::section_label(&tr!("布局选项", "LAYOUT"))),
            );
        for layout in [PaperLayout::Split, PaperLayout::Editor, PaperLayout::Pdf] {
            let selected = self.layout == layout;
            panel = panel.child(
                div()
                    .id(ElementId::Name(format!("paper-layout-{:?}", layout).into()))
                    .h(px(30.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layout(layout, cx)))
                    .child(ui::icon(
                        layout.icon(),
                        12.,
                        if selected {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(if selected {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(layout.label()),
                    )
                    .when(selected, |item| {
                        item.child(ui::icon("check", 11., theme::colors().accent))
                    }),
            );
        }
        self.menu_overlay(panel, cx)
    }

    fn insert_menu_overlay(&self, cx: &mut Context<Self>) -> Div {
        let Some(kind) = self.insert_menu else {
            return div();
        };
        let anchor = match kind {
            InsertMenuKind::Symbols => self.symbol_anchor.get(),
            InsertMenuKind::Citations => self.citation_anchor.get(),
        };
        let (left, top) = match (anchor, self.page_origin.get()) {
            (Some((ax, ay, _)), Some((ox, oy))) => (ax - ox, ay - oy + 28.),
            _ => (10., f32::from(theme::TAB_BAR_H) + 40.),
        };
        let width = match kind {
            InsertMenuKind::Symbols => 204.,
            InsertMenuKind::Citations => 262.,
        };
        let id = match kind {
            InsertMenuKind::Symbols => "paper-symbol-menu",
            InsertMenuKind::Citations => "paper-citation-menu",
        };
        let target = self.insert_target;
        let mut panel = self
            .menu_shell(id)
            .left(px(left.max(8.)))
            .top(px(top))
            .w(px(width));

        match kind {
            InsertMenuKind::Symbols => {
                panel = panel.child(
                    div()
                        .px(px(10.))
                        .pt(px(4.))
                        .pb(px(5.))
                        .child(ui::section_label(&tr!("数学符号", "SYMBOLS"))),
                );
                let mut grid = div().px(px(6.)).pb(px(6.)).flex().flex_wrap().gap(px(2.));
                for (glyph, command) in LATEX_SYMBOLS {
                    let command = *command;
                    grid = grid.child(
                        div()
                            .id(ElementId::Name(format!("paper-symbol-{command}").into()))
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(format!("${command}$")))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.insert_latex_symbol(target, command, window, cx)
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(14.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(*glyph),
                            ),
                    );
                }
                panel = panel.child(grid);
            }
            InsertMenuKind::Citations => {
                panel = panel.child(
                    div()
                        .px(px(10.))
                        .pt(px(4.))
                        .pb(px(5.))
                        .child(ui::section_label(&tr!("引用文献", "CITATIONS"))),
                );
                if self.citation_keys.is_empty() {
                    panel = panel.child(
                        div()
                            .id("paper-citation-empty")
                            .h(px(34.))
                            .mx(px(4.))
                            .mb(px(4.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(theme::RADIUS_CONTROL))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.insert_latex_citation(target, "", window, cx)
                            }))
                            .child(ui::icon("book-open", 12., theme::colors().muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "没有找到引用键，插入 \\cite{}",
                                        "No citation keys found — insert \\cite{}"
                                    )),
                            ),
                    );
                } else {
                    let mut list = div()
                        .id("paper-citation-list")
                        .max_h(px(270.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .pb(px(4.));
                    for (index, key) in self.citation_keys.iter().enumerate() {
                        let key_value = key.clone();
                        list = list.child(
                            div()
                                .id(ElementId::Name(format!("paper-citation-{index}").into()))
                                .h(px(27.))
                                .mx(px(4.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded(px(theme::RADIUS_CONTROL))
                                .cursor_pointer()
                                .tooltip(ui::tooltip(format!("\\cite{{{key}}}")))
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.insert_latex_citation(target, &key_value, window, cx)
                                }))
                                .child(ui::icon("book-open", 12., theme::colors().muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .font_family(theme::MONO)
                                        .text_size(theme::ui_text(9.5))
                                        .text_color(rgb(theme::colors().text))
                                        .child(key.clone()),
                                ),
                        );
                    }
                    panel = panel.child(list);
                }
            }
        }
        self.menu_overlay(panel, cx)
    }
}

impl PaperWorkspace {
    fn merge_overlay(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(session) = &self.merge_session else {
            return div().id("paper-merge-empty");
        };
        let mut conflict_list = div().w_full().flex().flex_col().gap_2();
        for (index, conflict) in session.outcome.conflicts.iter().enumerate() {
            let choice = session.choices.get(index);
            let ours_selected = matches!(choice, Some(papers::merge::Resolution::Ours));
            let theirs_selected = matches!(choice, Some(papers::merge::Resolution::Theirs));
            let mut comparison = div()
                .w_full()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(self.merge_choice_button(
                            index,
                            tr!("我的修改", "My edit"),
                            ours_selected,
                            conflict.ours.clone(),
                            papers::merge::Resolution::Ours,
                            cx,
                        ))
                        .child(
                            div()
                                .w_full()
                                .max_h(px(96.))
                                .overflow_hidden()
                                .rounded(px(theme::RADIUS_CHIP))
                                .bg(rgb(theme::colors().panel_alt))
                                .p(px(6.))
                                .font_family(theme::MONO)
                                .text_size(theme::ui_text(8.))
                                .line_height(theme::ui_text(11.))
                                .text_color(rgb(theme::colors().muted))
                                .child(conflict.ours.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(self.merge_choice_button(
                            index,
                            tr!("最新保存", "Latest saved"),
                            theirs_selected,
                            conflict.theirs.clone(),
                            papers::merge::Resolution::Theirs,
                            cx,
                        ))
                        .child(
                            div()
                                .w_full()
                                .max_h(px(96.))
                                .overflow_hidden()
                                .rounded(px(theme::RADIUS_CHIP))
                                .bg(rgb(theme::colors().panel_alt))
                                .p(px(6.))
                                .font_family(theme::MONO)
                                .text_size(theme::ui_text(8.))
                                .line_height(theme::ui_text(11.))
                                .text_color(rgb(theme::colors().muted))
                                .child(conflict.theirs.clone()),
                        ),
                );
            comparison = comparison.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .text_size(theme::ui_text(8.))
                    .text_color(rgb(theme::colors().faint))
                    .child(format!("#{}", index + 1)),
            );
            conflict_list = conflict_list.child(
                div()
                    .w_full()
                    .p(px(8.))
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .bg(rgb(theme::colors().panel_alt))
                    .child(comparison),
            );
        }
        let manual = session.manual_editor.is_some();
        let mut body = div()
        .id("paper-merge-scroll")
        .flex_1()
        .min_h(px(0.))
        .overflow_y_scroll()
        .p(px(12.))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(theme::ui_text(9.))
                .text_color(rgb(theme::colors().muted))
                .child(tr!(
                    format!(
                        "外部保存了新的源码，{} 处修改需要选择。其余修改已自动合并。",
                        session.outcome.conflicts.len()
                    ),
                    format!(
                        "The file changed on disk. Choose per conflict; {} conflicting region(s).",
                        session.outcome.conflicts.len()
                    )
                )),
        )
        .child(conflict_list);
        if let Some(editor) = &session.manual_editor {
            body = body.child(
                div()
                    .w_full()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .bg(rgb(theme::colors().panel))
                    .p(px(6.))
                    .child(
                        Textarea::new(editor)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .min_h(px(220.))
                            .font_family(theme::MONO)
                            .text_size(theme::ui_text(9.5)),
                    ),
            );
        }
        div()
            .id("paper-merge-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x000000a0))
            .child(
                div()
                    .w(px(720.))
                    .max_h(relative(0.82))
                    .flex()
                    .flex_col()
                    .rounded(px(theme::RADIUS_CARD))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .bg(rgb(theme::colors().panel))
                    .shadow_lg()
                    .child(
                        div()
                            .w_full()
                            .h(px(42.))
                            .flex_shrink_0()
                            .px(px(14.))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("合并外部修改", "Merge external edits")),
                            ),
                    )
                    .child(body)
                    .child(
                        div()
                            .w_full()
                            .h(px(48.))
                            .flex_shrink_0()
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_t_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .child(
                                div()
                                    .id("paper-merge-manual")
                                    .h(px(24.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_merge_manual(window, cx)
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().accent))
                                            .child(if manual {
                                                tr!("使用自动结果", "Use automatic result")
                                            } else {
                                                tr!("手动编辑合并结果", "Edit merged text")
                                            }),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("paper-merge-later")
                                    .h(px(24.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_merge(cx)))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(tr!("稍后处理", "Later")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-merge-apply")
                                    .h(px(24.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(theme::RADIUS_CHIP))
                                    .bg(rgb(theme::colors().accent))
                                    .cursor_pointer()
                                    .hover(|style| style.opacity(0.9))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_merge(window, cx)
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.))
                                            .text_color(rgb(theme::colors().bg))
                                            .child(tr!("合并并推送", "Merge & push")),
                                    ),
                            ),
                    ),
            )
    }

    fn merge_choice_button(
        &self,
        index: usize,
        label: &'static str,
        selected: bool,
        _preview: String,
        resolution: papers::merge::Resolution,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(ElementId::Name(
                format!("paper-merge-choice-{index}-{}", label).into(),
            ))
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(theme::RADIUS_CHIP))
            .border_1()
            .border_color(rgb(if selected {
                theme::colors().accent
            } else {
                theme::colors().border_soft
            }))
            .bg(rgb(if selected {
                theme::colors().selection
            } else {
                theme::colors().panel
            }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_merge_choice(index, resolution.clone(), cx)
            }))
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().muted
                    }))
                    .child(label),
            )
    }
}

impl Render for PaperWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().flex().flex_row().flex_1().min_h(px(0.));
        let body = match self.layout {
            PaperLayout::Split => body
                .child(self.editor_pane(cx))
                .child(self.preview_pane(PreviewSizing::Side, cx)),
            PaperLayout::Editor => body.child(self.editor_pane(cx)),
            PaperLayout::Pdf => {
                if self.show_reference {
                    body.child(self.pdf_area(cx))
                } else {
                    body.child(self.preview_pane(PreviewSizing::Full, cx))
                }
            }
        };
        let mut page = div()
            .on_children_prepainted({
                let origin = self.page_origin.clone();
                move |children: Vec<Bounds<Pixels>>, _, _| {
                    if let Some(bounds) = children.first() {
                        origin.set(Some((
                            f32::from(bounds.origin.x),
                            f32::from(bounds.origin.y),
                        )));
                    }
                }
            })
            .id("paper-workspace")
            .relative()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                // Three-finger drags can end without a mouse-up. Releasing
                // the left button finishes every pointer drag.
                if event.pressed_button == Some(MouseButton::Left) {
                    return;
                }
                let mut changed = false;
                changed |= this.pdf_drag.take().is_some();
                changed |= this.notes_drag.take().is_some();
                if this.page_slider_drag {
                    this.page_slider_drag = false;
                    changed = true;
                }
                changed |= this.selection_drag.take().is_some();
                changed |= this.box_drag.take().is_some();
                if changed {
                    cx.notify();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let modifiers = event.keystroke.modifiers;
                let with_command = modifiers.platform || modifiers.control;
                match event.keystroke.key.as_str() {
                    "b" if with_command && this.editing_block.is_some() => {
                        this.wrap_block_selection("\\textbf{", "}", window, cx);
                        cx.stop_propagation();
                    }
                    "i" if with_command && this.editing_block.is_some() => {
                        this.wrap_block_selection("\\emph{", "}", window, cx);
                        cx.stop_propagation();
                    }
                    "m" if with_command && this.editing_block.is_some() => {
                        this.wrap_block_selection("$", "$", window, cx);
                        cx.stop_propagation();
                    }
                    "backspace" if this.editing_block.is_some() => {
                        this.merge_previous_at_start(window, cx);
                    }
                    "delete" if this.editing_block.is_some() => {
                        this.merge_next_at_end(window, cx);
                    }
                    "enter" if this.selection.is_some() && !with_command && !modifiers.shift => {
                        this.save_selection_note(false, window, cx);
                        cx.stop_propagation();
                    }
                    "enter" if this.editing_block.is_some() && !with_command => {
                        if this.enter_after_heading(window, cx) {
                            cx.stop_propagation();
                        }
                    }
                    "enter" if with_command => {
                        if this.selection.is_some() {
                            this.save_selection_note(modifiers.shift, window, cx);
                        } else if this.editing_block.is_some() {
                            this.commit_block_edit(window, cx);
                        } else {
                            this.compile(cx);
                        }
                        cx.stop_propagation();
                    }
                    "s" if with_command => {
                        if this.view_mode == PaperViewMode::Rich {
                            this.push_edits(window, cx);
                        } else {
                            this.save(cx);
                        }
                        cx.stop_propagation();
                    }
                    "f" if with_command => {
                        this.pdf_search_open = true;
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" if this.pdf_search_open => {
                        let forward = !modifiers.shift;
                        this.step_pdf_search(forward, cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.pdf_search_open => {
                        this.pdf_search_open = false;
                        this.pdf_search_query.clear();
                        this.pdf_search_hits.clear();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "escape" if this.editing_note.is_some() => {
                        this.cancel_note_edit(cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.selection.is_some() => {
                        this.cancel_selection(cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.editing_block.is_some() => {
                        this.cancel_block_edit(cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.insert_menu.is_some() => {
                        this.insert_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "escape" if this.engine_menu_open || this.layout_menu_open => {
                        this.engine_menu_open = false;
                        this.layout_menu_open = false;
                        cx.stop_propagation();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(self.toolbar(cx))
            .child(body);
        if let Some(toast) = self.status_toast() {
            page = page.child(toast);
        }
        if self.engine_menu_open {
            page = page.child(self.engine_menu_overlay(cx));
        }
        if self.layout_menu_open {
            page = page.child(self.layout_menu_overlay(cx));
        }
        if self.insert_menu.is_some() {
            page = page.child(self.insert_menu_overlay(cx));
        }
        if self.merge_session.is_some() {
            page = page.child(self.merge_overlay(cx));
        }
        page
    }
}

fn latex_toolbar_separator() -> Div {
    div()
        .w(px(1.))
        .h(px(14.))
        .mx(px(4.))
        .bg(rgb(theme::colors().border_soft))
}

fn write_editor_snippet(
    editor: &mut EditorState,
    template: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let (text, caret) = prepare_snippet(&editor.value(), editor.selected_range().start, template);
    let length = text.len();
    editor.replace(text, window, cx);
    let start = editor.cursor().saturating_sub(length);
    let caret = start + caret;
    editor.set_selected_range(caret..caret, cx);
    editor.focus(window, cx);
}

fn write_textarea_snippet(
    editor: &mut TextareaState,
    template: &str,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) {
    let (text, caret) = prepare_snippet(&editor.value(), editor.selected_range().start, template);
    let length = text.len();
    editor.replace(text, window, cx);
    let start = editor.cursor().saturating_sub(length);
    let caret = start + caret;
    editor.set_selected_range(caret..caret, cx);
    editor.focus(window, cx);
}

/// Indent every continuation line like the line the snippet is inserted into,
/// then resolve the caret marker. The marker travels with the text, so adding
/// indentation before it cannot leave the caret at the wrong byte.
fn prepare_snippet(text: &str, selection_start: usize, template: &str) -> (String, usize) {
    let indent = line_indent_at(text, selection_start);
    let snippet = indent_snippet(template, &indent);
    let caret = snippet.find(SNIPPET_CARET).unwrap_or(snippet.len());
    (snippet.replace(SNIPPET_CARET, ""), caret)
}

fn line_indent_at(text: &str, offset: usize) -> String {
    let offset = clamp_boundary(text, offset);
    let line_start = text[..offset]
        .rfind('\n')
        .map(|position| position + 1)
        .unwrap_or(0);
    let line_end = text[offset..]
        .find('\n')
        .map(|position| offset + position)
        .unwrap_or(text.len());
    text[line_start..line_end]
        .chars()
        .take_while(|character| matches!(character, ' ' | '\t'))
        .collect()
}

fn indent_snippet(template: &str, indent: &str) -> String {
    if indent.is_empty() {
        return template.to_string();
    }
    let mut output = String::with_capacity(template.len() + indent.len() * 4);
    for (index, line) in template.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
            if line.is_empty() {
                continue;
            }
            output.push_str(indent);
        }
        output.push_str(line);
    }
    output
}

fn collect_citation_keys(dir: &Path, source: &str) -> Vec<String> {
    let mut keys = BTreeSet::new();
    keys.extend(extract_bibitem_keys(source));

    let mut pending = vec![(dir.to_path_buf(), 0usize)];
    while let Some((folder, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth >= 2 {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if name.starts_with('.') || matches!(name, "target" | "build" | "node_modules") {
                    continue;
                }
                pending.push((path, depth + 1));
            } else if path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("bib"))
                && entry
                    .metadata()
                    .map(|metadata| metadata.len() <= 2 * 1024 * 1024)
                    .unwrap_or(false)
                && let Ok(text) = fs::read_to_string(&path)
            {
                keys.extend(extract_bib_keys(&text));
            }
        }
    }
    keys.into_iter().take(200).collect()
}

fn extract_bib_keys(text: &str) -> Vec<String> {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)@\s*([A-Za-z]+)\s*[\{\(]\s*([^,\s\}]+)").expect("valid BibTeX entry")
    });
    ENTRY
        .captures_iter(text)
        .filter_map(|captures| {
            let kind = captures.get(1)?.as_str().to_ascii_lowercase();
            if matches!(kind.as_str(), "comment" | "string" | "preamble") {
                return None;
            }
            let key = captures.get(2)?.as_str().trim();
            (!key.is_empty()).then(|| key.to_string())
        })
        .collect()
}

fn extract_bibitem_keys(text: &str) -> Vec<String> {
    static BIBITEM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\bibitem(?:\[[^\]]*\])?\{([^}]+)\}").expect("valid bibitem pattern")
    });
    BIBITEM
        .captures_iter(text)
        .filter_map(|captures| {
            let key = captures.get(1)?.as_str().trim();
            (!key.is_empty()).then(|| key.to_string())
        })
        .collect()
}

fn clamp_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Map an LSP line/UTF-16-column position onto a byte offset.
fn line_column_offset(text: &str, line: usize, column: usize) -> usize {
    let mut offset = 0;
    for (index, value) in text.split('\n').enumerate() {
        if index == line {
            let mut units = 0;
            for (byte, character) in value.char_indices() {
                if units >= column {
                    return offset + byte;
                }
                units += character.len_utf16();
            }
            return offset + value.len();
        }
        offset += value.len() + 1;
    }
    text.len()
}

fn math_key(latex: &str, display: bool) -> String {
    format!(
        "{}:{:06x}:{}",
        if display { 'd' } else { 'i' },
        theme::colors().text,
        latex
    )
}

fn push_math(
    latex: &str,
    display: bool,
    requests: &mut Vec<(String, String, bool)>,
    seen: &mut HashSet<String>,
) {
    let key = math_key(latex, display);
    if seen.insert(key.clone()) {
        requests.push((key, latex.to_string(), display));
    }
}

fn collect_math(
    runs: &[Inline],
    requests: &mut Vec<(String, String, bool)>,
    seen: &mut HashSet<String>,
) {
    for run in runs {
        match run {
            Inline::Math { latex } => push_math(latex, false, requests, seen),
            Inline::Footnote(inner) => collect_math(inner, requests, seen),
            _ => {}
        }
    }
}

/// Flatten inline runs to a single line of text for headings and captions.
fn inline_plain(runs: &[Inline]) -> String {
    let mut text = String::new();
    for run in runs {
        match run {
            Inline::Text { text: value, .. } => text.push_str(value),
            Inline::Math { latex } => {
                text.push('$');
                text.push_str(latex);
                text.push('$');
            }
            Inline::Cite { keys } => {
                text.push('[');
                text.push_str(keys);
                text.push(']');
            }
            Inline::Ref { target } => {
                text.push('(');
                text.push_str(target);
                text.push(')');
            }
            Inline::Footnote(inner) => {
                text.push('（');
                text.push_str(&inline_plain(inner));
                text.push('）');
            }
            Inline::LineBreak => text.push(' '),
        }
    }
    text
}

/// Split prose into wrapping units: words, whitespace and single CJK glyphs.
fn flow_tokens(text: &str) -> Vec<(String, bool)> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, tokens: &mut Vec<(String, bool)>| {
        if !word.is_empty() {
            tokens.push((std::mem::take(word), false));
        }
    };
    for character in text.chars() {
        if character.is_whitespace() {
            flush(&mut word, &mut tokens);
            tokens.push((character.to_string(), true));
        } else if is_cjk(character) {
            flush(&mut word, &mut tokens);
            tokens.push((character.to_string(), false));
        } else {
            word.push(character);
        }
    }
    flush(&mut word, &mut tokens);
    tokens
}

fn is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x2E80..=0x2EFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x31C0..=0x31EF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

fn is_thumbnail_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
            )
        })
}

/// Versioned thumbnail for a figure so replacing a same-named image reloads.
/// PDF figures are rendered to their first page once.
fn figure_thumbnail(dir: &Path, image: &Path) -> Option<PathBuf> {
    let resolved = resolve_figure_path(dir, image)?;
    let modified = std::fs::metadata(&resolved)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let mut hash = 0xcbf29ce484222325u64;
    for byte in resolved.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let cache = crate::config::app_config_dir()
        .join("paper_figures")
        .join(format!("{hash:016x}-{modified}"));
    if is_thumbnail_path(&resolved) {
        std::fs::create_dir_all(&cache).ok()?;
        let extension = resolved.extension()?.to_str()?.to_ascii_lowercase();
        let output = cache.join(format!("figure.{extension}"));
        if !output.is_file() {
            std::fs::copy(&resolved, &output).ok()?;
        }
        return Some(output);
    }
    if resolved
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        let output = cache.join("figure-page-1.png");
        if output.is_file() {
            return Some(output);
        }
        let rendered = crate::pdf::render_page_at(&resolved, 0, &cache, 2.0).ok()?;
        return Some(rendered.png_path);
    }
    None
}

/// Resolve an `\includegraphics` path against the paper folder, trying the
/// extensions LaTeX would accept when the source omits one.
fn resolve_figure_path(dir: &Path, image: &Path) -> Option<PathBuf> {
    let candidate = if image.is_absolute() {
        image.to_path_buf()
    } else {
        dir.join(image)
    };
    if candidate.is_file() {
        return Some(candidate);
    }
    if candidate.extension().is_none() {
        for extension in ["png", "jpg", "jpeg", "pdf"] {
            let with_extension = candidate.with_extension(extension);
            if with_extension.is_file() {
                return Some(with_extension);
            }
        }
    }
    None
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

#[cfg(test)]
mod latex_insert_tests {
    use super::*;

    #[test]
    fn templates_keep_the_selection_and_place_the_caret() {
        let bold = LatexInsert::Bold.template("word");
        assert_eq!(bold, format!("\\textbf{{word{SNIPPET_CARET}}}"));
        let math = LatexInsert::Math.template("x");
        assert_eq!(math, format!("$x{SNIPPET_CARET}$"));
        let link = LatexInsert::Link.template("text");
        assert_eq!(link, format!("\\href{{{SNIPPET_CARET}}}{{text}}"));
        let cite = LatexInsert::Citation.template("lee2024");
        assert_eq!(cite, format!("\\cite{{lee2024}}{SNIPPET_CARET}"));
        let comment = LatexInsert::Comment.template("a\nb");
        assert_eq!(comment, format!("% a\n% b\n{SNIPPET_CARET}"));
    }

    #[test]
    fn block_templates_are_complete_latex() {
        let figure = LatexInsert::Figure.template("");
        assert!(figure.contains("\\begin{figure}"));
        assert!(figure.contains("\\includegraphics[width=0.8\\linewidth]{"));
        assert!(figure.contains("\\end{figure}"));
        let table = LatexInsert::Table.template("");
        assert!(table.contains("\\begin{tabular}{lcr}"));
        assert!(table.contains("Header 1 & Header 2 & Header 3 \\\\"));
        assert!(table.contains("\\end{table}"));
        for template in [figure, table] {
            assert!(template.starts_with("\\begin{"));
            assert!(!template.starts_with(' '));
        }
    }

    #[test]
    fn snippets_indent_continuation_lines_and_drop_the_marker() {
        let template = "a\nb\n\nc";
        let (text, caret) = prepare_snippet("  x", 3, &format!("{template}{SNIPPET_CARET}"));
        assert_eq!(text, "a\n  b\n\n  c");
        assert_eq!(caret, "a\n  b\n\n  c".len());

        let (text, caret) = prepare_snippet("x", 1, &format!("\\cite{{{SNIPPET_CARET}}}"));
        assert_eq!(text, "\\cite{}");
        assert_eq!(caret, "\\cite{".len());
        assert!(!text.contains(SNIPPET_CARET));
    }

    #[test]
    fn indentation_follows_the_line_the_caret_is_on() {
        // The whole line's leading indent counts, wherever the caret sits on it.
        assert_eq!(line_indent_at("  a\n    b", 8), "    ");
        assert_eq!(line_indent_at("  a\n    b", 7), "    ");
        assert_eq!(line_indent_at("\tfoo", 2), "\t");
        assert_eq!(line_indent_at("abc", 1), "");
        // A caret past a non-space character keeps the line's leading indent.
        assert_eq!(line_indent_at("    return x", 11), "    ");
    }

    #[test]
    fn citation_keys_come_from_bib_files_and_bibitems() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("refs.bib"),
            "@article{lee2024,\n  title = {Dense}}\n@Comment{ignored}\n@string{x = \"y\"}\n@book{doe99, title={T}}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("sub")).unwrap();
        fs::write(
            dir.path().join("sub").join("more.bib"),
            "@inproceedings{smith25, title={S}}",
        )
        .unwrap();
        fs::write(dir.path().join("notes.txt"), "@article{notabib, title={N}}").unwrap();

        let source = "\\bibitem{hand} Hand.\n\\bibitem[opt]{hand2} Hand 2.\n";
        let keys = collect_citation_keys(dir.path(), source);
        assert_eq!(keys, vec!["doe99", "hand", "hand2", "lee2024", "smith25"]);
    }

    #[test]
    fn bib_extraction_skips_non_entries_and_braces() {
        assert_eq!(
            extract_bib_keys("@misc{a-key_1, x={1}}\n@preamble{\"x\"}\n@comment{no}\n"),
            vec!["a-key_1"]
        );
        assert!(extract_bib_keys("plain text with {braces}").is_empty());
        assert_eq!(
            extract_bibitem_keys("\\bibitem{} empty\n\\bibitem{ok}"),
            vec!["ok"]
        );
    }

    #[test]
    fn symbol_palette_commands_are_valid_math() {
        assert!(LATEX_SYMBOLS.len() >= 24);
        for (glyph, command) in LATEX_SYMBOLS {
            assert!(!glyph.is_empty());
            assert!(command.starts_with('\\'), "{command}");
            assert!(!command.contains('{'));
        }
    }
}
