use std::{path::PathBuf, time::Duration};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity, Focusable,
    FontWeight, KeyBinding, PathPromptOptions, Render, ScrollHandle, ScrollStrategy,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowControlArea,
    WindowOptions, actions, div, prelude::*, px, rgb, rgba, size, uniform_list,
};
use gpui_platform::application;

use crate::{
    assets, config,
    data::{
        self,
        model::{Item, Library, LibrarySource, SortMode, ViewFilter, friendly_date},
    },
    i18n::{self, item_type_label, tr},
    theme,
    ui::{
        self,
        note_workspace::{NoteEvent, NoteWorkspace},
        text_input::TextInput,
    },
};

actions!(
    openliterature,
    [
        SelectNext,
        SelectPrev,
        FocusSearch,
        ReloadLibrary,
        ToggleSidebar,
        ToggleDetails,
        OpenSelected,
        OpenCommandPalette,
        OpenQuickOpen,
        Dismiss,
        CopyCitation,
        OpenDataFolder,
        ToggleTheme,
        ToggleLanguage,
        OpenSettings,
        SettingsDismiss,
        OpenImport,
        ImportConfirm,
        ImportDismiss,
        OpenNote,
        SaveNote,
        Quit,
        PaletteNext,
        PalettePrev,
        PaletteConfirm,
        PaletteDismiss
    ]
);

pub fn run() {
    let startup = StartupOptions::parse();
    if let Some(identifier) = startup.add.clone() {
        let root = resolve_library_root(&startup).unwrap_or_else(config::default_library_root);
        match data::import::import(&root, &identifier) {
            Ok(summary) => {
                println!("imported={} title={}", summary.key, summary.title);
                println!("folder={}", summary.folder.display());
                if let Some(pdf) = summary.pdf_path {
                    println!("pdf={} pages={}", pdf.display(), summary.page_count);
                }
            }
            Err(error) => {
                eprintln!("import failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if startup.dump {
        print_dump(&startup);
        return;
    }

    application().with_assets(assets::Assets).run(move |cx| {
        if let Err(error) = assets::load_fonts(cx) {
            eprintln!("could not register bundled fonts: {error:#}");
        }
        gpui_component::init(cx);
        gpui_component::Theme::update(cx, |theme| {
            theme.font_family = theme::SANS.into();
            theme.font_size = px(14.);
        });
        crate::ui::text_input::bind_keys(cx);
        bind_app_keys(cx);

        let root = resolve_library_root(&startup);
        let loaded_data = if startup.demo {
            Some(data::load(None, true))
        } else {
            root.as_ref().map(|root| data::load(Some(root), false))
        };
        let default_root = root.clone().unwrap_or_else(config::default_library_root);
        let view_startup = startup.clone();
        let bounds = Bounds {
            origin: gpui::point(px(40.0), px(20.0)),
            size: size(px(1400.0), px(560.0)),
        };

        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("OpenLiterature".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1100.0), px(540.0))),
                focus: true,
                show: true,
                ..Default::default()
            },
            move |window, cx| {
                if let Some(display) = cx.displays().first() {
                    // `visible_bounds` is already in logical pixels, so the
                    // margins and clamps below stay in the same unit as the
                    // window bounds.
                    let visible = display.visible_bounds();
                    let width = (visible.size.width.as_f32() - 100.0).clamp(1000.0, 1400.0);
                    let height = (visible.size.height.as_f32() - 80.0).clamp(540.0, 860.0);
                    window.resize(size(px(width), px(height)));
                }
                apply_windows_titlebar_theme(window);
                let view =
                    cx.new(|cx| OpenLiterature::new(loaded_data, view_startup, default_root, cx));
                let focus = view.read(cx).initial_focus(cx);
                window.focus(&focus, cx);
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn bind_app_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some("OpenLiterature")),
        KeyBinding::new("up", SelectPrev, Some("OpenLiterature")),
        KeyBinding::new("enter", OpenSelected, Some("OpenLiterature")),
        KeyBinding::new("ctrl-f", FocusSearch, Some("OpenLiterature")),
        KeyBinding::new("ctrl-r", ReloadLibrary, Some("OpenLiterature")),
        KeyBinding::new("f5", ReloadLibrary, Some("OpenLiterature")),
        KeyBinding::new("ctrl-b", ToggleSidebar, Some("OpenLiterature")),
        KeyBinding::new("ctrl-alt-b", ToggleDetails, Some("OpenLiterature")),
        KeyBinding::new("ctrl-shift-p", OpenCommandPalette, Some("OpenLiterature")),
        KeyBinding::new("ctrl-p", OpenQuickOpen, Some("OpenLiterature")),
        KeyBinding::new("escape", Dismiss, Some("OpenLiterature")),
        KeyBinding::new("ctrl-shift-c", CopyCitation, Some("OpenLiterature")),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, Some("OpenLiterature")),
        KeyBinding::new("ctrl-shift-l", ToggleLanguage, Some("OpenLiterature")),
        KeyBinding::new("ctrl-,", OpenSettings, Some("OpenLiterature")),
        KeyBinding::new("escape", SettingsDismiss, Some("Settings")),
        KeyBinding::new("ctrl-n", OpenImport, Some("OpenLiterature")),
        KeyBinding::new("ctrl-e", OpenNote, Some("OpenLiterature")),
        KeyBinding::new("ctrl-s", SaveNote, Some("OpenLiterature")),
        KeyBinding::new("enter", ImportConfirm, Some("Import")),
        KeyBinding::new("escape", ImportDismiss, Some("Import")),
        KeyBinding::new("down", PaletteNext, Some("Palette")),
        KeyBinding::new("up", PalettePrev, Some("Palette")),
        KeyBinding::new("enter", PaletteConfirm, Some("Palette")),
        KeyBinding::new("escape", PaletteDismiss, Some("Palette")),
    ]);
}

#[derive(Clone)]
struct StartupOptions {
    library: Option<PathBuf>,
    demo: bool,
    dump: bool,
    add: Option<String>,
}

impl StartupOptions {
    fn parse() -> Self {
        let mut options = Self {
            library: None,
            demo: false,
            dump: false,
            add: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--demo" => options.demo = true,
                "--dump" => options.dump = true,
                "--add" => {
                    if let Some(identifier) = args.next() {
                        options.add = Some(identifier);
                    }
                }
                "--library" => {
                    if let Some(path) = args.next() {
                        options.library = Some(PathBuf::from(path));
                    }
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other if other.starts_with("--library=") => {
                    options.library = Some(PathBuf::from(other.trim_start_matches("--library=")));
                }
                other if other.starts_with("--add=") => {
                    options.add = Some(other.trim_start_matches("--add=").to_string());
                }
                other => eprintln!("unknown argument: {other}"),
            }
        }
        options
    }
}

fn print_help() {
    println!(
        "OpenLiterature - 基于 Rust 与 GPUI 的本地文献管理器\n\n\
         用法: openliterature [--library <路径>] [--add <标识>] [--demo] [--dump]\n\n\
         选项:\n  \
         --library <路径>  指定书库文件夹；默认为“文档/OpenLiterature”\n  \
         --add <标识>      导入 arXiv ID 或 DOI 后退出\n  \
         --demo            使用内置示例书库\n  \
         --dump            在终端打印书库摘要后退出\n  \
         --help            显示此帮助"
    );
}

fn resolve_library_root(startup: &StartupOptions) -> Option<PathBuf> {
    startup
        .library
        .clone()
        .or_else(|| {
            std::env::var("OPENLITERATURE_LIBRARY")
                .ok()
                .map(PathBuf::from)
        })
        .or_else(|| config::load().library_root)
}

fn print_dump(startup: &StartupOptions) {
    let root = resolve_library_root(startup);
    let loaded = data::load(root.as_deref(), startup.demo);
    let library = loaded.library;
    println!(
        "source={:?} items={} collections={} tags={} with_pdf={}",
        library.source.label(),
        library.stats.items,
        library.stats.collections,
        library.stats.tags,
        library.stats.with_pdf
    );
    if let Some(notice) = loaded.notice {
        println!("notice={}", notice.text());
    }
    for item in library.items.iter().take(10) {
        println!(
            "{}\t{}\t{}\t{}",
            item.year_label(),
            item.type_label(),
            item.creator_summary(3),
            item.title
        );
    }
}

struct OpenLiterature {
    library: Library,
    notice: Option<data::Notice>,
    query: String,
    filter: ViewFilter,
    sort: SortMode,
    filtered: Vec<usize>,
    selected: Option<i64>,
    show_sidebar: bool,
    show_details: bool,
    search_input: Entity<TextInput>,
    palette_input: Entity<TextInput>,
    palette: Option<Palette>,
    scroll_handle: UniformListScrollHandle,
    detail_scroll: ScrollHandle,
    focus_handle: gpui::FocusHandle,
    startup: StartupOptions,
    status_message: Option<String>,
    status_generation: u64,
    onboarding: bool,
    library_root: PathBuf,
    onboarding_input: Entity<TextInput>,
    onboarding_error: Option<String>,
    note_workspace: Option<Entity<NoteWorkspace>>,
    note_subscription: Option<gpui::Subscription>,
    import_open: bool,
    import_input: Entity<TextInput>,
    import_busy: bool,
    import_error: Option<String>,
    settings_open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteMode {
    Commands,
    QuickOpen,
}

#[derive(Clone, Copy, Debug)]
struct Palette {
    mode: PaletteMode,
    index: usize,
}

#[derive(Clone, Copy, Debug)]
enum CommandAction {
    Reload,
    FocusSearch,
    ToggleSidebar,
    ToggleDetails,
    CopyCitation,
    OpenDataFolder,
    OpenSettings,
    OpenImport,
    OpenNote,
    SaveNote,
    Quit,
}

struct Command {
    name_zh: &'static str,
    name_en: &'static str,
    detail_zh: &'static str,
    detail_en: &'static str,
    shortcut: &'static str,
    action: CommandAction,
}

impl Command {
    fn name(&self) -> &'static str {
        if i18n::is_zh() {
            self.name_zh
        } else {
            self.name_en
        }
    }

