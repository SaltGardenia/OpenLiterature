use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity, Focusable,
    FontWeight, KeyBinding, KeyDownEvent, PathPromptOptions, Render, ScrollHandle, ScrollStrategy,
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
        OpenHome,
        CloseTab,
        NewItem,
        NewItemConfirm,
        NewItemDismiss,
        FsConfirm,
        FsDismiss,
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
        KeyBinding::new("ctrl-t", OpenHome, Some("OpenLiterature")),
        KeyBinding::new("ctrl-w", CloseTab, Some("OpenLiterature")),
        KeyBinding::new("ctrl-n", NewItem, Some("OpenLiterature")),
        KeyBinding::new("enter", NewItemConfirm, Some("NewItem")),
        KeyBinding::new("escape", NewItemDismiss, Some("NewItem")),
        KeyBinding::new("enter", FsConfirm, Some("FsDialog")),
        KeyBinding::new("escape", FsDismiss, Some("FsDialog")),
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum PageKind {
    Home,
    Library,
    Item(i64),
    Note { item_id: i64, path: PathBuf },
}

struct Tab {
    id: u64,
    kind: PageKind,
    note: Option<Entity<NoteWorkspace>>,
    note_subscription: Option<gpui::Subscription>,
}

struct FsDialog {
    directory: bool,
    parent: PathBuf,
    input: Entity<TextInput>,
    error: Option<String>,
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
    tab_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    focus_handle: gpui::FocusHandle,
    startup: StartupOptions,
    status_message: Option<String>,
    status_generation: u64,
    onboarding: bool,
    library_root: PathBuf,
    onboarding_input: Entity<TextInput>,
    onboarding_error: Option<String>,
    tabs: Vec<Tab>,
    active_tab: Option<u64>,
    next_tab_id: u64,
    search_menu_open: bool,
    expanded_dirs: HashSet<PathBuf>,
    selected_dir: PathBuf,
    new_item_open: bool,
    new_item_input: Entity<TextInput>,
    new_item_error: Option<String>,
    fs_dialog: Option<FsDialog>,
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
    NewItem,
    OpenHome,
    CloseTab,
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
        name_zh: "显示或隐藏 AI 对话",
        name_en: "Toggle AI Chat",
        detail_zh: "显示或隐藏右侧 AI 对话面板",
        detail_en: "Show or hide the AI chat panel",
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
        name_zh: "新建文献",
        name_en: "New Paper",
        detail_zh: "在书库中创建新的条目文件夹",
        detail_en: "Create a new item folder in the library",
        shortcut: "Ctrl N",
        action: CommandAction::NewItem,
    },
    Command {
        name_zh: "打开主页",
        name_en: "Open Home",
        detail_zh: "在中间区域打开主页启动页",
        detail_en: "Open the home launcher in the workspace",
        shortcut: "Ctrl T",
        action: CommandAction::OpenHome,
    },
    Command {
        name_zh: "关闭当前页面",
        name_en: "Close Current Tab",
        detail_zh: "关闭中间区域当前标签页",
        detail_en: "Close the active workspace tab",
        shortcut: "Ctrl W",
        action: CommandAction::CloseTab,
    },
    Command {
        name_zh: "从 arXiv / DOI 导入",
        name_en: "Import from arXiv / DOI",
        detail_zh: "用 arXiv ID 或 DOI 下载论文、PDF 与笔记",
        detail_en: "Download a paper, PDF and notes by arXiv ID or DOI",
        shortcut: "",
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
        let new_item_input = cx.new(|cx| TextInput::new(tr!("文献标题", "Paper title"), cx));
        let tabs = vec![Tab {
            id: 1,
            kind: PageKind::Library,
            note: None,
            note_subscription: None,
        }];
        let mut expanded_dirs = HashSet::new();
        expanded_dirs.insert(library_root.clone());
        if library_root.join("items").is_dir() {
            expanded_dirs.insert(library_root.join("items"));
        }
        let selected_dir = if library_root.join("items").is_dir() {
            library_root.join("items")
        } else {
            library_root.clone()
        };

        cx.observe(&search_input, |this, input, cx| {
            let query = input.read(cx).content().to_string();
            if query != this.query {
                let has_query = !query.trim().is_empty();
                this.query = query;
                if has_query {
                    this.search_menu_open = false;
                    this.ensure_library_tab(cx);
                }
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
            tab_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            startup,
            status_message: None,
            status_generation: 0,
            onboarding,
            library_root,
            onboarding_input,
            onboarding_error: None,
            tabs,
            active_tab: Some(1),
            next_tab_id: 2,
            search_menu_open: false,
            expanded_dirs,
            selected_dir,
            new_item_open: false,
            new_item_input,
            new_item_error: None,
            fs_dialog: None,
            import_open: false,
            import_input,
            import_busy: false,
            import_error: None,
            settings_open: false,
        }
    }

    fn open_item_tab(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::Item(item_id))
        {
            self.active_tab = Some(tab.id);
            self.selected = Some(item_id);
            if let Some(item) = self.library.items.iter().find(|item| item.id == item_id) {
                self.selected_dir = item.folder.clone();
            }
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Item(item_id),
            note: None,
            note_subscription: None,
        });
        self.active_tab = Some(id);
        self.selected = Some(item_id);
        if let Some(item) = self.library.items.iter().find(|item| item.id == item_id) {
            self.selected_dir = item.folder.clone();
        }
        self.search_menu_open = false;
        self.tab_scroll.scroll_to_bottom();
        cx.notify();
    }

    fn ensure_library_tab(&mut self, cx: &mut Context<Self>) -> u64 {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Library) {
            let id = tab.id;
            self.active_tab = Some(id);
            cx.notify();
            return id;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Library,
            note: None,
            note_subscription: None,
        });
        self.active_tab = Some(id);
        self.tab_scroll.scroll_to_bottom();
        cx.notify();
        id
    }

    fn open_home_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Home) {
            self.active_tab = Some(tab.id);
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(Tab {
                id,
                kind: PageKind::Home,
                note: None,
                note_subscription: None,
            });
            self.active_tab = Some(id);
        }
        self.search_menu_open = false;
        self.tab_scroll.scroll_to_bottom();
        cx.notify();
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
        let note_path = item
            .note_path
            .clone()
            .or_else(|| item.notes.iter().find_map(|note| note.path.clone()))
            .unwrap_or_else(|| item.folder.join("notes.md"));
        self.open_note_path(item_id, note_path, window, cx);
    }

    fn open_note_path(
        &mut self,
        item_id: i64,
        note_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            tab.kind
                == PageKind::Note {
                    item_id,
                    path: note_path.clone(),
                }
        }) {
            self.active_tab = Some(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let workspace =
            cx.new(|cx| NoteWorkspace::new_at_path(&item, note_path.clone(), window, cx));
        let subscription =
            cx.subscribe(
                &workspace,
                |this, workspace, event: &NoteEvent, cx| match event {
                    NoteEvent::Closed => {
                        this.close_tab_for_note_entity(workspace.entity_id(), cx);
                    }
                    NoteEvent::Saved {
                        item_id,
                        note_path,
                        markdown,
                    } => {
                        if let Some(item) = this
                            .library
                            .items
                            .iter_mut()
                            .find(|item| item.id == *item_id)
                        {
                            let is_notes_md = item
                                .note_path
                                .as_deref()
                                .is_some_and(|path| path == note_path.as_path());
                            if is_notes_md {
                                if let Some(note) = item.notes.first_mut() {
                                    note.text = markdown.clone();
                                }
                            }
                        }
                        this.set_status(tr!("笔记已保存", "Note saved"), cx);
                    }
                    NoteEvent::Error(error) => {
                        this.set_status(error.clone(), cx);
                    }
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Note {
                item_id,
                path: note_path,
            },
            note: Some(workspace.clone()),
            note_subscription: Some(subscription),
        });
        self.active_tab = Some(id);
        self.search_menu_open = false;
        self.tab_scroll.scroll_to_bottom();
        workspace.update(cx, |workspace, cx| workspace.ensure_pdf(cx));
        cx.notify();
    }

    fn open_note_for_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.selected_item() {
            let id = item.id;
            self.open_note_workspace(id, window, cx);
        }
    }

    fn close_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_inner(id, cx);
        if self.tabs.is_empty() {
            let focus = self.search_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    fn close_tab_inner(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        if let Some(workspace) = &tab.note {
            workspace.update(cx, |workspace, cx| workspace.save(cx));
        }
        drop(tab.note_subscription);
        if self.active_tab == Some(id) {
            self.active_tab = self
                .tabs
                .get(index.saturating_sub(1))
                .or_else(|| self.tabs.get(index))
                .map(|tab| tab.id);
        }
        cx.notify();
    }

    fn close_tab_for_note_entity(&mut self, entity_id: gpui::EntityId, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            tab.note
                .as_ref()
                .is_some_and(|note| note.entity_id() == entity_id)
        }) {
            let id = tab.id;
            self.close_tab_inner(id, cx);
        }
    }

    fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_tab {
            self.close_tab(id, window, cx);
        }
    }

    fn tab_title(&self, tab: &Tab) -> String {
        match &tab.kind {
            PageKind::Home => tr!("主页", "Home").to_string(),
            PageKind::Library => {
                if !self.query.trim().is_empty() {
                    format!("{} · {}", tr!("搜索", "Search"), self.query.trim())
                } else {
                    tr!("全部文献", "All Items").to_string()
                }
            }
            PageKind::Item(item_id) => self
                .library
                .items
                .iter()
                .find(|item| item.id == *item_id)
                .map(|item| item.title.clone())
                .unwrap_or_else(|| tr!("条目", "Item").to_string()),
            PageKind::Note { item_id, path } => {
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("notes.md");
                if file_name == "notes.md" {
                    self.library
                        .items
                        .iter()
                        .find(|item| item.id == *item_id)
                        .map(|item| format!("{} · {}", tr!("笔记", "Notes"), item.title))
                        .unwrap_or_else(|| tr!("笔记", "Notes").to_string())
                } else {
                    file_name.to_string()
                }
            }
        }
    }

    fn tab_icon(&self, tab: &Tab) -> &'static str {
        match tab.kind {
            PageKind::Home => "library",
            PageKind::Library => "search",
            PageKind::Item(_) => "book-open",
            PageKind::Note { .. } => "file-text",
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
        self.ensure_library_tab(cx);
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
        self.open_search_menu(window, cx);
    }

    fn open_search_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_menu_open = true;
        self.ensure_library_tab(cx);
        let handle = self.search_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn apply_tag_filter(&mut self, tag: String, cx: &mut Context<Self>) {
        self.query.clear();
        self.search_input
            .update(cx, |input, cx| input.replace_content("", cx));
        self.filter = ViewFilter::Tag(tag);
        self.ensure_library_tab(cx);
        self.search_menu_open = false;
        self.refilter(cx);
    }

    fn open_new_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_item_open = true;
        self.new_item_error = None;
        self.search_menu_open = false;
        self.palette = None;
        self.new_item_input
            .update(cx, |input, cx| input.replace_content("", cx));
        let focus = self.new_item_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_new_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_item_open = false;
        self.new_item_error = None;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_new_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.new_item_input.read(cx).content().trim().to_string();
        if title.is_empty() {
            self.new_item_error =
                Some(tr!("请输入文献标题。", "Enter a title for the paper.").to_string());
            cx.notify();
            return;
        }
        let root = self.library_root.clone();
        let result = data::library_db::create_manual_item(&root, &title);
        match result {
            Ok((key, _folder)) => {
                let loaded = data::load(Some(&self.library_root), false);
                self.library = loaded.library;
                self.notice = loaded.notice;
                self.new_item_open = false;
                self.new_item_error = None;
                self.new_item_input
                    .update(cx, |input, cx| input.replace_content("", cx));
                let item_id = self
                    .library
                    .items
                    .iter()
                    .find(|item| item.key == key)
                    .map(|item| item.id);
                self.query.clear();
                self.filter = ViewFilter::All;
                self.refilter(cx);
                if let Some(item_id) = item_id {
                    self.open_item_tab(item_id, cx);
                }
                let focus = self.search_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                self.set_status(
                    if i18n::is_zh() {
                        format!("已创建文献「{title}」")
                    } else {
                        format!("Created item \"{title}\"")
                    },
                    cx,
                );
            }
            Err(error) => {
                // Refreshing the tree is useful even when the database insert
                // failed half-way, since the folder may already exist.
                self.new_item_error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn open_fs_dialog(&mut self, directory: bool, window: &mut Window, cx: &mut Context<Self>) {
        let parent = if self.selected_dir.is_dir() {
            self.selected_dir.clone()
        } else {
            self.library_root.clone()
        };
        let input = cx.new(|cx| {
            TextInput::with_content(
                if directory {
                    tr!("文件夹名称", "Folder name")
                } else {
                    tr!("文件名（如 notes.md）", "File name (e.g. notes.md)")
                },
                "",
                cx,
            )
        });
        let focus = input.read(cx).focus_handle(cx);
        self.fs_dialog = Some(FsDialog {
            directory,
            parent,
            input,
            error: None,
        });
        self.search_menu_open = false;
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_fs_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fs_dialog = None;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_fs_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.fs_dialog.as_mut() else {
            return;
        };
        let name = dialog.input.read(cx).content().trim().to_string();
        let parent = dialog.parent.clone();
        let directory = dialog.directory;
        if name.is_empty() {
            dialog.error = Some(tr!("请输入名称。", "Enter a name.").to_string());
            cx.notify();
            return;
        }
        if name
            .chars()
            .any(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            dialog.error = Some(
                tr!(
                    "名称不能包含路径分隔符或特殊字符。",
                    "The name cannot contain a path separator or special characters."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        let target = parent.join(&name);
        if target.exists() {
            dialog.error = Some(
                tr!(
                    "同名文件或文件夹已存在。",
                    "A file or folder with this name already exists."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        let result = if directory {
            fs::create_dir_all(&target)
        } else {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map(|_| ())
        };
        match result {
            Ok(()) => {
                self.expanded_dirs.insert(parent.clone());
                self.fs_dialog = None;
                let focus = self.search_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                self.set_status(
                    if i18n::is_zh() {
                        format!("已创建 {name}")
                    } else {
                        format!("Created {name}")
                    },
                    cx,
                );
            }
            Err(error) => {
                if let Some(dialog) = self.fs_dialog.as_mut() {
                    dialog.error = Some(format!("{error}"));
                }
                cx.notify();
            }
        }
    }

    fn new_item_action(&mut self, _: &NewItem, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_item(window, cx);
    }

    fn open_home_action(&mut self, _: &OpenHome, _: &mut Window, cx: &mut Context<Self>) {
        self.open_home_tab(cx);
    }

    fn close_tab_action(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_active_tab(window, cx);
    }

    fn new_item_confirm_action(
        &mut self,
        _: &NewItemConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.new_item_open {
            self.start_new_item(window, cx);
        }
    }

    fn new_item_dismiss_action(
        &mut self,
        _: &NewItemDismiss,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.new_item_open {
            self.close_new_item(window, cx);
        }
    }

    fn fs_confirm_action(&mut self, _: &FsConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.fs_dialog.is_some() {
            self.start_fs_create(window, cx);
        }
    }

    fn fs_dismiss_action(&mut self, _: &FsDismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.fs_dialog.is_some() {
            self.close_fs_dialog(window, cx);
        }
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
        let item_id = item.id;
        self.open_item_tab(item_id, cx);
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
                if let Some(active) = self.active_tab {
                    if let Some(workspace) = self
                        .tabs
                        .iter()
                        .find(|tab| tab.id == active)
                        .and_then(|tab| tab.note.clone())
                    {
                        workspace.update(cx, |workspace, cx| workspace.save(cx));
                    }
                }
            }
            CommandAction::NewItem => self.open_new_item(window, cx),
            CommandAction::OpenHome => self.open_home_tab(cx),
            CommandAction::CloseTab => self.close_active_tab(window, cx),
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
        self.ensure_library_tab(cx);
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
        let Some(active) = self.active_tab else {
            return;
        };
        let Some(workspace) = self
            .tabs
            .iter()
            .find(|tab| tab.id == active)
            .and_then(|tab| tab.note.clone())
        else {
            return;
        };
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
        if self.search_menu_open {
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        if self.fs_dialog.is_some() {
            self.close_fs_dialog(window, cx);
            return;
        }
        if self.new_item_open {
            self.close_new_item(window, cx);
            return;
        }
        if self.settings_open {
            self.close_settings(window, cx);
            return;
        }
        if self.import_open {
            self.close_import(window, cx);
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
        let workspaces: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| tab.note.clone())
            .collect();
        for workspace in workspaces {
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
        if self.show_sidebar {
            body = body.child(self.render_sidebar(cx));
        }
        body = body.child(self.render_workspace(window, cx));
        if self.show_details {
            body = body.child(self.render_ai_panel(cx));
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
            .on_action(cx.listener(Self::open_home_action))
            .on_action(cx.listener(Self::close_tab_action))
            .on_action(cx.listener(Self::new_item_action))
            .on_action(cx.listener(Self::new_item_confirm_action))
            .on_action(cx.listener(Self::new_item_dismiss_action))
            .on_action(cx.listener(Self::fs_confirm_action))
            .on_action(cx.listener(Self::fs_dismiss_action))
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

        if self.search_menu_open {
            root = root.child(self.render_search_menu(cx));
        }
        if self.palette.is_some() {
            root = root.child(self.render_palette(cx));
        }
        if self.import_open {
            root = root.child(self.render_import_dialog(cx));
        }
        if self.new_item_open {
            root = root.child(self.render_new_item_dialog(cx));
        }
        if self.fs_dialog.is_some() {
            root = root.child(self.render_fs_dialog(cx));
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
                    .on_click(cx.listener(|this, _, window, cx| this.open_search_menu(window, cx)))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => {
                                this.open_selected(cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.search_menu_open = false;
                                let focus = this.search_input.read(cx).focus_handle(cx);
                                this.search_input.update(cx, |input, cx| {
                                    input.clear(window, cx);
                                });
                                window.focus(&focus, cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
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
                                this.open_new_item(window, cx);
                            }))
                            .child(ui::icon("plus", 11., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("新建文献", "New paper")),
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
                        "sparkles",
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
        let mut rows: Vec<AnyElement> = Vec::new();
        self.collect_folder_rows(&self.library_root, 0, &mut rows, cx);

        let mut header = div()
            .h(px(36.))
            .flex()
            .items_center()
            .justify_between()
            .px(px(10.))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(ui::section_label(tr!("书库", "LIBRARY")));
        let mut actions = div().flex().items_center().gap_1();
        actions = actions
            .child(self.icon_button(
                "sidebar-new-item",
                "plus",
                false,
                cx,
                |this, _, window, cx| this.open_new_item(window, cx),
            ))
            .child(self.icon_button(
                "sidebar-new-folder",
                "folder-plus",
                false,
                cx,
                |this, _, window, cx| this.open_fs_dialog(true, window, cx),
            ))
            .child(self.icon_button(
                "sidebar-new-file",
                "file-plus",
                false,
                cx,
                |this, _, window, cx| this.open_fs_dialog(false, window, cx),
            ))
            .child(
                self.icon_button("sidebar-refresh", "refresh", false, cx, |this, _, _, cx| {
                    this.reload(cx)
                }),
            );
        header = header.child(actions);

        let root_name = self
            .library_root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("library")
            .to_string();
        let root_expanded = self.expanded_dirs.contains(&self.library_root);
        let root_selected = self.selected_dir == self.library_root;
        let mut tree = div()
            .id("sidebar-tree-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(6.))
            .child(
                div()
                    .id("tree-root")
                    .h(px(26.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(6.))
                    .rounded_sm()
                    .bg(if root_selected {
                        rgb(theme::colors().active)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected_dir = this.library_root.clone();
                        if !this.expanded_dirs.remove(&this.library_root) {
                            this.expanded_dirs.insert(this.library_root.clone());
                        }
                        cx.notify();
                    }))
                    .child(ui::icon(
                        if root_expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        9.,
                        theme::colors().faint,
                    ))
                    .child(ui::icon(
                        if root_expanded {
                            "folder-open"
                        } else {
                            "folder"
                        },
                        13.,
                        theme::colors().accent,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(root_name),
                    ),
            );
        if root_expanded {
            for row in rows {
                tree = tree.child(row);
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
            .child(header)
            .child(tree)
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

    fn collect_folder_rows(
        &self,
        dir: &Path,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<PathBuf> = read_dir
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter(|path| {
                !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with('.'))
            })
            .collect();
        children.sort_by(|a, b| {
            a.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .cmp(
                    &b.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                )
        });

        for child in children {
            let is_item = child.join("metadata.json").is_file();
            let item_id = self
                .library
                .items
                .iter()
                .find(|item| item.folder == child)
                .map(|item| item.id);
            let active_item = item_id.is_some_and(|id| {
                self.selected == Some(id)
                    || self.active_tab.is_some_and(|tab_id| {
                        self.tabs.iter().any(|tab| {
                            tab.id == tab_id
                                && matches!(tab.kind, PageKind::Item(open_id) if open_id == id)
                        })
                    })
            });
            let expanded = !is_item && self.expanded_dirs.contains(&child);
            let name = child
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("folder")
                .to_string();
            let selected = self.selected_dir == child;
            let row_path = child.clone();
            let toggle_path = child.clone();
            let row_id = format!("tree-{}", child.display());

            let mut row = div()
                .id(ElementId::Name(row_id.into()))
                .h(px(25.))
                .w_full()
                .flex()
                .items_center()
                .gap_1()
                .pl(px(6. + depth as f32 * 12.))
                .pr(px(6.))
                .rounded_sm()
                .bg(if active_item {
                    rgb(theme::colors().selection)
                } else if selected {
                    rgb(theme::colors().active)
                } else {
                    rgba(0x00000000)
                })
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_dir = row_path.clone();
                    if let Some(item_id) = item_id {
                        this.open_item_tab(item_id, cx);
                    } else {
                        if !this.expanded_dirs.remove(&toggle_path) {
                            this.expanded_dirs.insert(toggle_path.clone());
                        }
                        cx.notify();
                    }
                }));

            if is_item {
                row = row.child(div().w(px(9.)));
            } else {
                row = row.child(ui::icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    9.,
                    theme::colors().faint,
                ));
            }
            row = row
                .child(ui::icon(
                    if is_item {
                        "file-text"
                    } else if expanded {
                        "folder-open"
                    } else {
                        "folder"
                    },
                    12.,
                    if active_item {
                        theme::colors().accent
                    } else if is_item {
                        theme::colors().muted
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
                        .text_color(rgb(if active_item {
                            theme::colors().text_strong
                        } else {
                            theme::colors().text
                        }))
                        .child(name),
                );
            rows.push(row.into_any_element());

            if expanded && !is_item {
                self.collect_folder_rows(&child, depth + 1, rows, cx);
            }
        }
    }

    fn render_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let active = self.active_tab.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| (tab.kind.clone(), tab.note.clone()))
        });
        let mut workspace = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg));
        workspace = workspace.child(self.render_tab_bar(cx));
        let content: AnyElement = match active {
            Some((PageKind::Home, _)) => self.render_home_page(cx).into_any_element(),
            Some((PageKind::Library, _)) => self.render_library_page(window, cx).into_any_element(),
            Some((PageKind::Item(item_id), _)) => self
                .render_item_page(item_id, window, cx)
                .into_any_element(),
            Some((PageKind::Note { .. }, Some(note))) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(note)
                .into_any_element(),
            _ => self.render_home_page(cx).into_any_element(),
        };
        workspace.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(content),
        )
    }

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div()
            .id("workspace-tab-bar")
            .h(theme::TAB_BAR_H)
            .flex()
            .items_center()
            .bg(rgb(theme::colors().panel_alt))
            .border_b_1()
            .border_color(rgb(theme::colors().border));
        let mut strip = div()
            .id("workspace-tab-strip")
            .flex()
            .items_center()
            .h_full()
            .flex_1()
            .min_w(px(0.))
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        for tab in &self.tabs {
            let active = self.active_tab == Some(tab.id);
            let tab_id = tab.id;
            let title = self.tab_title(tab);
            strip = strip.child(
                div()
                    .id(ElementId::named_usize("workspace-tab", tab.id as usize))
                    .h_full()
                    .max_w(px(230.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(12.))
                    .pr(px(6.))
                    .bg(rgb(if active {
                        theme::colors().bg
                    } else {
                        theme::colors().panel_alt
                    }))
                    .hover(move |style| {
                        style.bg(rgb(if active {
                            theme::colors().bg
                        } else {
                            theme::colors().hover
                        }))
                    })
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(if active {
                        rgb(theme::colors().accent)
                    } else {
                        rgba(0x00000000)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(kind) = this
                            .tabs
                            .iter()
                            .find(|tab| tab.id == tab_id)
                            .map(|tab| tab.kind.clone())
                        {
                            if let PageKind::Item(item_id) = kind {
                                this.selected = Some(item_id);
                                this.reset_detail_scroll();
                            }
                            this.active_tab = Some(tab_id);
                            this.search_menu_open = false;
                            cx.notify();
                        }
                    }))
                    .child(ui::icon(
                        self.tab_icon(tab),
                        12.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .max_w(px(170.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(if active {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(title),
                    )
                    .child(
                        div()
                            .id(ElementId::named_usize(
                                "workspace-tab-close",
                                tab.id as usize,
                            ))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().active)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_tab(tab_id, window, cx);
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            );
        }
        bar = bar.child(strip).child(
            div()
                .id("workspace-home-tab")
                .size(px(26.))
                .mr(px(8.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| this.open_home_tab(cx)))
                .child(ui::icon("plus", 12., theme::colors().muted)),
        );
        bar.into_any_element()
    }

    fn render_library_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .child(self.render_search_facets(cx))
            .child(self.render_library_results(window, cx))
    }

    fn render_search_facets(&self, cx: &mut Context<Self>) -> Div {
        let panel = div()
            .w(px(196.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_r_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("筛选", "FILTERS")))
                    .child(
                        div()
                            .id("facet-reset")
                            .text_size(px(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .cursor_pointer()
                            .hover(|style| style.text_color(rgb(theme::colors().accent)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.query.clear();
                                this.search_input
                                    .update(cx, |input, cx| input.clear(window, cx));
                                this.filter = ViewFilter::All;
                                this.refilter(cx);
                            }))
                            .child(tr!("重置", "RESET")),
                    ),
            );

        let mut scroll = div()
            .id("search-facet-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap_1();

        if !self.query.trim().is_empty() {
            scroll = scroll.child(
                div()
                    .mb(px(4.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded_sm()
                    .bg(rgb(theme::colors().selection))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("search", 11., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(self.query.clone()),
                    )
                    .child(
                        div()
                            .id("facet-clear-query")
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.query.clear();
                                this.search_input
                                    .update(cx, |input, cx| input.clear(window, cx));
                                this.refilter(cx);
                            }))
                            .child(ui::icon("x", 9., theme::colors().muted)),
                    ),
            );
        }

        let facets = [
            (
                ViewFilter::All,
                tr!("全部文献", "All Items").to_string(),
                self.library.stats.items,
            ),
            (
                ViewFilter::Recent,
                tr!("最近添加", "Recently Added").to_string(),
                self.library.stats.items.min(50),
            ),
            (
                ViewFilter::WithPdf,
                tr!("含 PDF", "With PDFs").to_string(),
                self.library.stats.with_pdf,
            ),
            (
                ViewFilter::Unfiled,
                tr!("未分类", "Unfiled").to_string(),
                self.library.stats.unfiled,
            ),
        ];
        for (index, (filter, label, count)) in facets.into_iter().enumerate() {
            let active = self.filter == filter;
            let click_filter = filter.clone();
            scroll = scroll.child(
                div()
                    .id(ElementId::named_usize("facet-row", index))
                    .h(px(26.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(8.))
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
                    .child(div().w(px(2.)).h(px(13.)).bg(if active {
                        rgb(theme::colors().accent)
                    } else {
                        rgba(0x00000000)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(if active {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format_count(count)),
                    ),
            );
        }

        if !self.library.tags.is_empty() {
            scroll = scroll.child(div().h(px(8.))).child(
                div()
                    .px(px(8.))
                    .pb(px(4.))
                    .child(ui::section_label(tr!("标签", "TAGS"))),
            );
            for (index, tag) in self.library.tags.iter().enumerate() {
                let active = matches!(&self.filter, ViewFilter::Tag(name) if name == &tag.name);
                let tag_name = tag.name.clone();
                scroll = scroll.child(
                    div()
                        .id(ElementId::named_usize("facet-tag", index))
                        .h(px(24.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded_sm()
                        .bg(if active {
                            rgb(theme::colors().active)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_tag_filter(tag_name.clone(), cx);
                        }))
                        .child(ui::icon(
                            "tag",
                            10.,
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
                                .text_size(px(10.5))
                                .text_color(rgb(if active {
                                    theme::colors().text_strong
                                } else {
                                    theme::colors().muted
                                }))
                                .child(tag.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format_count(tag.count)),
                        ),
                );
            }
        }

        panel.child(scroll)
    }

    fn render_library_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = self.filter.title(&self.library);
        let demo = self.library.source.is_demo();
        let shown = self.filtered.len();
        let total = self.library.stats.items;

        let mut head = div()
            .h(px(38.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(14.))
            .bg(rgb(theme::colors().bg))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(ui::icon("search", 12., theme::colors().accent))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(format!(
                        "{} SHOWN · {} TOTAL",
                        format_count(shown),
                        format_count(total)
                    )),
            );

        if demo {
            head = head.child(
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

        head = head.child(div().flex_1());

        if !self.query.trim().is_empty() {
            let clear_query = div()
                .id("result-query-chip")
                .h(px(21.))
                .flex()
                .items_center()
                .gap_1()
                .px(px(7.))
                .rounded_sm()
                .bg(rgb(theme::colors().selection))
                .text_size(px(9.5))
                .text_color(rgb(theme::colors().accent))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.query.clear();
                    this.search_input
                        .update(cx, |input, cx| input.clear(window, cx));
                    this.refilter(cx);
                }))
                .child(format!("\"{}\"", self.query.trim()))
                .child(ui::icon("x", 8., theme::colors().accent));
            head = head.child(clear_query);
        }

        head = head
            .child(
                div()
                    .id("sort-button")
                    .h(px(24.))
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
                "sparkles",
                self.show_details,
                cx,
                |this, _, _, cx| {
                    this.show_details = !this.show_details;
                    cx.notify();
                },
            ));

        let mut results = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(head);

        if let Some(notice) = &self.notice {
            results = results.child(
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

        results = results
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

        results
    }

    fn render_home_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut page = div()
            .id("home-scroll")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .py(px(54.))
            .px(px(24.));
        let mut card = div().w_full().max_w(px(720.)).flex().flex_col().gap_4();

        let mut actions = div().flex().flex_wrap().gap_2();
        actions = actions
            .child(self.home_action(
                "home-all-items",
                "library",
                tr!("打开全部文献", "Open all items"),
                tr!("浏览与筛选书库", "Browse and filter the library"),
                cx,
                |this, _, _, cx| {
                    this.filter = ViewFilter::All;
                    this.ensure_library_tab(cx);
                    this.refilter(cx);
                },
            ))
            .child(self.home_action(
                "home-new-item",
                "plus",
                tr!("新建文献", "New paper"),
                tr!("创建独立条目文件夹", "Create an item folder"),
                cx,
                |this, _, window, cx| this.open_new_item(window, cx),
            ))
            .child(self.home_action(
                "home-new-folder",
                "folder-plus",
                tr!("新建文件夹", "New folder"),
                tr!("在当前目录下创建", "Create in the selected folder"),
                cx,
                |this, _, window, cx| this.open_fs_dialog(true, window, cx),
            ))
            .child(self.home_action(
                "home-new-file",
                "file-plus",
                tr!("新建文件", "New file"),
                tr!("在当前目录下创建", "Create in the selected folder"),
                cx,
                |this, _, window, cx| this.open_fs_dialog(false, window, cx),
            ))
            .child(self.home_action(
                "home-open-folder",
                "folder-open",
                tr!("打开数据文件夹", "Open data folder"),
                tr!("在文件资源管理器中查看", "Show in File Explorer"),
                cx,
                |this, _, _, cx| this.open_data_folder(cx),
            ));

        card = card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(52.))
                            .rounded(px(12.))
                            .bg(rgb(theme::colors().accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon("book-open", 26., theme::colors().bg)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child("OpenLiterature"),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "本地优先的文献工作区",
                                        "A local-first literature workspace"
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        self.home_stat(
                            format_count(self.library.stats.items),
                            tr!("文献", "ITEMS"),
                        ),
                    )
                    .child(
                        self.home_stat(format_count(self.library.stats.tags), tr!("标签", "TAGS")),
                    )
                    .child(self.home_stat(
                        format_count(self.library.stats.with_pdf),
                        tr!("含 PDF", "PDFS"),
                    )),
            )
            .child(
                div()
                    .text_size(px(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(self.library_root.display().to_string()),
            )
            .child(actions);

        if !self.library.items.is_empty() {
            let mut recent = div().flex().flex_col().gap_1();
            recent = recent.child(ui::section_label(tr!("最近条目", "RECENT ITEMS")));
            for item in self.library.items.iter().take(6) {
                let item_id = item.id;
                recent = recent.child(
                    div()
                        .id(ElementId::named_usize("home-item", item.id as usize))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded_sm()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_item_tab(item_id, cx);
                        }))
                        .child(ui::icon("file-text", 12., theme::colors().muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(theme::colors().text))
                                .child(item.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(item.year_label()),
                        ),
                );
            }
            card = card.child(recent);
        }

        page = page.child(card);
        page.into_any_element()
    }

    fn home_action(
        &self,
        id: &'static str,
        icon_name: &'static str,
        title: &'static str,
        detail: &'static str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .w(px(214.))
            .h(px(58.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .rounded(px(7.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .hover(|style| style.border_color(rgb(theme::colors().accent)))
            .cursor_pointer()
            .on_click(cx.listener(on_click))
            .child(
                div()
                    .size(px(28.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon(icon_name, 14., theme::colors().accent)),
            )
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
                            .text_color(rgb(theme::colors().muted))
                            .child(detail),
                    ),
            )
    }

    fn home_stat(&self, value: String, label: &'static str) -> impl IntoElement {
        div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(value),
            )
            .child(
                div()
                    .text_size(px(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(label),
            )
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

    fn render_item_page(
        &mut self,
        item_id: i64,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(ui::icon("file-text", 28., theme::colors().faint))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("该条目已不存在", "This item no longer exists")),
                )
                .into_any_element();
        };

        let url = if !item.url.is_empty() {
            item.url.clone()
        } else if !item.doi.is_empty() {
            format!("https://doi.org/{}", item.doi)
        } else {
            String::new()
        };
        let note_path = item
            .note_path
            .clone()
            .or_else(|| item.notes.iter().find_map(|note| note.path.clone()))
            .unwrap_or_else(|| item.folder.join("notes.md"));
        let files = scan_item_files(&item.folder);

        let mut page = div()
            .id("item-page-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .p(px(26.));
        let inner = div().w_full().max_w(px(900.)).flex().flex_col().gap_3();

        let mut actions = div().flex().items_center().gap_1();
        actions = actions
            .child(
                div()
                    .id("open-note-detail")
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener({
                        let note_path = note_path.clone();
                        move |this, _, window, cx| {
                            this.open_note_path(item_id, note_path.clone(), window, cx);
                        }
                    }))
                    .child(ui::icon("file-text", 12., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("笔记", "Notes")),
                    ),
            )
            .child(
                div()
                    .id("open-item-folder")
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener({
                        let folder = item.folder.clone();
                        move |this, _, _, cx| {
                            cx.open_with_system(&folder);
                            this.set_status(tr!("已打开条目文件夹", "Opened item folder"), cx);
                        }
                    }))
                    .child(ui::icon("folder-open", 12., theme::colors().muted))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("文件夹", "Folder")),
                    ),
            )
            .child(
                div()
                    .id("copy-citation-detail")
                    .size(px(26.))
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
            actions = actions.child(
                div()
                    .id("open-link-detail")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener({
                        let url = url.clone();
                        move |this, _, _, cx| this.open_url(url.clone(), cx)
                    }))
                    .child(ui::icon("external-link", 13., theme::colors().muted)),
            );
        }

        let mut inner = inner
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
                    )
                    .child(div().flex_1())
                    .child(actions),
            )
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(30.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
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
            inner = inner.child(
                div()
                    .text_size(px(10.5))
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
            inner = inner.child(
                div()
                    .text_size(px(10.5))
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
                    .h(px(21.))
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
                    .h(px(21.))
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
        for (index, tag) in item.tags.iter().enumerate() {
            let tag_name = tag.clone();
            links = links.child(
                ui::chip(tag, theme::colors().muted)
                    .id(ElementId::named_usize("detail-tag", index))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_tag_filter(tag_name.clone(), cx);
                    })),
            );
        }
        if !item.tags.is_empty() || !item.doi.is_empty() || !item.url.is_empty() {
            inner = inner.child(links);
        }

        inner = inner.child(ui::divider()).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::section_label(tr!("文件夹内容", "FOLDER CONTENTS")))
                .child(
                    div()
                        .text_size(px(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format_count(files.len())),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("item-folder-open-inline")
                        .text_size(px(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .cursor_pointer()
                        .hover(|style| style.text_color(rgb(theme::colors().accent)))
                        .on_click(cx.listener({
                            let folder = item.folder.clone();
                            move |this, _, _, cx| {
                                cx.open_with_system(&folder);
                                this.set_status(tr!("已打开条目文件夹", "Opened item folder"), cx);
                            }
                        }))
                        .child(tr!("在资源管理器中打开", "OPEN IN EXPLORER")),
                ),
        );

        if files.is_empty() {
            inner = inner.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "这个文件夹还是空的。可以在左侧新建文件，或把 PDF 拖进该目录。",
                        "This folder is empty. Create a file from the sidebar or drop a PDF here."
                    )),
            );
        } else {
            for (index, path) in files.iter().enumerate() {
                let relative = path
                    .strip_prefix(&item.folder)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("file")
                    .to_string();
                let ext = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let icon_name = match ext.as_str() {
                    "pdf" => "file-text",
                    "md" => "file-text",
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => "file",
                    _ => "file",
                };
                let icon_color = match ext.as_str() {
                    "pdf" => theme::colors().red,
                    "md" => theme::colors().accent,
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => theme::colors().green,
                    _ => theme::colors().muted,
                };
                let kind = match ext.as_str() {
                    "pdf" => "PDF",
                    "md" => "MARKDOWN",
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => "IMAGE",
                    other if !other.is_empty() => other,
                    _ => "FILE",
                }
                .to_uppercase();
                let path_for_click = path.clone();
                inner = inner.child(
                    div()
                        .id(ElementId::named_usize("item-file", index))
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(theme::colors().border_soft))
                        .bg(rgb(theme::colors().elevated))
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let ext = path_for_click
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .unwrap_or("")
                                .to_lowercase();
                            match ext.as_str() {
                                "md" => {
                                    this.open_note_path(
                                        item_id,
                                        path_for_click.clone(),
                                        window,
                                        cx,
                                    );
                                }
                                "pdf" => {
                                    this.open_note_workspace(item_id, window, cx);
                                }
                                _ => {
                                    cx.open_with_system(&path_for_click);
                                    this.set_status(
                                        if i18n::is_zh() {
                                            format!("已打开 {file_name}")
                                        } else {
                                            format!("Opened {file_name}")
                                        },
                                        cx,
                                    );
                                }
                            }
                        }))
                        .child(ui::icon(icon_name, 13., icon_color))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(10.5))
                                .text_color(rgb(theme::colors().text))
                                .child(relative),
                        )
                        .child(
                            div()
                                .text_size(px(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(kind),
                        ),
                );
            }
        }

        inner = inner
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
            tr!("文件夹", "Folder").into(),
            item.folder.display().to_string(),
        ));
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
                            .w(px(96.))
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
        inner = inner.child(meta_rows);

        page = page.child(div().w_full().flex().justify_center().child(inner));
        page.into_any_element()
    }

    fn render_ai_panel(&self, cx: &mut Context<Self>) -> Div {
        let context_title = self.active_tab.and_then(|active| {
            self.tabs
                .iter()
                .find(|tab| tab.id == active)
                .and_then(|tab| match tab.kind {
                    PageKind::Item(item_id) => self
                        .library
                        .items
                        .iter()
                        .find(|item| item.id == item_id)
                        .map(|item| item.title.clone()),
                    _ => None,
                })
        });

        let mut panel = div()
            .w(px(380.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_l_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h(theme::TAB_BAR_H)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("sparkles", 13., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("AI 对话", "AI CHAT")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("close-ai-panel")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_details = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 11., theme::colors().muted)),
                    ),
            );

        if let Some(title) = context_title {
            panel = panel.child(
                div()
                    .mx(px(12.))
                    .mt(px(10.))
                    .px(px(9.))
                    .py(px(6.))
                    .rounded_sm()
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("book-open", 11., theme::colors().faint))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(title),
                    ),
            );
        }

        panel
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .px(px(26.))
                    .child(
                        div()
                            .size(px(46.))
                            .rounded(px(12.))
                            .bg(rgb(theme::colors().panel_alt))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon("sparkles", 22., theme::colors().accent)),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("AI 助手即将上线", "AI assistant coming soon")),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .line_height(px(16.))
                            .text_color(rgb(theme::colors().muted))
                            .text_center()
                            .child(tr!(
                                "之后可以围绕当前条目提问、总结全文、提取公式与生成笔记。",
                                "Soon you can ask about the current item, summarize papers, extract equations and generate notes."
                            )),
                    ),
            )
            .child(
                div()
                    .m(px(12.))
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("sparkles", 12., theme::colors().faint))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("向 AI 提问…", "Ask AI…")),
                    )
                    .child(ui::icon("arrow-up", 12., theme::colors().faint)),
            )
    }

    fn render_search_menu(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = div()
            .relative()
            .mt(px(6.))
            .w(px(470.))
            .max_h(px(400.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .child(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("tag", 12., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("按标签筛选", "FILTER BY TAG")),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format_count(self.library.tags.len())),
                    ),
            );

        let mut rows = div()
            .id("search-menu-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap_1();

        if matches!(self.filter, ViewFilter::Tag(_)) {
            rows = rows.child(
                div()
                    .id("search-menu-clear-tag")
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filter = ViewFilter::All;
                        this.refilter(cx);
                        this.search_menu_open = false;
                        cx.notify();
                    }))
                    .child(ui::icon("x", 10., theme::colors().muted))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("清除标签筛选", "Clear tag filter")),
                    ),
            );
        }

        if self.library.tags.is_empty() {
            rows = rows.child(
                div()
                    .p(px(12.))
                    .text_size(px(10.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("还没有标签。", "No tags yet.")),
            );
        } else {
            for (index, tag) in self.library.tags.iter().enumerate() {
                let active = matches!(&self.filter, ViewFilter::Tag(name) if name == &tag.name);
                let tag_name = tag.name.clone();
                rows = rows.child(
                    div()
                        .id(ElementId::named_usize("search-menu-tag", index))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded_sm()
                        .bg(if active {
                            rgb(theme::colors().active)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_tag_filter(tag_name.clone(), cx);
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
                                    theme::colors().text
                                }))
                                .child(tag.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format_count(tag.count)),
                        ),
                );
            }
        }
        panel = panel.child(rows);
        div()
            .absolute()
            .top(theme::TOP_BAR_H)
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .id("search-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_menu_open = false;
                        cx.notify();
                    })),
            )
            .child(panel)
    }

    fn render_new_item_dialog(&self, cx: &mut Context<Self>) -> Div {
        let can_create = !self.new_item_input.read(cx).content().trim().is_empty();
        let mut panel = div()
            .id("new-item-panel")
            .occlude()
            .mt(px(110.))
            .w(px(520.))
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
                    .px(px(16.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("book-open", 14., theme::colors().accent))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("新建文献", "New paper")),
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
                            .text_size(px(10.))
                            .line_height(px(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "会创建独立的条目文件夹，并生成 notes.md 与 images/。创建后可在中间区域打开条目页。",
                                "Creates an item folder with notes.md and images/. The item page opens in the middle workspace."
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
                            .child(self.new_item_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("new-item-cancel")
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
                                        this.close_new_item(window, cx);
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
                                    .id("new-item-confirm")
                                    .h(px(30.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .rounded(px(5.))
                                    .bg(rgb(if can_create {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().border
                                    }))
                                    .cursor_pointer()
                                    .when(can_create, |element| {
                                        element.hover(|style| style.opacity(0.9))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_new_item(window, cx);
                                    }))
                                    .child(ui::icon("plus", 12., theme::colors().bg))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().bg))
                                            .child(tr!("创建条目", "Create item")),
                                    ),
                            ),
                    ),
            );

        if let Some(error) = &self.new_item_error {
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
                    .text_color(rgb(theme::colors().yellow))
                    .child(error.clone()),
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
            .key_context("NewItem")
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        if this.new_item_open {
                            this.start_new_item(window, cx);
                            cx.stop_propagation();
                        }
                    }
                    "escape" => {
                        if this.new_item_open {
                            this.close_new_item(window, cx);
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("new-item-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_new_item(window, cx);
                    })),
            )
            .child(panel)
    }

    fn render_fs_dialog(&self, cx: &mut Context<Self>) -> Div {
        let Some(dialog) = &self.fs_dialog else {
            return div();
        };
        let can_create = !dialog.input.read(cx).content().trim().is_empty();
        let mut panel = div()
            .id("fs-panel")
            .occlude()
            .mt(px(110.))
            .w(px(520.))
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
                    .px(px(16.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon(
                        if dialog.directory {
                            "folder-plus"
                        } else {
                            "file-plus"
                        },
                        14.,
                        theme::colors().accent,
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(if dialog.directory {
                                tr!("新建文件夹", "New folder")
                            } else {
                                tr!("新建文件", "New file")
                            }),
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
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(9.))
                            .py(px(7.))
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .child(ui::icon("folder-open", 12., theme::colors().muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().text))
                                    .child(dialog.parent.display().to_string()),
                            ),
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
                            .child(dialog.input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(if dialog.directory {
                                        tr!(
                                            "创建在左侧所选目录下",
                                            "CREATED IN THE SELECTED FOLDER"
                                        )
                                    } else {
                                        tr!("可创建任意扩展名文件", "ANY FILE EXTENSION")
                                    }),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("fs-cancel")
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
                                        this.close_fs_dialog(window, cx);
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
                                    .id("fs-confirm")
                                    .h(px(30.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .rounded(px(5.))
                                    .bg(rgb(if can_create {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().border
                                    }))
                                    .cursor_pointer()
                                    .when(can_create, |element| {
                                        element.hover(|style| style.opacity(0.9))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_fs_create(window, cx);
                                    }))
                                    .child(ui::icon(
                                        if dialog.directory {
                                            "folder-plus"
                                        } else {
                                            "file-plus"
                                        },
                                        12.,
                                        theme::colors().bg,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().bg))
                                            .child(tr!("创建", "Create")),
                                    ),
                            ),
                    ),
            );

        if let Some(error) = &dialog.error {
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
                    .text_color(rgb(theme::colors().yellow))
                    .child(error.clone()),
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
            .key_context("FsDialog")
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        if this.fs_dialog.is_some() {
                            this.start_fs_create(window, cx);
                            cx.stop_propagation();
                        }
                    }
                    "escape" => {
                        if this.fs_dialog.is_some() {
                            this.close_fs_dialog(window, cx);
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("fs-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_fs_dialog(window, cx);
                    })),
            )
            .child(panel)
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
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        if this.import_open {
                            this.start_import(cx);
                            cx.stop_propagation();
                        }
                    }
                    "escape" => {
                        if this.import_open {
                            this.close_import(window, cx);
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }))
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
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        this.palette_confirm_action(&PaletteConfirm, window, cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.close_palette(window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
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

fn scan_item_files(folder: &Path) -> Vec<PathBuf> {
    fn collect(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
        if depth > 2 {
            return;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                collect(&path, depth + 1, files);
            } else if name != "metadata.json" {
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    collect(folder, 0, &mut files);
    files.sort_by(|a, b| {
        let rank = |path: &Path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_lowercase();
            let ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_lowercase();
            if name == "notes.md" {
                0
            } else if ext == "pdf" {
                1
            } else if ext == "md" {
                2
            } else if matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg"
            ) {
                3
            } else {
                4
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| {
            a.to_string_lossy()
                .to_lowercase()
                .cmp(&b.to_string_lossy().to_lowercase())
        })
    });
    files
}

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