    fn detail(&self) -> &'static str {
        if i18n::is_zh() {
            self.detail_zh
        } else {
            self.detail_en
        }
    }
}

const COMMANDS: &[Command] = &[
    Command {
        name_zh: "重新载入书库",
        name_en: "Reload Library",
        detail_zh: "从磁盘重新读取书库数据库",
        detail_en: "Re-read the library database from disk",
        shortcut: "Ctrl R",
        action: CommandAction::Reload,
    },
    Command {
        name_zh: "聚焦搜索",
        name_en: "Focus Search",
        detail_zh: "跳转到书库搜索框",
        detail_en: "Jump to the library search field",
        shortcut: "Ctrl F",
        action: CommandAction::FocusSearch,
    },
    Command {
        name_zh: "显示或隐藏侧边栏",
        name_en: "Toggle Sidebar",
        detail_zh: "显示或隐藏书库导航",
        detail_en: "Show or hide the library navigation",
        shortcut: "Ctrl B",
        action: CommandAction::ToggleSidebar,
    },
    Command {
        name_zh: "显示或隐藏详情",
        name_en: "Toggle Details",
        detail_zh: "显示或隐藏文献详情面板",
        detail_en: "Show or hide the item details pane",
        shortcut: "Ctrl Alt B",
        action: CommandAction::ToggleDetails,
    },
    Command {
        name_zh: "复制引用",
        name_en: "Copy Citation",
        detail_zh: "将所选文献复制为纯文本引用",
        detail_en: "Copy the selected item as a plain-text citation",
        shortcut: "Ctrl Shift C",
        action: CommandAction::CopyCitation,
    },
    Command {
        name_zh: "打开书库文件夹",
        name_en: "Open Library Folder",
        detail_zh: "在资源管理器中打开书库所在目录",
        detail_en: "Open the library folder in Explorer",
        shortcut: "",
        action: CommandAction::OpenDataFolder,
    },
    Command {
        name_zh: "添加文献",
        name_en: "Add Paper",
        detail_zh: "用 arXiv ID 或 DOI 导入论文、PDF 与笔记",
        detail_en: "Import a paper, PDF and notes by arXiv ID or DOI",
        shortcut: "Ctrl N",
        action: CommandAction::OpenImport,
    },
    Command {
        name_zh: "打开笔记",
        name_en: "Open Notes",
        detail_zh: "打开所选文献的 Markdown 工作区",
        detail_en: "Open the selected item's Markdown workspace",
        shortcut: "Ctrl E",
        action: CommandAction::OpenNote,
    },
    Command {
        name_zh: "保存笔记",
        name_en: "Save Notes",
        detail_zh: "保存当前 Markdown 笔记到文献文件夹",
        detail_en: "Save the current Markdown note into the item folder",
        shortcut: "Ctrl S",
        action: CommandAction::SaveNote,
    },
    Command {
        name_zh: "设置",
        name_en: "Settings",
        detail_zh: "外观、语言与书库文件夹",
        detail_en: "Appearance, language and library folder",
        shortcut: "Ctrl ,",
        action: CommandAction::OpenSettings,
    },
    Command {
        name_zh: "退出 OpenLiterature",
        name_en: "Quit OpenLiterature",
        detail_zh: "关闭应用",
        detail_en: "Close the application",
        shortcut: "",
        action: CommandAction::Quit,
    },
];

impl OpenLiterature {
    fn new(
        loaded: Option<data::LoadedLibrary>,
        startup: StartupOptions,
        default_root: PathBuf,
        cx: &mut Context<Self>,
    ) -> Self {
        let onboarding = loaded.is_none();
        let loaded = loaded.unwrap_or_else(|| data::LoadedLibrary {
            library: data::empty_library(&default_root),
            notice: None,
        });
        let library_root = match &loaded.library.source {
            LibrarySource::Local { data_dir, .. } => data_dir.clone(),
            LibrarySource::Demo => default_root.clone(),
        };
        let query = String::new();
        let filter = ViewFilter::All;
        let sort = SortMode::Added;
        let filtered = loaded.library.filtered_indices(&filter, &query, sort);
        let selected = filtered
            .first()
            .map(|index| loaded.library.items[*index].id);
        let search_input = cx.new(|cx| TextInput::new(i18n::search_placeholder(), cx));
        let palette_input = cx.new(|cx| TextInput::new(i18n::command_placeholder(), cx));
        let onboarding_input = cx.new(|cx| {
            TextInput::with_content(
                tr!("书库文件夹路径", "Library folder path"),
                default_root.display().to_string(),
                cx,
            )
        });
        let import_input = cx.new(|cx| {
            TextInput::with_content(tr!("arXiv ID、DOI 或链接", "arXiv ID, DOI or URL"), "", cx)
        });

        cx.observe(&search_input, |this, input, cx| {
            let query = input.read(cx).content().to_string();
            if query != this.query {
                this.query = query;
                this.refilter(cx);
            }
        })
        .detach();

        cx.observe(&palette_input, |this, _input, cx| {
            if let Some(palette) = this.palette.as_mut() {
                palette.index = 0;
            }
            cx.notify();
        })
        .detach();

        Self {
            library: loaded.library,
            notice: loaded.notice,
            query,
            filter,
            sort,
            filtered,
            selected,
            show_sidebar: true,
            show_details: true,
            search_input,
            palette_input,
            palette: None,
            scroll_handle: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            startup,
            status_message: None,
            status_generation: 0,
            onboarding,
            library_root,
            onboarding_input,
            onboarding_error: None,
            note_workspace: None,
            note_subscription: None,
            import_open: false,
            import_input,
            import_busy: false,
            import_error: None,
            settings_open: false,
        }
    }

    fn open_note_workspace(&mut self, item_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let workspace = cx.new(|cx| NoteWorkspace::new(&item, window, cx));
        let subscription =
            cx.subscribe(
                &workspace,
                |this, _workspace, event: &NoteEvent, cx| match event {
                    NoteEvent::Closed => {
                        this.note_workspace = None;
                        this.note_subscription = None;
                        cx.notify();
                    }
                    NoteEvent::Saved { item_id, markdown } => {
                        if let Some(item) = this
                            .library
                            .items
                            .iter_mut()
                            .find(|item| item.id == *item_id)
                        {
                            if let Some(note) = item.notes.first_mut() {
                                note.text = markdown.clone();
                            }
                        }
                        this.set_status(tr!("笔记已保存", "Note saved"), cx);
                    }
                    NoteEvent::Error(error) => {
                        this.set_status(error.clone(), cx);
                    }
                },
            );
        self.note_subscription = Some(subscription);
        self.note_workspace = Some(workspace.clone());
        workspace.update(cx, |workspace, cx| workspace.ensure_pdf(cx));
        cx.notify();
    }

    fn close_note_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(workspace) = self.note_workspace.take() {
            workspace.update(cx, |workspace, cx| workspace.save(cx));
        }
        self.note_subscription = None;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn open_note_for_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.selected_item() {
            let id = item.id;
            self.open_note_workspace(id, window, cx);
        }
    }

    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import_open = true;
        self.import_error = None;
        self.import_busy = false;
        self.import_input
            .update(cx, |input, cx| input.clear(window, cx));
        let focus = self.import_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.import_busy {
            return;
        }
        self.import_open = false;
        self.import_error = None;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_import(&mut self, cx: &mut Context<Self>) {
        if self.import_busy {
            return;
        }
        let identifier = self.import_input.read(cx).content().trim().to_string();
        if identifier.is_empty() {
            self.import_error =
                Some(tr!("请输入 arXiv ID 或 DOI。", "Enter an arXiv ID or DOI.").to_string());
            cx.notify();
            return;
        }
        self.import_busy = true;
        self.import_error = None;
        cx.notify();
        let root = self.library_root.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { data::import::import(&root, &identifier) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.import_busy = false;
                match result {
                    Ok(summary) => {
                        let loaded = data::load(Some(&this.library_root), false);
                        this.library = loaded.library;
                        this.notice = loaded.notice;
                        this.query.clear();
                        this.filter = ViewFilter::All;
                        this.selected = this
                            .library
                            .items
                            .iter()
                            .find(|item| item.key == summary.key)
                            .map(|item| item.id);
                        this.refilter(cx);
                        this.import_open = false;
                        this.import_error = None;
                        this.set_status(
                            if i18n::is_zh() {
                                format!("已导入《{}》", summary.title)
                            } else {
                                format!("Imported “{}”", summary.title)
                            },
                            cx,
                        );
                    }
                    Err(error) => {
                        this.import_error = Some(format!("{error:#}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn initial_focus(&self, cx: &App) -> gpui::FocusHandle {
        if self.onboarding {
            self.onboarding_input.read(cx).focus_handle(cx)
        } else {
            self.search_input.read(cx).focus_handle(cx)
        }
    }

    fn create_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.onboarding_input.read(cx).content().trim().to_string();
        if raw.is_empty() {
            self.onboarding_error = Some(
                tr!(
                    "请输入一个书库文件夹路径。",
                    "Choose a folder for your library."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        let root = PathBuf::from(raw);
        match crate::data::library_db::ensure_library(&root) {
            Ok(library) => {
                if let Err(error) = config::save_library_root(&root) {
                    self.onboarding_error = Some(format!(
                        "{}: {error}",
                        tr!("无法保存设置", "Could not save settings")
                    ));
                    cx.notify();
                    return;
                }
                self.notice = library.items.is_empty().then(|| {
                    data::Notice::new(
                        "书库已创建。点击右上角“添加文献”，用 arXiv ID 或 DOI 导入第一篇论文。",
                        "Library created. Use “Add paper” in the toolbar to import a paper by arXiv ID or DOI.",
                    )
                });
                self.library = library;
                self.library_root = root;
                self.onboarding = false;
                self.onboarding_error = None;
                self.query.clear();
                self.filter = ViewFilter::All;
                self.refilter(cx);
                let handle = self.search_input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                self.set_status(tr!("书库已就绪", "Library ready"), cx);
            }
            Err(error) => {
                self.onboarding_error = Some(format!(
                    "{}: {error:#}",
                    tr!("无法创建书库", "Could not create library")
                ));
                cx.notify();
            }
        }
    }

    fn browse_library(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("选择书库文件夹", "Choose a library folder").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.first() {
                    let path = path.display().to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.onboarding_input
                            .update(cx, |input, cx| input.replace_content(path, cx));
                        this.onboarding_error = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn render_onboarding(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let focused = self
            .onboarding_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let error = self.onboarding_error.clone();
        let mut card = div()
            .w(px(640.))
            .flex()
            .flex_col()
            .gap_4()
            .p(px(28.))
            .rounded_lg()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(40.))
                            .rounded(px(10.))
                            .bg(rgb(theme::colors().accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon("book-open", 22., theme::colors().bg)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("选择书库文件夹", "Choose your library folder")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "所有 PDF、Markdown 笔记和图片都会保存在这个文件夹里。",
                                        "Every PDF, Markdown note and image will live in this folder."
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(rgb(theme::colors().text))
                    .child(tr!(
                        "每篇文献对应一个独立文件夹，包含论文 PDF、Obsidian 风格的 notes.md 和 images/ 附件目录。书库数据库与全部资料都在你选择的路径下。",
                        "Each paper gets its own folder with the PDF, an Obsidian-friendly notes.md and an images/ attachment directory. The index and all files stay under the path you choose."
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .h(px(36.))
                            .flex()
                            .items_center()
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(if focused {
                                theme::colors().accent
                            } else {
                                theme::colors().border
                            }))
                            .child(self.onboarding_input.clone()),
                    )
                    .child(
                        div()
                            .id("browse-library")
                            .h(px(36.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.browse_library(cx)))
                            .child(ui::icon("folder-open", 14., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("浏览…", "Browse…")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("create-library")
                            .h(px(36.))
                            .px(px(18.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_library(window, cx);
                            }))
                            .child(ui::icon("folder-open", 14., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("创建并打开书库", "Create and open library")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "已有书库时直接选择原文件夹即可。",
                                "If the folder already has a library, choosing it opens it."
                            )),
                    ),
            );
        if let Some(error) = error {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 13., theme::colors().red))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::colors().red))
                            .child(error),
                    ),
            );
        }
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p(px(12.))
                .rounded(px(6.))
                .bg(rgb(theme::colors().panel_alt))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .child(ui::section_label(tr!("文件夹结构", "FOLDER LAYOUT")))
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(16.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().muted))
                        .child(
                            "OpenLiterature/
  library.sqlite
  items/
    vaswani-2017-attention/
      paper.pdf
      notes.md
      images/",
                        ),
                ),
        );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .text_size(px(13.))
            .key_context("Onboarding")
            .child(card)
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.filtered = self
            .library
            .filtered_indices(&self.filter, &self.query, self.sort);
        let selected_visible = self.selected.is_some_and(|id| {
            self.filtered
                .iter()
                .any(|index| self.library.items[*index].id == id)
        });
        if !selected_visible {
            self.selected = self
                .filtered
                .first()
                .map(|index| self.library.items[*index].id);
        }
        if !self.filtered.is_empty() {
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn set_filter(&mut self, filter: ViewFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.refilter(cx);
        self.reset_detail_scroll();
    }

    fn select_relative(&mut self, delta: i32, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        let current = self
            .selected
            .and_then(|id| {
                self.filtered
                    .iter()
                    .position(|index| self.library.items[*index].id == id)
            })
            .unwrap_or(0);
        let last = self.filtered.len() - 1;
        let next = (current as i32 + delta).clamp(0, last as i32) as usize;
        self.selected = Some(self.library.items[self.filtered[next]].id);
        self.scroll_handle
            .scroll_to_item(next, ScrollStrategy::Nearest);
        self.reset_detail_scroll();
        cx.notify();
    }

    fn select_item(&mut self, item_id: i64, _window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(item_id);
        if let Some(position) = self
            .filtered
            .iter()
            .position(|index| self.library.items[*index].id == item_id)
        {
            self.scroll_handle
                .scroll_to_item(position, ScrollStrategy::Nearest);
        }
        self.reset_detail_scroll();
        cx.notify();
    }

    fn reset_detail_scroll(&self) {
        self.detail_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.search_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn selected_item(&self) -> Option<&Item> {
        self.selected
            .and_then(|id| self.library.items.iter().find(|item| item.id == id))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let loaded = if self.startup.demo {
            data::load(None, true)
        } else {
            data::load(Some(&self.library_root), false)
        };
        self.library = loaded.library;
        self.notice = loaded.notice;
        if let ViewFilter::Collection(id) = self.filter {
            if self.library.collection(id).is_none() {
                self.filter = ViewFilter::All;
            }
        }
        self.refilter(cx);
        self.set_status(
            if i18n::is_zh() {
                format!(
                    "已重新载入 {} 条文献",
                    format_count(self.library.stats.items)
                )
            } else {
                format!("Reloaded {} items", format_count(self.library.stats.items))
            },
            cx,
        );
    }

    fn set_status(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.status_generation = self.status_generation.wrapping_add(1);
        let generation = self.status_generation;
        self.status_message = Some(message.into());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                if this.status_generation == generation {
                    this.status_message = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn set_theme(&mut self, light: bool, window: &mut Window, cx: &mut Context<Self>) {
        theme::set_light_mode(light);
        gpui_component::Theme::change(
            if light {
                gpui_component::ThemeMode::Light
            } else {
                gpui_component::ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        apply_windows_titlebar_theme(window);
        self.set_status(
            if light {
                tr!("已切换到亮色主题", "Switched to light theme")
            } else {
                tr!("已切换到暗色主题", "Switched to dark theme")
            },
            cx,
        );
    }

    fn toggle_theme_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(!theme::is_light_mode(), window, cx);
    }

    fn set_language(&mut self, lang: i18n::Lang, cx: &mut Context<Self>) {
        i18n::set_lang(lang);
        self.search_input.update(cx, |input, cx| {
            input.set_placeholder(i18n::search_placeholder());
            cx.notify();
        });
        if let Some(palette) = self.palette {
            let placeholder = match palette.mode {
                PaletteMode::Commands => i18n::command_placeholder(),
                PaletteMode::QuickOpen => i18n::quick_open_placeholder(),
            };
            self.palette_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder);
                cx.notify();
            });
        }
        self.set_status(
            if lang == i18n::Lang::Zh {
                "已切换到中文"
            } else {
                "Switched to English"
            },
            cx,
        );
    }

    fn toggle_language_action(&mut self, cx: &mut Context<Self>) {
        self.set_language(i18n::lang().next(), cx);
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.import_open = false;
        self.palette = None;
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn copy_citation(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item() else {
            return;
        };
        let citation = item.citation();
        cx.write_to_clipboard(ClipboardItem::new_string(citation));
        self.set_status(
            tr!("引用已复制到剪贴板", "Citation copied to clipboard"),
            cx,
        );
    }

    fn open_attachment(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = path else {
            self.set_status(
                tr!("此文献没有附件路径", "This item has no attachment path"),
                cx,
            );
            return;
        };
        if path.exists() {
            cx.open_with_system(&path);
            self.set_status(
                if i18n::is_zh() {
                    format!(
                        "已打开 {}",
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("附件")
                    )
                } else {
                    format!(
                        "Opened {}",
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("attachment")
                    )
                },
                cx,
            );
        } else {
            self.set_status(
                if i18n::is_zh() {
                    format!("未找到附件：{}", path.display())
                } else {
                    format!("Attachment not found: {}", path.display())
                },
                cx,
            );
        }
    }

    fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        if url.is_empty() {
            return;
        }
        cx.open_url(&url);
        self.set_status(
            tr!(
                "已在默认浏览器中打开链接",
                "Opened link in the default browser"
            ),
            cx,
        );
    }

    fn open_data_folder(&mut self, cx: &mut Context<Self>) {
        let path = match &self.library.source {
            LibrarySource::Local { data_dir, .. } => data_dir.clone(),
            LibrarySource::Demo => {
                let path = std::env::temp_dir().join("openliterature-demo");
                let _ = std::fs::create_dir_all(&path);
                path
            }
        };
        cx.open_with_system(&path);
        self.set_status(
            if i18n::is_zh() {
                format!("已打开 {}", path.display())
            } else {
                format!("Opened {}", path.display())
            },
            cx,
        );
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item() else {
            return;
        };
        if let Some(attachment) = item.attachments.first() {
            self.open_attachment(attachment.path.clone(), cx);
        } else if !item.url.is_empty() {
            let url = item.url.clone();
            self.open_url(url, cx);
        } else if !item.doi.is_empty() {
            let url = format!("https://doi.org/{}", item.doi);
            self.open_url(url, cx);
        } else {
            self.set_status(
                tr!(
                    "此文献没有附件或链接",
                    "No attachment or link for this item"
                ),
                cx,
            );
        }
    }

    fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = Some(Palette { mode, index: 0 });
        self.palette_input.update(cx, |input, cx| {
            input.clear(window, cx);
            input.set_placeholder(match mode {
                PaletteMode::Commands => i18n::command_placeholder(),
                PaletteMode::QuickOpen => i18n::quick_open_placeholder(),
            });
            cx.notify();
        });
        let handle = self.palette_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_search(window, cx);
        cx.notify();
    }

    fn palette_query(&self, cx: &Context<Self>) -> String {
        self.palette_input.read(cx).content().trim().to_lowercase()
    }

    fn filtered_commands(&self, query: &str) -> Vec<&'static Command> {
        COMMANDS
            .iter()
            .filter(|command| {
                query.is_empty()
                    || command.name().to_lowercase().contains(query)
                    || command.detail().to_lowercase().contains(query)
            })
            .collect()
    }

    fn palette_item_matches(&self, query: &str) -> Vec<usize> {
        let sort = if query.is_empty() {
            SortMode::Added
        } else {
            SortMode::Title
        };
        let mut matches = self.library.filtered_indices(&ViewFilter::All, query, sort);
        matches.truncate(8);
        matches
    }

    fn palette_len(&self, cx: &Context<Self>) -> usize {
        let query = self.palette_query(cx);
        match self.palette.map(|palette| palette.mode) {
            Some(PaletteMode::Commands) => self.filtered_commands(&query).len(),
            Some(PaletteMode::QuickOpen) => self.palette_item_matches(&query).len(),
            None => 0,
        }
    }

    fn palette_move(&mut self, delta: i32, cx: &mut Context<Self>) {
        let len = self.palette_len(cx);
        if len == 0 {
            return;
        }
        if let Some(palette) = self.palette.as_mut() {
            let len = len as i32;
            palette.index = (palette.index as i32 + delta).rem_euclid(len) as usize;
            cx.notify();
        }
    }

    fn run_command(&mut self, action: CommandAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            CommandAction::Reload => self.reload(cx),
            CommandAction::FocusSearch => self.focus_search(window, cx),
            CommandAction::ToggleSidebar => {
                self.show_sidebar = !self.show_sidebar;
                cx.notify();
            }
            CommandAction::ToggleDetails => {
                self.show_details = !self.show_details;
                cx.notify();
            }
            CommandAction::CopyCitation => self.copy_citation(cx),
            CommandAction::OpenDataFolder => self.open_data_folder(cx),
            CommandAction::OpenSettings => self.open_settings(window, cx),
            CommandAction::OpenImport => self.open_import(window, cx),
            CommandAction::OpenNote => self.open_note_for_selected(window, cx),
            CommandAction::SaveNote => {
                if let Some(workspace) = &self.note_workspace {
                    let workspace = workspace.clone();
                    workspace.update(cx, |workspace, cx| workspace.save(cx));
                }
            }
            CommandAction::Quit => cx.quit(),
        }
    }

    fn palette_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette else {
            return;
        };
        let query = self.palette_query(cx);
        match palette.mode {
            PaletteMode::Commands => {
                let commands = self.filtered_commands(&query);
                if let Some(command) =
                    commands.get(palette.index.min(commands.len().saturating_sub(1)))
                {
                    let action = command.action;
                    self.close_palette(window, cx);
                    self.run_command(action, window, cx);
                }
            }
            PaletteMode::QuickOpen => {
                let matches = self.palette_item_matches(&query);
                if let Some(index) = matches.get(palette.index.min(matches.len().saturating_sub(1)))
                {
                    let item_id = self.library.items[*index].id;
                    self.close_palette(window, cx);
                    self.quick_open(item_id, window, cx);
                }
            }
        }
    }

    fn quick_open(&mut self, item_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = ViewFilter::All;
        self.query.clear();
        self.search_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.refilter(cx);
        self.selected = Some(item_id);
        if let Some(position) = self
            .filtered
            .iter()
            .position(|index| self.library.items[*index].id == item_id)
        {
            self.scroll_handle
                .scroll_to_item(position, ScrollStrategy::Center);
        }
        self.reset_detail_scroll();
        cx.notify();
    }

    // Actions -----------------------------------------------------------------

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.select_relative(1, cx);
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.select_relative(-1, cx);
    }

    fn focus_search_action(
        &mut self,
        _: &FocusSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
    }

    fn reload_action(&mut self, _: &ReloadLibrary, _: &mut Window, cx: &mut Context<Self>) {
        self.reload(cx);
    }

    fn toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar = !self.show_sidebar;
        cx.notify();
    }

    fn toggle_details(&mut self, _: &ToggleDetails, _: &mut Window, cx: &mut Context<Self>) {
        self.show_details = !self.show_details;
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_theme_action(window, cx);
    }

    fn toggle_language(&mut self, _: &ToggleLanguage, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_language_action(cx);
    }

    fn open_settings_action(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(window, cx);
    }

    fn settings_dismiss_action(
        &mut self,
        _: &SettingsDismiss,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            self.close_settings(window, cx);
        }
    }

    fn open_import_action(&mut self, _: &OpenImport, window: &mut Window, cx: &mut Context<Self>) {
        self.open_import(window, cx);
    }

    fn import_confirm_action(&mut self, _: &ImportConfirm, _: &mut Window, cx: &mut Context<Self>) {
        if self.import_open {
            self.start_import(cx);
        }
    }

    fn import_dismiss_action(
        &mut self,
        _: &ImportDismiss,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.import_open {
            self.close_import(window, cx);
        }
    }

    fn open_note_action(&mut self, _: &OpenNote, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note_for_selected(window, cx);
    }

    fn save_note_action(&mut self, _: &SaveNote, _: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = &self.note_workspace else {
            return;
        };
        let workspace = workspace.clone();
        workspace.update(cx, |workspace, cx| workspace.save(cx));
    }

    fn open_selected_action(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        self.open_selected(cx);
    }

    fn command_palette(
        &mut self,
        _: &OpenCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_palette(PaletteMode::Commands, window, cx);
    }

    fn quick_open_palette(
        &mut self,
        _: &OpenQuickOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_palette(PaletteMode::QuickOpen, window, cx);
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings(window, cx);
            return;
        }
        if self.import_open {
            self.close_import(window, cx);
            return;
        }
        if self.note_workspace.is_some() {
            self.close_note_workspace(window, cx);
            return;
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search_input
                .update(cx, |input, cx| input.clear(window, cx));
            self.refilter(cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    fn copy_citation_action(&mut self, _: &CopyCitation, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_citation(cx);
    }

    fn open_data_folder_action(
        &mut self,
        _: &OpenDataFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_data_folder(cx);
    }

    fn quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn palette_next(&mut self, _: &PaletteNext, _: &mut Window, cx: &mut Context<Self>) {
        self.palette_move(1, cx);
    }

    fn palette_prev(&mut self, _: &PalettePrev, _: &mut Window, cx: &mut Context<Self>) {
        self.palette_move(-1, cx);
    }

    fn palette_confirm_action(
        &mut self,
        _: &PaletteConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_confirm(window, cx);
    }

    fn palette_dismiss(&mut self, _: &PaletteDismiss, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
    }

    // Rendering ---------------------------------------------------------------

    fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon_name: &'static str,
        active: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .bg(if active {
                rgb(theme::colors().active)
            } else {
                rgba(0x00000000)
            })
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .cursor_pointer()
            .on_click(cx.listener(on_click))
            .child(ui::icon(
                icon_name,
                15.,
                if active {
                    theme::colors().text_strong
                } else {
                    theme::colors().muted
                },
            ))
    }

    fn window_control_button(
        &self,
        id: &'static str,
        icon_name: &'static str,
        close: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let hover_bg = if close {
            if theme::is_light_mode() {
                0xfbe5e5
            } else {
                0x4a2024
            }
        } else {
            theme::colors().hover
        };
        div()
            .id(id)
            .w(px(44.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(hover_bg)))
            .on_click(cx.listener(on_click))
            .child(ui::icon(icon_name, 12., theme::colors().muted))
    }

    fn toggle_maximize(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            if let Some(hwnd) = native_window_handle(window) {
                const SW_MAXIMIZE: i32 = 3;
                const SW_RESTORE: i32 = 9;

                #[link(name = "user32")]
                unsafe extern "system" {
                    fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
                }

                let command = if window.is_maximized() {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                unsafe {
                    let _ = ShowWindowAsync(hwnd, command);
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            if !window.is_maximized() {
                window.zoom_window();
            }
        }
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(workspace) = self.note_workspace.clone() {
            workspace.update(cx, |workspace, cx| workspace.save(cx));
        }
        window.remove_window();
    }
}

impl Render for OpenLiterature {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.onboarding {
            return self.render_onboarding(window, cx).into_any_element();
        }
        let mut body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden();
        if let Some(workspace) = &self.note_workspace {
            body = body.child(workspace.clone());
        } else {
            if self.show_sidebar {
                body = body.child(self.render_sidebar(cx));
            }
            body = body.child(self.render_main(window, cx));
            if self.show_details {
                body = body.child(self.render_details(cx));
            }
        }

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .text_size(px(13.))
            .key_context("OpenLiterature")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::focus_search_action))
            .on_action(cx.listener(Self::reload_action))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_details))
            .on_action(cx.listener(Self::open_selected_action))
            .on_action(cx.listener(Self::command_palette))
            .on_action(cx.listener(Self::quick_open_palette))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::copy_citation_action))
            .on_action(cx.listener(Self::open_data_folder_action))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_language))
            .on_action(cx.listener(Self::open_settings_action))
            .on_action(cx.listener(Self::settings_dismiss_action))
            .on_action(cx.listener(Self::open_import_action))
            .on_action(cx.listener(Self::import_confirm_action))
            .on_action(cx.listener(Self::import_dismiss_action))
            .on_action(cx.listener(Self::open_note_action))
            .on_action(cx.listener(Self::save_note_action))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::palette_next))
            .on_action(cx.listener(Self::palette_prev))
            .on_action(cx.listener(Self::palette_confirm_action))
            .on_action(cx.listener(Self::palette_dismiss))
            .child(self.render_top_bar(window, cx))
            .child(body)
            .child(self.render_status_bar(cx));

        if self.palette.is_some() {
            root = root.child(self.render_palette(cx));
        }
        if self.import_open {
            root = root.child(self.render_import_dialog(cx));
        }
        if self.settings_open {
            root = root.child(self.render_settings_dialog(cx));
        }
        root.into_any_element()
    }
}

impl OpenLiterature {
    fn breadcrumb_segments(&self, title: &str) -> Vec<Div> {
        let mut segments = Vec::new();
        let names: Vec<String> = match &self.filter {
            ViewFilter::Collection(id) => self
                .library
                .collection_path(*id)
                .into_iter()
                .map(|collection| collection.name.clone())
                .collect(),
            _ => vec![title.to_string()],
        };
        for name in names {
            segments.push(div().child(ui::icon("chevron-right", 9., theme::colors().faint)));
            segments.push(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(theme::colors().muted))
                    .child(name),
            );
        }
        segments
    }

    fn render_top_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let demo = self.library.source.is_demo();
        let maximized = window.is_maximized();
        div()
            .h(theme::TOP_BAR_H)
            .flex()
            .items_center()
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .id("titlebar-brand")
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .pl(px(14.))
                    .pr(px(14.))
                    .child(
                        div()
                            .size(px(24.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon("book-open", 15., theme::colors().bg)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(16.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child("OpenLiterature"),
                            )
                            .child(
                                div()
                                    .text_size(px(8.5))
                                    .line_height(px(10.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("本地文献库", "LOCAL LIBRARY")),
                            ),
                    ),
            )
            .child(
                div()
                    .id("titlebar-drag-left")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .id("search-box")
                    .w(px(470.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(if search_focused {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .rounded(px(5.))
                    .on_click(cx.listener(|this, _, window, cx| this.focus_search(window, cx)))
                    .child(ui::icon(
                        "search",
                        13.,
                        if search_focused {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.search_input.clone()),
                    )
                    .child(ui::keycap("Ctrl F")),
            )
            .child(
                div()
                    .id("titlebar-drag-right")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr(px(8.))
                    .child(
                        div()
                            .id("add-paper")
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px(px(9.))
                            .rounded_sm()
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_import(window, cx);
                            }))
                            .child(ui::icon("plus", 11., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("添加文献", "Add paper")),
                            ),
                    )
                    .child(
                        div()
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(8.))
                            .rounded_sm()
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(ui::dot(if demo {
                                theme::colors().yellow
                            } else {
                                theme::colors().green
                            }))
                            .child(
                                div()
                                    .text_size(px(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(if demo {
                                        i18n::demo_badge()
                                    } else {
                                        i18n::local_badge()
                                    }),
                            ),
                    )
                    .child(
                        self.icon_button("reload", "refresh", false, cx, |this, _, _, cx| {
                            this.reload(cx)
                        }),
                    )
                    .child(self.icon_button(
                        "open-settings",
                        "settings",
                        false,
                        cx,
                        |this, _, window, cx| {
                            this.open_settings(window, cx);
                        },
                    ))
                    .child(self.icon_button(
                        "toggle-sidebar",
                        "panel-left",
                        self.show_sidebar,
                        cx,
                        |this, _, _, cx| {
                            this.show_sidebar = !this.show_sidebar;
                            cx.notify();
                        },
                    ))
                    .child(self.icon_button(
                        "toggle-details",
                        "panel-right",
                        self.show_details,
                        cx,
                        |this, _, _, cx| {
                            this.show_details = !this.show_details;
                            cx.notify();
                        },
                    )),
            )
            .child(
                div()
                    .h(px(18.))
                    .w(px(1.))
                    .flex_shrink_0()
                    .bg(rgb(theme::colors().border)),
            )
            .child(self.window_control_button(
                "caption-minimize",
                "window-minimize",
                false,
                cx,
                |_, _, window, _| window.minimize_window(),
            ))
            .child(self.window_control_button(
                "caption-maximize",
                if maximized {
                    "window-restore"
                } else {
                    "window-maximize"
                },
                false,
                cx,
                |this, _, window, cx| this.toggle_maximize(window, cx),
            ))
            .child(self.window_control_button(
                "caption-close",
                "x",
                true,
                cx,
                |this, _, window, cx| this.close_window(window, cx),
            ))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut content = div().flex().flex_col().w_full().p(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.))
                .pt(px(4.))
                .pb(px(6.))
                .child(ui::section_label(tr!("书库", "LIBRARY")))
                .child(
                    div()
                        .text_size(px(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format_count(self.library.stats.items)),
                ),
        );

        let smart_rows = vec![
            (
                ViewFilter::All,
                "library",
                tr!("全部文献", "All Items").to_string(),
                self.library.stats.items,
            ),
            (
                ViewFilter::Recent,
                "clock",
                tr!("最近添加", "Recently Added").to_string(),
                self.library.stats.items.min(50),
            ),
            (
                ViewFilter::WithPdf,
                "paperclip",
                tr!("含 PDF", "With PDFs").to_string(),
                self.library.stats.with_pdf,
            ),
            (
                ViewFilter::Unfiled,
                "file-text",
                tr!("未分类", "Unfiled").to_string(),
                self.library.stats.unfiled,
            ),
        ];

        for (index, (filter, icon_name, label, count)) in smart_rows.into_iter().enumerate() {
            let active = self.filter == filter;
            let click_filter = filter.clone();
            content = content.child(
                div()
                    .id(ElementId::named_usize("smart-nav", index))
                    .h(px(28.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(6.))
                    .pr(px(6.))
                    .rounded_sm()
                    .bg(if active {
                        rgb(theme::colors().active)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_filter(click_filter.clone(), cx);
                    }))
                    .child(div().w(px(2.)).h(px(14.)).bg(if active {
                        rgb(theme::colors().accent)
                    } else {
                        rgba(0x00000000)
                    }))
                    .child(ui::icon(
                        icon_name,
                        13.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(if active {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().faint
                            }))
                            .child(format_count(count)),
                    ),
            );
        }

        content = content.child(div().h(px(12.))).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.))
                .pb(px(4.))
                .child(ui::section_label(tr!("合集", "COLLECTIONS")))
                .child(
                    div()
                        .text_size(px(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format_count(self.library.stats.collections)),
                ),
        );

        for (index, row) in self.library.collection_rows().into_iter().enumerate() {
            let active = self.filter == ViewFilter::Collection(row.id);
            let Some(collection) = self.library.collection(row.id) else {
                continue;
            };
            let name = collection.name.clone();
            let collection_id = row.id;
            content = content.child(
                div()
                    .id(ElementId::named_usize("collection-nav", index))
                    .h(px(27.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(8. + row.depth as f32 * 14.))
                    .pr(px(6.))
                    .rounded_sm()
                    .bg(if active {
                        rgb(theme::colors().active)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_filter(ViewFilter::Collection(collection_id), cx);
                    }))
                    .child(ui::icon(
                        if active { "folder-open" } else { "folder" },
                        12.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(if active {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format_count(row.count)),
                    ),
            );
        }

        if !self.library.tags.is_empty() {
            content = content.child(div().h(px(12.))).child(
                div()
                    .px(px(6.))
                    .pb(px(4.))
                    .child(ui::section_label(tr!("标签", "TAGS"))),
            );
            for (index, tag) in self.library.tags.iter().take(12).enumerate() {
                let active = matches!(&self.filter, ViewFilter::Tag(name) if name == &tag.name);
                let tag_name = tag.name.clone();
                content = content.child(
                    div()
                        .id(ElementId::named_usize("tag-nav", index))
                        .h(px(25.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl(px(14.))
                        .pr(px(6.))
                        .rounded_sm()
                        .bg(if active {
                            rgb(theme::colors().active)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_filter(ViewFilter::Tag(tag_name.clone()), cx);
                        }))
                        .child(ui::icon(
                            "tag",
                            11.,
                            if active {
                                theme::colors().accent
                            } else {
                                theme::colors().faint
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(if active {
                                    theme::colors().text_strong
                                } else {
                                    theme::colors().muted
                                }))
                                .child(tag.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(9.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format_count(tag.count)),
                        ),
                );
            }
        }

        let source_color = if self.library.source.is_demo() {
            theme::colors().yellow
        } else {
            theme::colors().green
        };
        div()
            .w(theme::SIDEBAR_W)
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_r_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(content),
            )
            .child(
                div()
                    .id("sidebar-source")
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .border_t_1()
                    .border_color(rgb(theme::colors().border))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| this.open_data_folder(cx)))
                    .child(ui::dot(source_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(self.library.source.label()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(self.library.source.detail()),
                            ),
                    )
                    .child(ui::icon("database", 13., theme::colors().faint)),
            )
    }

    fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = self.filter.title(&self.library);
        let demo = self.library.source.is_demo();
        let shown = self.filtered.len();
        let total = self.library.stats.items;

        let mut tab_bar = div()
            .h(theme::TAB_BAR_H)
            .flex()
            .items_center()
            .bg(rgb(theme::colors().panel_alt))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .bg(rgb(theme::colors().bg))
                    .border_r_1()
                    .border_color(rgb(theme::colors().border))
                    .border_b_1()
                    .border_color(rgb(theme::colors().accent))
                    .child(ui::icon("book-open", 13., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title.clone()),
                    ),
            )
            .child(div().flex_1());

        if demo {
            tab_bar = tab_bar.child(
                div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .px(px(6.))
                    .rounded_sm()
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .text_size(px(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().yellow))
                    .child(i18n::demo_tag()),
            );
        }

        tab_bar = tab_bar
            .child(
                div()
                    .id("sort-button")
                    .h(px(24.))
                    .ml(px(8.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sort = this.sort.next();
                        this.refilter(cx);
                    }))
                    .child(ui::icon(
                        if self.sort == SortMode::Added {
                            "arrow-down"
                        } else {
                            "arrow-up"
                        },
                        11.,
                        theme::colors().muted,
                    ))
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!(
                                "{} · {}",
                                tr!("排序", "SORT"),
                                self.sort.short_label().to_uppercase()
                            )),
                    ),
            )
            .child(self.icon_button(
                "tab-toggle-details",
                "panel-right",
                self.show_details,
                cx,
                |this, _, _, cx| {
                    this.show_details = !this.show_details;
                    cx.notify();
                },
            ))
            .child(div().w(px(8.)));

        let mut main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(tab_bar)
            .child(
                div()
                    .h(theme::CRUMB_H)
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(16.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("书库", "LIBRARY")),
                    )
                    .children(self.breadcrumb_segments(&title))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{} SHOWN", format_count(shown))),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(10.))
                            .ml(px(6.))
                            .mr(px(6.))
                            .bg(rgb(theme::colors().border)),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{} TOTAL", format_count(total))),
                    ),
            );

        if let Some(notice) = &self.notice {
            main = main.child(
                div()
                    .id("demo-notice")
                    .min_h(px(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(16.))
                    .py(px(5.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_b_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 13., theme::colors().yellow))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(10.5))
                            .line_height(px(15.))
                            .text_color(rgb(theme::colors().yellow))
                            .child(notice.text().to_string()),
                    )
                    .child(
                        div()
                            .id("dismiss-notice")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notice = None;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 12., theme::colors().yellow)),
                    ),
            );
        }

        main = main
            .child(
                div()
                    .h(theme::TABLE_HEADER_H)
                    .flex()
                    .items_center()
                    .px(px(18.))
                    .gap_3()
                    .bg(rgb(theme::colors().panel))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .flex_1()
                            .child(ui::section_label(tr!("标题", "TITLE"))),
                    )
                    .child(div().w(px(30.)))
                    .child(
                        div()
                            .w(px(52.))
                            .child(ui::section_label(tr!("年份", "YEAR"))),
                    )
                    .child(
                        div()
                            .w(px(112.))
                            .child(ui::section_label(tr!("类型", "TYPE"))),
                    ),
            )
            .child({
                let mut area = div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(self.render_list(window, cx));
                if self.filtered.is_empty() {
                    area = area.child(self.render_empty_state(cx));
                }
                area
            });

        main
    }

    fn render_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let count = self.filtered.len();
        div().absolute().top_0().left_0().size_full().child(
            uniform_list(
                "library-items",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for index in range {
                        let Some(item_index) = this.filtered.get(index) else {
                            continue;
                        };
                        let item = &this.library.items[*item_index];
                        let selected = this.selected == Some(item.id);
                        let item_id = item.id;
                        let pdf = item.has_pdf();
                        let type_color = theme::item_type_color(&item.item_type);
                        let pdf_icon: AnyElement = if pdf {
                            ui::icon("paperclip", 12., theme::colors().muted).into_any_element()
                        } else {
                            div().into_any_element()
                        };
                        rows.push(
                            div()
                                .id(ElementId::named_usize("item-row", index))
                                .h(theme::ROW_H)
                                .w_full()
                                .flex()
                                .items_center()
                                .px(px(18.))
                                .gap_3()
                                .border_b_1()
                                .border_color(rgb(theme::colors().border_soft))
                                .bg(if selected {
                                    rgb(theme::colors().selection)
                                } else {
                                    rgb(theme::colors().bg)
                                })
                                .hover(move |style| {
                                    style.bg(if selected {
                                        rgb(theme::colors().selection_hover)
                                    } else {
                                        rgb(theme::colors().hover)
                                    })
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_item(item_id, window, cx);
                                }))
                                .child(div().w(px(3.)).h(px(20.)).rounded_sm().bg(rgb(type_color)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(13.))
                                                .line_height(px(17.))
                                                .font_weight(if selected {
                                                    theme::semibold()
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(rgb(if selected {
                                                    theme::colors().text_strong
                                                } else {
                                                    theme::colors().text
                                                }))
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(10.5))
                                                .line_height(px(14.))
                                                .text_color(rgb(if selected {
                                                    theme::colors().text
                                                } else {
                                                    theme::colors().muted
                                                }))
                                                .child(format!(
                                                    "{}  ·  {}",
                                                    item.creator_summary(2),
                                                    item.year_label()
                                                )),
                                        ),
                                )
                                .child(div().w(px(30.)).flex().justify_center().child(pdf_icon))
                                .child(
                                    div()
                                        .w(px(52.))
                                        .text_right()
                                        .text_size(px(10.))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(if selected {
                                            theme::colors().text
                                        } else {
                                            theme::colors().faint
                                        }))
                                        .child(item.year_label()),
                                )
                                .child(
                                    div()
                                        .w(px(112.))
                                        .truncate()
                                        .text_size(px(9.5))
                                        .font_family(theme::MONO)
                                        .text_color(rgb(if selected {
                                            theme::colors().text
                                        } else {
                                            theme::colors().faint
                                        }))
                                        .child(item.type_label().to_uppercase()),
                                ),
                        );
                    }
                    rows
                }),
            )
            .size_full()
            .track_scroll(&self.scroll_handle),
        )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> Div {
        let has_query = !self.query.is_empty();
        let mut state = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(ui::icon("search", 26., theme::colors().faint))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(theme::colors().text))
                    .child(if has_query {
                        tr!("没有匹配的文献", "No items match this search")
                    } else {
                        tr!("此视图暂无文献", "This view has no items")
                    }),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(if has_query {
                        tr!(
                            "试试更短的关键词、标签或作者名。",
                            "Try a shorter query, a tag, or an author name."
                        )
                    } else {
                        tr!(
                            "选择其他合集，或重新载入书库。",
                            "Pick another collection or reload the library."
                        )
                    }),
            );
        if has_query {
            state = state.child(
                div()
                    .id("clear-search")
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::keycap("Esc"))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!("清除搜索", "to clear the search")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.query.clear();
                        this.search_input
                            .update(cx, |input, cx| input.clear(window, cx));
                        this.refilter(cx);
                    })),
            );
        }
        state
    }

    fn render_details(&self, cx: &mut Context<Self>) -> Div {
        let mut header = div()
            .h(theme::TAB_BAR_H)
            .flex()
            .items_center()
            .justify_between()
            .px(px(14.))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(ui::section_label(tr!("详情", "DETAILS")));

        if let Some(item) = self.selected_item() {
            let url = if !item.url.is_empty() {
                item.url.clone()
            } else if !item.doi.is_empty() {
                format!("https://doi.org/{}", item.doi)
            } else {
                String::new()
            };
            let note_item_id = item.id;
            let mut buttons = div().flex().items_center().gap_1();
            buttons = buttons.child(
                div()
                    .id("open-note-detail")
                    .h(px(24.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_note_workspace(note_item_id, window, cx);
                    }))
                    .child(ui::icon("file-text", 12., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("笔记", "Notes")),
                    ),
            );
            buttons = buttons.child(
                div()
                    .id("copy-citation-detail")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.copy_citation(cx)))
                    .child(ui::icon("copy", 13., theme::colors().muted)),
            );
            if !url.is_empty() {
                buttons = buttons.child(
                    div()
                        .id("open-link-detail")
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_url(url.clone(), cx);
                        }))
                        .child(ui::icon("external-link", 13., theme::colors().muted)),
                );
            }
            header = header.child(buttons);
        }

        let pane = div()
            .w(theme::DETAIL_W)
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_l_1()
            .border_color(rgb(theme::colors().border))
            .child(header);

        let Some(item) = self.selected_item() else {
            return pane.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(ui::icon("book-open", 28., theme::colors().faint))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!("选择一条文献进行预览", "Select an item to preview")),
                    )
                    .child(
                        div()
                            .text_size(px(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("↑ ↓ 导航   Enter 打开", "↑ ↓ NAVIGATE   ENTER OPEN")),
                    ),
            );
        };

        let mut content = div()
            .id("detail-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .p(px(16.))
            .flex()
            .flex_col()
            .gap_3();

        content = content
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_sm()
                            .bg(rgb(theme::item_type_color(&item.item_type))),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(item_type_label(&item.item_type).to_uppercase()),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(item.year_label()),
                    ),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(23.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(rgb(theme::colors().text))
                    .child(item.authors_line()),
            );

        let editors = item.editors();
        if !editors.is_empty() {
            let names = editors
                .iter()
                .map(|creator| creator.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            content = content.child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(if i18n::is_zh() {
                        format!("编辑：{names}")
                    } else {
                        format!("Editors: {names}")
                    }),
            );
        }

        let publication = item.publication_line();
        if !publication.is_empty() {
            content = content.child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::colors().muted))
                    .child(publication),
            );
        }

        let mut links = div().flex().flex_wrap().gap_1();
        if !item.doi.is_empty() {
            let url = format!("https://doi.org/{}", item.doi);
            links = links.child(
                div()
                    .id("doi-link")
                    .h(px(20.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .text_size(px(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_url(url.clone(), cx);
                    }))
                    .child("DOI"),
            );
        }
        if !item.url.is_empty() {
            let url = item.url.clone();
            links = links.child(
                div()
                    .id("url-link")
                    .h(px(20.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .text_size(px(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_url(url.clone(), cx);
                    }))
                    .child("URL"),
            );
        }
        if !item.tags.is_empty() {
            for (index, tag) in item.tags.iter().enumerate() {
                let tag_name = tag.clone();
                links = links.child(
                    ui::chip(tag, theme::colors().muted)
                        .id(ElementId::named_usize("detail-tag", index))
                        .cursor_pointer()
                        .hover(|style| style.border_color(rgb(theme::colors().accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_filter(ViewFilter::Tag(tag_name.clone()), cx);
                        })),
                );
            }
        }
        if item.doi.is_empty() && item.url.is_empty() && item.tags.is_empty() {
            // keep the layout stable when there are no links or tags
        } else {
            content = content.child(links);
        }

        content = content
            .child(ui::divider())
            .child(ui::section_label(tr!("摘要", "ABSTRACT")))
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(rgb(if item.abstract_note.is_empty() {
                        theme::colors().faint
                    } else {
                        theme::colors().text
                    }))
                    .child(if item.abstract_note.is_empty() {
                        tr!("暂无摘要。", "No abstract available.").to_string()
                    } else {
                        item.abstract_note.clone()
                    }),
            )
            .child(ui::divider())
            .child(ui::section_label(tr!("元数据", "METADATA")));

        let mut metadata: Vec<(String, String)> = Vec::new();
        if !item.volume.is_empty() {
            metadata.push((tr!("卷", "Volume").into(), item.volume.clone()));
        }
        if !item.issue.is_empty() {
            metadata.push((tr!("期", "Issue").into(), item.issue.clone()));
        }
        if !item.pages.is_empty() {
            metadata.push((tr!("页码", "Pages").into(), item.pages.clone()));
        }
        if !item.publisher.is_empty() {
            metadata.push((tr!("出版社", "Publisher").into(), item.publisher.clone()));
        }
        if !item.issn.is_empty() {
            metadata.push(("ISSN".into(), item.issn.clone()));
        }
        if !item.isbn.is_empty() {
            metadata.push(("ISBN".into(), item.isbn.clone()));
        }
        if !item.language.is_empty() {
            metadata.push((tr!("语言", "Language").into(), item.language.clone()));
        }
        if !item.date.is_empty() {
            metadata.push((tr!("日期", "Date").into(), item.date.clone()));
        }
        if !item.key.is_empty() {
            metadata.push((tr!("文献标识", "Item key").into(), item.key.clone()));
        }
        metadata.push((
            tr!("添加时间", "Added").into(),
            friendly_date(&item.date_added),
        ));
        metadata.push((
            tr!("修改时间", "Modified").into(),
            friendly_date(&item.date_modified),
        ));
        for (label, value) in &item.extra {
            metadata.push((label.clone(), value.clone()));
        }

        let mut meta_rows = div().flex().flex_col().gap_2();
        for (label, value) in metadata {
            meta_rows = meta_rows.child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(86.))
                            .flex_shrink_0()
                            .text_size(px(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(label.to_uppercase()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .line_height(px(15.))
                            .text_color(rgb(theme::colors().text))
                            .child(value),
                    ),
            );
        }
        content = content.child(meta_rows);

        content = content
            .child(ui::divider())
            .child(ui::section_label(tr!("附件", "ATTACHMENTS")));
        if item.attachments.is_empty() {
            content = content.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("暂无附件。", "No attachments.")),
            );
        } else {
            for attachment in item.attachments.iter() {
                let path = attachment.path.clone();
                let file_name = attachment.file_name();
                content = content.child(
                    div()
                        .id(ElementId::named_usize("attachment", attachment.id as usize))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(6.))
                        .rounded_sm()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_attachment(path.clone(), cx);
                        }))
                        .child(ui::icon("file-text", 13., theme::colors().red))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(10.5))
                                .text_color(rgb(theme::colors().text))
                                .child(file_name),
                        )
                        .child(
                            div()
                                .text_size(px(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!(
                                    "{} · {}",
                                    attachment.kind_label(),
                                    if attachment.link_mode == 2 {
                                        tr!("已链接", "LINKED").to_string()
                                    } else {
                                        i18n::attachment_path_label(attachment.path.as_deref())
                                    }
                                )),
                        ),
                );
            }
        }

        if !item.notes.is_empty() {
            content = content
                .child(ui::divider())
                .child(ui::section_label(tr!("笔记", "NOTES")));
            for note in item.notes.iter() {
                content = content.child(
                    div()
                        .id(ElementId::named_usize("note", note.id as usize))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().muted))
                                .child(note.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(16.))
                                .text_color(rgb(theme::colors().text))
                                .child(note.text.clone()),
                        ),
                );
            }
        }

        pane.child(content)
    }

    fn render_status_bar(&self, _cx: &mut Context<Self>) -> Div {
        let source_color = if self.library.source.is_demo() {
            theme::colors().yellow
        } else {
            theme::colors().green
        };
        let mut right = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child("RUST · GPUI"),
            )
            .child(
                div()
                    .text_size(px(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            );
        if let Some(message) = &self.status_message {
            right = div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::dot(theme::colors().accent))
                .child(
                    div()
                        .text_size(px(9.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().accent))
                        .child(message.clone()),
                );
        }

        div()
            .h(theme::STATUS_H)
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .bg(rgb(theme::colors().statusbar_bg))
            .border_t_1()
            .border_color(rgb(theme::colors().border))
            .text_size(px(9.5))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().muted))
            .child(ui::dot(source_color))
            .child(
                div()
                    .text_color(rgb(theme::colors().muted))
                    .child(self.library.source.label()),
            )
            .child(div().w(px(1.)).h(px(10.)).bg(rgb(theme::colors().border)))
            .child(
                div()
                    .text_color(rgb(theme::colors().faint))
                    .child(format_count(self.library.stats.items)),
            )
            .child(
                div()
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("文献", "ITEMS")),
            )
            .child(
                div()
                    .text_color(rgb(theme::colors().faint))
                    .child(format_count(self.library.stats.collections)),
            )
            .child(
                div()
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("合集", "COLLECTIONS")),
            )
            .child(div().flex_1())
            .child(right)
    }

    fn render_settings_dialog(&self, cx: &mut Context<Self>) -> Div {
        let light = theme::is_light_mode();
        let chinese = i18n::is_zh();
        let option = |id: &'static str,
                      icon_name: &'static str,
                      title: &'static str,
                      detail: &'static str,
                      active: bool,
                      selected: bool| {
            div()
                .id(id)
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_start()
                .gap_2()
                .p(px(12.))
                .rounded(px(7.))
                .bg(rgb(if active {
                    theme::colors().selection
                } else {
                    theme::colors().panel_alt
                }))
                .border_1()
                .border_color(rgb(if active {
                    theme::colors().accent
                } else {
                    theme::colors().border
                }))
                .cursor_pointer()
                .hover(|style| style.border_color(rgb(theme::colors().accent)))
                .child(ui::icon(
                    icon_name,
                    16.,
                    if active {
                        theme::colors().accent
                    } else {
                        theme::colors().muted
                    },
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(theme::semibold())
                                .text_color(rgb(theme::colors().text_strong))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .line_height(px(14.))
                                .text_color(rgb(theme::colors().muted))
                                .child(detail),
                        ),
                )
                .child(div().flex_1())
                .when(selected, |element| {
                    element.child(ui::icon("check", 13., theme::colors().accent))
                })
        };

        let mut panel = div()
            .id("settings-panel")
            .occlude()
            .mt(px(64.))
            .w(px(680.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(50.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(16.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("settings", 15., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("设置", "Settings")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("settings-close")
                            .size(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_settings(window, cx);
                            }))
                            .child(ui::icon("x", 13., theme::colors().muted)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p(px(18.))
                    .child(ui::section_label(tr!("外观", "APPEARANCE")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                option(
                                    "theme-light",
                                    "sun",
                                    tr!("亮色", "Light"),
                                    tr!("明亮、低对比度的编辑界面", "Bright, low-contrast workspace"),
                                    light,
                                    light,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.set_theme(true, window, cx);
                                })),
                            )
                            .child(
                                option(
                                    "theme-dark",
                                    "moon",
                                    tr!("暗色", "Dark"),
                                    tr!("适合长时间阅读的深色界面", "Dark surface for long reading sessions"),
                                    !light,
                                    !light,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.set_theme(false, window, cx);
                                })),
                            ),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("界面语言", "LANGUAGE")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                option(
                                    "language-zh",
                                    "book-open",
                                    "中文",
                                    tr!("中文界面与提示", "Chinese interface and messages"),
                                    chinese,
                                    chinese,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_language(i18n::Lang::Zh, cx);
                                })),
                            )
                            .child(
                                option(
                                    "language-en",
                                    "book-open",
                                    "English",
                                    tr!("英文界面与提示", "English interface and messages"),
                                    !chinese,
                                    !chinese,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_language(i18n::Lang::En, cx);
                                })),
                            ),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("书库", "LIBRARY")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .child(ui::icon("folder-open", 14., theme::colors().muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(10.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().text))
                                    .child(self.library_root.display().to_string()),
                            )
                            .child(
                                div()
                                    .id("settings-open-folder")
                                    .h(px(24.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().elevated))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_data_folder(cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(9.5))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("打开文件夹", "Open folder")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(9.5))
                            .line_height(px(15.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "每篇文献都保存在独立文件夹中：paper.pdf、notes.md、images/ 与 metadata.json。",
                                "Every paper lives in its own folder: paper.pdf, notes.md, images/ and metadata.json."
                            )),
                    )
                    .child(ui::divider())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(format!("OpenLiterature v{}", env!("CARGO_PKG_VERSION"))),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("Ctrl+, 打开设置 · Esc 关闭", "Ctrl+, opens settings · Esc closes")),
                            ),
                    ),
            );

        if let Some(notice) = &self.notice {
            panel = panel.child(
                div()
                    .mx(px(18.))
                    .mb(px(16.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .text_size(px(9.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::colors().yellow))
                    .child(notice.text().to_string()),
            );
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .key_context("Settings")
            .child(
                div()
                    .id("settings-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000077))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_settings(window, cx);
                    })),
            )
            .child(panel)
    }

    fn render_import_dialog(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.import_busy;
        let can_import = !busy && !self.import_input.read(cx).content().trim().is_empty();
        let mut panel = div()
            .id("import-panel")
            .occlude()
            .mt(px(88.))
            .w(px(620.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(46.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("plus", 14., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("添加文献", "Add paper")),
                    )
                    .child(div().flex_1())
                    .child(ui::keycap("Esc")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p(px(18.))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "输入 arXiv ID（如 1706.03762）或 DOI。应用会下载开放获取 PDF、抓取元数据，并创建独立文献文件夹、notes.md 和首页预览图。",
                                "Enter an arXiv ID (such as 1706.03762) or DOI. The app downloads the open-access PDF, fetches metadata, and creates an item folder, notes.md and a first-page preview."
                            )),
                    )
                    .child(
                        div()
                            .h(px(38.))
                            .flex()
                            .items_center()
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .child(self.import_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child("arXiv · DOI · doi.org · arxiv.org/abs/…"),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("import-cancel")
                                    .h(px(30.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_import(window, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("取消", "Cancel")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("import-confirm")
                                    .h(px(30.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .rounded(px(5.))
                                    .bg(rgb(if can_import {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().border
                                    }))
                                    .cursor_pointer()
                                    .when(can_import, |element| {
                                        element.hover(|style| style.opacity(0.9))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_import(cx);
                                    }))
                                    .child(ui::icon(
                                        if busy { "clock" } else { "plus" },
                                        12.,
                                        theme::colors().bg,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().bg))
                                            .child(if busy {
                                                tr!("导入中…", "Importing…")
                                            } else {
                                                tr!("导入", "Import")
                                            }),
                                    ),
                            ),
                    ),
            );

        if let Some(error) = &self.import_error {
            panel = panel.child(
                div()
                    .mx(px(18.))
                    .mb(px(16.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        if busy {
            panel = panel.child(
                div()
                    .mx(px(18.))
                    .mb(px(16.))
                    .text_size(px(10.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().accent))
                    .child(tr!(
                        "正在下载 PDF 并生成首页预览，请稍候…",
                        "Downloading the PDF and rendering the first page…"
                    )),
            );
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .key_context("Import")
            .child(
                div()
                    .id("import-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000077))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_import(window, cx);
                    })),
            )
            .child(panel)
    }

    fn render_palette(&self, cx: &mut Context<Self>) -> Div {
        let Some(palette) = self.palette else {
            return div();
        };
        let query = self.palette_query(cx);
        let mut panel = div()
            .id("palette-panel")
            .occlude()
            .mt(px(88.))
            .w(px(600.))
            .max_h(px(430.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("command", 14., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.palette_input.clone()),
                    )
                    .child(ui::keycap("Esc")),
            );

        let mut results = div().flex().flex_col().py(px(4.));
        match palette.mode {
            PaletteMode::Commands => {
                let commands = self.filtered_commands(&query);
                if commands.is_empty() {
                    results =
                        results.child(palette_empty(tr!("没有匹配的命令", "No matching commands")));
                } else {
                    for (index, command) in commands.iter().enumerate() {
                        let selected = index == palette.index;
                        let action = command.action;
                        let shortcut: AnyElement = if command.shortcut.is_empty() {
                            div().into_any_element()
                        } else {
                            ui::keycap(command.shortcut).into_any_element()
                        };
                        results = results.child(
                            div()
                                .id(ElementId::named_usize("palette-command", index))
                                .h(px(38.))
                                .ml(px(6.))
                                .mr(px(6.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_sm()
                                .bg(if selected {
                                    rgb(theme::colors().selection)
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.close_palette(window, cx);
                                    this.run_command(action, window, cx);
                                }))
                                .child(ui::icon(
                                    "command",
                                    13.,
                                    if selected {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().muted
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(theme::colors().text_strong))
                                                .child(command.name()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(9.5))
                                                .text_color(rgb(theme::colors().muted))
                                                .child(command.detail()),
                                        ),
                                )
                                .child(shortcut),
                        );
                    }
                }
            }
            PaletteMode::QuickOpen => {
                let matches = self.palette_item_matches(&query);
                if matches.is_empty() {
                    results =
                        results.child(palette_empty(tr!("没有匹配的文献", "No matching items")));
                } else {
                    for (index, item_index) in matches.iter().enumerate() {
                        let item = &self.library.items[*item_index];
                        let selected = index == palette.index;
                        let item_id = item.id;
                        let meta = format!(
                            "{}  ·  {}  ·  {}",
                            item.creator_summary(2),
                            item.year_label(),
                            item_type_label(&item.item_type)
                        );
                        results = results.child(
                            div()
                                .id(ElementId::named_usize("palette-item", index))
                                .h(px(38.))
                                .ml(px(6.))
                                .mr(px(6.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_sm()
                                .bg(if selected {
                                    rgb(theme::colors().selection)
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(|style| style.bg(rgb(theme::colors().hover)))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.close_palette(window, cx);
                                    this.quick_open(item_id, window, cx);
                                }))
                                .child(ui::icon(
                                    "file-text",
                                    13.,
                                    theme::item_type_color(&item.item_type),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(theme::colors().text_strong))
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(9.5))
                                                .text_color(rgb(theme::colors().muted))
                                                .child(meta),
                                        ),
                                )
                                .child(ui::icon("chevron-right", 11., theme::colors().faint)),
                        );
                    }
                }
            }
        }
        panel = panel.child(results).child(
            div()
                .h(px(28.))
                .flex()
                .items_center()
                .gap_2()
                .px(px(12.))
                .border_t_1()
                .border_color(rgb(theme::colors().border))
                .child(ui::keycap("↑↓"))
                .child(
                    div()
                        .text_size(px(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("导航", "navigate")),
                )
                .child(ui::keycap("↵"))
                .child(
                    div()
                        .text_size(px(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("选择", "select")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(if palette.mode == PaletteMode::Commands {
                            tr!("命令面板", "COMMAND PALETTE")
                        } else {
                            tr!("快速打开", "QUICK OPEN")
                        }),
                ),
        );

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .key_context("Palette")
            .child(
                div()
                    .id("palette-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000077))
                    .on_click(cx.listener(|this, _, window, cx| this.close_palette(window, cx))),
            )
            .child(panel)
    }
}

#[cfg(target_os = "windows")]
fn native_window_handle(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(win32.hwnd.get())
}

fn apply_windows_titlebar_theme(window: &Window) {
    let Some(hwnd) = native_window_handle(window) else {
        return;
    };

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    // COLORREF is 0x00BBGGRR.
    let colorref = |color: u32| -> u32 {
        let red = (color >> 16) & 0xff;
        let green = (color >> 8) & 0xff;
        let blue = color & 0xff;
        red | (green << 8) | (blue << 16)
    };
    let light = theme::is_light_mode();
    let palette = theme::colors();
    let immersive_dark: u32 = if light { 0 } else { 1 };
    let caption = colorref(palette.titlebar_bg);
    let border = colorref(palette.border);
    let text = colorref(palette.titlebar_text);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &immersive_dark as *const _ as _,
            4,
        );
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text as *const _ as _, 4);
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_titlebar_theme(_window: &Window) {}

fn palette_empty(text: &str) -> Div {
    div()
        .h(px(52.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.5))
        .text_color(rgb(theme::colors().muted))
        .child(text.to_string())
}

fn format_count(count: usize) -> String {
    let text = count.to_string();
    let mut output = String::with_capacity(text.len() + text.len() / 3);
    for (index, ch) in text.chars().enumerate() {
        if index > 0 && (text.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(ch);
    }
    output
}
