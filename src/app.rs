use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::AtomicBool,
    time::Duration,
};

use gpui::{
    Action, Animation, AnimationExt as _, AnyElement, App, Bounds, ClickEvent, ClipboardItem,
    Context, Div, ElementId, Entity, Focusable, FontWeight, KeyBinding, KeyBindingContextPredicate,
    KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, NoAction,
    OperatingSystem, PathPromptOptions, Pixels, Render, ScrollHandle, ScrollStrategy, Subscription,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowControlArea,
    WindowOptions, actions, div, ease_out_quint, point, prelude::*, px, relative, rgb, rgba, size,
    uniform_list,
};
use gpui_component::{
    InteractiveElementExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    input::{Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_platform::application;

const AUTHOR_PREVIEW_LIMIT: usize = 6;

// Layered shell geometry: the workspace and Agent cards float above the
// window backdrop, inset from the edges and separated from each other.
const SHELL_CARD_GAP: f32 = 12.;
const SHELL_CARD_TOP: f32 = 10.;
const SHELL_CARD_SIDE: f32 = 12.;
const SHELL_CARD_BOTTOM: f32 = 12.;
const SHELL_CARD_RADIUS: f32 = theme::RADIUS_CARD;

/// Synthetic item id for a PDF opened from outside the library. It never
/// reaches the database; annotations go to an app-data folder instead.
const STANDALONE_FILE_ID: i64 = -1;

fn sync_secret_placeholder(backend: crate::sync::SyncBackend, saved: bool) -> String {
    if saved {
        tr!("已保存（留空保持不变）", "Saved (leave blank to keep)").to_string()
    } else {
        match backend {
            crate::sync::SyncBackend::Git => tr!("GitHub token", "GitHub token"),
            crate::sync::SyncBackend::WebDav => {
                tr!("密码或应用密码", "Password or app password")
            }
            crate::sync::SyncBackend::S3 => "Secret Access Key",
        }
        .to_string()
    }
}

fn text_input_value(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).content().trim().to_string()
}

use crate::{
    agent::{
        AgentEvent, AgentPanel, AutomationRunRequest, ReferenceTarget, SelectionReference,
        automation,
    },
    assets,
    bookmarks::{self, BookmarkStore},
    coco_translate, config,
    data::{
        self, library_db, meta,
        model::{Item, Library, LibrarySource, SortMode, ViewFilter, friendly_date},
        trash,
    },
    i18n::{self, item_type_label, tr},
    net, online_sources, pdf, pdf_full_translate, pdf_translate, theme,
    ui::{
        self,
        agent_config_page::AgentConfigPage,
        automation_page::AutomationPage,
        bib_export::{BibExportEvent, BibExportPage},
        bookmark_manager::{BookmarkManagerEvent, BookmarkManagerPage},
        browser_page::{BrowserEvent, BrowserPage},
        citation_graph::{CitationGraphEvent, CitationGraphPage},
        full_translate_page::{FullTranslatePage, FullTranslatePageEvent},
        graph_view::{GraphEvent, GraphView},
        library_stats::{LibraryStatsEvent, LibraryStatsPage},
        note_workspace::{NoteEvent, NoteWorkspace},
        office_page::OfficePage,
        pdf_workspace::{PdfEvent, PdfWorkspace},
        reading_workspace::{ReadingEvent, ReadingWorkspace},
        text_input::TextInput,
        translate_page::{TranslatePage, TranslatePageEvent},
        web_page::{WebPage, normalize_web_url},
    },
    update,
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
        OpenFileDialog,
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

// Menu-only actions; macOS installs them into the native menu bar. Keeping
// them platform-scoped leaves the Windows/Linux action set untouched.
#[cfg(target_os = "macos")]
actions!(
    openliterature,
    [
        OpenAbout,
        OpenShortcuts,
        MinimizeWindow,
        ZoomWindow,
        CloseWindow
    ]
);

pub fn run() {
    let startup = StartupOptions::parse();
    let startup_root = resolve_library_root(&startup);
    if startup.mcp_serve {
        let Some(root) = startup_root else {
            eprintln!("--mcp-serve requires --library <path>");
            std::process::exit(2);
        };
        let permission = startup
            .mcp_permission
            .as_deref()
            .map(crate::agent::permissions::PermissionMode::from_key)
            .unwrap_or_default();
        std::process::exit(crate::agent::mcp_server::serve(root, permission));
    }
    if let Some(identifier) = startup.add.clone() {
        let root = startup_root
            .clone()
            .unwrap_or_else(config::default_library_root);
        if let Err(error) = config::prepare_workspace(&root) {
            eprintln!("could not prepare workspace: {error:#}");
            std::process::exit(1);
        }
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
        if let Some(root) = &startup_root
            && let Err(error) = config::prepare_workspace(root)
        {
            eprintln!("could not prepare workspace: {error:#}");
            std::process::exit(1);
        }
        print_dump(&startup);
        return;
    }
    if startup.list_tools {
        for spec in crate::agent::tools::specs() {
            let function = &spec["function"];
            let name = function["name"].as_str().unwrap_or_default();
            let description = function["description"].as_str().unwrap_or_default();
            println!("{name}\t{}", description.lines().next().unwrap_or_default());
        }
        return;
    }
    if let Some(name) = startup.tool.clone() {
        let root = startup_root
            .clone()
            .unwrap_or_else(config::default_library_root);
        if let Err(error) = config::prepare_workspace(&root) {
            eprintln!("could not prepare workspace: {error:#}");
            std::process::exit(1);
        }
        if let Err(error) = library_db::ensure_library(&root) {
            eprintln!("could not open library: {error:#}");
            std::process::exit(1);
        }
        crate::agent::mcp::ensure_started();
        let arguments =
            serde_json::from_str(&startup.tool_args).unwrap_or_else(|_| serde_json::json!({}));
        let cancel = AtomicBool::new(false);
        let outcome = crate::agent::tools::execute(
            &root,
            None,
            &name,
            &arguments,
            &cancel,
            crate::agent::permissions::PermissionMode::FullAccess,
        );
        println!("{}", outcome.content);
        eprintln!("summary={} error={}", outcome.summary, outcome.is_error);
        std::process::exit(if outcome.is_error { 2 } else { 0 });
    }

    if startup.sync {
        let root = startup_root
            .clone()
            .unwrap_or_else(config::default_library_root);
        if let Err(error) = config::prepare_workspace(&root) {
            eprintln!("could not prepare workspace: {error:#}");
            std::process::exit(1);
        }
        if let Err(error) = library_db::ensure_library(&root) {
            eprintln!("could not open library: {error:#}");
            std::process::exit(1);
        }
        let config = config::load();
        let settings = config.sync.clone();
        if let Err(error) = crate::sync::validate_sync_config(&settings) {
            eprintln!("sync is not configured: {error:#}");
            std::process::exit(2);
        }
        let identity = crate::sync::secret_identity(&settings);
        let secret = match config::sync_secret(&identity) {
            Ok(Some(secret)) if !secret.trim().is_empty() => secret,
            _ => {
                eprintln!("sync credentials are not saved on this machine");
                std::process::exit(2);
            }
        };
        match crate::sync::sync_workspace_configured(&root, &settings, &secret) {
            Ok(outcome) => {
                if outcome.pulled {
                    let _ = library_db::reconcile_folder_index(&root);
                }
                println!("{}", outcome.message);
                println!(
                    "pulled={} pushed={} committed={}",
                    outcome.pulled, outcome.pushed, outcome.committed
                );
                return;
            }
            Err(error) => {
                eprintln!("sync failed: {error:#}");
                std::process::exit(2);
            }
        }
    }

    let default_root = startup_root
        .clone()
        .unwrap_or_else(config::default_library_root);
    // First-run setup happens inside the workspace UI, so do not create the
    // suggested folder before the user confirms it.
    if startup_root.is_some()
        && let Err(error) = config::prepare_workspace(&default_root)
    {
        eprintln!("could not prepare workspace: {error:#}");
    }
    crate::agent::mcp::ensure_started();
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
        #[cfg(target_os = "macos")]
        install_macos_menu(cx);
        let base_key_bindings = cx
            .key_bindings()
            .borrow()
            .bindings()
            .cloned()
            .collect::<Vec<_>>();

        let root = startup_root.clone();
        let loaded_data = root.as_ref().map(|root| data::load(root));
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
                // Center the native traffic lights in the 46px titlebar
                // instead of leaving them at AppKit's default titlebar height.
                #[cfg(target_os = "macos")]
                window.set_traffic_light_position(gpui::point(px(8.), px(15.)));
                apply_windows_titlebar_theme(window);
                let view = cx.new(|cx| {
                    OpenLiterature::new(
                        loaded_data,
                        view_startup,
                        default_root,
                        base_key_bindings,
                        window,
                        cx,
                    )
                });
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
    // macOS follows the Command-key convention. These are registered before
    // the Ctrl bindings below so the native menu bar shows ⌘ shortcuts, while
    // the Ctrl shortcuts keep working alongside them.
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, Some("OpenLiterature")),
        KeyBinding::new("cmd-,", OpenSettings, Some("OpenLiterature")),
        KeyBinding::new("cmd-f", FocusSearch, Some("OpenLiterature")),
        KeyBinding::new("cmd-r", ReloadLibrary, Some("OpenLiterature")),
        KeyBinding::new("cmd-b", ToggleSidebar, Some("OpenLiterature")),
        KeyBinding::new("cmd-alt-b", ToggleDetails, Some("OpenLiterature")),
        KeyBinding::new("cmd-shift-p", OpenCommandPalette, Some("OpenLiterature")),
        KeyBinding::new("cmd-p", OpenQuickOpen, Some("OpenLiterature")),
        KeyBinding::new("cmd-w", CloseTab, Some("OpenLiterature")),
        KeyBinding::new("cmd-shift-w", CloseWindow, Some("OpenLiterature")),
        KeyBinding::new("cmd-m", MinimizeWindow, Some("OpenLiterature")),
        KeyBinding::new("cmd-n", NewItem, Some("OpenLiterature")),
        KeyBinding::new("cmd-o", OpenFileDialog, Some("OpenLiterature")),
        KeyBinding::new("cmd-e", OpenNote, Some("OpenLiterature")),
        KeyBinding::new("cmd-s", SaveNote, Some("OpenLiterature")),
        KeyBinding::new("cmd-shift-c", CopyCitation, Some("OpenLiterature")),
        KeyBinding::new("cmd-shift-t", ToggleTheme, Some("OpenLiterature")),
        KeyBinding::new("cmd-shift-l", ToggleLanguage, Some("OpenLiterature")),
    ]);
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
        KeyBinding::new("ctrl-o", OpenFileDialog, Some("OpenLiterature")),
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

/// macOS always shows the focused application's menu bar. Without a native
/// menu that bar is empty, so install a conventional one. Other platforms keep
/// their in-window interface unchanged.
#[cfg(target_os = "macos")]
fn install_macos_menu(cx: &mut App) {
    use crate::ui::text_input;
    use gpui::{Menu, MenuItem, OsAction, SystemMenuType};

    let menus = vec![
        Menu::new("OpenLiterature").items([
            MenuItem::action(
                tr!("关于 OpenLiterature", "About OpenLiterature"),
                OpenAbout,
            ),
            MenuItem::separator(),
            MenuItem::action(tr!("设置…", "Settings…"), OpenSettings),
            MenuItem::os_submenu(tr!("服务", "Services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(tr!("退出 OpenLiterature", "Quit OpenLiterature"), Quit),
        ]),
        Menu::new(tr!("文件", "File")).items([
            MenuItem::action(tr!("新建条目…", "New Entry…"), NewItem),
            MenuItem::action(tr!("导入文献…", "Import…"), OpenImport),
            MenuItem::action(tr!("打开文件…", "Open File…"), OpenFileDialog),
            MenuItem::separator(),
            MenuItem::action(tr!("打开笔记", "Open Notes"), OpenNote),
            MenuItem::action(tr!("保存笔记", "Save Notes"), SaveNote),
            MenuItem::separator(),
            MenuItem::action(tr!("关闭标签页", "Close Tab"), CloseTab),
        ]),
        Menu::new(tr!("编辑", "Edit")).items([
            MenuItem::os_action(tr!("剪切", "Cut"), text_input::Cut, OsAction::Cut),
            MenuItem::os_action(tr!("复制", "Copy"), text_input::Copy, OsAction::Copy),
            MenuItem::os_action(tr!("粘贴", "Paste"), text_input::Paste, OsAction::Paste),
            MenuItem::os_action(
                tr!("全选", "Select All"),
                text_input::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action(tr!("复制引用", "Copy Citation"), CopyCitation),
        ]),
        Menu::new(tr!("显示", "View")).items([
            MenuItem::action(tr!("切换侧栏", "Toggle Sidebar"), ToggleSidebar),
            MenuItem::action(tr!("切换详情", "Toggle Details"), ToggleDetails),
            MenuItem::separator(),
            MenuItem::action(tr!("切换主题", "Toggle Theme"), ToggleTheme),
            MenuItem::action(tr!("切换语言", "Toggle Language"), ToggleLanguage),
            MenuItem::separator(),
            MenuItem::action(tr!("搜索", "Search"), FocusSearch),
            MenuItem::action(tr!("快速打开", "Quick Open"), OpenQuickOpen),
            MenuItem::action(tr!("命令面板", "Command Palette"), OpenCommandPalette),
        ]),
        Menu::new(tr!("窗口", "Window")).items([
            MenuItem::action(tr!("最小化", "Minimize"), MinimizeWindow),
            MenuItem::action(tr!("缩放", "Zoom"), ZoomWindow),
            MenuItem::separator(),
            MenuItem::action(tr!("关闭窗口", "Close Window"), CloseWindow),
        ]),
        Menu::new(tr!("帮助", "Help")).items([
            MenuItem::action(tr!("键盘快捷键", "Keyboard Shortcuts"), OpenShortcuts),
            MenuItem::action(tr!("打开数据文件夹", "Open Data Folder"), OpenDataFolder),
        ]),
    ];
    cx.set_menus(menus);
}

#[derive(Clone)]
struct StartupOptions {
    library: Option<PathBuf>,
    dump: bool,
    add: Option<String>,
    tool: Option<String>,
    tool_args: String,
    list_tools: bool,
    sync: bool,
    mcp_serve: bool,
    mcp_permission: Option<String>,
}

impl StartupOptions {
    fn parse() -> Self {
        let mut options = Self {
            library: None,
            dump: false,
            add: None,
            tool: None,
            tool_args: "{}".to_string(),
            list_tools: false,
            sync: false,
            mcp_serve: false,
            mcp_permission: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mcp-serve" => options.mcp_serve = true,
                "--permission" => {
                    if let Some(permission) = args.next() {
                        options.mcp_permission = Some(permission);
                    }
                }
                "--dump" => options.dump = true,
                "--list-tools" => options.list_tools = true,
                "--sync" => options.sync = true,
                "--tool" => {
                    if let Some(name) = args.next() {
                        options.tool = Some(name);
                    }
                }
                "--args" => {
                    if let Some(value) = args.next() {
                        options.tool_args = value;
                    }
                }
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
         用法: openliterature [--library <路径>] [--add <标识>] [--dump] [--sync] [--tool <名称> --args <JSON>] [--list-tools]\n\n\
         选项:\n  \
         --library <路径>  指定书库文件夹；默认为“文档/OpenLiterature”\n  \
         --add <标识>      导入 arXiv ID 或 DOI 后退出\n  \
         --dump            在终端打印书库摘要后退出\n  \
         --sync            按已配置的渠道执行一次同步后退出\n  \
         --list-tools      列出 agent 工具后退出\n  \
         --tool <名称>     直接执行一个 agent 工具后退出（结果以 JSON 打印）\n  \
         --args <JSON>     传给 --tool 的参数对象\n  \
         --help            显示此帮助"
    );
}

fn resolve_library_root(startup: &StartupOptions) -> Option<PathBuf> {
    if let Some(path) = startup.library.as_deref() {
        return Some(config::normalize_library_root(path));
    }
    if let Ok(path) = std::env::var("OPENLITERATURE_LIBRARY") {
        return Some(config::normalize_library_root(&PathBuf::from(path)));
    }
    // A remembered library that is no longer on disk may live on an unmounted
    // drive. Do not silently recreate it as an empty library; let the user pick
    // the folder again instead.
    config::locate_library_root()
        .map(|path| config::normalize_library_root(&path))
        .filter(|path| path.is_dir())
}

fn print_dump(startup: &StartupOptions) {
    let Some(root) = resolve_library_root(startup) else {
        println!("source=unconfigured items=0 collections=0 tags=0 with_pdf=0");
        return;
    };
    let loaded = data::load(&root);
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
    /// First-run setup page. It is created by the app only and cannot be
    /// opened or closed from the tab UI.
    Start,
    Library,
    Graph,
    LibraryStats,
    CitationGraph,
    BibExport,
    Translate,
    FullTranslate,
    /// The Agent conversation. It is an ordinary tab so it can live in any
    /// work-area pane; the panel entity itself stays a single instance.
    Agent,
    AgentConfig,
    Automations,
    Templates,
    Prompts,
    Models,
    Skills,
    Mcp,
    Ccfddl,
    Coolpaper,
    HuggingFace,
    PapersWithCode,
    Scholar,
    Scopus,
    CvfOpenAccess,
    Arxiv,
    /// A library from the configurable online-source catalog.
    OnlineSource(&'static online_sources::OnlineSource),
    OnlineSources,
    Browser,
    BookmarkManager,
    Settings,
    Trash,
    Item(i64),
    Note {
        item_id: i64,
        path: PathBuf,
    },
    Template(PathBuf),
    Pdf {
        item_id: i64,
        path: PathBuf,
    },
    Reading {
        item_id: i64,
        pdf: PathBuf,
        note: PathBuf,
    },
    Image(PathBuf),
    Office(PathBuf),
}

/// An embedded website shown in a workspace tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WebPageKind {
    Ccfddl,
    Coolpaper,
    HuggingFace,
    PapersWithCode,
    Scholar,
    Scopus,
    CvfOpenAccess,
    Arxiv,
    /// A site from the configurable catalog that has no dedicated adapter.
    Source(&'static online_sources::OnlineSource),
}

impl WebPageKind {
    /// Map a catalog entry onto its dedicated page adapter. The original seven
    /// keep their specialized injected scripts; everything else uses the
    /// generic online-import adapter.
    fn from_source(source: &'static online_sources::OnlineSource) -> Self {
        match source.id {
            "coolpaper" => Self::Coolpaper,
            "huggingface" => Self::HuggingFace,
            "paperswithcode" => Self::PapersWithCode,
            "scholar" => Self::Scholar,
            "scopus" => Self::Scopus,
            "cvf" => Self::CvfOpenAccess,
            "arxiv" => Self::Arxiv,
            _ => Self::Source(source),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Ccfddl => "ccfddl",
            Self::Coolpaper => "Papers.cool",
            Self::HuggingFace => "Hugging Face Daily Papers",
            Self::PapersWithCode => "paper with code",
            Self::Scholar => "Google Scholar",
            Self::Scopus => "Scopus",
            Self::CvfOpenAccess => "CVF Open Access",
            Self::Arxiv => "arXiv",
            Self::Source(source) => source.name,
        }
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Ccfddl => "CCFDDL",
            Self::Coolpaper => "Papers.cool",
            Self::HuggingFace => "Hugging Face Daily Papers",
            Self::PapersWithCode => "Papers with Code",
            Self::Scholar => "Google Scholar",
            Self::Scopus => "Scopus",
            Self::CvfOpenAccess => "CVF Open Access",
            Self::Arxiv => "arXiv",
            Self::Source(source) => source.name,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Ccfddl => "ccfddl",
            Self::Coolpaper => "coolpaper",
            Self::HuggingFace => "huggingface",
            Self::PapersWithCode => "paperswithcode",
            Self::Scholar => "scholar",
            Self::Scopus => "scopus",
            Self::CvfOpenAccess => "cvf",
            Self::Arxiv => "arxiv",
            Self::Source(source) => source.id,
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        let normalized = key
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match normalized.as_str() {
            "ccfddl" => Some(Self::Ccfddl),
            "coolpaper" => Some(Self::Coolpaper),
            "huggingface" | "huggingfacedailypaper" => Some(Self::HuggingFace),
            "paperswithcode" | "paperwithcode" => Some(Self::PapersWithCode),
            "scholar" | "googlescholar" => Some(Self::Scholar),
            "scopus" => Some(Self::Scopus),
            "cvf" | "cvfopenaccess" | "openaccesscvf" => Some(Self::CvfOpenAccess),
            "arxiv" | "arxivorg" => Some(Self::Arxiv),
            _ => online_sources::source(&normalized).map(Self::from_source),
        }
    }

    fn from_page_kind(kind: &PageKind) -> Option<Self> {
        match kind {
            PageKind::Ccfddl => Some(Self::Ccfddl),
            PageKind::Coolpaper => Some(Self::Coolpaper),
            PageKind::HuggingFace => Some(Self::HuggingFace),
            PageKind::PapersWithCode => Some(Self::PapersWithCode),
            PageKind::Scholar => Some(Self::Scholar),
            PageKind::Scopus => Some(Self::Scopus),
            PageKind::CvfOpenAccess => Some(Self::CvfOpenAccess),
            PageKind::Arxiv => Some(Self::Arxiv),
            PageKind::OnlineSource(source) => Some(Self::Source(source)),
            _ => None,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Ccfddl => "globe",
            Self::Coolpaper => "newspaper",
            Self::HuggingFace => "smile",
            Self::PapersWithCode => "code",
            Self::Scholar => "search",
            Self::Scopus => "globe",
            Self::CvfOpenAccess => "book-open",
            Self::Arxiv => "file-text",
            Self::Source(source) => source.icon,
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Ccfddl => ui::web_page::CCFDDL_URL,
            Self::Coolpaper => ui::coolpaper::URL,
            Self::HuggingFace => ui::huggingface::URL,
            Self::PapersWithCode => ui::papers_with_code::URL,
            Self::Scholar => ui::online_import::SCHOLAR_URL,
            Self::Scopus => ui::online_import::SCOPUS_URL,
            Self::CvfOpenAccess => ui::online_import::CVF_URL,
            Self::Arxiv => ui::online_import::ARXIV_URL,
            Self::Source(source) => source.url,
        }
    }
}

/// Dropdown entries owned by the left half of the titlebar menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TopMenu {
    View,
    Tools,
    Agent,
    Online,
    Open,
    Bookmarks,
    Settings,
}

impl TopMenu {
    fn label(self) -> &'static str {
        match self {
            Self::View => tr!("视图", "View"),
            Self::Tools => tr!("工具", "Tools"),
            Self::Agent => "Agent",
            Self::Online => tr!("在线文献库", "Online libraries"),
            Self::Open => tr!("打开", "Open"),
            Self::Bookmarks => tr!("书签", "Bookmarks"),
            Self::Settings => tr!("设置", "Settings"),
        }
    }

    fn actions(self) -> &'static [TopMenuAction] {
        match self {
            Self::View => &[
                TopMenuAction::LibraryStats,
                TopMenuAction::Graph,
                TopMenuAction::CitationGraph,
            ],
            Self::Tools => &[
                TopMenuAction::AutoDl,
                TopMenuAction::Overleaf,
                TopMenuAction::Ccfddl,
                TopMenuAction::ExportBib,
            ],
            Self::Agent => &[
                TopMenuAction::OpenAgent,
                TopMenuAction::AgentConfig,
                TopMenuAction::Automations,
                TopMenuAction::Prompts,
                TopMenuAction::Skills,
                TopMenuAction::Mcp,
                TopMenuAction::Models,
            ],
            // Online libraries render from the user's enabled catalog entries
            // plus a fixed edit row instead of a static action list.
            Self::Online => &[],
            Self::Open => &[TopMenuAction::Browser, TopMenuAction::OpenFile],
            // Bookmarks renders from the live bookmark tree instead of a
            // static action list.
            Self::Bookmarks => &[],
            Self::Settings => &[
                TopMenuAction::Settings,
                TopMenuAction::Templates,
                TopMenuAction::Translate,
                TopMenuAction::FullTranslate,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopMenuAction {
    Settings,
    Browser,
    AutoDl,
    Overleaf,
    AgentConfig,
    /// Focus (or open) the Agent conversation tab.
    OpenAgent,
    LibraryStats,
    Graph,
    CitationGraph,
    Templates,
    Ccfddl,
    ExportBib,
    Translate,
    FullTranslate,
    Automations,
    Prompts,
    Skills,
    Mcp,
    Models,
    /// Pick a local file with the platform file dialog and open it in a tab.
    OpenFile,
    /// A library from the configurable online-source catalog. The menu is
    /// built from the enabled entries instead of a static action list.
    OnlineSource(&'static online_sources::OnlineSource),
    /// Always the last row of the online-library menu.
    OnlineSources,
}

impl TopMenuAction {
    fn label(self) -> &'static str {
        match self {
            Self::Settings => tr!("OpenLiterature 设置", "OpenLiterature Settings"),
            Self::Browser => tr!("浏览器", "Browser"),
            Self::AutoDl => "AutoDL",
            Self::Overleaf => "Overleaf",
            Self::LibraryStats => tr!("文献库统计图", "Library statistics"),
            Self::AgentConfig => tr!("配置", "Agent setup"),
            Self::OpenAgent => tr!("打开 Agent", "Open Agent"),
            Self::Graph => tr!("双链关系图", "Backlink graph"),
            Self::CitationGraph => tr!("引用关系图", "Citation graph"),
            Self::Templates => tr!("笔记模板设置", "Note template settings"),
            Self::Ccfddl => "CCFDDL",
            Self::ExportBib => tr!("导出 BibTeX", "Export BibTeX"),
            Self::Translate => tr!("划词翻译设置", "Selection translation settings"),
            Self::FullTranslate => tr!("全文翻译设置", "Full translation settings"),
            Self::Automations => tr!("自动化任务", "Scheduled automations"),
            Self::Prompts => tr!("提示词", "Prompts"),
            Self::Skills => tr!("技能", "Skills"),
            Self::Mcp => "MCP",
            Self::Models => tr!("模型", "Models"),
            Self::OpenFile => tr!("打开文件", "Open file"),
            Self::OnlineSource(source) => source.name,
            Self::OnlineSources => tr!("编辑", "Edit"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchDocKind {
    Item,
    Pdf,
    Note,
}

impl SearchDocKind {
    fn label(self) -> &'static str {
        match self {
            Self::Item => tr!("条目", "ENTRY"),
            Self::Pdf => "PDF",
            Self::Note => tr!("笔记", "NOTE"),
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Item => theme::colors().accent,
            Self::Pdf => theme::colors().red,
            Self::Note => theme::colors().green,
        }
    }
}

/// One searchable object: an entry name, a PDF filename or a Markdown note.
#[derive(Clone, Debug)]
struct SearchDoc {
    item_id: i64,
    kind: SearchDocKind,
    title: String,
    subtitle: String,
    /// Lowercased title, names and (for notes) body text.
    haystack: String,
    /// Original note text used to build the result snippet.
    content: Option<String>,
    path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct SearchHit {
    item_id: i64,
    kind: SearchDocKind,
    title: String,
    subtitle: String,
    snippet: Option<String>,
    path: Option<PathBuf>,
    score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AgentToolPage {
    Models,
    Skills,
    Mcp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsSection {
    General,
    Shortcuts,
    Appearance,
    Library,
    Sync,
    Network,
    About,
}

impl SettingsSection {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::Library,
        Self::Sync,
        Self::Network,
        Self::Shortcuts,
        Self::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => tr!("通用", "General"),
            Self::Shortcuts => tr!("快捷键", "Shortcuts"),
            Self::Appearance => tr!("外观", "Appearance"),
            Self::Library => tr!("书库", "Library"),
            Self::Sync => tr!("同步", "Sync"),
            Self::Network => tr!("网络", "Network"),
            Self::About => tr!("关于", "About"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Shortcuts => "command",
            Self::Appearance => "sun",
            Self::Library => "library",
            Self::Sync => "refresh",
            Self::Network => "globe",
            Self::About => "info",
        }
    }
}

/// Actions whose global key binding the user can change on the Shortcuts
/// settings page. The ids are persisted in the workspace config, so they must
/// stay stable even if labels or defaults change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutAction {
    FocusSearch,
    OpenQuickOpen,
    OpenCommandPalette,
    ToggleSidebar,
    ToggleDetails,
    CloseTab,
    OpenHome,
    CopyCitation,
    ToggleTheme,
    ToggleLanguage,
    OpenSettings,
}

impl ShortcutAction {
    const ALL: [Self; 11] = [
        Self::FocusSearch,
        Self::OpenQuickOpen,
        Self::OpenCommandPalette,
        Self::ToggleSidebar,
        Self::ToggleDetails,
        Self::CloseTab,
        Self::OpenHome,
        Self::CopyCitation,
        Self::ToggleTheme,
        Self::ToggleLanguage,
        Self::OpenSettings,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::FocusSearch => "focus_search",
            Self::OpenQuickOpen => "quick_open",
            Self::OpenCommandPalette => "command_palette",
            Self::ToggleSidebar => "toggle_sidebar",
            Self::ToggleDetails => "toggle_details",
            Self::CloseTab => "close_tab",
            Self::OpenHome => "open_home",
            Self::CopyCitation => "copy_citation",
            Self::ToggleTheme => "toggle_theme",
            Self::ToggleLanguage => "toggle_language",
            Self::OpenSettings => "open_settings",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::FocusSearch => tr!("聚焦搜索", "Focus search"),
            Self::OpenQuickOpen => tr!("快速打开文献", "Quick open"),
            Self::OpenCommandPalette => tr!("命令面板", "Command palette"),
            Self::ToggleSidebar => tr!("显示/隐藏侧边栏", "Toggle sidebar"),
            Self::ToggleDetails => tr!("显示/隐藏 Agent 侧栏", "Toggle agent sidebar"),
            Self::CloseTab => tr!("关闭当前标签", "Close current tab"),
            Self::OpenHome => tr!("新建标签页", "New tab"),
            Self::CopyCitation => tr!("复制引用", "Copy citation"),
            Self::ToggleTheme => tr!("切换主题", "Toggle theme"),
            Self::ToggleLanguage => tr!("切换语言", "Toggle language"),
            Self::OpenSettings => tr!("打开设置", "Open settings"),
        }
    }

    /// The bindings registered today. macOS keeps the Ctrl aliases that older
    /// builds exposed alongside the Command shortcuts.
    fn defaults(self) -> &'static [&'static str] {
        #[cfg(target_os = "macos")]
        {
            match self {
                Self::FocusSearch => &["cmd-f", "ctrl-f"],
                Self::OpenQuickOpen => &["cmd-p", "ctrl-p"],
                Self::OpenCommandPalette => &["cmd-shift-p", "ctrl-shift-p"],
                Self::ToggleSidebar => &["cmd-b", "ctrl-b"],
                Self::ToggleDetails => &["cmd-alt-b", "ctrl-alt-b"],
                Self::CloseTab => &["cmd-w", "ctrl-w"],
                Self::OpenHome => &["ctrl-t"],
                Self::CopyCitation => &["cmd-shift-c", "ctrl-shift-c"],
                Self::ToggleTheme => &["cmd-shift-t", "ctrl-shift-t"],
                Self::ToggleLanguage => &["cmd-shift-l", "ctrl-shift-l"],
                Self::OpenSettings => &["cmd-,", "ctrl-,"],
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            match self {
                Self::FocusSearch => &["ctrl-f"],
                Self::OpenQuickOpen => &["ctrl-p"],
                Self::OpenCommandPalette => &["ctrl-shift-p"],
                Self::ToggleSidebar => &["ctrl-b"],
                Self::ToggleDetails => &["ctrl-alt-b"],
                Self::CloseTab => &["ctrl-w"],
                Self::OpenHome => &["ctrl-t"],
                Self::CopyCitation => &["ctrl-shift-c"],
                Self::ToggleTheme => &["ctrl-shift-t"],
                Self::ToggleLanguage => &["ctrl-shift-l"],
                Self::OpenSettings => &["ctrl-,"],
            }
        }
    }

    fn primary_default(self) -> &'static str {
        self.defaults()[0]
    }

    fn action(self) -> Box<dyn Action> {
        match self {
            Self::FocusSearch => Box::new(FocusSearch),
            Self::OpenQuickOpen => Box::new(OpenQuickOpen),
            Self::OpenCommandPalette => Box::new(OpenCommandPalette),
            Self::ToggleSidebar => Box::new(ToggleSidebar),
            Self::ToggleDetails => Box::new(ToggleDetails),
            Self::CloseTab => Box::new(CloseTab),
            Self::OpenHome => Box::new(OpenHome),
            Self::CopyCitation => Box::new(CopyCitation),
            Self::ToggleTheme => Box::new(ToggleTheme),
            Self::ToggleLanguage => Box::new(ToggleLanguage),
            Self::OpenSettings => Box::new(OpenSettings),
        }
    }

    fn effective_keys(self, overrides: &BTreeMap<String, String>) -> Vec<String> {
        match overrides.get(self.id()) {
            Some(key) => vec![key.clone()],
            None => self.defaults().iter().map(|key| key.to_string()).collect(),
        }
    }
}

/// A platform-normalized key combination. Overrides are stored with
/// `secondary` instead of `cmd`/`ctrl` so a workspace synced between macOS and
/// Windows keeps the same intentional shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ShortcutCombo {
    control: bool,
    alt: bool,
    shift: bool,
    secondary: bool,
    function: bool,
    key: String,
}

impl ShortcutCombo {
    fn from_keystroke(keystroke: &Keystroke, os: OperatingSystem) -> Option<Self> {
        if keystroke.is_modifier_key() || keystroke.key.is_empty() {
            return None;
        }
        let (control, secondary) = if os == OperatingSystem::Mac {
            (keystroke.modifiers.control, keystroke.modifiers.platform)
        } else {
            // Win/Super is not portable across platforms; keep it out of the
            // synced config. Ctrl is the secondary modifier elsewhere.
            if keystroke.modifiers.platform {
                return None;
            }
            (false, keystroke.modifiers.control)
        };
        Some(Self {
            control,
            alt: keystroke.modifiers.alt,
            shift: keystroke.modifiers.shift,
            secondary,
            function: keystroke.modifiers.function,
            key: keystroke.key.to_ascii_lowercase(),
        })
    }

    fn from_config(config: &str, os: OperatingSystem) -> Option<Self> {
        let keystroke = Keystroke::parse_with_os(config, os).ok()?;
        Self::from_keystroke(&keystroke, os)
    }

    fn modified(&self) -> bool {
        self.control || self.alt || self.shift || self.secondary || self.function
    }

    fn has_command_modifier(&self) -> bool {
        self.control || self.alt || self.secondary || self.function
    }

    fn to_config(&self) -> String {
        let mut parts = Vec::new();
        if self.function {
            parts.push("fn");
        }
        if self.control {
            parts.push("ctrl");
        }
        if self.alt {
            parts.push("alt");
        }
        if self.secondary {
            parts.push("secondary");
        }
        if self.shift {
            parts.push("shift");
        }
        let mut text = parts.join("-");
        if !text.is_empty() {
            text.push('-');
        }
        text.push_str(&self.key);
        text
    }

    fn label(&self, os: OperatingSystem) -> String {
        let mac = os == OperatingSystem::Mac;
        let mut parts = Vec::new();
        if self.function {
            parts.push(if mac {
                "fn".to_string()
            } else {
                "Fn".to_string()
            });
        }
        if self.control {
            parts.push(if mac {
                "⌃".to_string()
            } else {
                "Ctrl".to_string()
            });
        }
        if self.alt {
            parts.push(if mac {
                "⌥".to_string()
            } else {
                "Alt".to_string()
            });
        }
        // Apple's convention puts Command last (⌃⌥⇧⌘), while Windows
        // convention puts the primary modifier first (Ctrl+Alt+Shift).
        if mac && self.shift {
            parts.push("⇧".to_string());
        }
        if self.secondary {
            parts.push(if mac {
                "⌘".to_string()
            } else {
                "Ctrl".to_string()
            });
        }
        if !mac && self.shift {
            parts.push("Shift".to_string());
        }
        parts.push(self.key_label());
        if mac { parts.concat() } else { parts.join("+") }
    }

    fn key_label(&self) -> String {
        match self.key.as_str() {
            "escape" => "Esc".to_string(),
            "enter" => "Enter".to_string(),
            "tab" => "Tab".to_string(),
            "backspace" => "Backspace".to_string(),
            "delete" => "Delete".to_string(),
            "space" => "Space".to_string(),
            "up" => "↑".to_string(),
            "down" => "↓".to_string(),
            "left" => "←".to_string(),
            "right" => "→".to_string(),
            "pageup" => "PageUp".to_string(),
            "pagedown" => "PageDown".to_string(),
            "home" => "Home".to_string(),
            "end" => "End".to_string(),
            "insert" => "Insert".to_string(),
            key if key.len() == 1 => key.to_ascii_uppercase(),
            key if key.starts_with('f') && key[1..].chars().all(|ch| ch.is_ascii_digit()) => {
                key.to_ascii_uppercase()
            }
            key => {
                let mut chars = key.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        }
    }
}

fn reserved_shortcuts() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &[
            "cmd-q",
            "cmd-h",
            "cmd-alt-h",
            "cmd-c",
            "cmd-v",
            "cmd-x",
            "cmd-a",
            "cmd-z",
            "cmd-shift-z",
            "cmd-y",
            "cmd-r",
            "cmd-shift-w",
            "cmd-m",
            "cmd-n",
            "cmd-e",
            "cmd-s",
            "ctrl-r",
            "ctrl-n",
            "ctrl-e",
            "ctrl-s",
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        &[
            "ctrl-r",
            "ctrl-n",
            "ctrl-e",
            "ctrl-s",
            "ctrl-c",
            "ctrl-v",
            "ctrl-x",
            "ctrl-a",
            "ctrl-z",
            "ctrl-shift-z",
            "ctrl-y",
        ]
    }
}

fn shortcut_conflict(
    action: ShortcutAction,
    combo: &ShortcutCombo,
    overrides: &BTreeMap<String, String>,
    os: OperatingSystem,
) -> Option<String> {
    if reserved_shortcuts()
        .iter()
        .filter_map(|key| ShortcutCombo::from_config(key, os))
        .any(|reserved| &reserved == combo)
    {
        return Some(
            tr!(
                "该组合键保留给系统或固定功能。",
                "That shortcut is reserved for the system or a fixed action."
            )
            .to_string(),
        );
    }
    for other in ShortcutAction::ALL {
        if other == action {
            continue;
        }
        if other
            .effective_keys(overrides)
            .iter()
            .filter_map(|key| ShortcutCombo::from_config(key, os))
            .any(|candidate| &candidate == combo)
        {
            return Some(tr!(
                format!("该组合键已用于「{}」。", other.label()),
                format!("That shortcut is already used by “{}”.", other.label())
            ));
        }
    }
    None
}

/// Rebuild the keymap from the bindings registered at startup, then layer the
/// user's overrides on top. Rebuilding instead of only appending lets a reset
/// remove old NoAction entries and keeps TextInput/editor bindings intact.
fn apply_shortcut_bindings(
    cx: &mut App,
    base: &[KeyBinding],
    overrides: &BTreeMap<String, String>,
) {
    cx.clear_key_bindings();
    cx.bind_keys(base.iter().cloned());
    let Ok(context) = KeyBindingContextPredicate::parse("OpenLiterature") else {
        return;
    };
    let context = Rc::new(context);
    let mut bindings = Vec::new();
    for action in ShortcutAction::ALL {
        let Some(custom) = overrides.get(action.id()) else {
            continue;
        };
        let Ok(custom_binding) = KeyBinding::load(
            custom,
            action.action(),
            Some(context.clone()),
            false,
            None,
            cx,
        ) else {
            // A hand-edited invalid value should not disable the action.
            continue;
        };
        for default in action.defaults() {
            if *default == custom.as_str() {
                continue;
            }
            if let Ok(disabled) = KeyBinding::load(
                default,
                Box::new(NoAction {}),
                Some(context.clone()),
                false,
                None,
                cx,
            ) {
                bindings.push(disabled);
            }
        }
        bindings.push(custom_binding);
    }
    cx.bind_keys(bindings);
    #[cfg(target_os = "macos")]
    install_macos_menu(cx);
}

enum TabContent {
    Note {
        entity: Entity<NoteWorkspace>,
        _subscription: gpui::Subscription,
    },
    Pdf {
        entity: Entity<PdfWorkspace>,
        _subscription: gpui::Subscription,
    },
    Reading {
        entity: Entity<ReadingWorkspace>,
        _subscription: gpui::Subscription,
    },
    Graph {
        entity: Entity<GraphView>,
        _subscription: gpui::Subscription,
    },
    Stats {
        entity: Entity<LibraryStatsPage>,
        _subscription: gpui::Subscription,
    },
    CitationGraph {
        entity: Entity<CitationGraphPage>,
        _subscription: gpui::Subscription,
    },
    BibExport {
        entity: Entity<BibExportPage>,
        _subscription: gpui::Subscription,
    },
    Translate {
        entity: Entity<TranslatePage>,
        _subscription: gpui::Subscription,
    },
    FullTranslate {
        entity: Entity<FullTranslatePage>,
        _subscription: gpui::Subscription,
    },
    Automations {
        entity: Entity<AutomationPage>,
    },
    AgentConfig {
        entity: Entity<AgentConfigPage>,
    },
    Browser {
        entity: Entity<BrowserPage>,
        _subscription: gpui::Subscription,
    },
    BookmarkManager {
        entity: Entity<BookmarkManagerPage>,
        _subscription: gpui::Subscription,
    },
    Office {
        entity: Entity<OfficePage>,
    },
}

struct Tab {
    id: u64,
    kind: PageKind,
    content: Option<TabContent>,
}

/// One tab group inside the work area. Every pane owns its own tab strip and
/// its own active tab, like an Obsidian leaf or a Chrome window.
struct PaneState {
    id: u64,
    tabs: Vec<u64>,
    active: Option<u64>,
}

/// Split orientation of a work-area split node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitAxis {
    /// Panes side by side (左右分屏).
    Horizontal,
    /// Panes stacked (上下分屏).
    Vertical,
}

/// Binary split tree of work-area panes.
#[derive(Clone)]
enum PaneNode {
    Leaf(u64),
    Split {
        id: u64,
        axis: SplitAxis,
        /// Share of the leading pane along the split axis (0..1).
        fraction: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

/// Where a dragged tab would land when released.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TabDrop {
    /// Append to an existing pane.
    Pane(u64),
    /// Create a new pane on one side of the target pane.
    Split {
        pane: u64,
        axis: SplitAxis,
        before: bool,
    },
}

struct TabDrag {
    tab_id: u64,
    from_pane: u64,
    start: gpui::Point<gpui::Pixels>,
    current: gpui::Point<gpui::Pixels>,
    started: bool,
    drop: Option<TabDrop>,
}

struct SplitDrag {
    id: u64,
    axis: SplitAxis,
    start: f32,
    fraction: f32,
    total: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditField {
    Title,
    Authors,
    ItemType,
    Date,
    Publication,
    Volume,
    Issue,
    Pages,
    Doi,
    PaperUrl,
    CodeUrl,
    ProjectUrl,
    Publisher,
    Language,
    Tags,
    Issn,
    Isbn,
    Metadata(&'static str),
    Abstract,
}

const PAPER_URL_FIELD: &str = "paperUrl";
const CODE_URL_FIELD: &str = "codeUrl";
const PROJECT_URL_FIELD: &str = "projectUrl";

const ITEM_TYPE_CHOICES: &[&str] = crate::data::meta::ITEM_TYPES;

fn item_paper_url(item: &Item) -> String {
    if let Some(stored) = item.metadata.get(PAPER_URL_FIELD) {
        let stored = stored.trim();
        if !stored.is_empty() {
            return stored.to_string();
        }
    }
    let url = item.url.trim();
    if url.is_empty() {
        return String::new();
    }
    if url.contains("arxiv.org/abs/") {
        return url.replacen("/abs/", "/pdf/", 1);
    }
    url.to_string()
}

fn item_code_url(item: &Item) -> String {
    item.metadata
        .get(CODE_URL_FIELD)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn item_project_url(item: &Item) -> String {
    item.metadata
        .get(PROJECT_URL_FIELD)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

enum FieldInput {
    Single(Entity<TextInput>),
    Multi(Entity<TextareaState>),
    Tags {
        input: Entity<TextInput>,
        tags: Vec<String>,
    },
}

struct FieldEditor {
    item_id: i64,
    field: EditField,
    input: FieldInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InlineKind {
    NewItem,
    NewFolder,
    Rename,
}

struct InlineEdit {
    parent: PathBuf,
    path: Option<PathBuf>,
    kind: InlineKind,
    input: Entity<TextInput>,
}

struct TemplateRename {
    path: PathBuf,
    input: Entity<TextInput>,
}

struct PromptEdit {
    path: PathBuf,
    input: Entity<TextareaState>,
    new_file: bool,
}

struct TreeMenu {
    position: gpui::Point<gpui::Pixels>,
    path: PathBuf,
    is_dir: bool,
    item_id: Option<i64>,
    item_key: Option<String>,
}

struct TabMenu {
    position: gpui::Point<gpui::Pixels>,
    tab_id: u64,
}

struct GetTranslationMenu {
    position: gpui::Point<gpui::Pixels>,
    item_id: i64,
}

#[derive(Clone, Copy)]
enum GetTranslationAction {
    Full,
    PdfTranslator,
    Coco,
}

struct MetadataFetch {
    item_id: i64,
    input: Entity<TextInput>,
    busy: bool,
    error: Option<String>,
}

#[derive(Clone)]
struct PendingDelete {
    path: PathBuf,
    is_dir: bool,
    item_id: Option<i64>,
    item_key: Option<String>,
    item_folder: Option<PathBuf>,
}

#[derive(Clone)]
struct ColumnState {
    key: String,
    visible: bool,
    width: f32,
}

struct ColumnResize {
    index: usize,
    start_x: f32,
    start_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizePanel {
    Sidebar,
}

struct PanelResize {
    panel: ResizePanel,
    start_x: f32,
    start_width: f32,
}

struct ColumnDef {
    key: &'static str,
    zh: &'static str,
    en: &'static str,
    width: f32,
    visible: bool,
}

const CORE_COLUMNS: &[ColumnDef] = &[
    ColumnDef {
        key: "title",
        zh: "标题",
        en: "Title",
        width: 260.0,
        visible: true,
    },
    ColumnDef {
        key: "creators",
        zh: "作者",
        en: "Creators",
        width: 150.0,
        visible: true,
    },
    ColumnDef {
        key: "itemType",
        zh: "类型",
        en: "Type",
        width: 80.0,
        visible: true,
    },
    ColumnDef {
        key: "year",
        zh: "年份",
        en: "Year",
        width: 50.0,
        visible: true,
    },
    ColumnDef {
        key: "date",
        zh: "日期",
        en: "Date",
        width: 92.0,
        visible: false,
    },
    ColumnDef {
        key: "publication",
        zh: "来源",
        en: "Publication",
        width: 140.0,
        visible: false,
    },
    ColumnDef {
        key: "volume",
        zh: "卷",
        en: "Volume",
        width: 50.0,
        visible: false,
    },
    ColumnDef {
        key: "issue",
        zh: "期",
        en: "Issue",
        width: 50.0,
        visible: false,
    },
    ColumnDef {
        key: "pages",
        zh: "页码",
        en: "Pages",
        width: 70.0,
        visible: false,
    },
    ColumnDef {
        key: "publisher",
        zh: "出版社",
        en: "Publisher",
        width: 110.0,
        visible: false,
    },
    ColumnDef {
        key: "doi",
        zh: "DOI",
        en: "DOI",
        width: 130.0,
        visible: false,
    },
    ColumnDef {
        key: "url",
        zh: "URL",
        en: "URL",
        width: 150.0,
        visible: false,
    },
    ColumnDef {
        key: "isbn",
        zh: "ISBN",
        en: "ISBN",
        width: 110.0,
        visible: false,
    },
    ColumnDef {
        key: "issn",
        zh: "ISSN",
        en: "ISSN",
        width: 96.0,
        visible: false,
    },
    ColumnDef {
        key: "language",
        zh: "语言",
        en: "Language",
        width: 70.0,
        visible: false,
    },
    ColumnDef {
        key: "tags",
        zh: "标签",
        en: "Tags",
        width: 170.0,
        visible: true,
    },
    ColumnDef {
        key: "abstractNote",
        zh: "摘要",
        en: "Abstract",
        width: 220.0,
        visible: false,
    },
    ColumnDef {
        key: "key",
        zh: "文献标识",
        en: "Item Key",
        width: 150.0,
        visible: false,
    },
];

struct FsDialog {
    parent: PathBuf,
    input: Entity<TextInput>,
    error: Option<String>,
}

struct BookmarkPopup {
    url: String,
    title_input: Entity<TextInput>,
    folder: Option<String>,
    existing_id: Option<String>,
    anchor: gpui::Point<Pixels>,
}

fn bookmark_import_message(report: &bookmarks::ImportReport, action: &str) -> String {
    if report.sources.is_empty() {
        return tr!(
            "未检测到 Chrome、Edge 或 Safari 的书签",
            "No bookmarks were found in installed browsers"
        )
        .to_string();
    }
    let sources = report.sources.join("、");
    if report.total() == 0 {
        return tr!(
            format!("已检查 {sources}，没有新的书签"),
            format!("Checked {sources}; no new bookmarks")
        );
    }
    tr!(
        format!("{action}了 {} 条书签（{sources}）", report.total()),
        format!("{action} {} bookmarks from {sources}", report.total())
    )
}

#[derive(Clone, Debug)]
struct TreeEntry {
    path: PathBuf,
    depth: usize,
    name: String,
    display_name: String,
    is_dir: bool,
    is_item: bool,
    item_id: Option<i64>,
    item_key: Option<String>,
}

#[derive(Clone, Debug)]
enum TreeRow {
    Entry(TreeEntry),
    InlineCreate { depth: usize },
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
    /// The left sidebar was auto-hidden because the reading page needs the
    /// width. The pre-reading state is restored as soon as the focused pane is
    /// not showing a reading page; manual toggles while reading stay untouched.
    sidebars_hidden_for_reading: bool,
    reading_sidebar_restore: Option<bool>,
    sidebar_width: f32,
    panel_resize: Option<PanelResize>,
    /// Work-area tab groups and the split tree that arranges them.
    panes: Vec<PaneState>,
    pane_root: PaneNode,
    active_pane: u64,
    next_pane_id: u64,
    next_split_id: u64,
    tab_drag: Option<TabDrag>,
    split_drag: Option<SplitDrag>,
    /// Pane rectangles captured during prepaint; used to resolve drop targets.
    pane_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    /// Split spans captured during prepaint; used to drag the divider.
    split_bounds: Rc<RefCell<HashMap<u64, f32>>>,
    /// Measured spans of the top-bar menu buttons, keyed by menu index.
    menu_spans: Rc<RefCell<HashMap<usize, (f32, f32)>>>,
    /// Total width of the menu button group, so the bar can center it.
    menu_width: Rc<Cell<f32>>,
    /// Top-bar menu hover pill: hovered menu index and its measured span.
    menu_hover: Rc<Cell<Option<(usize, f32, f32)>>>,
    /// Previous pill span, so the indicator animates from where it was.
    menu_pill: Rc<Cell<(f32, f32)>>,
    /// Ambient backdrop raster, cached per theme id.
    backdrop_cache: Option<(String, std::sync::Arc<gpui::RenderImage>)>,
    search_input: Entity<TextInput>,
    palette_input: Entity<TextInput>,
    palette: Option<Palette>,
    scroll_handle: UniformListScrollHandle,
    detail_scroll: ScrollHandle,
    focus_handle: gpui::FocusHandle,
    startup: StartupOptions,
    status_message: Option<String>,
    status_generation: u64,
    reload_generation: u64,
    onboarding: bool,
    library_root: PathBuf,
    onboarding_input: Entity<TextInput>,
    onboarding_error: Option<String>,
    tabs: Vec<Tab>,
    active_tab: Option<u64>,
    /// Last external page the user opened or viewed. Tool calls fall back to
    /// it when the active tab is not a web page.
    last_web_page: Option<WebPageKind>,
    next_tab_id: u64,
    ccfddl_page: Option<WebPage>,
    ccfddl_error: Option<String>,
    coolpaper_page: Option<WebPage>,
    coolpaper_error: Option<String>,
    huggingface_page: Option<WebPage>,
    huggingface_error: Option<String>,
    papers_with_code_page: Option<WebPage>,
    papers_with_code_error: Option<String>,
    scholar_page: Option<WebPage>,
    scholar_error: Option<String>,
    scopus_page: Option<WebPage>,
    scopus_error: Option<String>,
    cvf_page: Option<WebPage>,
    cvf_error: Option<String>,
    arxiv_page: Option<WebPage>,
    arxiv_error: Option<String>,
    /// Catalog of online literature libraries the user can show in the menu.
    online_sources: Rc<RefCell<online_sources::OnlineSourceStore>>,
    /// Embedded pages for catalog sources without a dedicated module, keyed by
    /// catalog id so enabling/disabling does not invalidate the page.
    online_pages: HashMap<&'static str, WebPage>,
    online_errors: HashMap<&'static str, String>,
    /// Editable address-bar values, one per embedded site.
    web_url_inputs: HashMap<WebPageKind, Entity<TextInput>>,
    /// Page titles reported by the navigation bridge, used for the bookmark
    /// name and the tab label of browser pages.
    web_page_titles: HashMap<WebPageKind, String>,
    bookmarks: Rc<RefCell<BookmarkStore>>,
    browser_titles: HashMap<u64, String>,
    bookmark_menu_expanded: HashSet<String>,
    bookmark_popup: Option<BookmarkPopup>,
    bookmark_popup_focus: bool,
    bookmark_busy: bool,
    /// URL a bookmark page asked to open; the render pass owns the window.
    pending_browser_url: Option<String>,
    /// File chosen in the native dialog; the render pass owns the window and
    /// opens it in a tab.
    pending_file_open: Option<PathBuf>,
    search_menu_open: bool,
    search_docs: Vec<SearchDoc>,
    search_result_index: usize,
    /// Left edge of the search field, measured during prepaint so the result
    /// dropdown aligns under it instead of the window centre.
    search_anchor: Rc<Cell<Option<Pixels>>>,
    expanded_dirs: HashSet<PathBuf>,
    /// Entry whose folder contents are expanded in the sidebar. Selecting
    /// another entry replaces this, which collapses the previous entry.
    expanded_item: Option<PathBuf>,
    selected_dir: PathBuf,
    tree_selection: HashSet<PathBuf>,
    tree_anchor: Option<PathBuf>,
    /// Sentence selected in the active PDF reader, offered to the agent
    /// composer alongside the library-tree references.
    pdf_selection_reference: Option<ReferenceTarget>,
    tree_rows: Vec<TreeRow>,
    tree_dirty: bool,
    tree_scroll: UniformListScrollHandle,
    new_item_open: bool,
    new_item_input: Entity<TextInput>,
    new_item_error: Option<String>,
    fs_dialog: Option<FsDialog>,
    import_open: bool,
    import_input: Entity<TextInput>,
    import_busy: bool,
    import_error: Option<String>,
    settings_open: bool,
    field_editor: Option<FieldEditor>,
    metadata_fetch: Option<MetadataFetch>,
    pending_delete: Option<PendingDelete>,
    inline_edit: Option<InlineEdit>,
    template_rename: Option<TemplateRename>,
    prompt_edit: Option<PromptEdit>,
    tree_menu: Option<TreeMenu>,
    get_translation_menu: Option<GetTranslationMenu>,
    settings_path_input: Entity<TextInput>,
    settings_path_error: Option<String>,
    settings_section: SettingsSection,
    shortcuts: config::ShortcutConfig,
    shortcut_recording: Option<ShortcutAction>,
    shortcut_error: Option<String>,
    shortcut_capture: Option<Subscription>,
    base_key_bindings: Vec<KeyBinding>,
    sync_config: config::SyncConfig,
    sync_backend: crate::sync::SyncBackend,
    sync_repo_input: Entity<TextInput>,
    sync_token_input: Entity<TextInput>,
    sync_webdav_url_input: Entity<TextInput>,
    sync_webdav_username_input: Entity<TextInput>,
    sync_webdav_password_input: Entity<TextInput>,
    sync_s3_endpoint_input: Entity<TextInput>,
    sync_s3_region_input: Entity<TextInput>,
    sync_s3_bucket_input: Entity<TextInput>,
    sync_s3_prefix_input: Entity<TextInput>,
    sync_s3_access_key_input: Entity<TextInput>,
    sync_s3_secret_input: Entity<TextInput>,
    sync_s3_path_style: bool,
    /// Identity whose secret is known to be stored locally. Rendering compares
    /// it with the draft identity so editing an endpoint hides a stale "saved".
    sync_secret_saved_identity: Option<String>,
    sync_busy: bool,
    sync_status: Option<String>,
    sync_error: Option<String>,
    sync_last_success: Option<u64>,
    sync_last_attempt: u64,
    sync_generation: u64,
    network: net::NetworkConfig,
    network_proxy_input: Entity<TextInput>,
    /// Success or error text shown under the proxy form.
    network_message: Option<(bool, String)>,
    ui: config::UiConfig,
    /// Template copied into the note of every item created from now on.
    default_template: Option<PathBuf>,
    pending_graph_note: Option<PathBuf>,
    /// Item whose split reading page a PDF or note toolbar asked to open. The
    /// event handler has no window, so the render pass opens the page.
    pending_reading_mode: Option<i64>,
    /// Last tab drawn by the render pass. Re-entering a reading tab refreshes
    /// its Markdown pane from disk.
    rendered_active_tab: Option<u64>,
    columns: Vec<ColumnState>,
    table_scroll: ScrollHandle,
    column_resize: Option<ColumnResize>,
    columns_menu: Option<gpui::Point<Pixels>>,
    tag_menu: Option<gpui::Point<Pixels>>,
    tab_menu: Option<TabMenu>,
    /// Horizontal anchor of the open titlebar menu.
    open_top_menu: Option<TopMenu>,
    /// Left edge of each titlebar menu label, measured during prepaint so the
    /// popover aligns to the trigger instead of the pointer.
    top_menu_anchors: Rc<RefCell<HashMap<TopMenu, Pixels>>>,
    /// Cancels a pending hover-to-open timer when the pointer leaves.
    top_menu_hover_generation: u64,
    tag_filter: HashSet<String>,
    agent: Entity<AgentPanel>,
    pending_open_settings: bool,
    expanded_authors: HashSet<i64>,
    update: update::UpdateState,
    update_generation: u64,
    update_auto_checked: bool,
    /// PDF translations started from the item page, keyed by item id.
    pdf_translation: HashMap<i64, PdfTranslationJob>,
    /// A generated translation PDF to open once the workspace can access a window.
    pending_pdf_open: Option<(i64, PathBuf)>,
    trash_entries: Vec<trash::TrashEntry>,
    trash_error: Option<String>,
    trash_pending_delete: Option<String>,
    trash_confirm_empty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfTranslationEngine {
    PdfTranslator,
    YouyaYi,
    Coco,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfTranslationPhase {
    Preparing,
    Uploading,
    Inspecting,
    Queued { position: u64, total: u64 },
    Translating { percent: u8 },
    TranslatingPage { page: usize, total: usize },
    Rendering,
    Downloading,
    Done,
    Failed,
    QuotaExhausted,
}

#[derive(Clone, Debug)]
struct PdfTranslationJob {
    engine: PdfTranslationEngine,
    generation: u64,
    file_index: usize,
    file_count: usize,
    phase: PdfTranslationPhase,
    error: Option<String>,
}

impl PdfTranslationJob {
    fn active(&self) -> bool {
        !matches!(
            self.phase,
            PdfTranslationPhase::Done
                | PdfTranslationPhase::Failed
                | PdfTranslationPhase::QuotaExhausted
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteMode {
    Commands,
    QuickOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeAction {
    Open,
    NewItem,
    NewFolder,
    NewMarkdown,
    Rename,
    Delete,
    Reveal,
}

#[derive(Clone)]
struct TreeDrag {
    path: PathBuf,
}

struct TreeDragChip {
    label: String,
}

impl Render for TreeDragChip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(9.))
            .py(px(4.))
            .rounded(px(5.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().accent))
            .shadow_sm()
            .text_size(theme::ui_text(10.5))
            .text_color(rgb(theme::colors().text))
            .child(self.label.clone())
    }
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
        name_zh: "显示或隐藏 Agent 侧边栏",
        name_en: "Toggle Agent Sidebar",
        detail_zh: "显示或隐藏右侧文献整理 agent",
        detail_en: "Show or hide the literature agent sidebar",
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
        name_zh: "新建条目",
        name_en: "New Entry",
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

/// Visibility change required when the active page enters or leaves the split
/// reading page. Manual toggles while a reading page is already active are not
/// overridden (`None`), so expanding a sidebar by hand stays expanded until the
/// user navigates away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadingSidebarSync {
    None,
    Hide,
    Restore,
}

fn reading_sidebar_sync(reading: bool, hidden_for_reading: bool) -> ReadingSidebarSync {
    match (reading, hidden_for_reading) {
        (true, false) => ReadingSidebarSync::Hide,
        (false, true) => ReadingSidebarSync::Restore,
        _ => ReadingSidebarSync::None,
    }
}

impl OpenLiterature {
    fn new(
        loaded: Option<data::LoadedLibrary>,
        startup: StartupOptions,
        default_root: PathBuf,
        base_key_bindings: Vec<KeyBinding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let onboarding = loaded.is_none();
        let loaded = loaded.unwrap_or_else(|| data::LoadedLibrary {
            library: data::empty_library(&default_root),
            notice: None,
        });
        let LibrarySource::Local { data_dir, .. } = &loaded.library.source;
        let library_root = if onboarding {
            // The suggested folder may already contain a real library. Do not
            // expose or write it until the user confirms the path.
            config::app_config_dir().join("start")
        } else {
            data_dir.clone()
        };
        let initial_config = config::load();
        let ui = initial_config.ui.clone();
        let shortcuts = initial_config.shortcuts.clone();
        let sync_config = initial_config.sync.clone();
        let network = net::load();
        update::remove_legacy_installed_notice();
        theme::apply_ui_config(&ui);
        gpui_component::Theme::change(
            if theme::is_light_mode() {
                gpui_component::ThemeMode::Light
            } else {
                gpui_component::ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        let component_font_size = px(ui.ui_font_size);
        gpui_component::Theme::update(cx, |theme| {
            theme.font_size = component_font_size;
        });
        if !onboarding {
            ensure_default_templates(&library_root);
        }
        let default_template =
            resolve_default_template(&library_root, &initial_config.default_note_template);
        let query = String::new();
        let filter = ViewFilter::All;
        let sort = SortMode::Added;
        let filtered = loaded.library.filtered_indices(&filter, &query, sort);
        let selected = filtered
            .first()
            .map(|index| loaded.library.items[*index].id);
        // The titlebar search field stays unlabeled; the icon and shortcut
        // keycap already identify it.
        let search_input = cx.new(|cx| TextInput::new("", cx));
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
        let new_item_input = cx.new(|cx| TextInput::new(tr!("条目标题", "Entry title"), cx));
        let settings_path_input = cx.new(|cx| {
            TextInput::with_content(
                tr!("书库文件夹路径", "Library folder path"),
                library_root.display().to_string(),
                cx,
            )
        });
        let sync_backend = crate::sync::SyncBackend::from_config(&sync_config);
        let sync_secret_saved_identity =
            if config::has_sync_secret(&crate::sync::secret_identity(&sync_config)) {
                Some(crate::sync::secret_identity(&sync_config))
            } else {
                None
            };
        let sync_repo_input = cx.new(|cx| {
            TextInput::with_content(
                "https://github.com/user/repo.git",
                sync_config.repository.clone(),
                cx,
            )
        });
        let sync_token_input = cx.new(|cx| {
            let saved =
                config::has_sync_secret(&crate::sync::secret_identity(&config::SyncConfig {
                    backend: "git".into(),
                    ..sync_config.clone()
                }));
            let mut input = TextInput::new(
                sync_secret_placeholder(crate::sync::SyncBackend::Git, saved),
                cx,
            );
            input.set_masked(true, cx);
            input
        });
        let webdav_saved =
            config::has_sync_secret(&crate::sync::secret_identity(&config::SyncConfig {
                backend: "webdav".into(),
                ..sync_config.clone()
            }));
        let sync_webdav_url_input = cx.new(|cx| {
            TextInput::with_content(
                "https://dav.example.com/library/",
                sync_config.webdav_url.clone(),
                cx,
            )
        });
        let sync_webdav_username_input = cx.new(|cx| {
            TextInput::with_content(
                tr!("WebDAV 用户名", "WebDAV username"),
                sync_config.webdav_username.clone(),
                cx,
            )
        });
        let sync_webdav_password_input = cx.new(|cx| {
            let mut input = TextInput::new(
                sync_secret_placeholder(crate::sync::SyncBackend::WebDav, webdav_saved),
                cx,
            );
            input.set_masked(true, cx);
            input
        });
        let s3_saved =
            config::has_sync_secret(&crate::sync::secret_identity(&config::SyncConfig {
                backend: "s3".into(),
                ..sync_config.clone()
            }));
        let sync_s3_endpoint_input = cx.new(|cx| {
            TextInput::with_content(
                "https://s3.us-east-1.amazonaws.com",
                sync_config.s3_endpoint.clone(),
                cx,
            )
        });
        let sync_s3_region_input =
            cx.new(|cx| TextInput::with_content("us-east-1", sync_config.s3_region.clone(), cx));
        let sync_s3_bucket_input = cx.new(|cx| {
            TextInput::with_content(
                tr!("Bucket 名称", "Bucket name"),
                sync_config.s3_bucket.clone(),
                cx,
            )
        });
        let sync_s3_prefix_input = cx.new(|cx| {
            TextInput::with_content(
                tr!(
                    "例如 library/ 或 team/papers（可留空）",
                    "e.g. library/ or team/papers (optional)"
                ),
                sync_config.s3_prefix.clone(),
                cx,
            )
        });
        let sync_s3_access_key_input = cx.new(|cx| {
            TextInput::with_content("Access Key ID", sync_config.s3_access_key.clone(), cx)
        });
        let sync_s3_secret_input = cx.new(|cx| {
            let mut input = TextInput::new(
                sync_secret_placeholder(crate::sync::SyncBackend::S3, s3_saved),
                cx,
            );
            input.set_masked(true, cx);
            input
        });
        let sync_s3_path_style = sync_config.s3_path_style;
        let network_proxy_input = cx
            .new(|cx| TextInput::with_content("http://127.0.0.1:7897", network.proxy.clone(), cx));
        let web_url_inputs = {
            let view = cx.weak_entity();
            let mut inputs = HashMap::new();
            for kind in [
                WebPageKind::Ccfddl,
                WebPageKind::Coolpaper,
                WebPageKind::HuggingFace,
                WebPageKind::PapersWithCode,
                WebPageKind::Scholar,
                WebPageKind::Scopus,
                WebPageKind::CvfOpenAccess,
                WebPageKind::Arxiv,
            ] {
                let view = view.clone();
                let url = kind.url().to_string();
                let input = cx.new(|cx| {
                    TextInput::with_content(tr!("输入网址", "Enter a URL"), url, cx).on_submit(
                        move |_, app| {
                            let _ = view.update(app, |this, cx| {
                                this.navigate_web_page_url(kind, cx);
                            });
                        },
                    )
                });
                inputs.insert(kind, input);
            }
            // Catalog entries without a dedicated module share the generic
            // online-import adapter and still need an address bar.
            for source in online_sources::SOURCES.iter() {
                let kind = WebPageKind::from_source(source);
                if inputs.contains_key(&kind) {
                    continue;
                }
                let view = view.clone();
                let url = kind.url().to_string();
                let input = cx.new(|cx| {
                    TextInput::with_content(tr!("输入网址", "Enter a URL"), url, cx).on_submit(
                        move |_, app| {
                            let _ = view.update(app, |this, cx| {
                                this.navigate_web_page_url(kind, cx);
                            });
                        },
                    )
                });
                inputs.insert(kind, input);
            }
            inputs
        };
        let selected_meta = selected.and_then(|id| {
            loaded
                .library
                .items
                .iter()
                .find(|item| item.id == id)
                .map(|item| (item.id, item.title.clone()))
        });
        let agent = cx.new(|cx| {
            AgentPanel::new(
                library_root.clone(),
                selected_meta,
                loaded.library.items.len(),
                loaded
                    .library
                    .tags
                    .iter()
                    .map(|tag| tag.name.clone())
                    .collect(),
                window,
                cx,
            )
        });
        cx.subscribe(&agent, |this, _, event: &AgentEvent, cx| match event {
            AgentEvent::LibraryChanged => this.schedule_reload(cx),
            AgentEvent::OpenSettings => {
                this.pending_open_settings = true;
                cx.notify();
            }
            AgentEvent::OpenModels => {
                this.open_agent_tool_page(AgentToolPage::Models, cx);
            }
            AgentEvent::OpenSkills => {
                this.open_agent_tool_page(AgentToolPage::Skills, cx);
            }
            AgentEvent::OpenMcp => {
                this.open_agent_tool_page(AgentToolPage::Mcp, cx);
            }
            AgentEvent::OpenAgentConfig => {
                this.open_agent_config_tab(cx);
            }
            AgentEvent::CloseSidebar => {
                this.close_agent_tab(cx);
                cx.notify();
            }
            AgentEvent::AutomationFinished {
                run_id,
                outcome,
                error,
                ..
            } => {
                let _ = crate::agent::automation::mark_run_outcome(
                    &this.library_root,
                    run_id,
                    *outcome,
                    error.as_deref(),
                );
                cx.notify();
            }
        })
        .detach();
        let tabs = vec![Tab {
            id: 1,
            kind: if onboarding {
                PageKind::Start
            } else {
                PageKind::Library
            },
            content: None,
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
                this.query = query;
                this.search_result_index = 0;
                if !this.query.trim().is_empty() {
                    if this.search_docs.is_empty() {
                        this.rebuild_search_index();
                    }
                    this.search_menu_open = true;
                }
                cx.notify();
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

        // On macOS the native close path (red traffic light, ⌘W, ⌘Q) doesn't go
        // through `close_window`, so flush drafts here.
        #[cfg(target_os = "macos")]
        {
            let entity = cx.entity();
            window.on_window_should_close(cx, move |_window, cx| {
                let _ = entity.update(cx, |this, cx| this.persist_open_notes(cx));
                true
            });
        }

        // Scheduled automations run while the window is open. The scheduler
        // claims a due plan in the workspace store, then hands it to the single
        // Agent transcript; the panel reports the turn outcome through
        // AgentEvent::AutomationFinished.
        {
            let agent = agent.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let _ = this.update(cx, |app, cx| {
                        app.tick_automation_scheduler(&agent, cx);
                    });
                }
            })
            .detach();
        }

        // Page tools enqueue requests from the background executor; this UI
        // task evaluates them in the embedded page and reports back through
        // the page's AgentResult IPC message.
        {
            let requests = crate::agent::page_bridge::init();
            cx.spawn(async move |this, cx| {
                while let Ok(request) = requests.recv().await {
                    let _ = this.update(cx, |this, cx| this.dispatch_page_request(request, cx));
                }
            })
            .detach();
        }

        let mut app = Self {
            library: loaded.library,
            notice: loaded.notice,
            query,
            filter,
            sort,
            filtered,
            selected,
            show_sidebar: true,
            sidebars_hidden_for_reading: false,
            reading_sidebar_restore: None,
            sidebar_width: f32::from(theme::SIDEBAR_W),
            panel_resize: None,
            panes: vec![PaneState {
                id: 1,
                tabs: vec![1],
                active: Some(1),
            }],
            pane_root: PaneNode::Leaf(1),
            active_pane: 1,
            next_pane_id: 2,
            next_split_id: 1,
            tab_drag: None,
            split_drag: None,
            pane_bounds: Rc::new(RefCell::new(HashMap::new())),
            split_bounds: Rc::new(RefCell::new(HashMap::new())),
            menu_spans: Rc::new(RefCell::new(HashMap::new())),
            menu_width: Rc::new(Cell::new(0.0)),
            menu_hover: Rc::new(Cell::new(None)),
            menu_pill: Rc::new(Cell::new((0.0, 0.0))),
            backdrop_cache: None,
            search_input,
            palette_input,
            palette: None,
            scroll_handle: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            startup,
            status_message: None,
            status_generation: 0,
            reload_generation: 0,
            onboarding,
            library_root,
            onboarding_input,
            onboarding_error: None,
            tabs,
            active_tab: Some(1),
            last_web_page: None,
            next_tab_id: 2,
            ccfddl_page: None,
            ccfddl_error: None,
            coolpaper_page: None,
            coolpaper_error: None,
            huggingface_page: None,
            huggingface_error: None,
            papers_with_code_page: None,
            papers_with_code_error: None,
            scholar_page: None,
            scholar_error: None,
            scopus_page: None,
            scopus_error: None,
            cvf_page: None,
            cvf_error: None,
            arxiv_page: None,
            arxiv_error: None,
            online_sources: Rc::new(RefCell::new(online_sources::OnlineSourceStore::load())),
            online_pages: HashMap::new(),
            online_errors: HashMap::new(),
            web_url_inputs,
            web_page_titles: HashMap::new(),
            bookmarks: Rc::new(RefCell::new(BookmarkStore::load())),
            browser_titles: HashMap::new(),
            bookmark_menu_expanded: HashSet::new(),
            bookmark_popup: None,
            bookmark_popup_focus: false,
            bookmark_busy: false,
            pending_browser_url: None,
            pending_file_open: None,
            search_menu_open: false,
            search_docs: Vec::new(),
            search_result_index: 0,
            search_anchor: Rc::new(Cell::new(None)),
            expanded_dirs,
            expanded_item: None,
            selected_dir,
            tree_selection: HashSet::new(),
            tree_anchor: None,
            pdf_selection_reference: None,
            tree_rows: Vec::new(),
            tree_dirty: true,
            tree_scroll: UniformListScrollHandle::new(),
            new_item_open: false,
            new_item_input,
            new_item_error: None,
            fs_dialog: None,
            import_open: false,
            import_input,
            import_busy: false,
            import_error: None,
            settings_open: false,
            field_editor: None,
            metadata_fetch: None,
            pending_delete: None,
            inline_edit: None,
            template_rename: None,
            prompt_edit: None,
            tree_menu: None,
            get_translation_menu: None,
            settings_path_input,
            settings_path_error: None,
            settings_section: SettingsSection::General,
            shortcuts,
            shortcut_recording: None,
            shortcut_error: None,
            shortcut_capture: None,
            base_key_bindings,
            sync_config,
            sync_backend,
            sync_repo_input,
            sync_token_input,
            sync_webdav_url_input,
            sync_webdav_username_input,
            sync_webdav_password_input,
            sync_s3_endpoint_input,
            sync_s3_region_input,
            sync_s3_bucket_input,
            sync_s3_prefix_input,
            sync_s3_access_key_input,
            sync_s3_secret_input,
            sync_s3_path_style,
            sync_secret_saved_identity,
            sync_busy: false,
            sync_status: None,
            sync_error: None,
            sync_last_success: None,
            sync_last_attempt: 0,
            sync_generation: 0,
            network,
            network_proxy_input,
            network_message: None,
            ui,
            default_template,
            pending_graph_note: None,
            pending_reading_mode: None,
            rendered_active_tab: Some(1),
            columns: load_columns(),
            table_scroll: ScrollHandle::new(),
            column_resize: None,
            columns_menu: None,
            tag_menu: None,
            tab_menu: None,
            open_top_menu: None,
            top_menu_anchors: Rc::new(RefCell::new(HashMap::new())),
            top_menu_hover_generation: 0,
            tag_filter: HashSet::new(),
            agent,
            pending_open_settings: false,
            expanded_authors: HashSet::new(),
            update: update::UpdateState::new(),
            update_generation: 0,
            update_auto_checked: false,
            pdf_translation: HashMap::new(),
            pending_pdf_open: None,
            trash_entries: Vec::new(),
            trash_error: None,
            trash_pending_delete: None,
            trash_confirm_empty: false,
        };
        app.update_bibtex_auto_export();
        app.purge_expired_trash(cx);
        app.load_trash(cx);
        app.spawn_trash_cleanup_loop(cx);
        app.spawn_sync_loop(cx);
        app.maybe_auto_sync(cx);
        apply_shortcut_bindings(cx, &app.base_key_bindings, &app.shortcuts.bindings);
        app
    }

    /// Keep the sidebar's single-item selection in step with the active item
    /// tab. Multi-selection is only meaningful while navigating the tree, so a
    /// tab switch collapses it to the item that became active.
    fn select_tree_item(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let Some(folder) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(|item| item.folder.clone())
        else {
            return;
        };
        self.tree_selection.clear();
        self.tree_selection.insert(folder.clone());
        self.tree_anchor = Some(folder.clone());
        self.selected_dir = folder.clone();
        if self.expanded_item.as_ref() != Some(&folder) {
            self.expanded_item = Some(folder);
            self.tree_dirty = true;
        }
        self.sync_agent_references(cx);
    }

    // Work-area panes ------------------------------------------------------

    fn pane(&self, id: u64) -> Option<&PaneState> {
        self.panes.iter().find(|pane| pane.id == id)
    }

    fn pane_mut(&mut self, id: u64) -> Option<&mut PaneState> {
        self.panes.iter_mut().find(|pane| pane.id == id)
    }

    fn pane_of_tab(&self, tab_id: u64) -> Option<u64> {
        self.panes
            .iter()
            .find(|pane| pane.tabs.contains(&tab_id))
            .map(|pane| pane.id)
    }

    /// Make `id` the focused tab. Tabs that were just created (not attached to
    /// any pane yet) join the currently focused pane; existing tabs focus the
    /// pane that owns them.
    fn activate_tab(&mut self, id: u64) {
        let mut pane_id = self.pane_of_tab(id);
        if pane_id.is_none() {
            let target = self.active_pane;
            if let Some(pane) = self.pane_mut(target) {
                pane.tabs.push(id);
                pane_id = Some(target);
            }
        }
        let Some(pane_id) = pane_id else { return };
        self.active_pane = pane_id;
        if let Some(pane) = self.pane_mut(pane_id) {
            pane.active = Some(id);
        }
        self.active_tab = Some(id);
    }

    fn focus_pane(&mut self, pane_id: u64) {
        let Some(active) = self.pane(pane_id).map(|pane| pane.active) else {
            return;
        };
        self.active_pane = pane_id;
        self.active_tab = active;
    }

    fn first_leaf(node: &PaneNode) -> u64 {
        match node {
            PaneNode::Leaf(id) => *id,
            PaneNode::Split { first, .. } => Self::first_leaf(first),
        }
    }

    /// Attach tabs that were pushed without activation and drop ids whose tabs
    /// are gone, keeping the invariant that every tab belongs to one pane.
    fn reconcile_panes(&mut self) {
        let tab_ids: HashSet<u64> = self.tabs.iter().map(|tab| tab.id).collect();
        for pane in &mut self.panes {
            pane.tabs.retain(|id| tab_ids.contains(id));
            if pane.active.is_some_and(|id| !pane.tabs.contains(&id)) {
                pane.active = pane.tabs.last().copied();
            }
        }
        let assigned: HashSet<u64> = self
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter().copied())
            .collect();
        let orphans: Vec<u64> = self
            .tabs
            .iter()
            .map(|tab| tab.id)
            .filter(|id| !assigned.contains(id))
            .collect();
        for id in orphans {
            let target = self.active_pane;
            if let Some(pane) = self.pane_mut(target) {
                pane.tabs.push(id);
                if pane.active.is_none() {
                    pane.active = Some(id);
                }
            }
        }
        if self.pane(self.active_pane).is_none() {
            self.active_pane = Self::first_leaf(&self.pane_root);
            self.active_tab = self.pane(self.active_pane).and_then(|pane| pane.active);
        }
    }

    fn split_leaf_in(node: &mut PaneNode, target: u64, split: PaneNode) -> bool {
        match node {
            PaneNode::Leaf(id) if *id == target => {
                *node = split;
                true
            }
            PaneNode::Leaf(_) => false,
            PaneNode::Split { first, second, .. } => {
                if Self::split_leaf_in(first, target, split.clone()) {
                    true
                } else {
                    Self::split_leaf_in(second, target, split)
                }
            }
        }
    }

    fn detach_leaf_in(node: &mut PaneNode, target: u64) -> bool {
        let mut collapsed = None;
        if let PaneNode::Split { first, second, .. } = node {
            if matches!(&**first, PaneNode::Leaf(id) if *id == target) {
                collapsed = Some(std::mem::replace(&mut **second, PaneNode::Leaf(0)));
            } else if matches!(&**second, PaneNode::Leaf(id) if *id == target) {
                collapsed = Some(std::mem::replace(&mut **first, PaneNode::Leaf(0)));
            }
        }
        if let Some(sibling) = collapsed {
            *node = sibling;
            return true;
        }
        if let PaneNode::Split { first, second, .. } = node {
            if Self::detach_leaf_in(first, target) {
                return true;
            }
            return Self::detach_leaf_in(second, target);
        }
        false
    }

    /// Remove an empty pane and fold its split node back into the sibling. The
    /// last remaining pane always stays, even when it has no tabs.
    fn prune_empty_pane(&mut self, pane_id: u64) {
        if self.panes.len() <= 1 {
            return;
        }
        let empty = self.pane(pane_id).is_some_and(|pane| pane.tabs.is_empty());
        if !empty {
            return;
        }
        Self::detach_leaf_in(&mut self.pane_root, pane_id);
        self.panes.retain(|pane| pane.id != pane_id);
        if self.active_pane == pane_id {
            self.active_pane = Self::first_leaf(&self.pane_root);
            self.active_tab = self.pane(self.active_pane).and_then(|pane| pane.active);
        }
    }

    /// Create a pane on one side of `target` and, when a tab is given, move it
    /// into the new pane. This backs both the tab-menu split items and a tab
    /// dropped on a pane edge.
    fn split_pane_with(
        &mut self,
        target: u64,
        axis: SplitAxis,
        before: bool,
        tab_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.pane(target).is_none() {
            return;
        }
        let new_id = self.next_pane_id;
        self.next_pane_id += 1;
        let split_id = self.next_split_id;
        self.next_split_id += 1;
        let mut new_pane = PaneState {
            id: new_id,
            tabs: Vec::new(),
            active: None,
        };
        let mut source = None;
        if let Some(tab_id) = tab_id {
            if let Some(from) = self.pane_of_tab(tab_id) {
                source = Some(from);
                if let Some(pane) = self.pane_mut(from) {
                    pane.tabs.retain(|id| *id != tab_id);
                    if pane.active == Some(tab_id) {
                        pane.active = pane.tabs.last().copied();
                    }
                }
            }
            new_pane.tabs.push(tab_id);
            new_pane.active = Some(tab_id);
        }
        self.panes.push(new_pane);
        let split = if before {
            PaneNode::Split {
                id: split_id,
                axis,
                fraction: 0.5,
                first: Box::new(PaneNode::Leaf(new_id)),
                second: Box::new(PaneNode::Leaf(target)),
            }
        } else {
            PaneNode::Split {
                id: split_id,
                axis,
                fraction: 0.5,
                first: Box::new(PaneNode::Leaf(target)),
                second: Box::new(PaneNode::Leaf(new_id)),
            }
        };
        Self::split_leaf_in(&mut self.pane_root, target, split);
        self.active_pane = new_id;
        self.active_tab = self.pane(new_id).and_then(|pane| pane.active);
        if let Some(source) = source
            && source != target
        {
            self.prune_empty_pane(source);
        }
        self.search_menu_open = false;
        self.tab_menu = None;
        cx.notify();
    }

    /// Create a second view of `tab_id` in a pane split off `target`, keeping
    /// the original tab where it is (Obsidian's "split left/right|top/bottom").
    fn duplicate_split(&mut self, tab_id: u64, axis: SplitAxis, cx: &mut Context<Self>) {
        let Some(target) = self.pane_of_tab(tab_id) else {
            return;
        };
        let Some(source) = self.tabs.iter().find(|tab| tab.id == tab_id) else {
            return;
        };
        let kind = source.kind.clone();
        let browser_title = self.browser_titles.get(&tab_id).cloned();
        let content = self.duplicate_tab_content(tab_id, cx);
        let new_tab_id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id: new_tab_id,
            kind,
            content,
        });
        if let Some(title) = browser_title {
            self.browser_titles.insert(new_tab_id, title);
        }
        let new_pane_id = self.next_pane_id;
        self.next_pane_id += 1;
        let split_id = self.next_split_id;
        self.next_split_id += 1;
        self.panes.push(PaneState {
            id: new_pane_id,
            tabs: vec![new_tab_id],
            active: Some(new_tab_id),
        });
        let split = PaneNode::Split {
            id: split_id,
            axis,
            fraction: 0.5,
            first: Box::new(PaneNode::Leaf(target)),
            second: Box::new(PaneNode::Leaf(new_pane_id)),
        };
        Self::split_leaf_in(&mut self.pane_root, target, split);
        self.active_pane = new_pane_id;
        self.active_tab = Some(new_tab_id);
        self.tab_menu = None;
        self.search_menu_open = false;
        cx.notify();
    }

    /// Clone a tab's content by sharing its entity. The duplicate gets a
    /// no-op subscription so both tabs keep the same page instance.
    fn duplicate_tab_content(&mut self, tab_id: u64, cx: &mut Context<Self>) -> Option<TabContent> {
        let content = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.content.as_ref());
        Some(match content? {
            TabContent::Note { entity, .. } => TabContent::Note {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Pdf { entity, .. } => TabContent::Pdf {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Reading { entity, .. } => TabContent::Reading {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Graph { entity, .. } => TabContent::Graph {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Stats { entity, .. } => TabContent::Stats {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::CitationGraph { entity, .. } => TabContent::CitationGraph {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::BibExport { entity, .. } => TabContent::BibExport {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Translate { entity, .. } => TabContent::Translate {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::FullTranslate { entity, .. } => TabContent::FullTranslate {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Automations { entity } => TabContent::Automations {
                entity: entity.clone(),
            },
            TabContent::AgentConfig { entity } => TabContent::AgentConfig {
                entity: entity.clone(),
            },
            TabContent::Browser { entity, .. } => TabContent::Browser {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::BookmarkManager { entity, .. } => TabContent::BookmarkManager {
                entity: entity.clone(),
                _subscription: cx.observe(entity, |_, _, _| {}),
            },
            TabContent::Office { entity } => TabContent::Office {
                entity: entity.clone(),
            },
        })
    }

    /// Move a dragged tab into another pane (existing or freshly split).
    fn drop_tab(&mut self, tab_id: u64, drop: TabDrop, cx: &mut Context<Self>) {
        match drop {
            TabDrop::Pane(target) => {
                let Some(from) = self.pane_of_tab(tab_id) else {
                    return;
                };
                if from == target {
                    self.activate_tab(tab_id);
                    cx.notify();
                    return;
                }
                if let Some(pane) = self.pane_mut(from) {
                    pane.tabs.retain(|id| *id != tab_id);
                    if pane.active == Some(tab_id) {
                        pane.active = pane.tabs.last().copied();
                    }
                }
                if let Some(pane) = self.pane_mut(target) {
                    pane.tabs.push(tab_id);
                    pane.active = Some(tab_id);
                }
                self.active_pane = target;
                self.active_tab = Some(tab_id);
                self.prune_empty_pane(from);
                cx.notify();
            }
            TabDrop::Split { pane, axis, before } => {
                self.split_pane_with(pane, axis, before, Some(tab_id), cx);
            }
        }
    }

    fn open_agent_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Agent) {
            let id = tab.id;
            self.activate_tab(id);
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(Tab {
                id,
                kind: PageKind::Agent,
                content: None,
            });
            self.activate_tab(id);
        }
        self.search_menu_open = false;
        cx.notify();
    }

    fn close_agent_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::Agent)
            .map(|tab| tab.id)
        {
            self.close_tab_inner(id, cx);
        }
    }

    fn toggle_agent_tab(&mut self, cx: &mut Context<Self>) {
        if self.agent_tab_open() {
            self.close_agent_tab(cx);
        } else {
            self.open_agent_tab(cx);
        }
    }

    fn agent_tab_open(&self) -> bool {
        self.tabs.iter().any(|tab| tab.kind == PageKind::Agent)
    }

    fn open_item_tab(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::Item(item_id))
        {
            self.activate_tab(tab.id);
            self.selected = Some(item_id);
            self.select_tree_item(item_id, cx);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Item(item_id),
            content: None,
        });
        self.activate_tab(id);
        self.selected = Some(item_id);
        self.select_tree_item(item_id, cx);
        self.search_menu_open = false;
        cx.notify();
    }

    fn ensure_library_tab(&mut self, cx: &mut Context<Self>) -> u64 {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Library) {
            let id = tab.id;
            self.activate_tab(id);
            cx.notify();
            return id;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Library,
            content: None,
        });
        self.activate_tab(id);
        cx.notify();
        id
    }

    fn open_home_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Home) {
            self.activate_tab(tab.id);
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(Tab {
                id,
                kind: PageKind::Home,
                content: None,
            });
            self.activate_tab(id);
        }
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_graph_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Graph) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }

        let mut note_titles = Vec::new();
        for item in &self.library.items {
            note_titles.push((item.folder.join("notes.md"), item.title.clone()));
            let primary = item
                .note_path
                .clone()
                .or_else(|| item.notes.iter().find_map(|note| note.path.clone()));
            if let Some(path) = primary {
                if path.file_name().and_then(|name| name.to_str()) != Some("notes.md") {
                    note_titles.push((path, item.title.clone()));
                }
            }
            for note in &item.notes {
                if let Some(path) = &note.path {
                    if path.file_name().and_then(|name| name.to_str()) == Some("notes.md") {
                        continue;
                    }
                    note_titles.push((path.clone(), note.title.clone()));
                }
            }
        }
        let graph = cx.new(|cx| GraphView::new(&self.library_root, &note_titles, cx));
        let subscription = cx.subscribe(&graph, |this, _, event: &GraphEvent, cx| {
            let GraphEvent::OpenNote(path) = event;
            this.pending_graph_note = Some(path.clone());
            cx.notify();
        });
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Graph,
            content: Some(TabContent::Graph {
                entity: graph,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_library_stats_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::LibraryStats)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let entity = cx.new(|cx| LibraryStatsPage::new(self.library.clone(), cx));
        let subscription = cx.subscribe(&entity, |this, _, event: &LibraryStatsEvent, cx| {
            let LibraryStatsEvent::OpenItem(item_id) = event;
            this.open_item_tab(*item_id, cx);
        });
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::LibraryStats,
            content: Some(TabContent::Stats {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn refresh_stats_pages(&mut self, cx: &mut Context<Self>) {
        let library = self.library.clone();
        for tab in &self.tabs {
            if let Some(TabContent::Stats { entity, .. }) = &tab.content {
                entity.update(cx, |page, cx| page.set_library(library.clone(), cx));
            }
        }
    }

    fn open_citation_graph_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::CitationGraph)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let seed = self.selected_item().map(|item| item.id);
        let entity = cx.new(|cx| CitationGraphPage::new(self.library.clone(), seed, cx));
        entity.update(cx, |page, cx| page.start_sync(false, cx));
        let subscription =
            cx.subscribe(
                &entity,
                |this, _, event: &CitationGraphEvent, cx| match event {
                    CitationGraphEvent::OpenItem(item_id) => this.open_item_tab(*item_id, cx),
                    CitationGraphEvent::OpenUrl(url) => cx.open_url(url),
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::CitationGraph,
            content: Some(TabContent::CitationGraph {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn refresh_citation_graph_pages(&mut self, cx: &mut Context<Self>) {
        let library = self.library.clone();
        for tab in &self.tabs {
            if let Some(TabContent::CitationGraph { entity, .. }) = &tab.content {
                entity.update(cx, |page, cx| page.set_library(library.clone(), cx));
            }
        }
    }

    fn open_bib_export_tab(&mut self, cx: &mut Context<Self>) {
        let existing = self.tabs.iter().find_map(|tab| match &tab.content {
            Some(TabContent::BibExport { entity, .. }) => Some((tab.id, entity.clone())),
            _ => None,
        });
        if let Some((id, entity)) = existing {
            let library = self.library.clone();
            let filter = self.filter.clone();
            entity.update(cx, |page, cx| page.set_context(library, filter, cx));
            self.activate_tab(id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let filter = self.filter.clone();
        let entity = cx.new(|cx| BibExportPage::new(self.library.clone(), filter, cx));
        let subscription =
            cx.subscribe(&entity, |this, _, event: &BibExportEvent, cx| match event {
                BibExportEvent::PinKeys(keys) => this.pin_citation_keys(keys.clone(), cx),
                BibExportEvent::UnpinKey(item_id) => this.unpin_citation_key(*item_id, cx),
            });
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::BibExport,
            content: Some(TabContent::BibExport {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn refresh_bib_export_pages(&mut self, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let filter = self.filter.clone();
        for tab in &self.tabs {
            if let Some(TabContent::BibExport { entity, .. }) = &tab.content {
                entity.update(cx, |page, cx| {
                    page.set_context(library.clone(), filter.clone(), cx)
                });
            }
        }
    }

    fn open_translate_tab(&mut self, cx: &mut Context<Self>) {
        let existing = self.tabs.iter().find_map(|tab| match &tab.content {
            Some(TabContent::Translate { entity, .. }) => Some((tab.id, entity.clone())),
            _ => None,
        });
        if let Some((id, entity)) = existing {
            entity.update(cx, |page, cx| page.refresh_agent(cx));
            self.activate_tab(id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let entity = cx.new(|cx| TranslatePage::new(cx));
        let subscription =
            cx.subscribe(
                &entity,
                |this, _, event: &TranslatePageEvent, cx| match event {
                    TranslatePageEvent::OpenModels => {
                        this.open_agent_tool_page(AgentToolPage::Models, cx)
                    }
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Translate,
            content: Some(TabContent::Translate {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn show_full_translate_coco(&mut self, cx: &mut Context<Self>) {
        if let Some(entity) = self.tabs.iter().find_map(|tab| match &tab.content {
            Some(TabContent::FullTranslate { entity, .. }) => Some(entity.clone()),
            _ => None,
        }) {
            entity.update(cx, |page, cx| page.show_coco(cx));
        }
    }

    fn show_full_translate_youya(&mut self, cx: &mut Context<Self>) {
        if let Some(entity) = self.tabs.iter().find_map(|tab| match &tab.content {
            Some(TabContent::FullTranslate { entity, .. }) => Some(entity.clone()),
            _ => None,
        }) {
            entity.update(cx, |page, cx| page.show_youya(cx));
        }
    }

    fn open_full_translate_tab(&mut self, cx: &mut Context<Self>) {
        let existing = self.tabs.iter().find_map(|tab| match &tab.content {
            Some(TabContent::FullTranslate { entity, .. }) => Some((tab.id, entity.clone())),
            _ => None,
        });
        if let Some((id, entity)) = existing {
            entity.update(cx, |page, cx| page.refresh_agent(cx));
            self.activate_tab(id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let entity = cx.new(|cx| FullTranslatePage::new(cx));
        let subscription =
            cx.subscribe(
                &entity,
                |this, _, event: &FullTranslatePageEvent, cx| match event {
                    FullTranslatePageEvent::OpenModels => {
                        this.open_agent_tool_page(AgentToolPage::Models, cx)
                    }
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::FullTranslate,
            content: Some(TabContent::FullTranslate {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_agent_config_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::AgentConfig)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let root = self.library_root.clone();
        let panel = self.agent.downgrade();
        let entity = cx.new(|cx| AgentConfigPage::new(root, panel, cx));
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::AgentConfig,
            content: Some(TabContent::AgentConfig { entity }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_browser_tab(
        &mut self,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let bookmarks = self.bookmarks.clone();
        let entity = cx.new(|cx| BrowserPage::new(url.as_deref(), bookmarks, window, cx));
        let initial_title = entity.read(cx).display_title();
        self.browser_titles.insert(id, initial_title);
        let subscription =
            cx.subscribe(
                &entity,
                move |this, _, event: &BrowserEvent, cx| match event {
                    BrowserEvent::MetaChanged { title } => {
                        this.browser_titles.insert(id, title.clone());
                        cx.notify();
                    }
                    BrowserEvent::Bookmark { url, title, anchor } => {
                        this.open_bookmark_popup(url.clone(), title.clone(), *anchor, cx);
                    }
                },
            );
        self.tabs.push(Tab {
            id,
            kind: PageKind::Browser,
            content: Some(TabContent::Browser {
                entity: entity.clone(),
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        self.open_top_menu = None;
        if url.is_none() {
            entity.update(cx, |page, cx| page.focus_url(window, cx));
        }
        cx.notify();
        id
    }

    fn open_browser_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !ui::web_page::is_web_url(url) {
            self.set_status(
                tr!("该链接不是网页地址", "That link is not a web address"),
                cx,
            );
            return;
        }
        self.open_browser_tab(Some(url.to_string()), window, cx);
    }

    fn browser_entity(&self, id: u64) -> Option<Entity<BrowserPage>> {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .and_then(|tab| match &tab.content {
                Some(TabContent::Browser { entity, .. }) => Some(entity.clone()),
                _ => None,
            })
    }

    fn open_bookmark_popup(
        &mut self,
        url: String,
        title: String,
        anchor: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !ui::web_page::is_web_url(&url) {
            return;
        }
        let (existing_id, folder, title) = {
            let store = self.bookmarks.borrow();
            match store.find_by_url(&url) {
                Some(node) => (
                    Some(node.id.clone()),
                    store.parent_of(&node.id).flatten(),
                    if node.title.trim().is_empty() {
                        title.clone()
                    } else {
                        node.title.clone()
                    },
                ),
                None => (None, None, title),
            }
        };
        let fallback = if title.trim().is_empty() {
            url.clone()
        } else {
            title
        };
        let view = cx.weak_entity();
        let submit_view = view.clone();
        let title_input = cx.new(|cx| {
            TextInput::with_content(tr!("名称", "Name"), fallback, cx)
                .on_submit(move |_, app| {
                    let _ = submit_view.update(app, |this, cx| this.commit_bookmark_popup(cx));
                })
                .on_cancel(move |_, app| {
                    let _ = view.update(app, |this, cx| {
                        this.bookmark_popup = None;
                        this.bookmark_popup_focus = false;
                        cx.notify();
                    });
                })
        });
        self.bookmark_popup = Some(BookmarkPopup {
            url,
            title_input,
            folder,
            existing_id,
            anchor,
        });
        self.bookmark_popup_focus = true;
        self.open_top_menu = None;
        self.search_menu_open = false;
        cx.notify();
    }

    fn commit_bookmark_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.bookmark_popup.take() else {
            return;
        };
        self.bookmark_popup_focus = false;
        let mut title = popup.title_input.read(cx).content().trim().to_string();
        if title.is_empty() {
            title = popup.url.clone();
        }
        let mut saved = Ok(());
        let changed = {
            let mut store = self.bookmarks.borrow_mut();
            let changed = if let Some(id) = &popup.existing_id {
                let renamed = store.rename(id, &title);
                let moved = store.move_node(id, popup.folder.as_deref(), usize::MAX);
                renamed || moved
            } else {
                store
                    .add_bookmark(&popup.url, &title, popup.folder.as_deref())
                    .is_some()
            };
            saved = store.save();
            changed
        };
        if let Err(error) = saved {
            self.set_status(
                tr!(
                    format!("保存书签失败：{error:#}"),
                    format!("Could not save bookmarks: {error:#}")
                ),
                cx,
            );
        } else if changed {
            self.set_status(
                if popup.existing_id.is_some() {
                    tr!("书签已更新", "Bookmark updated")
                } else {
                    tr!("已添加到书签", "Bookmark added")
                },
                cx,
            );
        }
        self.notify_bookmark_views(cx);
    }

    fn remove_bookmark_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.bookmark_popup.take() else {
            return;
        };
        self.bookmark_popup_focus = false;
        if let Some(id) = popup.existing_id {
            let result = {
                let mut store = self.bookmarks.borrow_mut();
                store.remove(&id);
                store.save()
            };
            match result {
                Ok(()) => self.set_status(tr!("已移除书签", "Bookmark removed"), cx),
                Err(error) => self.set_status(
                    tr!(
                        format!("保存书签失败：{error:#}"),
                        format!("Could not save bookmarks: {error:#}")
                    ),
                    cx,
                ),
            }
        }
        self.notify_bookmark_views(cx);
    }

    fn notify_bookmark_views(&mut self, cx: &mut Context<Self>) {
        let entities = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Some(TabContent::Browser { entity, .. }) => Some(entity.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        for entity in entities {
            entity.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    fn import_browser_bookmarks(&mut self, cx: &mut Context<Self>) {
        if self.bookmark_busy {
            return;
        }
        self.bookmark_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async { bookmarks::scan_browsers() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bookmark_busy = false;
                let report = {
                    let mut store = this.bookmarks.borrow_mut();
                    let report = store.merge_detected(&detected, false);
                    if report.is_ok() {
                        let _ = store.save();
                    }
                    report
                };
                match report {
                    Ok(report) => {
                        let folders = this
                            .bookmarks
                            .borrow()
                            .bar
                            .iter()
                            .filter(|node| node.is_folder())
                            .map(|node| node.id.clone())
                            .collect::<Vec<_>>();
                        this.bookmark_menu_expanded.extend(folders);
                        this.set_status(
                            bookmark_import_message(&report, tr!("导入", "Imported")),
                            cx,
                        );
                    }
                    Err(error) => this.set_status(
                        tr!(
                            format!("导入书签失败：{error:#}"),
                            format!("Could not import bookmarks: {error:#}")
                        ),
                        cx,
                    ),
                }
                this.notify_bookmark_views(cx);
            });
        })
        .detach();
    }

    fn sync_browser_bookmarks(&mut self, cx: &mut Context<Self>) {
        if self.bookmark_busy {
            return;
        }
        self.bookmark_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async { bookmarks::scan_browsers() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bookmark_busy = false;
                let report = {
                    let mut store = this.bookmarks.borrow_mut();
                    let report = store.merge_detected(&detected, true);
                    if report.is_ok() {
                        let _ = store.save();
                    }
                    report
                };
                match report {
                    Ok(report) => {
                        this.set_status(bookmark_import_message(&report, tr!("同步", "Synced")), cx)
                    }
                    Err(error) => this.set_status(error.to_string(), cx),
                }
                this.notify_bookmark_views(cx);
            });
        })
        .detach();
    }

    fn open_bookmark_manager_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::BookmarkManager)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let store = self.bookmarks.clone();
        let entity = cx.new(|cx| BookmarkManagerPage::new(store, cx));
        let subscription =
            cx.subscribe(
                &entity,
                |this, _, event: &BookmarkManagerEvent, cx| match event {
                    BookmarkManagerEvent::Changed => this.notify_bookmark_views(cx),
                    BookmarkManagerEvent::OpenUrl(url) => {
                        this.pending_browser_url = Some(url.clone());
                        this.notify_bookmark_views(cx);
                    }
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::BookmarkManager,
            content: Some(TabContent::BookmarkManager {
                entity,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_automations_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::Automations)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let root = self.library_root.clone();
        let entity = cx.new(|cx| AutomationPage::new(root, window, cx));
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Automations,
            content: Some(TabContent::Automations { entity }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn pin_citation_keys(&mut self, keys: Vec<(i64, String)>, cx: &mut Context<Self>) {
        let mut changed = 0usize;
        let mut failed = 0usize;
        for (item_id, key) in keys {
            let Some(item) = self
                .library
                .items
                .iter()
                .find(|item| item.id == item_id)
                .cloned()
            else {
                continue;
            };
            if key.trim().is_empty() {
                continue;
            }
            let mut fields = library_db::ItemFields::from_item(&item);
            fields
                .metadata
                .insert("citationKey".to_string(), key.trim().to_string());
            match library_db::update_item(&self.library_root, item_id, &item.key, &fields) {
                Ok(()) => changed += 1,
                Err(_) => failed += 1,
            }
        }
        if changed > 0 {
            self.reload_silent(cx);
        }
        let message = if failed == 0 {
            tr!(
                format!("已固定 {changed} 个引用键"),
                format!("Pinned {changed} citation keys")
            )
        } else {
            tr!(
                format!("已固定 {changed} 个引用键，{failed} 个写入失败"),
                format!("Pinned {changed} citation keys; {failed} failed")
            )
        };
        self.set_status(message, cx);
    }

    fn unpin_citation_key(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let mut fields = library_db::ItemFields::from_item(&item);
        if fields.metadata.remove("citationKey").is_none() {
            return;
        }
        match library_db::update_item(&self.library_root, item_id, &item.key, &fields) {
            Ok(()) => {
                self.reload_silent(cx);
                self.set_status(
                    tr!("已取消固定引用键", "Citation key unpinned").to_string(),
                    cx,
                );
            }
            Err(error) => {
                self.set_status(
                    tr!(
                        format!("取消固定失败：{error}"),
                        format!("Could not unpin the key: {error}")
                    ),
                    cx,
                );
            }
        }
    }

    /// Rewrite the auto-export target after library changes so the `.bib` file
    /// stays current even when the export tab is closed.
    fn update_bibtex_auto_export(&self) {
        let config = config::load();
        if config.bibtex.auto_update {
            let _ = data::bibtex::auto_export(&self.library_root, &self.library, &config.bibtex);
        }
    }

    fn open_graph_note(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item_id) = self
            .library
            .items
            .iter()
            .find(|item| path.starts_with(&item.folder))
            .map(|item| item.id)
        {
            self.open_note_path(item_id, path, window, cx);
        } else if path.is_file() {
            cx.open_with_system(&path);
        }
    }

    fn open_templates_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Templates) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Templates,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_online_sources_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::OnlineSources)
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::OnlineSources,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_prompts_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Prompts) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Prompts,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_agent_tool_page(&mut self, page: AgentToolPage, cx: &mut Context<Self>) {
        let kind = match page {
            AgentToolPage::Models => PageKind::Models,
            AgentToolPage::Skills => PageKind::Skills,
            AgentToolPage::Mcp => PageKind::Mcp,
        };
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == kind) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn active_web_page_kind(&self) -> Option<WebPageKind> {
        let tab = self
            .tabs
            .iter()
            .find(|tab| Some(tab.id) == self.active_tab)?;
        WebPageKind::from_page_kind(&tab.kind)
    }

    /// The page tools use the active tab when it is a web page, and otherwise
    /// remember the last external page the user was viewing.
    fn current_web_page_kind(&self) -> Option<WebPageKind> {
        self.active_web_page_kind().or(self.last_web_page)
    }

    fn dispatch_page_request(
        &mut self,
        request: crate::agent::page_bridge::PageRequest,
        _cx: &mut Context<Self>,
    ) {
        let kind = match request.page.as_deref() {
            Some(page) => WebPageKind::from_key(page),
            None => self.current_web_page_kind(),
        };
        let Some(kind) = kind else {
            let message = if request.page.is_some() {
                tr!(
                    "未知的外部页面；可选 ccfddl 或在线文献库目录 id（如 arxiv、pubmed、openreview）",
                    "Unknown external page; expected ccfddl or an online-library catalog id such as arxiv, pubmed or openreview"
                )
                .to_string()
            } else {
                tr!(
                    "主工作区当前没有打开外部页面，请先打开一个在线文献库",
                    "No external page is open in the workspace; open an online library first"
                )
                .to_string()
            };
            crate::agent::page_bridge::complete(request.id, Err(message));
            return;
        };
        let Some(page) = self.web_page(kind) else {
            crate::agent::page_bridge::complete(
                request.id,
                Err(tr!(
                    "该页面尚未创建或创建失败，请先在主工作区打开一次",
                    "The page has not been created or failed to load; open it in the workspace first"
                )
                .to_string()),
            );
            return;
        };
        let script = crate::agent::page_bridge::command_script(request.id, &request.command);
        page.evaluate_script(&script);
    }

    fn web_page(&self, kind: WebPageKind) -> Option<&WebPage> {
        match kind {
            WebPageKind::Ccfddl => self.ccfddl_page.as_ref(),
            WebPageKind::Coolpaper => self.coolpaper_page.as_ref(),
            WebPageKind::HuggingFace => self.huggingface_page.as_ref(),
            WebPageKind::PapersWithCode => self.papers_with_code_page.as_ref(),
            WebPageKind::Scholar => self.scholar_page.as_ref(),
            WebPageKind::Scopus => self.scopus_page.as_ref(),
            WebPageKind::CvfOpenAccess => self.cvf_page.as_ref(),
            WebPageKind::Arxiv => self.arxiv_page.as_ref(),
            WebPageKind::Source(source) => self.online_pages.get(source.id),
        }
    }

    fn web_page_error(&self, kind: WebPageKind) -> Option<&String> {
        match kind {
            WebPageKind::Ccfddl => self.ccfddl_error.as_ref(),
            WebPageKind::Coolpaper => self.coolpaper_error.as_ref(),
            WebPageKind::HuggingFace => self.huggingface_error.as_ref(),
            WebPageKind::PapersWithCode => self.papers_with_code_error.as_ref(),
            WebPageKind::Scholar => self.scholar_error.as_ref(),
            WebPageKind::Scopus => self.scopus_error.as_ref(),
            WebPageKind::CvfOpenAccess => self.cvf_error.as_ref(),
            WebPageKind::Arxiv => self.arxiv_error.as_ref(),
            WebPageKind::Source(source) => self.online_errors.get(source.id),
        }
    }

    /// Creates the page and its message listener the first time it is opened.
    /// The web view then keeps its state while the tab is closed.
    fn ensure_web_page(&mut self, kind: WebPageKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.web_page(kind).is_some() || !ui::web_page::SUPPORTED {
            return;
        }
        self.create_web_page(kind, window, cx);
    }

    fn create_web_page(&mut self, kind: WebPageKind, window: &mut Window, cx: &mut Context<Self>) {
        self.set_web_page_url(kind, kind.url().to_string(), cx);
        let script = match kind {
            WebPageKind::Ccfddl => None,
            WebPageKind::Coolpaper => Some(ui::coolpaper::SCRIPT),
            WebPageKind::HuggingFace => Some(ui::huggingface::SCRIPT),
            WebPageKind::PapersWithCode => Some(ui::papers_with_code::SCRIPT),
            WebPageKind::Scholar
            | WebPageKind::Scopus
            | WebPageKind::CvfOpenAccess
            | WebPageKind::Arxiv => Some(ui::online_import::SCRIPT),
            WebPageKind::Source(_) => Some(ui::online_import::SCRIPT),
        };
        match WebPage::new(window, cx, kind.url(), script, net::web_proxy()) {
            Ok(page) => {
                let messages = page.messages();
                match kind {
                    WebPageKind::Ccfddl => {
                        self.ccfddl_page = Some(page);
                        self.ccfddl_error = None;
                    }
                    WebPageKind::Coolpaper => {
                        self.coolpaper_page = Some(page);
                        self.coolpaper_error = None;
                    }
                    WebPageKind::HuggingFace => {
                        self.huggingface_page = Some(page);
                        self.huggingface_error = None;
                    }
                    WebPageKind::PapersWithCode => {
                        self.papers_with_code_page = Some(page);
                        self.papers_with_code_error = None;
                    }
                    WebPageKind::Scholar => {
                        self.scholar_page = Some(page);
                        self.scholar_error = None;
                    }
                    WebPageKind::Scopus => {
                        self.scopus_page = Some(page);
                        self.scopus_error = None;
                    }
                    WebPageKind::CvfOpenAccess => {
                        self.cvf_page = Some(page);
                        self.cvf_error = None;
                    }
                    WebPageKind::Arxiv => {
                        self.arxiv_page = Some(page);
                        self.arxiv_error = None;
                    }
                    WebPageKind::Source(source) => {
                        self.online_pages.insert(source.id, page);
                        self.online_errors.remove(source.id);
                    }
                }
                self.listen_to_page(kind, messages, cx);
            }
            Err(error) => match kind {
                WebPageKind::Ccfddl => self.ccfddl_error = Some(error.to_string()),
                WebPageKind::Coolpaper => self.coolpaper_error = Some(error.to_string()),
                WebPageKind::HuggingFace => self.huggingface_error = Some(error.to_string()),
                WebPageKind::PapersWithCode => {
                    self.papers_with_code_error = Some(error.to_string())
                }
                WebPageKind::Scholar => self.scholar_error = Some(error.to_string()),
                WebPageKind::Scopus => self.scopus_error = Some(error.to_string()),
                WebPageKind::CvfOpenAccess => self.cvf_error = Some(error.to_string()),
                WebPageKind::Arxiv => self.arxiv_error = Some(error.to_string()),
                WebPageKind::Source(source) => {
                    self.online_errors.insert(source.id, error.to_string());
                }
            },
        }
    }

    fn set_web_page_url(&mut self, kind: WebPageKind, url: String, cx: &mut Context<Self>) {
        if !ui::web_page::is_web_url(&url) {
            return;
        }
        let Some(input) = self.web_url_inputs.get(&kind).cloned() else {
            return;
        };
        if input.read(cx).content() == url {
            return;
        }
        input.update(cx, |input, cx| input.replace_content(url, cx));
    }

    fn navigate_web_page_url(&mut self, kind: WebPageKind, cx: &mut Context<Self>) {
        let Some(input) = self.web_url_inputs.get(&kind).cloned() else {
            return;
        };
        let raw = input.read(cx).content().trim().to_string();
        let Some(url) = normalize_web_url(&raw) else {
            self.set_status(
                tr!("请输入有效的 http(s) 网址", "Enter a valid http(s) URL"),
                cx,
            );
            return;
        };
        if let Some(page) = self.web_page(kind) {
            page.navigate(&url);
        }
        input.update(cx, |input, cx| input.replace_content(url.clone(), cx));
        self.set_status(tr!(format!("正在打开 {url}"), format!("Opening {url}")), cx);
    }

    fn open_web_page_tab(
        &mut self,
        kind: WebPageKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_web_page(kind, window, cx);
        self.last_web_page = Some(kind);
        let page_kind = match kind {
            WebPageKind::Ccfddl => PageKind::Ccfddl,
            WebPageKind::Coolpaper => PageKind::Coolpaper,
            WebPageKind::HuggingFace => PageKind::HuggingFace,
            WebPageKind::PapersWithCode => PageKind::PapersWithCode,
            WebPageKind::Scholar => PageKind::Scholar,
            WebPageKind::Scopus => PageKind::Scopus,
            WebPageKind::CvfOpenAccess => PageKind::CvfOpenAccess,
            WebPageKind::Arxiv => PageKind::Arxiv,
            WebPageKind::Source(source) => PageKind::OnlineSource(source),
        };
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == page_kind) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: page_kind,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn retry_web_page(&mut self, kind: WebPageKind, window: &mut Window, cx: &mut Context<Self>) {
        if !ui::web_page::SUPPORTED {
            self.open_web_page_externally(kind, cx);
            return;
        }
        self.create_web_page(kind, window, cx);
        cx.notify();
    }

    fn open_web_page_externally(&mut self, kind: WebPageKind, cx: &mut Context<Self>) {
        cx.open_url(kind.url());
        let message = if i18n::is_zh() {
            format!("已在默认浏览器中打开 {}", kind.name())
        } else {
            format!("Opened {} in the default browser", kind.name())
        };
        self.set_status(message, cx);
    }

    /// Handles messages posted by an embedded paper page. Imports run on the
    /// background executor so a slow PDF download never blocks the UI.
    fn listen_to_page(
        &self,
        kind: WebPageKind,
        messages: async_channel::Receiver<String>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(raw) = messages.recv().await {
                let Some(message) = ui::web_page::PageMessage::parse(&raw) else {
                    continue;
                };
                let _ = this.update(cx, |this, cx| match message {
                    ui::web_page::PageMessage::Import {
                        id,
                        branch,
                        source,
                        url,
                        title,
                        pdf_url,
                        doi,
                        authors,
                        publication,
                        year,
                        abstract_note,
                        code_url,
                        project_url,
                    } => {
                        let request = data::import::WebImportRequest {
                            source,
                            url,
                            pdf_url,
                            doi,
                            title: title.unwrap_or_default(),
                            authors,
                            publication,
                            year,
                            abstract_note,
                            code_url,
                            project_url,
                        };
                        this.start_page_import(kind, id, branch, request, cx)
                    }
                    ui::web_page::PageMessage::OpenExternal { url } => {
                        if ui::web_page::is_web_url(&url) {
                            cx.open_url(&url);
                        }
                    }
                    ui::web_page::PageMessage::Location { url, title } => {
                        if !title.trim().is_empty() {
                            this.web_page_titles.insert(kind, title);
                        }
                        this.set_web_page_url(kind, url, cx);
                    }
                    ui::web_page::PageMessage::AgentResult { id, ok, result } => {
                        let value = serde_json::from_str(&result)
                            .unwrap_or(serde_json::Value::String(result));
                        crate::agent::page_bridge::complete(
                            id,
                            if ok {
                                Ok(value)
                            } else {
                                Err(value.as_str().unwrap_or("页面脚本执行失败").to_string())
                            },
                        );
                    }
                });
            }
        })
        .detach();
    }

    fn start_page_import(
        &mut self,
        kind: WebPageKind,
        id: String,
        branch: String,
        request: data::import::WebImportRequest,
        cx: &mut Context<Self>,
    ) {
        let root = self.library_root.clone();
        let task_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if branch == "web" {
                        data::import::import_web_page(&root, &request)
                    } else {
                        data::import::import_coolpaper(
                            &root,
                            &branch,
                            &task_id,
                            &request.url,
                            &request.code_url,
                            &request.project_url,
                        )
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (ok, message) = match result {
                    Ok(data::import::PageImport::Imported(summary)) => {
                        this.apply_default_note_template(&summary.folder);
                        this.schedule_reload(cx);
                        let message = if i18n::is_zh() {
                            match &summary.pdf_error {
                                Some(error) => {
                                    format!("已导入《{}》（PDF 未下载：{error}）", summary.title)
                                }
                                None => format!("已导入《{}》", summary.title),
                            }
                        } else {
                            match &summary.pdf_error {
                                Some(error) => format!(
                                    "Imported “{}” (PDF not downloaded: {error})",
                                    summary.title
                                ),
                                None => format!("Imported “{}”", summary.title),
                            }
                        };
                        (true, message)
                    }
                    Ok(data::import::PageImport::AlreadyInLibrary { title }) => {
                        let message = if i18n::is_zh() {
                            format!("《{title}》已在书库中")
                        } else {
                            format!("“{title}” is already in the library")
                        };
                        (true, message)
                    }
                    Err(error) => {
                        let message = if i18n::is_zh() {
                            format!("导入失败：{error:#}")
                        } else {
                            format!("Import failed: {error:#}")
                        };
                        (false, message)
                    }
                };
                this.set_status(message.clone(), cx);
                if let Some(page) = this.web_page(kind) {
                    page.evaluate_script(&ui::web_page::import_result_script(&id, ok, &message));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_template(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| matches!(&tab.kind, PageKind::Template(candidate) if candidate == &path))
        {
            self.activate_tab(tab.id);
            cx.notify();
            return;
        }
        let workspace = cx.new(|cx| NoteWorkspace::new_file(path.clone(), window, cx));
        let subscription =
            cx.subscribe(
                &workspace,
                |this, workspace, event: &NoteEvent, cx| match event {
                    NoteEvent::Closed => {
                        this.close_tab_for_note_entity(workspace.entity_id(), cx);
                    }
                    NoteEvent::OpenReadingMode => {}
                    NoteEvent::Saved { .. } => {
                        this.set_status(tr!("模板已保存", "Template saved"), cx);
                    }
                    NoteEvent::Error(error) => {
                        this.set_status(format!("{}: {error}", tr!("保存失败", "Save failed")), cx);
                    }
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Template(path),
            content: Some(TabContent::Note {
                entity: workspace,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_image(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| matches!(&tab.kind, PageKind::Image(candidate) if candidate == &path))
        {
            self.activate_tab(tab.id);
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Image(path),
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_office_view(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| matches!(&tab.kind, PageKind::Office(candidate) if candidate == &path))
        {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let entity = cx.new(|cx| OfficePage::new(path.clone(), cx));
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Office(path),
            content: Some(TabContent::Office { entity }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    /// Item folder that owns a file, if the file lives inside one.
    fn item_id_for_path(&self, path: &Path) -> Option<i64> {
        self.library
            .items
            .iter()
            .filter(|item| path.starts_with(&item.folder))
            .max_by_key(|item| item.folder.components().count())
            .map(|item| item.id)
    }

    /// Ask the platform for a file (Finder on macOS, Explorer on Windows) and
    /// queue it for the render pass, which owns the window.
    fn choose_file_to_open(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择要打开的文件", "Choose a file to open").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.pending_file_open = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Open a file chosen in the system dialog. Files that belong to a library
    /// entry reuse the sidebar routing; standalone files get path-only pages.
    fn open_selected_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !path.is_file() {
            self.set_status(tr!("无法打开该路径", "That path is not a file"), cx);
            return;
        }
        if self.item_id_for_path(&path).is_some() {
            self.open_workspace_file(path, window, cx);
            return;
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => self.open_standalone_pdf(path, window, cx),
            "md" | "markdown" => self.open_template(path, window, cx),
            _ if is_image_path(&path) => self.open_image(path, cx),
            _ if is_office_path(&path) => self.open_office_view(path, cx),
            _ => self.set_status(
                tr!(
                    "该文件类型暂不支持在标签页中打开",
                    "This file type cannot be opened in a tab"
                ),
                cx,
            ),
        }
    }

    fn open_standalone_pdf(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            matches!(
                &tab.kind,
                PageKind::Pdf { item_id, path: open }
                    if *item_id == STANDALONE_FILE_ID && open == &path
            )
        }) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let folder = external_document_folder(&path);
        let _ = fs::create_dir_all(&folder);
        let mut item = Item::default();
        item.id = STANDALONE_FILE_ID;
        item.title = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("PDF")
            .to_string();
        item.folder = folder;
        self.push_pdf_tab(&item, STANDALONE_FILE_ID, path, false, window, cx);
    }

    /// Open a file from the sidebar in the main workspace. Returns false when
    /// the file type has no in-app viewer and was handed to the system.
    fn open_workspace_file(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let item_id = self.item_id_for_path(&path);
        match extension.as_str() {
            "md" => {
                let Some(item_id) = item_id else {
                    cx.open_with_system(&path);
                    return false;
                };
                self.open_note_path(item_id, path, window, cx);
                true
            }
            "pdf" => {
                let Some(item_id) = item_id else {
                    cx.open_with_system(&path);
                    return false;
                };
                self.open_pdf_path(item_id, path, window, cx);
                true
            }
            _ if is_image_path(&path) => {
                self.open_image(path, cx);
                true
            }
            _ if is_office_path(&path) => {
                self.open_office_view(path, cx);
                true
            }
            _ => {
                cx.open_with_system(&path);
                false
            }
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
            self.activate_tab(tab.id);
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
        let subscription = cx.subscribe(
            &workspace,
            move |this, workspace, event: &NoteEvent, cx| match event {
                NoteEvent::Closed => {
                    this.close_tab_for_note_entity(workspace.entity_id(), cx);
                }
                NoteEvent::OpenReadingMode => {
                    this.pending_reading_mode = Some(item_id);
                    cx.notify();
                }
                NoteEvent::Saved {
                    item_id,
                    note_path,
                    markdown,
                } => {
                    this.note_saved(*item_id, note_path, markdown, cx);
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
            content: Some(TabContent::Note {
                entity: workspace,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    fn open_pdf_path(
        &mut self,
        item_id: i64,
        pdf_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            tab.kind
                == PageKind::Pdf {
                    item_id,
                    path: pdf_path.clone(),
                }
        }) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        // The reading page already owns the only reader for this PDF.
        if let Some(tab) = self.tabs.iter().find(|tab| {
            matches!(
                &tab.kind,
                PageKind::Reading { pdf, .. } if pdf == &pdf_path
            )
        }) {
            self.activate_tab(tab.id);
            self.sync_sidebars_with_active_tab();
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
        self.push_pdf_tab(&item, item_id, pdf_path, true, window, cx);
    }

    /// Create the PDF workspace and its tab. Standalone PDFs pass
    /// `allow_reading_mode = false` because the split page needs a library
    /// entry and its note.
    fn push_pdf_tab(
        &mut self,
        item: &Item,
        item_id: i64,
        pdf_path: PathBuf,
        allow_reading_mode: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.new(|cx| PdfWorkspace::new(item, pdf_path.clone(), window, cx));
        let subscription = cx.subscribe(
            &workspace,
            move |this, workspace, event: &PdfEvent, cx| match event {
                PdfEvent::Closed => this.close_tab_for_pdf_entity(workspace.entity_id(), cx),
                PdfEvent::OpenReadingMode => {
                    if allow_reading_mode {
                        this.pending_reading_mode = Some(item_id);
                        cx.notify();
                    }
                }
                PdfEvent::SelectionChanged {
                    text,
                    page,
                    title,
                    path,
                } => this.set_pdf_selection_reference(
                    text.clone(),
                    *page,
                    title.clone(),
                    path.clone(),
                    cx,
                ),
                PdfEvent::AskAi {
                    text,
                    page,
                    title,
                    path,
                } => this.ask_ai_about_pdf_selection(
                    text.clone(),
                    *page,
                    title.clone(),
                    path.clone(),
                    cx,
                ),
                PdfEvent::OpenTranslateSettings => this.open_translate_tab(cx),
            },
        );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Pdf {
                item_id,
                path: pdf_path,
            },
            content: Some(TabContent::Pdf {
                entity: workspace,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        cx.notify();
    }

    /// Whether the active tab is the split reading page.
    fn active_tab_is_reading(&self) -> bool {
        self.active_tab
            .and_then(|id| self.tabs.iter().find(|tab| tab.id == id))
            .is_some_and(|tab| matches!(tab.kind, PageKind::Reading { .. }))
    }

    /// Keep sidebar visibility in sync with the active page kind. The reading
    /// page auto-hides both sidebars and remembers the state the user had;
    /// every other page restores it. Because this keys off the active tab, any
    /// way of leaving the reading page (tab click, close, keyboard) brings the
    /// sidebars back, not just closing the last reading tab.
    fn sync_sidebars_with_active_tab(&mut self) {
        match reading_sidebar_sync(
            self.active_tab_is_reading(),
            self.sidebars_hidden_for_reading,
        ) {
            ReadingSidebarSync::Hide => {
                self.reading_sidebar_restore = Some(self.show_sidebar);
                self.show_sidebar = false;
                self.sidebars_hidden_for_reading = true;
            }
            ReadingSidebarSync::Restore => {
                self.show_sidebar = self.reading_sidebar_restore.take().unwrap_or(true);
                self.sidebars_hidden_for_reading = false;
            }
            ReadingSidebarSync::None => {}
        }
    }

    /// Open the split reading page: the PDF on the left and the item's
    /// Markdown note on the right. Both sidebars step aside so the panes get
    /// the full width; the usual toggles bring them back.
    fn open_reading_mode(&mut self, item_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let Some(pdf_path) = item_pdf_path(&item) else {
            self.set_status(
                tr!(
                    "该条目没有 PDF，无法进入阅读模式",
                    "This item has no PDF to read"
                ),
                cx,
            );
            return;
        };
        let note_path = item
            .note_path
            .clone()
            .or_else(|| item.notes.iter().find_map(|note| note.path.clone()))
            .unwrap_or_else(|| item.folder.join("notes.md"));
        // A PDF tab and the reading page must not hold two separate PDF states:
        // annotating in one would overwrite the other's stale copy. Move the
        // open reader into the split page instead.
        let existing_pdf = self
            .tabs
            .iter()
            .position(|tab| {
                matches!(
                    &tab.kind,
                    PageKind::Pdf { item_id: tab_item, path }
                        if *tab_item == item_id && path == &pdf_path
                )
            })
            .and_then(|index| {
                let tab = self.tabs.remove(index);
                match tab.content {
                    Some(TabContent::Pdf { entity, .. }) => Some(entity),
                    _ => None,
                }
            });
        if let Some(tab) = self.tabs.iter().find(|tab| {
            tab.kind
                == PageKind::Reading {
                    item_id,
                    pdf: pdf_path.clone(),
                    note: note_path.clone(),
                }
        }) {
            self.activate_tab(tab.id);
            self.sync_sidebars_with_active_tab();
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let workspace = if let Some(pdf) = existing_pdf {
            pdf.update(cx, |pdf, cx| pdf.enter_reading(cx));
            cx.new(|cx| ReadingWorkspace::with_pdf(&item, pdf, note_path.clone(), window, cx))
        } else {
            cx.new(|cx| {
                ReadingWorkspace::new(&item, pdf_path.clone(), note_path.clone(), window, cx)
            })
        };
        let subscription =
            cx.subscribe(
                &workspace,
                |this, workspace, event: &ReadingEvent, cx| match event {
                    ReadingEvent::Closed => {
                        this.close_tab_for_reading_entity(workspace.entity_id(), cx);
                    }
                    ReadingEvent::SelectionChanged {
                        text,
                        page,
                        title,
                        path,
                    } => this.set_pdf_selection_reference(
                        text.clone(),
                        *page,
                        title.clone(),
                        path.clone(),
                        cx,
                    ),
                    ReadingEvent::AskAi {
                        text,
                        page,
                        title,
                        path,
                    } => this.ask_ai_about_pdf_selection(
                        text.clone(),
                        *page,
                        title.clone(),
                        path.clone(),
                        cx,
                    ),
                    ReadingEvent::OpenTranslateSettings => this.open_translate_tab(cx),
                    ReadingEvent::NoteSaved {
                        item_id,
                        note_path,
                        markdown,
                    } => this.note_saved(*item_id, note_path, markdown, cx),
                    ReadingEvent::NoteError(error) => this.set_status(error.clone(), cx),
                },
            );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Reading {
                item_id,
                pdf: pdf_path,
                note: note_path,
            },
            content: Some(TabContent::Reading {
                entity: workspace,
                _subscription: subscription,
            }),
        });
        self.activate_tab(id);
        self.sync_sidebars_with_active_tab();
        self.search_menu_open = false;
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

    fn close_tabs_after(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_of_tab(id).and_then(|pane_id| self.pane(pane_id)) else {
            return;
        };
        let Some(index) = pane.tabs.iter().position(|tab_id| *tab_id == id) else {
            return;
        };
        let ids = pane.tabs[index + 1..].to_vec();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
        cx.notify();
    }

    fn close_other_tabs(&mut self, keep: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == keep) else {
            return;
        };
        if let PageKind::Item(item_id) = tab.kind {
            self.selected = Some(item_id);
            self.reset_detail_scroll();
        }
        let pane_tabs = self
            .pane_of_tab(keep)
            .and_then(|pane_id| self.pane(pane_id))
            .map(|pane| pane.tabs.clone())
            .unwrap_or_default();
        let ids = pane_tabs
            .into_iter()
            .filter(|id| *id != keep)
            .collect::<Vec<_>>();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
        self.activate_tab(keep);
        self.tab_menu = None;
        cx.notify();
    }

    fn close_all_tabs(&mut self, anchor: u64, window: &mut Window, cx: &mut Context<Self>) {
        // The tab menu only owns one strip: close that pane's tabs and let the
        // pane fold away once it is empty, instead of wiping every pane.
        let ids = self
            .pane_of_tab(anchor)
            .and_then(|pane_id| self.pane(pane_id))
            .map(|pane| pane.tabs.clone())
            .unwrap_or_default();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
        self.tab_menu = None;
        if self.tabs.is_empty() {
            let focus = self.search_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn close_tab_inner(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if self.tabs[index].kind == PageKind::Start {
            // First-run setup is owned by the app; only a successful
            // confirmation removes it.
            return;
        }
        let tab = self.tabs.remove(index);
        if matches!(
            &tab.content,
            Some(TabContent::Pdf { .. }) | Some(TabContent::Reading { .. })
        ) && self.pdf_selection_reference.is_some()
        {
            self.pdf_selection_reference = None;
            self.sync_agent_references(cx);
        }
        if WebPageKind::from_page_kind(&tab.kind) == self.last_web_page {
            self.last_web_page = self
                .tabs
                .iter()
                .rev()
                .find_map(|tab| WebPageKind::from_page_kind(&tab.kind));
        }
        if tab.kind == PageKind::Settings {
            self.settings_open = false;
            self.shortcut_recording = None;
            self.shortcut_error = None;
            self.shortcut_capture = None;
        }
        self.browser_titles.remove(&id);
        match tab.content {
            Some(TabContent::Note { entity, .. }) => {
                entity.update(cx, |workspace, cx| workspace.save(cx));
            }
            Some(TabContent::Reading { entity, .. }) => {
                let note = entity.read(cx).note().clone();
                note.update(cx, |note, cx| note.save(cx));
            }
            Some(TabContent::Graph { .. })
            | Some(TabContent::Stats { .. })
            | Some(TabContent::CitationGraph { .. })
            | Some(TabContent::BibExport { .. })
            | Some(TabContent::Translate { .. })
            | Some(TabContent::FullTranslate { .. })
            | Some(TabContent::Automations { .. })
            | Some(TabContent::AgentConfig { .. })
            | Some(TabContent::Browser { .. })
            | Some(TabContent::BookmarkManager { .. })
            | Some(TabContent::Office { .. })
            | Some(TabContent::Pdf { .. })
            | None => {}
        }
        if self.tab_menu.as_ref().is_some_and(|menu| menu.tab_id == id) {
            self.tab_menu = None;
        }
        // Pane-aware fallback: the tab that slides into the closed slot of the
        // same strip becomes active, and a pane that loses its last tab folds
        // away (the last remaining pane stays as an empty workspace).
        if let Some(pane_id) = self.pane_of_tab(id) {
            let mut next = None;
            if let Some(pane) = self.pane_mut(pane_id) {
                if let Some(position) = pane.tabs.iter().position(|tab_id| *tab_id == id) {
                    pane.tabs.remove(position);
                    next = pane
                        .tabs
                        .get(position)
                        .or_else(|| pane.tabs.get(position.saturating_sub(1)))
                        .copied();
                }
                if pane.active == Some(id) {
                    pane.active = next;
                }
                next = pane.active;
            }
            if self.active_pane == pane_id {
                self.active_tab = next;
            }
            self.prune_empty_pane(pane_id);
            if self.pane_of_tab(id).is_none() && self.active_tab.is_none() {
                self.active_tab = self.pane(self.active_pane).and_then(|pane| pane.active);
            }
            if let Some(item_id) = self.active_tab.and_then(|active| {
                self.tabs
                    .iter()
                    .find(|tab| tab.id == active)
                    .and_then(|tab| match tab.kind {
                        PageKind::Item(item_id) => Some(item_id),
                        _ => None,
                    })
            }) {
                self.selected = Some(item_id);
                self.select_tree_item(item_id, cx);
            }
        }
        self.reconcile_panes();
        self.sync_sidebars_with_active_tab();
        cx.notify();
    }

    fn close_tab_for_note_entity(&mut self, entity_id: gpui::EntityId, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            matches!(
                &tab.content,
                Some(TabContent::Note { entity, .. }) if entity.entity_id() == entity_id
            )
        }) {
            let id = tab.id;
            self.close_tab_inner(id, cx);
        }
    }

    fn close_tab_for_pdf_entity(&mut self, entity_id: gpui::EntityId, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            matches!(
                &tab.content,
                Some(TabContent::Pdf { entity, .. }) if entity.entity_id() == entity_id
            )
        }) {
            let id = tab.id;
            if self.pdf_selection_reference.is_some() {
                self.pdf_selection_reference = None;
                self.sync_agent_references(cx);
            }
            self.close_tab_inner(id, cx);
        }
    }

    /// Apply a note saved by either the note tab or the reading page's Markdown
    /// pane to the in-memory library, then report it in the status bar.
    fn note_saved(
        &mut self,
        item_id: i64,
        note_path: &Path,
        markdown: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self
            .library
            .items
            .iter_mut()
            .find(|item| item.id == item_id)
            && item.note_path.as_deref() == Some(note_path)
            && let Some(note) = item.notes.first_mut()
        {
            note.text = markdown.to_string();
        }
        self.refresh_stats_pages(cx);
        self.set_status(tr!("笔记已保存", "Note saved"), cx);
    }

    fn close_tab_for_reading_entity(&mut self, entity_id: gpui::EntityId, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|tab| {
            matches!(
                &tab.content,
                Some(TabContent::Reading { entity, .. }) if entity.entity_id() == entity_id
            )
        }) {
            let id = tab.id;
            if self.pdf_selection_reference.is_some() {
                self.pdf_selection_reference = None;
                self.sync_agent_references(cx);
            }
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
            PageKind::Start => tr!("开始", "Start").to_string(),
            PageKind::Library => tr!("总览", "Overview").to_string(),
            PageKind::Graph => tr!("双链关系图", "Backlink graph").to_string(),
            PageKind::LibraryStats => tr!("文献库统计", "Library analytics").to_string(),
            PageKind::CitationGraph => tr!("引用关系图", "Citation graph").to_string(),
            PageKind::BibExport => tr!("导出 BibTeX", "Export BibTeX").to_string(),
            PageKind::Translate => tr!("划词翻译", "Selection translation").to_string(),
            PageKind::FullTranslate => tr!("全文翻译", "Full translation").to_string(),
            PageKind::Agent => "Agent".to_string(),
            PageKind::Automations => tr!("自动化任务", "Scheduled automations").to_string(),
            PageKind::AgentConfig => tr!("Agent 配置", "Agent setup").to_string(),
            PageKind::Templates => tr!("模板", "Templates").to_string(),
            PageKind::Prompts => tr!("提示词", "Prompts").to_string(),
            PageKind::Models => tr!("模型", "Models").to_string(),
            PageKind::Skills => tr!("技能", "Skills").to_string(),
            PageKind::Mcp => "MCP".to_string(),
            PageKind::Ccfddl => "ccfddl".to_string(),
            PageKind::Coolpaper => "Papers.cool".to_string(),
            PageKind::HuggingFace => "Hugging Face Daily Papers".to_string(),
            PageKind::PapersWithCode => "paper with code".to_string(),
            PageKind::Scholar => "Google Scholar".to_string(),
            PageKind::Scopus => "Scopus".to_string(),
            PageKind::CvfOpenAccess => "CVF Open Access".to_string(),
            PageKind::Arxiv => "arXiv".to_string(),
            PageKind::OnlineSource(source) => source.name.to_string(),
            PageKind::OnlineSources => tr!("在线文献库", "Online libraries").to_string(),
            PageKind::Browser => self
                .browser_titles
                .get(&tab.id)
                .filter(|title| !title.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| tr!("浏览器", "Browser").to_string()),
            PageKind::BookmarkManager => tr!("书签", "Bookmarks").to_string(),
            PageKind::Settings => tr!("设置", "Settings").to_string(),
            PageKind::Trash => tr!("回收站", "Trash").to_string(),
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
            PageKind::Template(path) => path
                .file_stem()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| tr!("模板", "Template").to_string()),
            PageKind::Image(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| tr!("图片", "Image").to_string()),
            PageKind::Office(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| tr!("文档", "Document").to_string()),
            PageKind::Pdf { path, .. } => path
                .file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| "PDF".to_string()),
            PageKind::Reading { item_id, .. } => self
                .library
                .items
                .iter()
                .find(|item| item.id == *item_id)
                .map(|item| format!("{} · {}", tr!("阅读模式", "Reading"), item.title))
                .unwrap_or_else(|| tr!("阅读模式", "Reading").to_string()),
        }
    }

    fn tab_icon(&self, tab: &Tab) -> &'static str {
        match tab.kind {
            PageKind::Home => "library",
            PageKind::Start => "book-open",
            PageKind::Library => "table",
            PageKind::Graph => "network",
            PageKind::LibraryStats => "columns",
            PageKind::CitationGraph => "network",
            PageKind::BibExport => "download",
            PageKind::Translate => "globe",
            PageKind::FullTranslate => "book-open",
            PageKind::Agent => "sparkles",
            PageKind::Automations => "clock",
            PageKind::AgentConfig => "plug",
            PageKind::Templates => "file-plus",
            PageKind::Prompts => "sparkles",
            PageKind::Models => "sparkles",
            PageKind::Skills => "book-open",
            PageKind::Mcp => "network",
            PageKind::Ccfddl => "globe",
            PageKind::Coolpaper => "newspaper",
            PageKind::HuggingFace => "smile",
            PageKind::PapersWithCode => "code",
            PageKind::Scholar => "search",
            PageKind::Scopus => "globe",
            PageKind::CvfOpenAccess => "book-open",
            PageKind::Arxiv => "file-text",
            PageKind::OnlineSource(source) => source.icon,
            PageKind::OnlineSources => "globe",
            PageKind::Browser => "globe",
            PageKind::BookmarkManager => "star",
            PageKind::Settings => "settings",
            PageKind::Trash => "trash",
            PageKind::Item(_) => "book-open",
            PageKind::Note { .. } => "file-text",
            PageKind::Template(_) => "file-text",
            PageKind::Image(_) => "file",
            PageKind::Office(ref path) => match path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "xlsx" | "xlsm" | "xls" => "table",
                "pptx" | "pptm" | "ppt" => "columns",
                _ => "file-text",
            },
            PageKind::Pdf { .. } => "file-text",
            PageKind::Reading { .. } => "columns",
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
                        this.apply_default_note_template(&summary.folder);
                        let loaded = data::load(&this.library_root);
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

    /// Reload settings that live in the selected workspace. Called whenever the
    /// active library changes, so fonts, columns and agent providers follow the
    /// folder instead of leaking from the previous library.
    fn reload_workspace_preferences(&mut self, cx: &mut Context<Self>) {
        let config = config::load_workspace(&self.library_root);
        self.default_template =
            resolve_default_template(&self.library_root, &config.default_note_template);
        self.ui = config.ui;
        self.sync_config = config.sync;
        self.sync_backend = crate::sync::SyncBackend::from_config(&self.sync_config);
        self.sync_generation = self.sync_generation.wrapping_add(1);
        self.sync_busy = false;
        self.sync_status = None;
        self.sync_error = None;
        self.sync_last_success = None;
        self.sync_last_attempt = 0;

        let sync_config = self.sync_config.clone();
        let secret_saved = |backend: crate::sync::SyncBackend| {
            let settings = config::SyncConfig {
                backend: backend.key().to_string(),
                ..sync_config.clone()
            };
            config::has_sync_secret(&crate::sync::secret_identity(&settings))
        };
        self.sync_repo_input.update(cx, |input, cx| {
            input.replace_content(sync_config.repository.clone(), cx)
        });
        self.sync_webdav_url_input.update(cx, |input, cx| {
            input.replace_content(sync_config.webdav_url.clone(), cx)
        });
        self.sync_webdav_username_input.update(cx, |input, cx| {
            input.replace_content(sync_config.webdav_username.clone(), cx)
        });
        self.sync_s3_endpoint_input.update(cx, |input, cx| {
            input.replace_content(sync_config.s3_endpoint.clone(), cx)
        });
        self.sync_s3_region_input.update(cx, |input, cx| {
            input.replace_content(sync_config.s3_region.clone(), cx)
        });
        self.sync_s3_bucket_input.update(cx, |input, cx| {
            input.replace_content(sync_config.s3_bucket.clone(), cx)
        });
        self.sync_s3_prefix_input.update(cx, |input, cx| {
            input.replace_content(sync_config.s3_prefix.clone(), cx)
        });
        self.sync_s3_access_key_input.update(cx, |input, cx| {
            input.replace_content(sync_config.s3_access_key.clone(), cx)
        });
        self.sync_s3_path_style = sync_config.s3_path_style;

        self.sync_token_input.update(cx, |input, cx| {
            input.replace_content("", cx);
            input.set_placeholder(sync_secret_placeholder(
                crate::sync::SyncBackend::Git,
                secret_saved(crate::sync::SyncBackend::Git),
            ));
        });
        self.sync_webdav_password_input.update(cx, |input, cx| {
            input.replace_content("", cx);
            input.set_placeholder(sync_secret_placeholder(
                crate::sync::SyncBackend::WebDav,
                secret_saved(crate::sync::SyncBackend::WebDav),
            ));
        });
        self.sync_s3_secret_input.update(cx, |input, cx| {
            input.replace_content("", cx);
            input.set_placeholder(sync_secret_placeholder(
                crate::sync::SyncBackend::S3,
                secret_saved(crate::sync::SyncBackend::S3),
            ));
        });

        let identity = crate::sync::secret_identity(&self.sync_config);
        self.sync_secret_saved_identity =
            (!identity.trim().is_empty() && config::has_sync_secret(&identity)).then_some(identity);
        theme::apply_ui_config(&self.ui);
        gpui_component::Theme::change(
            if theme::is_light_mode() {
                gpui_component::ThemeMode::Light
            } else {
                gpui_component::ThemeMode::Dark
            },
            None,
            cx,
        );
        let component_font_size = px(self.ui.ui_font_size);
        gpui_component::Theme::update(cx, |theme| {
            theme.font_size = component_font_size;
        });
        self.columns = load_columns();
        cx.notify();
        self.maybe_auto_sync(cx);
    }

    /// Start the periodic auto-sync loop. The loop only starts a sync when one
    /// is not already running and the configured interval has elapsed.
    fn spawn_sync_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                if this
                    .update(cx, |this, cx| this.maybe_auto_sync(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn draft_sync_settings(&self, cx: &App) -> config::SyncConfig {
        let mut settings = self.sync_config.clone();
        settings.backend = self.sync_backend.key().to_string();
        settings.repository = text_input_value(&self.sync_repo_input, cx);
        settings.webdav_url = text_input_value(&self.sync_webdav_url_input, cx);
        settings.webdav_username = text_input_value(&self.sync_webdav_username_input, cx);
        settings.s3_endpoint = text_input_value(&self.sync_s3_endpoint_input, cx);
        settings.s3_region = text_input_value(&self.sync_s3_region_input, cx);
        settings.s3_bucket = text_input_value(&self.sync_s3_bucket_input, cx);
        settings.s3_prefix = text_input_value(&self.sync_s3_prefix_input, cx);
        settings.s3_access_key = text_input_value(&self.sync_s3_access_key_input, cx);
        settings.s3_path_style = self.sync_s3_path_style;
        settings
    }

    fn selected_sync_secret_input(&self) -> Entity<TextInput> {
        match self.sync_backend {
            crate::sync::SyncBackend::Git => self.sync_token_input.clone(),
            crate::sync::SyncBackend::WebDav => self.sync_webdav_password_input.clone(),
            crate::sync::SyncBackend::S3 => self.sync_s3_secret_input.clone(),
        }
    }

    fn sync_channel_card(
        &self,
        backend: crate::sync::SyncBackend,
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        icon_name: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.sync_backend == backend;
        div()
            .id(id)
            .flex_1()
            .min_w(px(0.))
            .p(px(10.))
            .rounded(px(6.))
            .bg(rgb(if selected {
                theme::colors().selection
            } else {
                theme::colors().panel_alt
            }))
            .border_1()
            .border_color(rgb(if selected {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .cursor_pointer()
            .hover(|style| style.border_color(rgb(theme::colors().accent)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_sync_backend(backend, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon(
                        icon_name,
                        14.,
                        if selected {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(if selected {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(title),
                    )
                    .when(selected, |element| {
                        element.child(ui::icon("check", 12., theme::colors().accent))
                    }),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().muted))
                    .child(subtitle),
            )
    }

    fn sync_input_row(
        &self,
        label: &str,
        icon_name: &'static str,
        input: Entity<TextInput>,
        secret_saved: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(label.to_string()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon(icon_name, 14., theme::colors().muted))
                    .child(
                        div()
                            .h(px(34.))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .px(px(9.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .capture_key_down(cx.listener(
                                |this, event: &KeyDownEvent, window, cx| {
                                    match event.keystroke.key.as_str() {
                                        "enter" | "return" => {
                                            this.save_sync_settings(Some(true), true, cx);
                                            cx.stop_propagation();
                                        }
                                        "escape" => {
                                            this.close_settings(window, cx);
                                            cx.stop_propagation();
                                        }
                                        _ => {}
                                    }
                                },
                            ))
                            .child(input),
                    )
                    .when(secret_saved, |row| {
                        row.child(ui::chip(tr!("已保存", "SAVED"), theme::colors().green))
                            .child(
                                div()
                                    .id("sync-clear-secret")
                                    .h(px(34.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_sync_secret(cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .text_color(rgb(theme::colors().red))
                                            .child(tr!("清除", "Clear")),
                                    ),
                            )
                    }),
            )
    }

    fn refresh_sync_secret_state(&mut self, cx: &mut Context<Self>) {
        let settings = self.draft_sync_settings(cx);
        let identity = crate::sync::secret_identity(&settings);
        let saved = !identity.trim().is_empty() && config::has_sync_secret(&identity);
        self.sync_secret_saved_identity = saved.then_some(identity);
        let backend = self.sync_backend;
        let placeholder = sync_secret_placeholder(backend, saved);
        self.selected_sync_secret_input()
            .update(cx, |input, _cx| input.set_placeholder(placeholder));
    }

    fn set_sync_backend(&mut self, backend: crate::sync::SyncBackend, cx: &mut Context<Self>) {
        if self.sync_backend == backend {
            return;
        }
        self.sync_backend = backend;
        self.sync_error = None;
        self.refresh_sync_secret_state(cx);
        cx.notify();
    }

    fn set_s3_path_style(&mut self, path_style: bool, cx: &mut Context<Self>) {
        if self.sync_s3_path_style == path_style {
            return;
        }
        self.sync_s3_path_style = path_style;
        self.sync_error = None;
        cx.notify();
    }

    fn maybe_auto_sync(&mut self, cx: &mut Context<Self>) {
        if !self.sync_config.enabled || self.sync_busy {
            return;
        }
        if crate::sync::validate_sync_config(&self.sync_config).is_err() {
            return;
        }
        let identity = crate::sync::secret_identity(&self.sync_config);
        if identity.trim().is_empty() || !config::has_sync_secret(&identity) {
            return;
        }
        let interval = u64::from(self.sync_config.interval_minutes.max(1)) * 60;
        let now = unix_now();
        if self.sync_last_attempt != 0 && now.saturating_sub(self.sync_last_attempt) < interval {
            return;
        }
        self.start_sync(false, cx);
    }

    fn save_sync_settings(&mut self, enable: Option<bool>, sync_now: bool, cx: &mut Context<Self>) {
        let mut settings = self.draft_sync_settings(cx);
        if let Some(enable) = enable {
            settings.enabled = enable;
        }
        if settings.interval_minutes == 0 {
            settings.interval_minutes = 15;
        }
        if let Err(error) = crate::sync::validate_sync_config(&settings) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        let identity = crate::sync::secret_identity(&settings);
        let secret_input = self.selected_sync_secret_input();
        let secret = secret_input.read(cx).content().trim().to_string();
        if secret.is_empty() && !config::has_sync_secret(&identity) {
            self.sync_error = Some(
                match self.sync_backend {
                    crate::sync::SyncBackend::Git => {
                        tr!("请输入 GitHub token。", "Enter a GitHub token.")
                    }
                    crate::sync::SyncBackend::WebDav => tr!(
                        "请输入 WebDAV 密码或应用密码。",
                        "Enter the WebDAV password or app password."
                    ),
                    crate::sync::SyncBackend::S3 => tr!(
                        "请输入 S3 Secret Access Key。",
                        "Enter the S3 Secret Access Key."
                    ),
                }
                .to_string(),
            );
            cx.notify();
            return;
        }
        if !secret.is_empty()
            && let Err(error) = config::save_sync_secret(&identity, &secret)
        {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        if let Err(error) = config::save_sync(&settings) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }

        self.sync_config = settings;
        let backend = self.sync_backend;
        let placeholder = sync_secret_placeholder(backend, true);
        secret_input.update(cx, |input, cx| {
            input.replace_content("", cx);
            input.set_placeholder(placeholder);
        });
        self.sync_secret_saved_identity = Some(identity);
        self.sync_error = None;
        if sync_now {
            self.start_sync(true, cx);
        } else {
            self.sync_status = Some(
                if self.sync_config.enabled {
                    tr!("自动同步已开启", "Automatic sync is on")
                } else {
                    tr!("设置已保存", "Settings saved")
                }
                .to_string(),
            );
            cx.notify();
        }
    }

    fn toggle_sync_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled {
            if let Err(error) = crate::sync::validate_sync_config(&self.sync_config) {
                self.sync_error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
            let identity = crate::sync::secret_identity(&self.sync_config);
            if identity.trim().is_empty() || !config::has_sync_secret(&identity) {
                self.sync_error = Some(
                    tr!(
                        "请先保存当前同步渠道的凭据，再开启自动同步。",
                        "Save credentials for the current sync channel before enabling automatic sync."
                    )
                    .to_string(),
                );
                cx.notify();
                return;
            }
        }
        let mut settings = self.sync_config.clone();
        settings.enabled = enabled;
        if let Err(error) = config::save_sync(&settings) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        self.sync_config = settings;
        self.sync_error = None;
        if enabled {
            self.start_sync(false, cx);
        } else {
            self.sync_status = Some(tr!("自动同步已关闭", "Automatic sync is off").to_string());
            cx.notify();
        }
    }

    fn set_sync_interval(&mut self, minutes: u32, cx: &mut Context<Self>) {
        let mut settings = self.sync_config.clone();
        settings.interval_minutes = minutes.max(1);
        if let Err(error) = config::save_sync(&settings) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        self.sync_config = settings;
        self.sync_error = None;
        cx.notify();
    }

    fn clear_sync_secret(&mut self, cx: &mut Context<Self>) {
        let settings = self.draft_sync_settings(cx);
        let identity = crate::sync::secret_identity(&settings);
        if identity.trim().is_empty() {
            return;
        }
        if let Err(error) = config::clear_sync_secret(&identity) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        self.sync_secret_saved_identity = None;
        let backend = self.sync_backend;
        let placeholder = sync_secret_placeholder(backend, false);
        self.selected_sync_secret_input().update(cx, |input, cx| {
            input.replace_content("", cx);
            input.set_placeholder(placeholder);
        });
        let mut settings = self.sync_config.clone();
        settings.enabled = false;
        if let Err(error) = config::save_sync(&settings) {
            self.sync_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        self.sync_config = settings;
        self.sync_error = None;
        self.sync_status = Some(
            tr!(
                "已清除凭据，自动同步已关闭",
                "Credentials cleared; automatic sync is off"
            )
            .to_string(),
        );
        cx.notify();
    }

    fn network_input_config(&self, cx: &App) -> net::NetworkConfig {
        let mut config = self.network.clone();
        config.proxy = self
            .network_proxy_input
            .read(cx)
            .content()
            .trim()
            .to_string();
        config
    }

    fn save_network_proxy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = self.network_input_config(cx);
        if config.proxy.is_empty() {
            config.enabled = false;
        } else if let Err(error) = net::parse_proxy(&config.proxy) {
            self.network_message = Some((false, error));
            cx.notify();
            return;
        }
        if let Err(error) = net::save(&config) {
            self.network_message = Some((false, format!("保存失败：{error:#}")));
            cx.notify();
            return;
        }
        self.network = config;
        self.network_message = Some((
            true,
            tr!("代理设置已保存", "Proxy settings saved").to_string(),
        ));
        self.refresh_web_pages(window, cx);
        cx.notify();
    }

    fn set_network_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = self.network_input_config(cx);
        if enabled {
            if config.proxy.is_empty() {
                self.network_message = Some((
                    false,
                    tr!("请先填写代理地址。", "Enter a proxy address first.").to_string(),
                ));
                cx.notify();
                return;
            }
            if let Err(error) = net::parse_proxy(&config.proxy) {
                self.network_message = Some((false, error));
                cx.notify();
                return;
            }
        }
        config.enabled = enabled;
        if let Err(error) = net::save(&config) {
            self.network_message = Some((false, format!("保存失败：{error:#}")));
            cx.notify();
            return;
        }
        self.network = config;
        self.network_message = Some((
            true,
            if enabled {
                tr!(
                    "代理已启用；各请求类别按下方分流按钮执行。",
                    "Proxy enabled; traffic follows the routing switches below."
                )
            } else {
                tr!(
                    "代理已关闭；所有请求恢复直连。",
                    "Proxy disabled; all requests go direct."
                )
            }
            .to_string(),
        ));
        self.refresh_web_pages(window, cx);
        cx.notify();
    }

    fn set_app_proxy_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut config = self.network_input_config(cx);
        config.app_use_proxy = enabled;
        if let Err(error) = net::save(&config) {
            self.network_message = Some((false, format!("保存失败：{error:#}")));
            cx.notify();
            return;
        }
        self.network = config;
        self.network_message = Some((
            true,
            if enabled {
                tr!(
                    "浏览器页面、网页导入、PDF 下载、同步与翻译将走代理。",
                    "Pages, web imports, PDF downloads, sync and translation will use the proxy."
                )
            } else {
                tr!(
                    "浏览器页面与下载将保持直连。",
                    "Pages and downloads stay direct."
                )
            }
            .to_string(),
        ));
        self.refresh_web_pages(window, cx);
        cx.notify();
    }

    fn set_agent_proxy_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut config = self.network_input_config(cx);
        config.agent_use_proxy = enabled;
        if let Err(error) = net::save(&config) {
            self.network_message = Some((false, format!("保存失败：{error:#}")));
            cx.notify();
            return;
        }
        self.network = config;
        self.network_message = Some((
            true,
            if enabled {
                tr!(
                    "Agent 的模型、MCP 与工具请求将走代理。",
                    "Agent model, MCP and tool requests will use the proxy."
                )
            } else {
                tr!(
                    "Agent 的请求将保持直连，不受代理影响。",
                    "Agent requests stay direct and bypass the proxy."
                )
            }
            .to_string(),
        ));
        cx.notify();
    }

    fn set_update_proxy_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut config = self.network_input_config(cx);
        config.update_use_proxy = enabled;
        if let Err(error) = net::save(&config) {
            self.network_message = Some((false, format!("保存失败：{error:#}")));
            cx.notify();
            return;
        }
        self.network = config;
        self.network_message = Some((
            true,
            if enabled {
                tr!(
                    "软件更新检查与安装包下载将走代理。",
                    "Update checks and installer downloads will use the proxy."
                )
            } else {
                tr!("软件更新将保持直连。", "Software updates stay direct.")
            }
            .to_string(),
        ));
        cx.notify();
    }

    fn import_clash_proxy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match net::import_from_clash() {
            Ok(found) => {
                self.network_proxy_input.update(cx, |input, cx| {
                    input.replace_content(found.proxy.clone(), cx)
                });
                let mut config = self.network.clone();
                config.proxy = found.proxy;
                config.enabled = true;
                if let Err(error) = net::save(&config) {
                    self.network_message = Some((false, format!("保存失败：{error:#}")));
                    cx.notify();
                    return;
                }
                self.network = config;
                let source = found
                    .source
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| found.source.display().to_string());
                let message = if i18n::is_zh() {
                    format!("已从 Clash 导入 {}（{}）", self.network.proxy, source)
                } else {
                    format!("Imported {} from Clash ({})", self.network.proxy, source)
                };
                self.network_message = Some((true, message));
                self.refresh_web_pages(window, cx);
            }
            Err(error) => self.network_message = Some((false, error)),
        }
        cx.notify();
    }

    /// Recreate embedded pages because their proxy is fixed when the native
    /// web view is constructed. Tabs that are not open are created lazily with
    /// the new settings anyway.
    fn refresh_web_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ccfddl_page = None;
        self.ccfddl_error = None;
        self.coolpaper_page = None;
        self.coolpaper_error = None;
        self.huggingface_page = None;
        self.huggingface_error = None;
        self.papers_with_code_page = None;
        self.papers_with_code_error = None;
        self.scholar_page = None;
        self.scholar_error = None;
        self.scopus_page = None;
        self.scopus_error = None;
        self.cvf_page = None;
        self.cvf_error = None;
        self.arxiv_page = None;
        self.arxiv_error = None;
        self.online_pages.clear();
        self.online_errors.clear();
        for kind in [
            WebPageKind::Ccfddl,
            WebPageKind::Coolpaper,
            WebPageKind::HuggingFace,
            WebPageKind::PapersWithCode,
            WebPageKind::Scholar,
            WebPageKind::Scopus,
            WebPageKind::CvfOpenAccess,
            WebPageKind::Arxiv,
        ] {
            let page_kind = match kind {
                WebPageKind::Ccfddl => PageKind::Ccfddl,
                WebPageKind::Coolpaper => PageKind::Coolpaper,
                WebPageKind::HuggingFace => PageKind::HuggingFace,
                WebPageKind::PapersWithCode => PageKind::PapersWithCode,
                WebPageKind::Scholar => PageKind::Scholar,
                WebPageKind::Scopus => PageKind::Scopus,
                WebPageKind::CvfOpenAccess => PageKind::CvfOpenAccess,
                WebPageKind::Arxiv => PageKind::Arxiv,
                WebPageKind::Source(_) => continue,
            };
            if self.tabs.iter().any(|tab| tab.kind == page_kind) {
                self.create_web_page(kind, window, cx);
            }
        }
        for source in online_sources::SOURCES.iter() {
            let kind = WebPageKind::from_source(source);
            if !matches!(kind, WebPageKind::Source(_)) {
                continue;
            }
            let open = self.tabs.iter().any(
                |tab| matches!(&tab.kind, PageKind::OnlineSource(open) if open.id == source.id),
            );
            if open {
                self.create_web_page(kind, window, cx);
            }
        }
    }

    fn start_sync(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.sync_busy {
            if manual {
                self.set_status(tr!("同步正在进行…", "Sync is already running…"), cx);
            }
            return;
        }
        let settings = self.sync_config.clone();
        if let Err(error) = crate::sync::validate_sync_config(&settings) {
            let message = format!("{error:#}");
            self.sync_error = Some(message.clone());
            if manual {
                self.set_status(message, cx);
            } else {
                cx.notify();
            }
            return;
        }
        let identity = crate::sync::secret_identity(&settings);
        let secret = match config::sync_secret(&identity) {
            Ok(Some(secret)) if !secret.trim().is_empty() => secret,
            Ok(_) => {
                let message = match crate::sync::SyncBackend::from_config(&settings) {
                    crate::sync::SyncBackend::Git => {
                        tr!("请先保存 GitHub token。", "Save a GitHub token first.")
                    }
                    crate::sync::SyncBackend::WebDav => {
                        tr!("请先保存 WebDAV 密码。", "Save the WebDAV password first.")
                    }
                    crate::sync::SyncBackend::S3 => tr!(
                        "请先保存 S3 Secret Access Key。",
                        "Save the S3 Secret Access Key first."
                    ),
                }
                .to_string();
                self.sync_error = Some(message.clone());
                if manual {
                    self.set_status(message, cx);
                } else {
                    cx.notify();
                }
                return;
            }
            Err(error) => {
                let message = format!("{error:#}");
                self.sync_error = Some(message.clone());
                if manual {
                    self.set_status(message, cx);
                } else {
                    cx.notify();
                }
                return;
            }
        };
        let root = self.library_root.clone();
        self.sync_busy = true;
        self.sync_error = None;
        self.sync_status = Some(tr!("正在同步…", "Syncing…").to_string());
        self.sync_last_attempt = unix_now();
        self.sync_generation = self.sync_generation.wrapping_add(1);
        let generation = self.sync_generation;
        if manual {
            self.set_status(tr!("正在同步…", "Syncing…"), cx);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        crate::sync::sync_workspace_configured(&root, &settings, &secret)
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                if this.sync_generation != generation {
                    return;
                }
                this.sync_busy = false;
                match result {
                    Ok(outcome) => {
                        this.sync_error = None;
                        this.sync_last_success = Some(unix_now());
                        this.sync_status = Some(outcome.message.clone());
                        if outcome.pulled {
                            if let Err(error) =
                                library_db::reconcile_folder_index(&this.library_root)
                            {
                                this.notice = Some(data::Notice::new(
                                    format!("同步后重建条目索引失败：{error}"),
                                    format!(
                                        "Could not rebuild the entry index after sync: {error}"
                                    ),
                                ));
                            }
                            this.reload_silent(cx);
                        }
                        if manual {
                            this.set_status(
                                format!(
                                    "{}{}",
                                    tr!("同步完成：", "Sync finished: "),
                                    outcome.message
                                ),
                                cx,
                            );
                        } else {
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        this.sync_error = Some(message.clone());
                        this.sync_status = None;
                        if manual {
                            this.set_status(
                                format!("{}{}", tr!("同步失败：", "Sync failed: "), message),
                                cx,
                            );
                        } else {
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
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
        let root = config::normalize_library_root(&PathBuf::from(raw));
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
                self.notice = None;
                self.library = library;
                self.library_root = root;
                ensure_default_templates(&self.library_root);
                let root_text = self.library_root.display().to_string();
                self.settings_path_input
                    .update(cx, |input, cx| input.replace_content(root_text, cx));
                self.reload_workspace_preferences(cx);
                self.template_rename = None;
                self.prompt_edit = None;
                self.tree_dirty = true;
                self.onboarding = false;
                self.onboarding_error = None;
                self.query.clear();
                self.filter = ViewFilter::All;
                self.expanded_dirs.clear();
                self.expanded_dirs.insert(self.library_root.clone());
                self.expanded_item = None;
                let items = self.library_root.join("items");
                if items.is_dir() {
                    self.expanded_dirs.insert(items.clone());
                }
                self.selected_dir = items;
                self.refilter(cx);
                // The start page has no close affordance of its own; finishing
                // setup removes it and leaves the user in the library.
                self.tabs.retain(|tab| tab.kind != PageKind::Start);
                self.ensure_library_tab(cx);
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

    /// First-run workspace page. It lives inside the normal shell, is created
    /// only by the app, and disappears as soon as the library is configured.
    fn render_start_page(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let focused = self
            .onboarding_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let error = self.onboarding_error.clone();
        let mut card = div()
            .w_full()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_4()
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
                                    .text_size(theme::ui_text(20.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("开始", "Start")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "先选择书库的存储路径，确认后即可开始使用。",
                                        "Choose where your library lives, then confirm to start."
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .line_height(theme::ui_text(16.))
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
                            .capture_key_down(cx.listener(
                                |this, event: &KeyDownEvent, window, cx| {
                                    if event.keystroke.key == "enter" {
                                        this.create_library(window, cx);
                                        cx.stop_propagation();
                                    }
                                },
                            ))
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
                                    .text_size(theme::ui_text(11.))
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
                            .child(ui::icon("check", 14., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("确认", "Confirm")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "已有书库时直接选择原文件夹即可；确认后此页自动关闭。",
                                "Choose an existing library folder to reopen it; this page closes after confirmation."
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
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().red))
                            .child(error),
                    ),
            );
        }
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt(px(4.))
                .child(ui::section_label(tr!("文件夹结构", "FOLDER LAYOUT")))
                .child(
                    div()
                        .text_size(theme::ui_text(10.))
                        .line_height(theme::ui_text(16.))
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
            .flex_col()
            .bg(rgb(theme::colors().bg))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .text_size(theme::ui_text(13.))
            .child(
                div()
                    .id("start-page-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .p(px(28.))
                    .child(card),
            )
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        // The titlebar search is global and no longer filters the overview.
        self.filtered = self.library.filtered_indices(&self.filter, "", self.sort);
        if !self.tag_filter.is_empty() {
            self.filtered.retain(|index| {
                let item = &self.library.items[*index];
                self.tag_filter
                    .iter()
                    .all(|tag| item.tags.iter().any(|item_tag| item_tag == tag))
            });
        }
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
        self.rebuild_search_index();
        self.search_menu_open = true;
        self.search_result_index = 0;
        self.open_top_menu = None;
        let handle = self.search_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Rebuild the in-memory search catalogue from the loaded library. Entry
    /// names, PDF filenames and Markdown note names/contents all live here, so
    /// typing never has to hit the filesystem on every keystroke.
    fn rebuild_search_index(&mut self) {
        let mut docs = Vec::new();
        for item in &self.library.items {
            let mut item_haystack = format!(
                "{} {} {} {}",
                item.title,
                item.creator_summary(12),
                item.year_label(),
                item.publication
            );
            item_haystack.push(' ');
            item_haystack.push_str(&item.tags.join(" "));
            docs.push(SearchDoc {
                item_id: item.id,
                kind: SearchDocKind::Item,
                title: item.title.clone(),
                subtitle: format!("{} · {}", item.creator_summary(2), item.year_label()),
                haystack: item_haystack.to_lowercase(),
                content: None,
                path: None,
            });

            for attachment in &item.attachments {
                let Some(path) = attachment.path.as_ref() else {
                    continue;
                };
                let file_name = attachment.file_name();
                let extension = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default();
                if attachment.content_type.contains("pdf") || extension.eq_ignore_ascii_case("pdf")
                {
                    docs.push(SearchDoc {
                        item_id: item.id,
                        kind: SearchDocKind::Pdf,
                        title: file_name.clone(),
                        subtitle: item.title.clone(),
                        haystack: format!("{file_name} {}", attachment.title).to_lowercase(),
                        content: None,
                        path: Some(path.clone()),
                    });
                }
            }

            let mut seen_notes = HashSet::new();
            for note in &item.notes {
                let Some(path) = note.path.as_ref() else {
                    continue;
                };
                let is_markdown = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
                if !is_markdown || !seen_notes.insert(path.clone()) {
                    continue;
                }
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&note.title)
                    .to_string();
                docs.push(SearchDoc {
                    item_id: item.id,
                    kind: SearchDocKind::Note,
                    title: file_name.clone(),
                    subtitle: item.title.clone(),
                    haystack: format!("{file_name} {} {}", note.title, note.text).to_lowercase(),
                    content: Some(note.text.clone()),
                    path: Some(path.clone()),
                });
            }

            // notes.md may be the primary note and is not duplicated as an
            // attachment. Markdown files added beside the item folder are
            // attachments, so index their content as well.
            for attachment in &item.attachments {
                let Some(path) = attachment.path.as_ref() else {
                    continue;
                };
                let is_markdown = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
                if !is_markdown || !seen_notes.insert(path.clone()) {
                    continue;
                }
                let text = fs::read_to_string(path).unwrap_or_default();
                let file_name = attachment.file_name();
                docs.push(SearchDoc {
                    item_id: item.id,
                    kind: SearchDocKind::Note,
                    title: file_name.clone(),
                    subtitle: item.title.clone(),
                    haystack: format!("{file_name} {} {text}", attachment.title).to_lowercase(),
                    content: Some(text),
                    path: Some(path.clone()),
                });
            }
        }
        self.search_docs = docs;
    }

    fn search_tokens(query: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut quoted = false;
        for character in query.chars() {
            match character {
                '"' => {
                    if quoted {
                        if !current.trim().is_empty() {
                            tokens.push(current.trim().to_lowercase());
                        }
                        current.clear();
                    }
                    quoted = !quoted;
                }
                character if character.is_whitespace() && !quoted => {
                    if !current.trim().is_empty() {
                        tokens.push(current.trim().to_lowercase());
                    }
                    current.clear();
                }
                character => current.push(character),
            }
        }
        if !current.trim().is_empty() {
            tokens.push(current.trim().to_lowercase());
        }
        tokens
    }

    fn search_snippet(text: &str, tokens: &[String]) -> Option<String> {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let lower = normalized.to_lowercase();
        let byte_position = tokens.iter().filter_map(|token| lower.find(token)).min()?;
        let character_position = lower[..byte_position].chars().count();
        let characters: Vec<char> = normalized.chars().collect();
        let start = character_position.saturating_sub(32);
        let end = (character_position + 96).min(characters.len());
        let mut snippet: String = characters[start..end].iter().collect();
        if start > 0 {
            snippet.insert(0, '…');
        }
        if end < characters.len() {
            snippet.push('…');
        }
        Some(snippet)
    }

    fn search_hits(&self) -> Vec<SearchHit> {
        let tokens = Self::search_tokens(&self.query);
        if tokens.is_empty() {
            return Vec::new();
        }
        let phrase = tokens.join(" ");
        let mut hits = Vec::new();
        for doc in &self.search_docs {
            if !tokens.iter().all(|token| doc.haystack.contains(token)) {
                continue;
            }
            let title = doc.title.to_lowercase();
            let mut score = match doc.kind {
                SearchDocKind::Item => 40.0,
                SearchDocKind::Note => 25.0,
                SearchDocKind::Pdf => 10.0,
            };
            if title == phrase {
                score += 600.0;
            } else if title.starts_with(&phrase) {
                score += 350.0;
            } else if title.contains(&phrase) {
                score += 220.0;
            }
            for token in &tokens {
                if title.contains(token.as_str()) {
                    score += 120.0;
                    score += (title.matches(token.as_str()).count().min(4) as f64) * 25.0;
                } else {
                    score += 30.0;
                }
                if let Some(position) = doc.haystack.find(token) {
                    let closeness = 1.0 - position as f64 / doc.haystack.len().max(1) as f64;
                    score += closeness * 15.0;
                }
            }
            let snippet = if doc.kind == SearchDocKind::Note {
                doc.content
                    .as_deref()
                    .and_then(|content| Self::search_snippet(content, &tokens))
            } else {
                None
            };
            hits.push(SearchHit {
                item_id: doc.item_id,
                kind: doc.kind,
                title: doc.title.clone(),
                subtitle: doc.subtitle.clone(),
                snippet,
                path: doc.path.clone(),
                score,
            });
        }
        hits.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });
        hits.truncate(80);
        hits
    }

    fn move_search_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.search_menu_open {
            return;
        }
        let count = self.search_hits().len();
        if count == 0 {
            return;
        }
        let current = self.search_result_index.min(count - 1) as isize;
        let next = (current + delta).clamp(0, count as isize - 1) as usize;
        if next != self.search_result_index {
            self.search_result_index = next;
            cx.notify();
        }
    }

    fn open_search_hit(&mut self, hit: SearchHit, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(hit.item_id);
        self.select_tree_item(hit.item_id, cx);
        self.query.clear();
        self.search_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.search_menu_open = false;
        self.search_result_index = 0;
        match hit.kind {
            SearchDocKind::Item => self.open_item_tab(hit.item_id, cx),
            SearchDocKind::Pdf => {
                if let Some(path) = hit.path {
                    self.open_pdf_path(hit.item_id, path, window, cx);
                } else {
                    self.open_item_tab(hit.item_id, cx);
                }
            }
            SearchDocKind::Note => {
                if let Some(path) = hit.path {
                    self.open_note_path(hit.item_id, path, window, cx);
                } else {
                    self.open_item_tab(hit.item_id, cx);
                }
            }
        }
    }

    fn confirm_search_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.search_menu_open {
            return false;
        }
        let hits = self.search_hits();
        let Some(hit) = hits
            .get(self.search_result_index.min(hits.len().saturating_sub(1)))
            .cloned()
        else {
            return false;
        };
        self.open_search_hit(hit, window, cx);
        true
    }

    /// Stable color per tag. Sorting the live tag list means slots are
    /// reallocated as tags disappear and no two tags share a color while the
    /// palette lasts.
    fn tag_color_for(&self, tag: &str) -> u32 {
        let mut names: Vec<&str> = self
            .library
            .tags
            .iter()
            .map(|count| count.name.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        let index = names
            .iter()
            .position(|name| *name == tag)
            .unwrap_or_default();
        theme::TAG_PALETTE[index % theme::TAG_PALETTE.len()]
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
                Some(tr!("请输入条目标题。", "Enter a title for the entry.").to_string());
            cx.notify();
            return;
        }
        let root = self.library_root.clone();
        let parent = self.creation_parent();
        let result = data::library_db::create_manual_item_in(&root, &parent, &title);
        match result {
            Ok((key, folder)) => {
                self.apply_default_note_template(&folder);
                let loaded = data::load(&self.library_root);
                self.library = loaded.library;
                self.notice = loaded.notice;
                self.tree_dirty = true;
                self.expanded_dirs.insert(parent.clone());
                self.selected_dir = parent;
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

    fn open_fs_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.creation_parent();
        let input = cx.new(|cx| TextInput::with_content(tr!("文件夹名称", "Folder name"), "", cx));
        let focus = input.read(cx).focus_handle(cx);
        self.fs_dialog = Some(FsDialog {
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
        let result = fs::create_dir_all(&target);
        match result {
            Ok(()) => {
                self.expanded_dirs.insert(parent.clone());
                self.tree_dirty = true;
                self.selected_dir = target.clone();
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
        let loaded = data::load(&self.library_root);
        self.library = loaded.library;
        self.notice = loaded.notice;
        self.search_docs.clear();
        self.tree_dirty = true;
        if let ViewFilter::Collection(id) = self.filter {
            if self.library.collection(id).is_none() {
                self.filter = ViewFilter::All;
            }
        }
        self.refilter(cx);
        self.refresh_stats_pages(cx);
        self.refresh_citation_graph_pages(cx);
        self.refresh_bib_export_pages(cx);
        self.update_bibtex_auto_export();
        self.load_trash(cx);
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

    /// Coalesce bursts of library mutations (for example a batch import) into
    /// one reload so the UI thread is not re-reading the whole database for
    /// every added paper.
    fn schedule_reload(&mut self, cx: &mut Context<Self>) {
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.reload_generation == generation {
                    this.reload_silent(cx);
                }
            });
        })
        .detach();
    }

    /// Refresh the in-memory library after an agent mutation without replacing
    /// the status line the agent is using for progress.
    fn reload_silent(&mut self, cx: &mut Context<Self>) {
        let loaded = data::load(&self.library_root);
        self.library = loaded.library;
        self.notice = loaded.notice;
        self.search_docs.clear();
        self.tree_dirty = true;
        if let ViewFilter::Collection(id) = self.filter {
            if self.library.collection(id).is_none() {
                self.filter = ViewFilter::All;
            }
        }
        self.refilter(cx);
        self.refresh_stats_pages(cx);
        self.refresh_citation_graph_pages(cx);
        self.refresh_bib_export_pages(cx);
        self.update_bibtex_auto_export();
        self.load_trash(cx);
    }

    fn load_trash(&mut self, cx: &mut Context<Self>) {
        match trash::load_entries(&self.library_root) {
            Ok(entries) => {
                self.trash_entries = entries;
                self.trash_error = None;
                if let Some(pending) = self.trash_pending_delete.as_deref()
                    && !self.trash_entries.iter().any(|entry| entry.id == pending)
                {
                    self.trash_pending_delete = None;
                }
            }
            Err(error) => {
                self.trash_entries.clear();
                self.trash_error = Some(format!("{error:#}"));
            }
        }
        cx.notify();
    }

    /// One scheduler tick. Claims at most one due plan or manual run, skips
    /// windows missed during sleep/shutdown, and hands the work to the Agent
    /// panel only when it is idle. The panel is the single execution runtime,
    /// so runs are serialized instead of opening hidden transcripts.
    fn tick_automation_scheduler(&mut self, agent: &Entity<AgentPanel>, cx: &mut Context<Self>) {
        let root = self.library_root.clone();
        let now = automation::now_ms();
        if agent.read(cx).is_busy() {
            if let Some((automation_id, _, automation::Trigger::Manual)) =
                agent.read(cx).active_automation()
            {
                let _ = automation::touch_manual_claim(&root, &automation_id);
            }
            return;
        }
        for _ in 0..4 {
            let claimed = match automation::claim_due(&root, now, 1) {
                Ok(claimed) => claimed,
                Err(error) => {
                    eprintln!("automation scheduler: {error:#}");
                    return;
                }
            };
            let Some(item) = claimed.into_iter().next() else {
                break;
            };
            let scheduled_at = automation::resolve_scheduled_at(&item, now);
            let is_retry = item.dispatch_attempts > 0;
            let missed = !is_retry
                && item
                    .next_run_at
                    .is_some_and(|next| next <= now - automation::MISFIRE_GRACE_MS);
            let run_id = automation::schedule_run_id(&item.automation_id, scheduled_at);
            if missed {
                let next_run_at = if item.is_one_shot() {
                    None
                } else {
                    automation::next_run_for(&item, now)
                };
                let _ = automation::skip_and_reschedule(
                    &root,
                    &item.automation_id,
                    &run_id,
                    scheduled_at,
                    "computer_asleep_or_app_not_running",
                    next_run_at,
                    item.is_one_shot(),
                );
                continue;
            }
            let request = AutomationRunRequest {
                automation_id: item.automation_id.clone(),
                run_id: run_id.clone(),
                title: item.title.clone(),
                prompt: item.prompt.clone(),
                target_conversation_id: item.target_conversation().map(str::to_string),
                model_selection: item.model_selection.clone(),
                mode: item.mode,
                trigger: automation::Trigger::Schedule,
            };
            let queued = agent.update(cx, |panel, cx| panel.queue_automation(request, cx));
            let Some(session_id) = queued else {
                let _ = automation::release_claim(&root, &item.automation_id);
                return;
            };
            let run = automation::AutomationRun {
                run_id: run_id.clone(),
                automation_id: item.automation_id.clone(),
                scheduled_at: Some(scheduled_at),
                trigger: automation::Trigger::Schedule,
                model_selection: item.model_selection.clone(),
                dispatch_status: automation::RunDispatchStatus::Claimed,
                attempts: 0,
                created_at: now,
                updated_at: now,
                ..automation::AutomationRun::default()
            };
            let _ = automation::upsert_run_claimed(&root, &run);
            let _ = automation::mark_run_dispatch(
                &root,
                &run_id,
                automation::RunDispatchStatus::Dispatched,
                Some(&session_id),
                None,
            );
            let next_run_at = automation::next_run_for(&item, now);
            let _ = automation::mark_dispatched(&root, &item.automation_id, now, next_run_at);
            self.open_agent_tab(cx);
            cx.notify();
            return;
        }
        let claimed_manual = match automation::claim_manual_run(&root, now) {
            Ok(claimed) => claimed,
            Err(error) => {
                eprintln!("automation scheduler: {error:#}");
                return;
            }
        };
        let Some((item, run)) = claimed_manual else {
            return;
        };
        let request = AutomationRunRequest {
            automation_id: item.automation_id.clone(),
            run_id: run.run_id.clone(),
            title: item.title.clone(),
            prompt: item.prompt.clone(),
            target_conversation_id: item.target_conversation().map(str::to_string),
            model_selection: run
                .model_selection
                .clone()
                .or_else(|| item.model_selection.clone()),
            mode: item.mode,
            trigger: automation::Trigger::Manual,
        };
        let queued = agent.update(cx, |panel, cx| panel.queue_automation(request, cx));
        let Some(session_id) = queued else {
            let _ = automation::release_manual_run_claim(&root, &item.automation_id, &run.run_id);
            return;
        };
        let _ = automation::mark_manual_run_dispatched(&root, &run.run_id, Some(&session_id), now);
        self.open_agent_tab(cx);
        cx.notify();
    }

    fn open_trash_tab(&mut self, cx: &mut Context<Self>) {
        self.purge_expired_trash(cx);
        self.load_trash(cx);
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Trash) {
            self.activate_tab(tab.id);
            self.search_menu_open = false;
            cx.notify();
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            kind: PageKind::Trash,
            content: None,
        });
        self.activate_tab(id);
        self.search_menu_open = false;
        self.trash_pending_delete = None;
        self.trash_confirm_empty = false;
        cx.notify();
    }

    fn restore_trash_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self
            .trash_entries
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
        else {
            return;
        };
        match trash::restore(&self.library_root, id) {
            Ok(_) => {
                self.trash_pending_delete = None;
                self.trash_confirm_empty = false;
                self.reload_silent(cx);
                if let Some(key) = entry.item_key.as_deref()
                    && let Some(item) = self.library.items.iter().find(|item| item.key == key)
                {
                    self.selected = Some(item.id);
                    self.select_tree_item(item.id, cx);
                }
                self.set_status(
                    tr!(
                        format!("已从回收站恢复「{}」", entry.name),
                        format!("Restored “{}” from Trash", entry.name)
                    ),
                    cx,
                );
            }
            Err(error) => {
                self.load_trash(cx);
                self.trash_error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn permanently_delete_trash_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self
            .trash_entries
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
        else {
            return;
        };
        match trash::permanently_delete(&self.library_root, id) {
            Ok(_) => {
                self.trash_pending_delete = None;
                self.load_trash(cx);
                self.set_status(
                    tr!(
                        format!("已永久删除「{}」", entry.name),
                        format!("Permanently deleted “{}”", entry.name)
                    ),
                    cx,
                );
            }
            Err(error) => {
                self.trash_error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn empty_trash(&mut self, cx: &mut Context<Self>) {
        match trash::empty(&self.library_root) {
            Ok(removed) => {
                self.trash_confirm_empty = false;
                self.trash_pending_delete = None;
                self.load_trash(cx);
                self.set_status(
                    tr!(
                        format!("已永久删除回收站中的 {removed} 项"),
                        format!("Permanently deleted {removed} trash items")
                    ),
                    cx,
                );
            }
            Err(error) => {
                self.trash_error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn purge_expired_trash(&mut self, cx: &mut Context<Self>) {
        match trash::purge_expired(&self.library_root) {
            Ok(removed) if !removed.is_empty() => {
                self.load_trash(cx);
                self.set_status(
                    tr!(
                        format!("已自动永久删除 {} 个超过 7 天的回收站项目", removed.len()),
                        format!(
                            "Automatically purged {} trash items older than 7 days",
                            removed.len()
                        )
                    ),
                    cx,
                );
            }
            Ok(_) => {}
            Err(error) => {
                self.trash_error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn spawn_trash_cleanup_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60 * 60))
                    .await;
                if this
                    .update(cx, |this, cx| this.purge_expired_trash(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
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

    fn set_theme(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let choice = theme::set_theme(id);
        self.ui.theme = choice.id.to_string();
        gpui_component::Theme::change(
            if choice.light {
                gpui_component::ThemeMode::Light
            } else {
                gpui_component::ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        apply_windows_titlebar_theme(window);
        if let Err(error) = config::save_ui(&self.ui) {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        } else {
            self.set_status(
                tr!(
                    format!("已切换到 {} 主题", choice.name()),
                    format!("Switched to {} theme", choice.name())
                ),
                cx,
            );
        }
        cx.notify();
    }

    fn toggle_theme_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(theme::toggle_theme_id(), window, cx);
    }

    fn set_language(&mut self, lang: i18n::Lang, window: &mut Window, cx: &mut Context<Self>) {
        i18n::set_lang(lang);
        self.ui.language = lang.code().to_string();
        let save_error = config::save_ui(&self.ui).err();
        #[cfg(target_os = "macos")]
        install_macos_menu(cx);
        self.agent
            .update(cx, |agent, cx| agent.refresh_language(window, cx));
        self.search_input.update(cx, |input, cx| {
            input.set_placeholder("");
            cx.notify();
        });
        self.import_input.update(cx, |input, cx| {
            input.set_placeholder(tr!("arXiv ID、DOI 或链接", "arXiv ID, DOI or URL"));
            cx.notify();
        });
        self.new_item_input.update(cx, |input, cx| {
            input.set_placeholder(tr!("条目标题", "Entry title"));
            cx.notify();
        });
        self.settings_path_input.update(cx, |input, cx| {
            input.set_placeholder(tr!("书库文件夹路径", "Library folder path"));
            cx.notify();
        });
        let web_inputs = self.web_url_inputs.values().cloned().collect::<Vec<_>>();
        for input in web_inputs {
            input.update(cx, |input, cx| {
                input.set_placeholder(tr!("输入网址", "Enter a URL"));
                cx.notify();
            });
        }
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
        if let Some(error) = save_error {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        } else {
            self.set_status(lang.native().to_string(), cx);
        }
        cx.notify();
    }

    fn toggle_language_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_language(i18n::lang().next(), window, cx);
    }

    fn choose_ui_font(&mut self, family: &str, cx: &mut Context<Self>) {
        self.ui.font_family = family.to_string();
        theme::set_ui_font(family);
        if let Err(error) = config::save_ui(&self.ui) {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        }
        cx.notify();
    }

    fn adjust_ui_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.ui.ui_font_size = (self.ui.ui_font_size + delta)
            .clamp(theme::UI_FONT_MIN, theme::UI_FONT_MAX)
            .round();
        theme::set_ui_font_size(self.ui.ui_font_size);
        let component_font_size = px(self.ui.ui_font_size);
        gpui_component::Theme::update(cx, |theme| {
            theme.font_size = component_font_size;
        });
        if let Err(error) = config::save_ui(&self.ui) {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        }
        cx.notify();
    }

    fn adjust_reading_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.ui.font_size = (self.ui.font_size + delta).clamp(11.0, 24.0);
        theme::set_reading_typography(self.ui.font_size, self.ui.line_height);
        if let Err(error) = config::save_ui(&self.ui) {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        }
        cx.notify();
    }

    fn adjust_line_height(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.ui.line_height = ((self.ui.line_height + delta) * 10.0).round() / 10.0;
        self.ui.line_height = self.ui.line_height.clamp(1.2, 2.4);
        theme::set_reading_typography(self.ui.font_size, self.ui.line_height);
        if let Err(error) = config::save_ui(&self.ui) {
            self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
        }
        cx.notify();
    }

    fn start_field_edit(
        &mut self,
        item_id: i64,
        field: EditField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.library.items.iter().find(|item| item.id == item_id) else {
            return;
        };
        let value = field_value(item, field);
        let placeholder = field_label(field);
        let weak = cx.weak_entity();
        let submit = weak.clone();
        let input = if field == EditField::Tags {
            let add = weak.clone();
            let input = cx.new(|cx| {
                TextInput::with_content(tr!("输入标签后回车", "Type a tag and press Enter"), "", cx)
                    .on_submit(move |_, app| {
                        let _ = add.update(app, |this, cx| this.add_tag_from_input(cx));
                    })
            });
            FieldInput::Tags {
                input,
                tags: item.tags.clone(),
            }
        } else if field == EditField::Abstract || field == EditField::Authors {
            let value = value.clone();
            FieldInput::Multi(cx.new(|cx| TextareaState::new(window, cx).default_value(value)))
        } else {
            FieldInput::Single(cx.new(|cx| {
                TextInput::with_content(placeholder, &value, cx).on_submit(move |_, app| {
                    let _ = submit.update(app, |this, cx| this.submit_field_edit(cx));
                })
            }))
        };
        let focus = match &input {
            FieldInput::Single(input) => Some(input.read(cx).focus_handle(cx)),
            FieldInput::Multi(input) => Some(input.read(cx).focus_handle(cx)),
            FieldInput::Tags { input, .. } => Some(input.read(cx).focus_handle(cx)),
        };
        self.field_editor = Some(FieldEditor {
            item_id,
            field,
            input,
        });
        if field != EditField::ItemType {
            if let Some(focus) = focus {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    fn add_tag_from_input(&mut self, cx: &mut Context<Self>) {
        let Some(FieldEditor {
            input: FieldInput::Tags { input, .. },
            ..
        }) = &self.field_editor
        else {
            return;
        };
        let input = input.clone();
        let text = input.read(cx).content().trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Some(FieldEditor {
            input: FieldInput::Tags { tags, .. },
            ..
        }) = &mut self.field_editor
        {
            if !tags.iter().any(|tag| tag == &text) {
                tags.push(text);
            }
        }
        input.update(cx, |input, cx| input.replace_content("", cx));
        cx.notify();
    }

    fn toggle_editor_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        let Some(FieldEditor {
            input: FieldInput::Tags { tags, .. },
            ..
        }) = &mut self.field_editor
        else {
            return;
        };
        if let Some(index) = tags.iter().position(|current| current == &tag) {
            tags.remove(index);
        } else {
            tags.push(tag);
        }
        cx.notify();
    }

    fn cancel_field_edit(&mut self, cx: &mut Context<Self>) {
        self.field_editor = None;
        cx.notify();
    }

    /// Leaving the editor saves it, matching the check button. A tag that was
    /// typed but not confirmed with Enter is kept as part of the edit.
    fn submit_field_edit_on_blur(&mut self, cx: &mut Context<Self>) {
        let pending_tag = self.field_editor.as_ref().and_then(|editor| {
            let FieldInput::Tags { input, .. } = &editor.input else {
                return None;
            };
            let text = input.read(cx).content().trim().to_string();
            (!text.is_empty()).then(|| (input.clone(), text))
        });
        if let Some((input, text)) = pending_tag {
            if let Some(FieldEditor {
                input: FieldInput::Tags { tags, .. },
                ..
            }) = &mut self.field_editor
                && !tags.iter().any(|tag| tag == &text)
            {
                tags.push(text);
            }
            input.update(cx, |input, cx| input.replace_content("", cx));
        }
        self.submit_field_edit(cx);
    }

    fn submit_field_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.field_editor.take() else {
            return;
        };
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == editor.item_id)
            .cloned()
        else {
            return;
        };
        let current = library_db::ItemFields::from_item(&item);
        let mut fields = current.clone();
        match &editor.input {
            FieldInput::Single(input) => {
                let value = input.read(cx).content().to_string();
                apply_field(&mut fields, editor.field, &value);
            }
            FieldInput::Multi(input) => {
                let value = input.read(cx).value().to_string();
                apply_field(&mut fields, editor.field, &value);
            }
            FieldInput::Tags { tags, .. } => {
                fields.tags = tags.clone();
            }
        }
        if fields == current {
            cx.notify();
            return;
        }
        self.save_item_fields(editor.item_id, fields, cx);
    }

    fn save_item_fields(
        &mut self,
        item_id: i64,
        fields: library_db::ItemFields,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        match library_db::update_item(&self.library_root, item_id, &item.key, &fields) {
            Ok(()) => {
                self.selected = Some(item_id);
                self.reload(cx);
                self.set_status(tr!("条目信息已保存", "Item metadata saved"), cx);
            }
            Err(error) => {
                self.set_status(format!("{}: {error:#}", tr!("保存失败", "Save failed")), cx);
            }
        }
    }

    fn open_metadata_fetch(&mut self, item_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.library.items.iter().find(|item| item.id == item_id) else {
            return;
        };
        let seed = if !item.doi.is_empty() {
            item.doi.clone()
        } else if !item.url.is_empty() {
            item.url.clone()
        } else {
            String::new()
        };
        let weak = cx.weak_entity();
        let submit = weak.clone();
        let cancel = weak.clone();
        let input = cx.new(|cx| {
            TextInput::with_content(
                tr!("arXiv ID、DOI 或链接", "arXiv ID, DOI or URL"),
                &seed,
                cx,
            )
            .on_submit(move |_, app| {
                let _ = submit.update(app, |this, cx| this.submit_metadata_fetch(cx));
            })
            .on_cancel(move |_, app| {
                let _ = cancel.update_in(app, |this, window, cx| {
                    this.close_metadata_fetch(window, cx);
                });
            })
        });
        let focus = input.read(cx).focus_handle(cx);
        self.metadata_fetch = Some(MetadataFetch {
            item_id,
            input,
            busy: false,
            error: None,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_metadata_fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.metadata_fetch.as_ref().is_some_and(|fetch| fetch.busy) {
            return;
        }
        self.metadata_fetch = None;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn submit_metadata_fetch(&mut self, cx: &mut Context<Self>) {
        let Some(fetch) = self.metadata_fetch.as_mut() else {
            return;
        };
        if fetch.busy {
            return;
        }
        let identifier = fetch.input.read(cx).content().trim().to_string();
        if identifier.is_empty() {
            fetch.error = Some(
                tr!(
                    "请输入 arXiv ID、DOI 或链接。",
                    "Enter an arXiv ID, DOI or URL."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        let item_id = fetch.item_id;
        fetch.busy = true;
        fetch.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { data::import::fetch_metadata(&identifier) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(fetch) = this.metadata_fetch.as_mut() {
                    fetch.busy = false;
                    if let Err(error) = &result {
                        fetch.error = Some(format!("{error:#}"));
                    }
                }
                if let Ok(metadata) = result {
                    let Some(item) = this
                        .library
                        .items
                        .iter()
                        .find(|item| item.id == item_id)
                        .cloned()
                    else {
                        return;
                    };
                    let mut fields = library_db::ItemFields::from_item(&item);
                    fields.item_type = metadata.item_type;
                    fields.title = metadata.title;
                    fields.creators = metadata.creators;
                    fields.date = metadata.date;
                    fields.publication = metadata.publication;
                    fields.volume = metadata.volume;
                    fields.issue = metadata.issue;
                    fields.pages = metadata.pages;
                    fields.doi = metadata.doi;
                    fields.url = metadata.url;
                    fields.publisher = metadata.publisher;
                    fields.abstract_note = metadata.abstract_note;
                    if !metadata.tags.is_empty() {
                        fields.tags = metadata.tags;
                    }
                    this.metadata_fetch = None;
                    this.save_item_fields(item_id, fields, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create_item_note(&mut self, item_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let path = next_markdown_path(&item.folder);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(error) = fs::write(&path, format!("# {}\n\n", item.title)) {
            self.set_status(format!("{}: {error}", tr!("创建失败", "Create failed")), cx);
            return;
        }
        self.reload(cx);
        self.open_note_path(item_id, path, window, cx);
    }

    /// Translate every source PDF in an item folder with YouyaTranslate and
    /// write bilingual/translated PDFs next to the originals.
    fn start_full_translation(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if self
            .pdf_translation
            .get(&item_id)
            .is_some_and(PdfTranslationJob::active)
        {
            return;
        }
        let settings = config::load().full_translate;
        if let Err(error) = pdf_full_translate::validate(&settings) {
            self.set_status(format!("{error:#}"), cx);
            self.open_full_translate_tab(cx);
            self.show_full_translate_youya(cx);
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
        let pdfs = scan_item_files(&item.folder)
            .into_iter()
            .filter(|path| pdf_translate::is_source_pdf(path))
            .collect::<Vec<_>>();
        if pdfs.is_empty() {
            self.set_status(
                tr!(
                    "这个文件夹中没有可翻译的 PDF",
                    "No PDFs to translate in this folder"
                ),
                cx,
            );
            return;
        }
        let generation = self
            .pdf_translation
            .get(&item_id)
            .map(|job| job.generation)
            .unwrap_or(0)
            .wrapping_add(1);
        let file_count = pdfs.len();
        self.pdf_translation.insert(
            item_id,
            PdfTranslationJob {
                engine: PdfTranslationEngine::YouyaYi,
                generation,
                file_index: 1,
                file_count,
                phase: PdfTranslationPhase::Preparing,
                error: None,
            },
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            macro_rules! fail {
                ($message:expr) => {{
                    let _ = this.update(cx, |this, cx| {
                        this.fail_pdf_translation(item_id, generation, $message, cx);
                    });
                    return;
                }};
            }
            let mut first_output: Option<PathBuf> = None;
            for (index, pdf) in pdfs.iter().enumerate() {
                let file_index = index + 1;
                macro_rules! set_phase {
                    ($phase:expr) => {
                        if this
                            .update(cx, |this, cx| {
                                this.set_pdf_translation_phase(
                                    item_id, generation, file_index, file_count, $phase, cx,
                                );
                            })
                            .is_err()
                        {
                            return;
                        }
                    };
                }
                let page_count = cx
                    .background_executor()
                    .spawn({
                        let pdf = pdf.clone();
                        async move { pdf::page_count(&pdf) }
                    })
                    .await;
                let page_count = match page_count {
                    Ok(count) => count,
                    Err(error) => fail!(format!("{error:#}")),
                };
                if page_count == 0 {
                    fail!(tr!("PDF 没有页面", "The PDF has no pages").to_string());
                }
                let mut pages = Vec::with_capacity(page_count);
                for page in 0..page_count {
                    set_phase!(PdfTranslationPhase::TranslatingPage {
                        page: page + 1,
                        total: page_count,
                    });
                    let source = cx
                        .background_executor()
                        .spawn({
                            let pdf = pdf.clone();
                            async move { pdf::page_markdown(&pdf, page) }
                        })
                        .await;
                    let source = match source {
                        Ok(text) => text,
                        Err(error) => fail!(format!("{error:#}")),
                    };
                    if source.trim().is_empty() {
                        pages.push(pdf_full_translate::PageTranslation {
                            page,
                            source,
                            translated: String::new(),
                            skipped: false,
                        });
                        continue;
                    }
                    if settings.skip_references && pdf_full_translate::is_references_page(&source) {
                        pages.push(pdf_full_translate::PageTranslation {
                            page,
                            source,
                            translated: String::new(),
                            skipped: true,
                        });
                        continue;
                    }
                    let translated = cx
                        .background_executor()
                        .spawn({
                            let settings = settings.clone();
                            let source = source.clone();
                            async move { pdf_full_translate::translate_page(&settings, &source) }
                        })
                        .await;
                    let translated = match translated {
                        Ok(text) => text,
                        Err(error) => fail!(format!("{error:#}")),
                    };
                    pages.push(pdf_full_translate::PageTranslation {
                        page,
                        source,
                        translated,
                        skipped: false,
                    });
                }
                set_phase!(PdfTranslationPhase::Rendering);
                let outputs = cx
                    .background_executor()
                    .spawn({
                        let pdf = pdf.clone();
                        let pages = pages.clone();
                        let settings = settings.clone();
                        async move { pdf_full_translate::write_outputs(&pdf, &pages, &settings) }
                    })
                    .await;
                let outputs = match outputs {
                    Ok(outputs) => outputs,
                    Err(error) => fail!(format!("{error:#}")),
                };
                if first_output.is_none() {
                    first_output = outputs.bilingual.clone().or(outputs.mono.clone());
                }
            }
            let open_path = if settings.auto_open {
                first_output.clone()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.finish_pdf_translation(item_id, generation, file_count, cx);
                if let Some(path) = open_path {
                    this.pending_pdf_open = Some((item_id, path));
                }
                this.reload_silent(cx);
            });
        })
        .detach();
    }

    /// Send every source PDF in the item folder through CocoTranslate's cloud
    /// pipeline, then save the bilingual and/or translated-only result.
    fn start_coco_translation(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if self
            .pdf_translation
            .get(&item_id)
            .is_some_and(PdfTranslationJob::active)
        {
            return;
        }
        let settings = config::load().full_translate;
        let Some(client) = (match coco_translate::Client::from_stored() {
            Ok(client) => client,
            Err(error) => {
                self.set_status(format!("{error:#}"), cx);
                self.open_full_translate_tab(cx);
                self.show_full_translate_coco(cx);
                return;
            }
        }) else {
            self.set_status(
                tr!(
                    "请先在「工具 → 全文翻译 → 椰子翻译」登录账号",
                    "Sign in to CocoTranslate first under Tools → Full translation → CocoTranslate"
                ),
                cx,
            );
            self.open_full_translate_tab(cx);
            self.show_full_translate_coco(cx);
            return;
        };
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        let pdfs = scan_item_files(&item.folder)
            .into_iter()
            .filter(|path| pdf_translate::is_source_pdf(path))
            .collect::<Vec<_>>();
        if pdfs.is_empty() {
            self.set_status(
                tr!(
                    "这个文件夹中没有可翻译的 PDF",
                    "No PDFs to translate in this folder"
                ),
                cx,
            );
            return;
        }
        let generation = self
            .pdf_translation
            .get(&item_id)
            .map(|job| job.generation)
            .unwrap_or(0)
            .wrapping_add(1);
        let file_count = pdfs.len();
        self.pdf_translation.insert(
            item_id,
            PdfTranslationJob {
                engine: PdfTranslationEngine::Coco,
                generation,
                file_index: 1,
                file_count,
                phase: PdfTranslationPhase::Preparing,
                error: None,
            },
        );
        cx.notify();
        let folder = item.folder.clone();
        cx.spawn(async move |this, cx| {
            macro_rules! fail {
                ($message:expr) => {{
                    let _ = this.update(cx, |this, cx| {
                        this.fail_pdf_translation(item_id, generation, $message, cx);
                    });
                    return;
                }};
            }
            // Blocking API calls move the client into the background thread and
            // back, so a token refresh made during one call is kept for the next.
            macro_rules! blocking {
                ($client:ident, $body:expr) => {{
                    let (returned, result) = cx
                        .background_executor()
                        .spawn(async move {
                            let mut client = $client;
                            let result = $body(&mut client);
                            (client, result)
                        })
                        .await;
                    $client = returned;
                    result
                }};
            }

            let mut client = client;
            let model = if settings.coco_model.trim().is_empty() {
                let plans = blocking!(client, |client: &mut coco_translate::Client| client
                    .fetch_plans());
                match plans {
                    Ok(plans) => plans.default_model(),
                    Err(error) => fail!(format!("{error:#}")),
                }
            } else {
                settings.coco_model.trim().to_string()
            };
            let mut first_output: Option<PathBuf> = None;

            for (index, pdf) in pdfs.iter().enumerate() {
                let file_index = index + 1;
                macro_rules! set_phase {
                    ($phase:expr) => {
                        if this
                            .update(cx, |this, cx| {
                                this.set_pdf_translation_phase(
                                    item_id, generation, file_index, file_count, $phase, cx,
                                );
                            })
                            .is_err()
                        {
                            return;
                        }
                    };
                }
                let source_name = pdf
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("paper.pdf")
                    .to_string();
                let page_count = cx
                    .background_executor()
                    .spawn({
                        let pdf = pdf.clone();
                        async move { pdf::page_count(&pdf) }
                    })
                    .await;
                let page_count = match page_count {
                    Ok(count) => count,
                    Err(error) => fail!(format!("{error:#}")),
                };
                if let Err(error) = coco_translate::validate_pages(page_count) {
                    fail!(format!("{error:#}"));
                }
                let bytes = cx
                    .background_executor()
                    .spawn({
                        let pdf = pdf.clone();
                        async move { fs::read(&pdf) }
                    })
                    .await;
                let bytes = match bytes {
                    Ok(bytes) => bytes,
                    Err(error) => fail!(format!("{error:#}")),
                };
                if bytes.len() > coco_translate::MAX_UPLOAD_BYTES {
                    fail!(
                        tr!(
                            format!(
                                "PDF 超过椰子翻译的 {} MB 大小限制",
                                coco_translate::MAX_UPLOAD_BYTES / (1024 * 1024)
                            ),
                            format!(
                                "The PDF exceeds CocoTranslate's {} MB limit",
                                coco_translate::MAX_UPLOAD_BYTES / (1024 * 1024)
                            )
                        )
                        .to_string()
                    );
                }

                set_phase!(PdfTranslationPhase::Uploading);
                let upload_name = source_name.clone();
                let uploaded = blocking!(client, |client: &mut coco_translate::Client| client
                    .upload(&upload_name, &bytes));
                let object_key = match uploaded {
                    Ok(key) => key,
                    Err(error) => fail!(format!("{error:#}")),
                };

                let task_source_name = source_name.clone();
                let task_target = settings.coco_target_lang.clone();
                let task_model = model.clone();
                let task_output = settings.coco_output.clone();
                let task = blocking!(client, |client: &mut coco_translate::Client| {
                    client.create_task(
                        &object_key,
                        &task_source_name,
                        &task_target,
                        &task_model,
                        &task_output,
                    )
                });
                let task = match task {
                    Ok(task) => task,
                    Err(error) => fail!(format!("{error:#}")),
                };
                let task_id = task.id.clone();
                set_phase!(match task.queue_position {
                    Some(queue) if queue.position > 0 => PdfTranslationPhase::Queued {
                        position: queue.position as u64,
                        total: queue.total_waiting as u64,
                    },
                    _ => PdfTranslationPhase::Translating { percent: 0 },
                });

                let deadline = std::time::Instant::now() + Duration::from_secs(60 * 60);
                let completed = loop {
                    if std::time::Instant::now() >= deadline {
                        fail!(
                            tr!("等待翻译结果超时", "Timed out waiting for the translation")
                                .to_string()
                        );
                    }
                    let poll_task_id = task_id.clone();
                    let status = blocking!(client, |client: &mut coco_translate::Client| client
                        .get_task(&poll_task_id));
                    match status {
                        Ok(task) => match task.status.as_str() {
                            "PENDING" => {
                                let phase = match task.queue_position {
                                    Some(queue) => PdfTranslationPhase::Queued {
                                        position: queue.position as u64,
                                        total: queue.total_waiting as u64,
                                    },
                                    None => PdfTranslationPhase::Queued {
                                        position: 0,
                                        total: 0,
                                    },
                                };
                                set_phase!(phase);
                            }
                            "TRANSLATING" => {
                                set_phase!(PdfTranslationPhase::Translating {
                                    percent: task.progress_percent(),
                                });
                            }
                            "COMPLETED" => break task,
                            "FAILED" => fail!(coco_task_failure(
                                task.error_code.as_deref().unwrap_or_default()
                            )),
                            "CANCELLED" => {
                                fail!(
                                    tr!("椰子翻译任务已取消", "CocoTranslate task was cancelled")
                                        .to_string()
                                )
                            }
                            _ => {}
                        },
                        Err(error) => fail!(format!("{error:#}")),
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(2500))
                        .await;
                };
                let _ = completed;

                set_phase!(PdfTranslationPhase::Downloading);
                let destination = pdf
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| folder.clone());
                let modes: &[&str] = match settings.coco_output.as_str() {
                    "dual" => &["dual"],
                    "mono" => &["mono"],
                    _ => &["dual", "mono"],
                };
                for mode in modes {
                    let download_task_id = task_id.clone();
                    let download_destination = destination.clone();
                    let download_source_name = source_name.clone();
                    let downloaded =
                        blocking!(client, |client: &mut coco_translate::Client| client
                            .download(
                                &download_task_id,
                                mode,
                                &download_destination,
                                &download_source_name
                            ));
                    match downloaded {
                        Ok(path) => {
                            if first_output.is_none() {
                                first_output = Some(path);
                            }
                        }
                        Err(error) => fail!(format!("{error:#}")),
                    }
                }
            }

            let open_path = if settings.coco_auto_open {
                first_output.clone()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.finish_pdf_translation(item_id, generation, file_count, cx);
                if let Some(path) = open_path {
                    this.pending_pdf_open = Some((item_id, path));
                }
                this.reload_silent(cx);
            });
        })
        .detach();
    }

    /// Send every source PDF in the item folder through the free
    /// pdftranslator.org guest pipeline, one at a time, and save the English
    /// and bilingual results next to each paper.
    fn start_pdf_translation(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if self
            .pdf_translation
            .get(&item_id)
            .is_some_and(PdfTranslationJob::active)
        {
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
        let pdfs = scan_item_files(&item.folder)
            .into_iter()
            .filter(|path| pdf_translate::is_source_pdf(path))
            .collect::<Vec<_>>();
        if pdfs.is_empty() {
            self.set_status(
                tr!(
                    "这个文件夹中没有可翻译的 PDF",
                    "No PDFs to translate in this folder"
                ),
                cx,
            );
            return;
        }
        let generation = self
            .pdf_translation
            .get(&item_id)
            .map(|job| job.generation)
            .unwrap_or(0)
            .wrapping_add(1);
        let file_count = pdfs.len();
        self.pdf_translation.insert(
            item_id,
            PdfTranslationJob {
                engine: PdfTranslationEngine::PdfTranslator,
                generation,
                file_index: 1,
                file_count,
                phase: PdfTranslationPhase::Uploading,
                error: None,
            },
        );
        cx.notify();
        let folder = item.folder.clone();
        cx.spawn(async move |this, cx| {
            // Every blocking step below is followed by either a live phase
            // update or a terminal failure, so the pipeline reads top to bottom.
            macro_rules! fail {
                ($message:expr) => {{
                    let _ = this.update(cx, |this, cx| {
                        this.fail_pdf_translation(item_id, generation, $message, cx);
                    });
                    return;
                }};
            }

            let client = cx
                .background_executor()
                .spawn(async { pdf_translate::Client::new() })
                .await;
            let client = match client {
                Ok(client) => client,
                Err(error) => fail!(format!("{error:#}")),
            };

            for (index, pdf) in pdfs.iter().enumerate() {
                let file_index = index + 1;
                macro_rules! set_phase {
                    ($phase:expr) => {
                        if this
                            .update(cx, |this, cx| {
                                this.set_pdf_translation_phase(
                                    item_id, generation, file_index, file_count, $phase, cx,
                                );
                            })
                            .is_err()
                        {
                            return;
                        }
                    };
                }
                set_phase!(PdfTranslationPhase::Uploading);
                let uploaded = cx
                    .background_executor()
                    .spawn({
                        let client = client.clone();
                        let pdf = pdf.clone();
                        async move { client.upload(&pdf) }
                    })
                    .await;
                let uploaded = match uploaded {
                    Ok(uploaded) => uploaded,
                    Err(error) => fail!(format!("{error:#}")),
                };

                set_phase!(PdfTranslationPhase::Inspecting);
                let inspected = cx
                    .background_executor()
                    .spawn({
                        let client = client.clone();
                        let upload_id = uploaded.upload_id;
                        async move { client.inspect(&upload_id) }
                    })
                    .await;
                let inspected = match inspected {
                    Ok(inspected) => inspected,
                    Err(error) => fail!(format!("{error:#}")),
                };

                let submitted = cx
                    .background_executor()
                    .spawn({
                        let client = client.clone();
                        let inspection_id = inspected.inspection_id;
                        async move { client.submit(&inspection_id) }
                    })
                    .await;
                let submitted = match submitted {
                    Ok(submitted) => submitted,
                    Err(error) => {
                        if let Some(quota) = pdf_translate::quota_exceeded(&error) {
                            let quota = quota.clone();
                            let _ = this.update(cx, |this, cx| {
                                this.quota_exhausted_pdf_translation(
                                    item_id, generation, quota, cx,
                                );
                            });
                            return;
                        }
                        fail!(format!("{error:#}"))
                    }
                };
                set_phase!(match submitted.queue_position {
                    Some(position) if position > 0 => PdfTranslationPhase::Queued {
                        position,
                        total: submitted.queue_length.unwrap_or(0),
                    },
                    _ => PdfTranslationPhase::Translating { percent: 0 },
                });

                let deadline = std::time::Instant::now() + Duration::from_secs(60 * 60);
                let mut transient_errors = 0u32;
                let completed = loop {
                    if std::time::Instant::now() >= deadline {
                        fail!(
                            tr!("等待翻译结果超时", "Timed out waiting for the translation")
                                .to_string()
                        );
                    }
                    let status = cx
                        .background_executor()
                        .spawn({
                            let client = client.clone();
                            let task_id = submitted.task_id.clone();
                            async move { client.status(&task_id) }
                        })
                        .await;
                    match status {
                        Ok(status) => {
                            transient_errors = 0;
                            match status.status.as_str() {
                                "pending" => {
                                    let phase = match status.queue() {
                                        Some((position, total)) => {
                                            PdfTranslationPhase::Queued { position, total }
                                        }
                                        None => PdfTranslationPhase::Queued {
                                            position: 0,
                                            total: 0,
                                        },
                                    };
                                    set_phase!(phase);
                                }
                                "processing" => {
                                    set_phase!(PdfTranslationPhase::Translating {
                                        percent: status.progress_percent(),
                                    });
                                }
                                "completed" => break status,
                                "failed" | "cancelled" => fail!(status.failure_message()),
                                _ => {}
                            }
                        }
                        Err(error) => {
                            transient_errors += 1;
                            if transient_errors >= 5 {
                                fail!(format!("{error:#}"));
                            }
                        }
                    }
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                };

                set_phase!(PdfTranslationPhase::Downloading);
                let Some(result) = completed.result.clone() else {
                    fail!(
                        tr!(
                            "翻译完成但没有下载地址",
                            "Translation finished without a download link"
                        )
                        .to_string()
                    );
                };
                let destination = pdf
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| folder.clone());
                let source_name = pdf
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("paper.pdf")
                    .to_string();
                let downloaded = cx
                    .background_executor()
                    .spawn({
                        let client = client.clone();
                        async move { client.download(&result, &destination, &source_name) }
                    })
                    .await;
                if let Err(error) = downloaded {
                    fail!(format!("{error:#}"));
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.finish_pdf_translation(item_id, generation, file_count, cx);
            });
        })
        .detach();
    }

    fn set_pdf_translation_phase(
        &mut self,
        item_id: i64,
        generation: u64,
        file_index: usize,
        file_count: usize,
        phase: PdfTranslationPhase,
        cx: &mut Context<Self>,
    ) {
        if let Some(job) = self.pdf_translation.get_mut(&item_id)
            && job.generation == generation
        {
            job.file_index = file_index;
            job.file_count = file_count;
            job.phase = phase;
            job.error = None;
            cx.notify();
        }
    }

    fn quota_exhausted_pdf_translation(
        &mut self,
        item_id: i64,
        generation: u64,
        quota: pdf_translate::QuotaExceeded,
        cx: &mut Context<Self>,
    ) {
        let detail = if quota.page_count > quota.free_pages {
            tr!(
                format!(
                    "pdftranslator 每月免费 {} 页，本月额度已用完；下月重置。本文件 {} 页，超出 {} 页需 {} 积分，可改用「有鸭译」。",
                    quota.free_pages,
                    quota.page_count,
                    quota.page_count.saturating_sub(quota.free_pages),
                    quota.required_credits
                ),
                format!(
                    "pdftranslator offers {} free pages per month and this month's allowance is used up; it resets next month. This file has {} pages; the extra {} pages need {} credits. Try YouyaTranslate instead.",
                    quota.free_pages,
                    quota.page_count,
                    quota.page_count.saturating_sub(quota.free_pages),
                    quota.required_credits
                )
            )
        } else {
            tr!(
                format!(
                    "pdftranslator 每月免费 {} 页，本月额度已用完；下月重置。本文件 {} 页未超出免费页数，但本月免费额度已用尽，可改用「有鸭译」。",
                    quota.free_pages, quota.page_count
                ),
                format!(
                    "pdftranslator offers {} free pages per month and this month's allowance is used up; it resets next month. This file has {} pages, within the free allowance, but no free pages remain this month. Try YouyaTranslate instead.",
                    quota.free_pages, quota.page_count
                )
            )
        }
        .to_string();
        let mut updated = false;
        if let Some(job) = self.pdf_translation.get_mut(&item_id)
            && job.generation == generation
        {
            job.phase = PdfTranslationPhase::QuotaExhausted;
            job.error = Some(detail.clone());
            updated = true;
        }
        if updated {
            self.set_status(
                tr!(
                    format!("本月额度已用完：{detail}"),
                    format!("Monthly quota used up: {detail}")
                ),
                cx,
            );
            cx.notify();
        }
    }

    fn fail_pdf_translation(
        &mut self,
        item_id: i64,
        generation: u64,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let mut updated = false;
        let mut engine = PdfTranslationEngine::PdfTranslator;
        if let Some(job) = self.pdf_translation.get_mut(&item_id)
            && job.generation == generation
        {
            engine = job.engine;
            job.phase = PdfTranslationPhase::Failed;
            job.error = Some(message.clone());
            updated = true;
        }
        if updated {
            let prefix = match engine {
                PdfTranslationEngine::YouyaYi => {
                    tr!("全文翻译失败", "Full translation failed")
                }
                PdfTranslationEngine::Coco => {
                    tr!("椰子翻译失败", "CocoTranslate failed")
                }
                PdfTranslationEngine::PdfTranslator => {
                    tr!("PDF 翻译失败", "PDF translation failed")
                }
            };
            self.set_status(format!("{prefix}：{message}"), cx);
        }
    }

    fn finish_pdf_translation(
        &mut self,
        item_id: i64,
        generation: u64,
        file_count: usize,
        cx: &mut Context<Self>,
    ) {
        let mut finished = false;
        let mut engine = PdfTranslationEngine::PdfTranslator;
        if let Some(job) = self.pdf_translation.get_mut(&item_id)
            && job.generation == generation
        {
            engine = job.engine;
            job.phase = PdfTranslationPhase::Done;
            job.error = None;
            finished = true;
        }
        if finished {
            let message = if engine == PdfTranslationEngine::YouyaYi {
                if file_count > 1 {
                    tr!(
                        format!("有鸭译完成：已生成 {file_count} 个 PDF 的双语/纯译版本"),
                        format!(
                            "YouyaTranslate finished: bilingual/translated PDFs for {file_count} files"
                        )
                    )
                } else {
                    tr!(
                        "有鸭译完成：双语对照与纯译文 PDF 已保存",
                        "YouyaTranslate finished: bilingual and translated PDFs were saved"
                    )
                    .to_string()
                }
            } else if engine == PdfTranslationEngine::Coco {
                if file_count > 1 {
                    tr!(
                        format!("椰子翻译完成：已生成 {file_count} 个 PDF 的译文"),
                        format!("CocoTranslate finished: translated PDFs for {file_count} files")
                    )
                } else {
                    tr!(
                        "椰子翻译完成：双语对照 / 纯译文 PDF 已保存",
                        "CocoTranslate finished: bilingual and translated-only PDFs were saved"
                    )
                    .to_string()
                }
            } else if file_count > 1 {
                tr!(
                    format!("已翻译 {file_count} 个 PDF，英文版与中英对照版已保存"),
                    format!(
                        "Translated {file_count} PDFs and saved the English and bilingual versions"
                    )
                )
            } else {
                tr!(
                    "PDF 翻译完成，英文版与中英对照版已保存",
                    "PDF translated; the English and bilingual versions were saved"
                )
                .to_string()
            };
            self.set_status(message, cx);
        }
    }

    fn request_delete(&mut self, pending: PendingDelete, cx: &mut Context<Self>) {
        self.pending_delete = Some(pending);
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete = None;
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_delete.take() else {
            return;
        };
        // Deleting a regular folder also removes every entry nested in it.
        let nested_item_ids = if pending.is_dir && pending.item_id.is_none() {
            self.library
                .items
                .iter()
                .filter(|item| item.folder.starts_with(&pending.path))
                .map(|item| item.id)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let result = if let (Some(item_id), Some(key)) = (pending.item_id, &pending.item_key) {
            library_db::trash_item(&self.library_root, item_id, key).map(|_| ())
        } else {
            let kind = if pending.is_dir {
                trash::TrashKind::Folder
            } else {
                trash::TrashKind::File
            };
            trash::move_to_trash(&self.library_root, &pending.path, kind, None, None).map(|_| ())
        };
        if let Err(error) = result {
            self.set_status(format!("{error:#}"), cx);
            cx.notify();
            return;
        }
        if pending.item_id.is_none() {
            if let (Some(key), Some(folder)) = (&pending.item_key, &pending.item_folder) {
                let relative = pending
                    .path
                    .strip_prefix(folder)
                    .unwrap_or(&pending.path)
                    .display()
                    .to_string();
                let _ = library_db::remove_file_record(&self.library_root, key, &relative);
            }
        }
        // Deleting a regular folder also deletes every entry folder nested in
        // it. Rebuild the index so the overview drops those entries too.
        if pending.item_id.is_none() && pending.is_dir {
            if let Err(error) = library_db::reconcile_folder_index(&self.library_root) {
                self.set_status(format!("{error:#}"), cx);
            }
        }
        if let Some(item_id) = pending.item_id {
            self.close_tabs_for_item(item_id, cx);
        }
        for item_id in nested_item_ids {
            self.close_tabs_for_item(item_id, cx);
        }
        self.close_tabs_for_path(&pending.path, cx);
        self.reload(cx);
        self.set_status(tr!("已移入回收站", "Moved to Trash"), cx);
    }

    fn close_tabs_for_item(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| match &tab.kind {
                PageKind::Item(id) => *id == item_id,
                PageKind::Note { item_id: id, .. } | PageKind::Pdf { item_id: id, .. } => {
                    *id == item_id
                }
                _ => false,
            })
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
    }

    fn close_tabs_for_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| match &tab.kind {
                PageKind::Note { path: open, .. } | PageKind::Pdf { path: open, .. } => {
                    open == path || open.starts_with(path)
                }
                PageKind::Template(open) => open == path || open.starts_with(path),
                _ => false,
            })
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
    }

    /// Entries are leaves: create new entries/folders in the selected regular
    /// folder, but never inside an entry folder or one of its attachments.
    fn creation_parent(&self) -> PathBuf {
        let items = self.library_root.join("items");
        let candidate = if self.selected_dir.is_dir() {
            self.selected_dir.clone()
        } else {
            items.clone()
        };
        if !candidate.starts_with(&items) {
            return items;
        }
        let mut cursor = Some(candidate.as_path());
        while let Some(path) = cursor {
            if path == items {
                return items;
            }
            if path.join("metadata.json").is_file() {
                return path
                    .parent()
                    .filter(|parent| parent.starts_with(&items))
                    .unwrap_or(&items)
                    .to_path_buf();
            }
            cursor = path.parent();
        }
        candidate
    }

    fn target_inside_entry(&self, target: &Path) -> bool {
        let items = self.library_root.join("items");
        let mut cursor = Some(target);
        while let Some(path) = cursor {
            if path == items || !path.starts_with(&items) {
                return false;
            }
            if path.join("metadata.json").is_file() {
                return true;
            }
            cursor = path.parent();
        }
        false
    }

    fn detach_file_record(&self, path: &Path) {
        let Some(item) = self
            .library
            .items
            .iter()
            .filter(|item| path.starts_with(&item.folder))
            .max_by_key(|item| item.folder.as_os_str().len())
        else {
            return;
        };
        let Ok(relative) = path.strip_prefix(&item.folder) else {
            return;
        };
        let _ = library_db::remove_file_record(
            &self.library_root,
            &item.key,
            &relative.to_string_lossy(),
        );
    }

    fn start_inline_create(
        &mut self,
        kind: InlineKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.template_rename = None;
        let parent = match kind {
            InlineKind::NewItem | InlineKind::NewFolder => self.creation_parent(),
            InlineKind::Rename => return,
        };
        let placeholder = match kind {
            InlineKind::NewItem => tr!("条目标题", "Entry title"),
            InlineKind::NewFolder => tr!("文件夹名称", "Folder name"),
            InlineKind::Rename => tr!("新名称", "New name"),
        };
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let focus = input.read(cx).focus_handle(cx);
        self.expanded_dirs.insert(parent.clone());
        self.inline_edit = Some(InlineEdit {
            parent,
            path: None,
            kind,
            input,
        });
        self.tree_menu = None;
        self.tree_dirty = true;
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_inline_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.template_rename = None;
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            return;
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_string();
        let input = cx.new(|cx| TextInput::with_content(tr!("新名称", "New name"), &name, cx));
        let focus = input.read(cx).focus_handle(cx);
        self.expanded_dirs.insert(parent.clone());
        self.inline_edit = Some(InlineEdit {
            parent,
            path: Some(path),
            kind: InlineKind::Rename,
            input,
        });
        self.tree_menu = None;
        self.tree_dirty = true;
        window.focus(&focus, cx);
        cx.notify();
    }

    fn cancel_inline_edit(&mut self, cx: &mut Context<Self>) {
        self.inline_edit = None;
        // Rebuild immediately so the uniform list never sees a stale inline
        // row (which has zero height once the editor is gone) as its first item.
        self.rebuild_tree_rows();
        self.tree_dirty = false;
        cx.notify();
    }

    /// Losing mouse focus commits the inline name, matching the check button.
    /// An empty name has nothing to save, so it quietly exits instead.
    fn commit_inline_edit_on_blur(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self
            .inline_edit
            .as_ref()
            .map(|edit| edit.input.read(cx).content().trim().to_string())
        else {
            return;
        };
        if name.is_empty() {
            self.cancel_inline_edit(cx);
        } else {
            self.commit_inline_edit(cx);
        }
    }

    /// Choose the template that new items copy into their notes. Clicking the
    /// template that is already the default clears the choice.
    fn toggle_default_template(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let next = if self.default_template.as_ref() == Some(&path) {
            None
        } else {
            Some(path)
        };
        let stored = next
            .as_ref()
            .and_then(|path| workspace_relative(&self.library_root, path));
        if next.is_some() && stored.is_none() {
            self.set_status(
                tr!(
                    "模板必须位于书库的 templates 文件夹。",
                    "The template must live in the library's templates folder."
                ),
                cx,
            );
            return;
        }
        match config::save_default_note_template(&self.library_root, stored.as_deref()) {
            Ok(()) => {
                let message = if next.is_some() {
                    tr!("已设为默认模板", "Default template set")
                } else {
                    tr!("已取消默认模板", "Default template cleared")
                };
                self.default_template = next;
                self.set_status(message, cx);
            }
            Err(error) => self.set_status(format!("{error}"), cx),
        }
        cx.notify();
    }

    /// Copy the chosen template over the skeleton note of a freshly created
    /// item. The template is written verbatim: placeholders are not filled.
    fn apply_default_note_template(&self, item_folder: &Path) -> bool {
        let Some(template) = self.default_template.as_ref() else {
            return false;
        };
        let Ok(content) = fs::read_to_string(template) else {
            return false;
        };
        fs::write(item_folder.join("notes.md"), content).is_ok()
    }

    fn start_template_rename(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_string();
        let weak = cx.weak_entity();
        let submit = weak.clone();
        let cancel = weak.clone();
        let input = cx.new(|cx| {
            TextInput::with_content(tr!("模板文件名", "Template file name"), &name, cx)
                .on_submit(move |_, app| {
                    let _ = submit.update(app, |this, cx| this.commit_template_rename(cx));
                })
                .on_cancel(move |_, app| {
                    let _ = cancel.update(app, |this, cx| this.cancel_template_rename(cx));
                })
        });
        let focus = input.read(cx).focus_handle(cx);
        self.inline_edit = None;
        self.tree_dirty = true;
        self.template_rename = Some(TemplateRename { path, input });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn cancel_template_rename(&mut self, cx: &mut Context<Self>) {
        self.template_rename = None;
        cx.notify();
    }

    fn commit_template_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.template_rename.as_ref() else {
            return;
        };
        let old_path = rename.path.clone();
        let raw = rename.input.read(cx).content().trim().to_string();
        if raw.is_empty() {
            self.set_status(tr!("请输入名称。", "Enter a name."), cx);
            return;
        }
        if raw
            .chars()
            .any(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            self.set_status(
                tr!(
                    "名称不能包含路径分隔符或特殊字符。",
                    "The name cannot contain a path separator or special characters."
                ),
                cx,
            );
            return;
        }
        let file_name = if raw.to_ascii_lowercase().ends_with(".md") {
            raw
        } else if Path::new(&raw).extension().is_some() {
            self.set_status(
                tr!(
                    "模板文件名需要以 .md 结尾。",
                    "Template names must end in .md."
                ),
                cx,
            );
            return;
        } else {
            format!("{raw}.md")
        };
        if file_name.starts_with('.') {
            self.set_status(
                tr!("请输入可见的文件名。", "Enter a visible file name."),
                cx,
            );
            return;
        }
        let parent = old_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.library_root.join("templates"));
        let new_path = parent.join(&file_name);
        if new_path == old_path {
            self.template_rename = None;
            cx.notify();
            return;
        }
        if new_path.exists() {
            self.set_status(
                tr!(
                    "同名文件或文件夹已存在。",
                    "A file or folder with this name already exists."
                ),
                cx,
            );
            return;
        }
        self.close_tabs_for_path(&old_path, cx);
        if let Err(error) = fs::rename(&old_path, &new_path) {
            self.set_status(format!("{error}"), cx);
            return;
        }
        self.template_rename = None;
        if self
            .default_template
            .as_ref()
            .is_some_and(|path| path == &old_path)
        {
            self.default_template = Some(new_path.clone());
            if let Some(relative) = workspace_relative(&self.library_root, &new_path)
                && let Err(error) =
                    config::save_default_note_template(&self.library_root, Some(&relative))
            {
                self.set_status(format!("{error}"), cx);
            }
        }
        self.set_status(tr!("已重命名模板", "Template renamed"), cx);
        cx.notify();
    }

    fn start_prompt_edit(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt_edit.is_some() {
            self.save_prompt_edit(cx);
            if self.prompt_edit.is_some() {
                return;
            }
        }
        let content = fs::read_to_string(&path).unwrap_or_default();
        let input = cx.new(|cx| TextareaState::new(window, cx).default_value(content));
        let focus = input.read(cx).focus_handle(cx);
        self.prompt_edit = Some(PromptEdit {
            path,
            input,
            new_file: false,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn save_prompt_edit(&mut self, cx: &mut Context<Self>) {
        let Some((path, content, new_file)) = self.prompt_edit.as_ref().map(|edit| {
            (
                edit.path.clone(),
                edit.input.read(cx).value().to_string(),
                edit.new_file,
            )
        }) else {
            return;
        };
        if new_file && content.trim().is_empty() {
            self.prompt_edit = None;
            let _ = fs::remove_file(&path);
            self.set_status(tr!("已丢弃空提示词", "Discarded empty prompt"), cx);
            return;
        }
        match fs::write(&path, content) {
            Ok(()) => {
                self.prompt_edit = None;
                self.set_status(tr!("提示词已保存", "Prompt saved"), cx);
            }
            Err(error) => {
                self.set_status(format!("{error}"), cx);
            }
        }
    }

    fn cancel_prompt_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.prompt_edit.take() {
            if edit.new_file {
                let _ = fs::remove_file(&edit.path);
            }
        }
        cx.notify();
    }

    fn create_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt_edit.is_some() {
            self.save_prompt_edit(cx);
            if self.prompt_edit.is_some() {
                return;
            }
        }
        let dir = self.library_root.join("prompts");
        if let Err(error) = fs::create_dir_all(&dir) {
            self.set_status(format!("{error}"), cx);
            return;
        }
        let mut index = 1;
        let path = loop {
            let candidate = dir.join(format!("{} {}.md", tr!("提示词", "Prompt"), index));
            if !candidate.exists() {
                break candidate;
            }
            index += 1;
        };
        if let Err(error) = fs::write(&path, "") {
            self.set_status(format!("{error}"), cx);
            return;
        }
        self.start_prompt_edit(path, window, cx);
        if let Some(edit) = self.prompt_edit.as_mut() {
            edit.new_file = true;
        }
    }

    fn commit_inline_edit(&mut self, cx: &mut Context<Self>) {
        self.tree_dirty = true;
        let Some(edit) = self.inline_edit.as_ref() else {
            return;
        };
        let kind = edit.kind;
        let parent = edit.parent.clone();
        let path = edit.path.clone();
        let name = edit.input.read(cx).content().trim().to_string();
        if name.is_empty() {
            self.set_status(tr!("请输入名称。", "Enter a name."), cx);
            return;
        }
        if kind != InlineKind::NewItem
            && name
                .chars()
                .any(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            self.set_status(
                tr!(
                    "名称不能包含路径分隔符或特殊字符。",
                    "The name cannot contain a path separator or special characters."
                ),
                cx,
            );
            return;
        }

        if kind == InlineKind::Rename {
            let Some(old_path) = path else {
                return;
            };
            let new_path = parent.join(&name);
            if old_path == new_path {
                self.inline_edit = None;
                cx.notify();
                return;
            }
            if new_path.exists() {
                self.set_status(
                    tr!(
                        "同名文件或文件夹已存在。",
                        "A file or folder with this name already exists."
                    ),
                    cx,
                );
                return;
            }
            let is_dir = old_path.is_dir();
            if !is_dir {
                let file_name = old_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if matches!(file_name, "notes.md" | "metadata.json") {
                    self.set_status(
                        tr!(
                            "notes.md 与 metadata.json 由条目管理，不能重命名。",
                            "notes.md and metadata.json are managed by the entry and cannot be renamed."
                        ),
                        cx,
                    );
                    return;
                }
            }
            self.close_tabs_for_path(&old_path, cx);
            if is_dir {
                if let Err(error) = library_db::move_tree(&self.library_root, &old_path, &new_path)
                {
                    self.set_status(format!("{error:#}"), cx);
                    return;
                }
            } else {
                if let Err(error) = fs::rename(&old_path, &new_path) {
                    self.set_status(format!("{error}"), cx);
                    return;
                }
                self.detach_file_record(&old_path);
            }
            self.reload(cx);
            if let Some(item) = self
                .library
                .items
                .iter()
                .find(|item| item.folder == new_path)
                .map(|item| item.id)
            {
                self.selected = Some(item);
            }
            if self.selected_dir == old_path || self.selected_dir.starts_with(&old_path) {
                self.selected_dir = new_path.clone();
            }
            self.inline_edit = None;
            self.set_status(tr!("已重命名", "Renamed"), cx);
            return;
        }

        let target = parent.join(&name);
        if target.exists() {
            self.set_status(
                tr!(
                    "同名文件或文件夹已存在。",
                    "A file or folder with this name already exists."
                ),
                cx,
            );
            return;
        }
        let result = match kind {
            InlineKind::NewItem => {
                library_db::create_manual_item_in(&self.library_root, &parent, &name)
                    .map(|(_, folder)| folder)
            }
            InlineKind::NewFolder => fs::create_dir_all(&target)
                .map(|_| target.clone())
                .map_err(|error| anyhow::anyhow!("{error}")),
            InlineKind::Rename => unreachable!(),
        };

        match result {
            Ok(created) => {
                if kind == InlineKind::NewItem {
                    self.apply_default_note_template(&created);
                }
                self.inline_edit = None;
                self.expanded_dirs.insert(parent.clone());
                self.selected_dir = if created.is_dir() {
                    created.clone()
                } else {
                    parent.clone()
                };
                self.reload(cx);
                if kind == InlineKind::NewItem {
                    if let Some(item) = self
                        .library
                        .items
                        .iter()
                        .find(|item| item.folder == created)
                        .map(|item| item.id)
                    {
                        self.selected = Some(item);
                        self.open_item_tab(item, cx);
                    }
                }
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
                self.set_status(format!("{error:#}"), cx);
            }
        }
    }

    fn open_tree_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        path: PathBuf,
        is_dir: bool,
        item_id: Option<i64>,
        item_key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.tree_menu = Some(TreeMenu {
            position,
            path,
            is_dir,
            item_id,
            item_key,
        });
        cx.notify();
    }

    fn close_tree_menu(&mut self, cx: &mut Context<Self>) {
        self.tree_menu = None;
        cx.notify();
    }

    fn move_tree_path(&mut self, source: PathBuf, target: PathBuf, cx: &mut Context<Self>) {
        if !source.exists() || !target.is_dir() {
            return;
        }
        if source == target || target.starts_with(&source) {
            return;
        }
        let Some(name) = source.file_name().map(ToOwned::to_owned) else {
            return;
        };
        let destination = target.join(&name);
        if destination == source {
            return;
        }
        if destination.exists() {
            self.set_status(
                tr!(
                    "目标位置已有同名文件或文件夹。",
                    "A file or folder with this name already exists there."
                ),
                cx,
            );
            return;
        }

        let is_dir = source.is_dir();
        if is_dir {
            // Entries are leaves. Users can organise entries into regular
            // folders, but may not put a folder inside an entry or its files.
            if self.target_inside_entry(&target) {
                self.set_status(
                    tr!(
                        "条目是最小单位，不能把文件夹放入条目中。",
                        "Entries are leaves; folders cannot be placed inside an entry."
                    ),
                    cx,
                );
                return;
            }
        } else {
            let file_name = source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if matches!(file_name, "notes.md" | "metadata.json") {
                self.set_status(
                    tr!(
                        "notes.md 与 metadata.json 由条目管理，不能移动。",
                        "notes.md and metadata.json are managed by the entry and cannot be moved."
                    ),
                    cx,
                );
                return;
            }
        }

        // Close note/PDF tabs before renaming so Windows releases its file
        // handles. The move keeps the item itself selected by id.
        self.close_tabs_for_path(&source, cx);
        let result = if is_dir {
            library_db::move_tree(&self.library_root, &source, &destination)
        } else {
            fs::rename(&source, &destination).map_err(anyhow::Error::from)
        };
        if let Err(error) = result {
            self.set_status(format!("{error:#}"), cx);
            return;
        }
        if !is_dir {
            self.detach_file_record(&source);
        }
        if self.tree_selection.remove(&source) {
            self.tree_selection.insert(destination.clone());
        }
        if self.tree_anchor.as_ref() == Some(&source) {
            self.tree_anchor = Some(destination.clone());
        }
        self.selected_dir = target.clone();
        self.expanded_dirs.insert(target);
        self.reload(cx);
        self.set_status(
            if i18n::is_zh() {
                format!("已移动到 {}", name.to_string_lossy())
            } else {
                format!("Moved {}", name.to_string_lossy())
            },
            cx,
        );
    }

    fn browse_settings_library(&mut self, cx: &mut Context<Self>) {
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
                        this.settings_path_input
                            .update(cx, |input, cx| input.replace_content(path, cx));
                        this.settings_path_error = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn apply_settings_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self
            .settings_path_input
            .read(cx)
            .content()
            .trim()
            .to_string();
        if raw.is_empty() {
            self.settings_path_error =
                Some(tr!("请输入书库文件夹路径。", "Enter a library folder path.").to_string());
            cx.notify();
            return;
        }
        let path = config::normalize_library_root(&PathBuf::from(raw));
        if let Err(error) = fs::create_dir_all(&path) {
            self.settings_path_error = Some(format!("{error}"));
            cx.notify();
            return;
        }
        let loaded = data::load(&path);
        if let Some(notice) = &loaded.notice {
            self.settings_path_error = Some(notice.text().to_string());
            cx.notify();
            return;
        }

        if let Err(error) = config::prepare_workspace(&path) {
            self.settings_path_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }

        let ids: Vec<u64> = self.tabs.iter().map(|tab| tab.id).collect();
        for id in ids {
            self.close_tab_inner(id, cx);
        }
        self.library_root = path.clone();
        self.library = loaded.library;
        self.trash_entries.clear();
        self.trash_error = None;
        self.trash_pending_delete = None;
        self.trash_confirm_empty = false;
        self.purge_expired_trash(cx);
        self.load_trash(cx);
        ensure_default_templates(&self.library_root);
        self.reload_workspace_preferences(cx);
        self.notice = loaded.notice;
        self.template_rename = None;
        self.prompt_edit = None;
        self.tree_dirty = true;
        self.startup.library = None;
        self.startup.add = None;
        self.query.clear();
        self.filter = ViewFilter::All;
        self.selected = None;
        self.expanded_authors.clear();
        self.expanded_dirs.clear();
        self.expanded_item = None;
        let items = path.join("items");
        self.expanded_dirs.insert(path.clone());
        if items.is_dir() {
            self.expanded_dirs.insert(items.clone());
        }
        self.selected_dir = items;
        self.settings_path_error = None;
        self.settings_open = false;
        self.onboarding = false;
        self.search_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.ensure_library_tab(cx);
        self.refilter(cx);
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.set_status(tr!("已切换书库文件夹", "Library folder switched"), cx);
        cx.notify();
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.import_open = false;
        self.palette = None;
        self.settings_path_error = None;
        let path = self.library_root.display().to_string();
        self.settings_path_input
            .update(cx, |input, cx| input.replace_content(path, cx));
        if let Some(tab) = self.tabs.iter().find(|tab| tab.kind == PageKind::Settings) {
            self.activate_tab(tab.id);
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(Tab {
                id,
                kind: PageKind::Settings,
                content: None,
            });
            self.activate_tab(id);
        }
        self.search_menu_open = false;
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.shortcut_recording = None;
        self.shortcut_error = None;
        self.shortcut_capture = None;
        if let Some(id) = self
            .tabs
            .iter()
            .find(|tab| tab.kind == PageKind::Settings)
            .map(|tab| tab.id)
        {
            self.close_tab_inner(id, cx);
        }
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn begin_shortcut_recording(&mut self, action: ShortcutAction, cx: &mut Context<Self>) {
        self.shortcut_capture = None;
        self.shortcut_recording = Some(action);
        self.shortcut_error = None;
        let view = cx.weak_entity();
        self.shortcut_capture = Some(cx.intercept_keystrokes(move |event, _, cx| {
            let Some(view) = view.upgrade() else {
                return;
            };
            let Some(action) = view.read(cx).shortcut_recording else {
                return;
            };
            // Interceptors run before key bindings, so the shortcut being
            // recorded cannot trigger its old action or any other action.
            cx.stop_propagation();
            view.update(cx, |this, cx| {
                this.handle_shortcut_key(action, event.keystroke.clone(), cx);
            });
        }));
        cx.notify();
    }

    fn cancel_shortcut_recording(&mut self, cx: &mut Context<Self>) {
        self.shortcut_recording = None;
        self.shortcut_error = None;
        self.shortcut_capture = None;
        cx.notify();
    }

    fn handle_shortcut_key(
        &mut self,
        action: ShortcutAction,
        keystroke: Keystroke,
        cx: &mut Context<Self>,
    ) {
        let os = cx.platform_info().os;
        if keystroke.key == "escape" && !keystroke.modifiers.modified() {
            self.cancel_shortcut_recording(cx);
            return;
        }
        if keystroke.is_modifier_key() {
            return;
        }
        let Some(combo) = ShortcutCombo::from_keystroke(&keystroke, os) else {
            self.shortcut_error = Some(
                tr!(
                    "不支持该组合键；请使用 Ctrl/Cmd、Alt 或 Shift。",
                    "That combination is not supported; use Ctrl/Cmd, Alt or Shift."
                )
                .to_string(),
            );
            cx.notify();
            return;
        };
        if !combo.modified() {
            self.shortcut_error = Some(
                tr!(
                    "快捷键必须包含 Ctrl/Cmd、Alt 或 Shift。",
                    "Shortcuts must include Ctrl/Cmd, Alt or Shift."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        if !combo.has_command_modifier() {
            self.shortcut_error = Some(
                tr!(
                    "快捷键需要 Ctrl/Cmd 或 Alt，不能只使用 Shift。",
                    "Use Ctrl/Cmd or Alt as well; Shift alone is not enough."
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        if let Some(conflict) = shortcut_conflict(action, &combo, &self.shortcuts.bindings, os) {
            self.shortcut_error = Some(conflict);
            cx.notify();
            return;
        }

        let mut shortcuts = self.shortcuts.clone();
        shortcuts
            .bindings
            .insert(action.id().to_string(), combo.to_config());
        if let Err(error) = config::save_shortcuts(&shortcuts) {
            self.shortcut_error = Some(format!("{}: {error}", tr!("保存失败", "Save failed")));
            cx.notify();
            return;
        }
        apply_shortcut_bindings(cx, &self.base_key_bindings, &shortcuts.bindings);
        self.shortcuts = shortcuts;
        self.shortcut_recording = None;
        self.shortcut_error = None;
        self.shortcut_capture = None;
        self.set_status(
            format!(
                "{}: {}",
                tr!("快捷键已更新", "Shortcut updated"),
                combo.label(os)
            ),
            cx,
        );
    }

    fn reset_shortcut(&mut self, action: ShortcutAction, cx: &mut Context<Self>) {
        if !self.shortcuts.bindings.contains_key(action.id()) {
            return;
        }
        let mut shortcuts = self.shortcuts.clone();
        shortcuts.bindings.remove(action.id());
        if let Err(error) = config::save_shortcuts(&shortcuts) {
            self.set_status(format!("{}: {error}", tr!("保存失败", "Save failed")), cx);
            return;
        }
        apply_shortcut_bindings(cx, &self.base_key_bindings, &shortcuts.bindings);
        self.shortcuts = shortcuts;
        self.set_status(
            format!(
                "{}: {}",
                tr!("已恢复默认快捷键", "Shortcut reset"),
                action.label()
            ),
            cx,
        );
    }

    fn reset_all_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.shortcuts.bindings.is_empty() {
            return;
        }
        let shortcuts = config::ShortcutConfig::default();
        if let Err(error) = config::save_shortcuts(&shortcuts) {
            self.set_status(format!("{}: {error}", tr!("保存失败", "Save failed")), cx);
            return;
        }
        apply_shortcut_bindings(cx, &self.base_key_bindings, &shortcuts.bindings);
        self.shortcuts = shortcuts;
        self.set_status(tr!("已恢复全部默认快捷键", "All shortcuts reset"), cx);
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
        let LibrarySource::Local { data_dir, .. } = &self.library.source;
        let path = data_dir.clone();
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
                self.toggle_agent_tab(cx);
                cx.notify();
            }
            CommandAction::CopyCitation => self.copy_citation(cx),
            CommandAction::OpenDataFolder => self.open_data_folder(cx),
            CommandAction::OpenSettings => self.open_settings(window, cx),
            CommandAction::OpenImport => self.open_import(window, cx),
            CommandAction::OpenNote => self.toggle_or_open_note(window, cx),
            CommandAction::SaveNote => {
                if let Some(workspace) = self.active_note() {
                    workspace.update(cx, |workspace, cx| workspace.save(cx));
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
        if self.search_menu_open {
            self.move_search_selection(1, cx);
            return;
        }
        self.select_relative(1, cx);
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        if self.search_menu_open {
            self.move_search_selection(-1, cx);
            return;
        }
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
        self.toggle_agent_tab(cx);
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_theme_action(window, cx);
    }

    fn toggle_language(&mut self, _: &ToggleLanguage, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_language_action(window, cx);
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

    fn open_file_dialog_action(
        &mut self,
        _: &OpenFileDialog,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_file_to_open(cx);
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
        self.toggle_or_open_note(window, cx);
    }

    fn toggle_or_open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(workspace) = self.active_note() {
            workspace.update(cx, |workspace, cx| workspace.toggle_mode(window, cx));
            return;
        }
        self.open_note_for_selected(window, cx);
    }

    fn active_note(&self) -> Option<Entity<NoteWorkspace>> {
        let active = self.active_tab?;
        self.tabs
            .iter()
            .find(|tab| tab.id == active)
            .and_then(|tab| match &tab.content {
                Some(TabContent::Note { entity, .. }) => Some(entity.clone()),
                _ => None,
            })
    }

    fn save_note_action(&mut self, _: &SaveNote, _: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.active_note() else {
            return;
        };
        workspace.update(cx, |workspace, cx| workspace.save(cx));
    }

    #[cfg(target_os = "macos")]
    fn open_about_action(&mut self, _: &OpenAbout, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_section = SettingsSection::About;
        self.open_settings(window, cx);
    }

    #[cfg(target_os = "macos")]
    fn open_shortcuts_action(
        &mut self,
        _: &OpenShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_section = SettingsSection::Shortcuts;
        self.open_settings(window, cx);
    }

    #[cfg(target_os = "macos")]
    fn minimize_window_action(
        &mut self,
        _: &MinimizeWindow,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.minimize_window();
    }

    #[cfg(target_os = "macos")]
    fn zoom_window_action(&mut self, _: &ZoomWindow, window: &mut Window, _cx: &mut Context<Self>) {
        window.zoom_window();
    }

    #[cfg(target_os = "macos")]
    fn close_window_action(
        &mut self,
        _: &CloseWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.persist_open_notes(cx);
        window.remove_window();
    }

    fn open_selected_action(
        &mut self,
        _: &OpenSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_menu_open {
            self.confirm_search_selection(window, cx);
            return;
        }
        // The browser-style address bar owns Enter while focused.
        if let Some(kind) = self.active_web_page_kind()
            && let Some(input) = self.web_url_inputs.get(&kind)
            && input.read(cx).focus_handle(cx).is_focused(window)
        {
            self.navigate_web_page_url(kind, cx);
            return;
        }
        // The editor owns Enter while it is open: inline naming commits, tags
        // add the typed tag, and other fields save. Escape still cancels.
        if self.inline_edit.is_some() {
            self.commit_inline_edit(cx);
            return;
        }
        if let Some(editor) = self.field_editor.as_ref() {
            match editor.field {
                EditField::Tags => self.add_tag_from_input(cx),
                // The abstract textarea keeps Enter for new lines.
                EditField::Abstract => {}
                _ => self.submit_field_edit(cx),
            }
            return;
        }
        if self.template_rename.is_some() {
            self.commit_template_rename(cx);
            return;
        }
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
        if self.tab_drag.take().is_some() || self.split_drag.take().is_some() {
            cx.notify();
        }
        if self.column_resize.is_some() {
            self.column_resize = None;
            self.persist_columns();
            cx.notify();
            return;
        }
        if self.tab_menu.is_some() {
            self.tab_menu = None;
            cx.notify();
            return;
        }
        if self.open_top_menu.is_some() {
            self.close_top_menu(cx);
            return;
        }
        if self.tag_menu.is_some() {
            self.tag_menu = None;
            cx.notify();
            return;
        }
        if self.columns_menu.is_some() {
            self.columns_menu = None;
            cx.notify();
            return;
        }
        if self.tree_menu.is_some() {
            self.tree_menu = None;
            cx.notify();
            return;
        }
        if self.inline_edit.is_some() {
            self.cancel_inline_edit(cx);
            return;
        }
        if self.field_editor.is_some() {
            self.cancel_field_edit(cx);
            return;
        }
        if self.template_rename.is_some() {
            self.template_rename = None;
            cx.notify();
            return;
        }
        if self.prompt_edit.is_some() {
            self.prompt_edit = None;
            cx.notify();
            return;
        }
        if self.search_menu_open {
            self.search_menu_open = false;
            self.search_result_index = 0;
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
        if self
            .tabs
            .iter()
            .any(|tab| Some(tab.id) == self.active_tab && tab.kind == PageKind::Settings)
        {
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
        #[cfg(target_os = "macos")]
        self.persist_open_notes(cx);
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
        let tooltip_text = match icon_name {
            "settings" => tr!("设置", "Settings"),
            "panel-left" => tr!("显示或隐藏左侧边栏", "Toggle the left sidebar"),
            "panel-right" => tr!("显示或隐藏右侧边栏", "Toggle the right sidebar"),
            "table" => tr!("总览页", "Overview"),
            "network" => tr!("双链关系图", "Backlink graph"),
            "file-text" => tr!("模板", "Templates"),
            "sparkles" => tr!("提示词", "Prompts"),
            "refresh" => tr!("刷新", "Refresh"),
            "plus" => tr!("新建条目", "New entry"),
            "folder-plus" => tr!("新建文件夹", "New folder"),
            _ => tr!("按钮", "Button"),
        };
        self.icon_button_with_tooltip(id, icon_name, tooltip_text, active, cx, on_click)
    }

    /// Icon button with an explicit tooltip, for actions whose icon is shared
    /// with a different default meaning (the sidebar's sync action uses the
    /// refresh glyph).
    fn icon_button_with_tooltip(
        &self,
        id: impl Into<ElementId>,
        icon_name: &'static str,
        tooltip_text: &'static str,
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
            .tooltip(ui::tooltip(tooltip_text))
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

    /// One text-only entry in the titlebar menu bar. The active indicator is
    /// the accent text color only: no underline, border, or filled tab
    /// background.
    fn menu_bar_button(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        index: usize,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let spans = self.menu_spans.clone();
        let spans_hover = self.menu_spans.clone();
        let hover = self.menu_hover.clone();
        let pill = self.menu_pill.clone();
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(label) = bounds.first() {
                    spans.borrow_mut().insert(
                        index,
                        (
                            f32::from(label.origin.x) - 7.0,
                            f32::from(label.size.width) + 14.0,
                        ),
                    );
                }
            })
            .id(id)
            .on_hover(cx.listener(move |_, hovered: &bool, _, cx| {
                if *hovered {
                    if let Some((_, x, width)) = hover.get() {
                        pill.set((x, width));
                    }
                    if let Some((x, width)) = spans_hover.borrow().get(&index).copied() {
                        hover.set(Some((index, x, width)));
                        cx.notify();
                    }
                }
            }))
            .h(px(27.))
            .px(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(theme::ui_text(10.5))
            .text_color(rgb(if active {
                theme::colors().accent
            } else {
                theme::colors().text
            }))
            .hover(|style| {
                style.text_color(rgb(if active {
                    theme::colors().accent
                } else {
                    theme::colors().text_strong
                }))
            })
            .on_click(cx.listener(on_click))
            .child(label)
    }

    /// A titlebar menu label that owns a text-only dropdown. Hovering opens it
    /// after a short delay; clicking toggles it immediately.
    fn top_menu_button(
        &self,
        menu: TopMenu,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let anchors = self.top_menu_anchors.clone();
        let spans = self.menu_spans.clone();
        let spans_hover = self.menu_spans.clone();
        let hover = self.menu_hover.clone();
        let pill = self.menu_pill.clone();
        let active = self.top_menu_active(menu);
        div()
            .on_children_prepainted({
                let anchors = anchors.clone();
                move |bounds, _, _| {
                    if let Some(label) = bounds.first() {
                        anchors.borrow_mut().insert(menu, label.origin.x - px(7.));
                        spans.borrow_mut().insert(
                            index,
                            (
                                f32::from(label.origin.x) - 7.0,
                                f32::from(label.size.width) + 14.0,
                            ),
                        );
                    }
                }
            })
            .h(px(27.))
            .px(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(theme::ui_text(10.5))
            .text_color(rgb(if active {
                theme::colors().accent
            } else {
                theme::colors().text
            }))
            .hover(|style| style.text_color(rgb(theme::colors().accent)))
            .id(ElementId::Name(format!("open-top-menu-{menu:?}").into()))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.top_menu_hover_generation = this.top_menu_hover_generation.wrapping_add(1);
                if this.open_top_menu == Some(menu) {
                    this.close_top_menu(cx);
                } else {
                    let anchor = this
                        .top_menu_anchors
                        .borrow()
                        .get(&menu)
                        .copied()
                        .unwrap_or_else(|| event.position().x);
                    this.open_top_menu_at(menu, anchor, cx);
                }
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                if *hovered {
                    if let Some((_, x, width)) = hover.get() {
                        pill.set((x, width));
                    }
                    if let Some((x, width)) = spans_hover.borrow().get(&index).copied() {
                        hover.set(Some((index, x, width)));
                        cx.notify();
                    }
                }
                this.top_menu_hover_generation = this.top_menu_hover_generation.wrapping_add(1);
                if !*hovered {
                    return;
                }
                let anchor = this
                    .top_menu_anchors
                    .borrow()
                    .get(&menu)
                    .copied()
                    .unwrap_or_else(|| window.mouse_position().x);
                if this.open_top_menu.is_some() {
                    if this.open_top_menu != Some(menu) {
                        this.open_top_menu_at(menu, anchor, cx);
                    }
                    return;
                }
                let generation = this.top_menu_hover_generation;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(260))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.top_menu_hover_generation == generation
                            && this.open_top_menu.is_none()
                        {
                            this.open_top_menu_at(menu, anchor, cx);
                        }
                    });
                })
                .detach();
            }))
            .child(menu.label())
    }

    /// The titlebar indicator only reflects direct menu interaction. The
    /// content page below must not light up the menu it happens to belong to.
    fn top_menu_active(&self, menu: TopMenu) -> bool {
        self.open_top_menu == Some(menu)
    }

    fn open_top_menu_at(&mut self, menu: TopMenu, anchor: Pixels, cx: &mut Context<Self>) {
        self.open_top_menu = Some(menu);
        self.top_menu_anchors.borrow_mut().insert(menu, anchor);
        self.top_menu_hover_generation = self.top_menu_hover_generation.wrapping_add(1);
        self.search_menu_open = false;
        self.columns_menu = None;
        self.tag_menu = None;
        self.tab_menu = None;
        self.tree_menu = None;
        cx.notify();
    }

    fn close_top_menu(&mut self, cx: &mut Context<Self>) {
        if self.open_top_menu.take().is_some() {
            self.top_menu_hover_generation = self.top_menu_hover_generation.wrapping_add(1);
            cx.notify();
        }
    }

    fn run_top_menu_action(
        &mut self,
        action: TopMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TopMenuAction::Settings => self.open_settings(window, cx),
            TopMenuAction::AutoDl => {
                self.open_browser_url("https://www.autodl.com/login", window, cx);
            }
            TopMenuAction::Overleaf => {
                self.open_browser_url("https://cn.overleaf.com/login", window, cx);
            }
            TopMenuAction::Browser => {
                self.open_browser_tab(None, window, cx);
            }
            TopMenuAction::OpenFile => self.choose_file_to_open(cx),
            TopMenuAction::LibraryStats => self.open_library_stats_tab(cx),
            TopMenuAction::Graph => self.open_graph_tab(cx),
            TopMenuAction::CitationGraph => self.open_citation_graph_tab(cx),
            TopMenuAction::Templates => self.open_templates_tab(cx),
            TopMenuAction::Ccfddl => self.open_web_page_tab(WebPageKind::Ccfddl, window, cx),
            TopMenuAction::ExportBib => self.open_bib_export_tab(cx),
            TopMenuAction::Translate => self.open_translate_tab(cx),
            TopMenuAction::FullTranslate => self.open_full_translate_tab(cx),
            TopMenuAction::OpenAgent => self.open_agent_tab(cx),
            TopMenuAction::AgentConfig => self.open_agent_config_tab(cx),
            TopMenuAction::Automations => self.open_automations_tab(window, cx),
            TopMenuAction::Prompts => self.open_prompts_tab(cx),
            TopMenuAction::Skills => self.open_agent_tool_page(AgentToolPage::Skills, cx),
            TopMenuAction::Mcp => self.open_agent_tool_page(AgentToolPage::Mcp, cx),
            TopMenuAction::Models => self.open_agent_tool_page(AgentToolPage::Models, cx),
            TopMenuAction::OnlineSource(source) => {
                self.open_web_page_tab(WebPageKind::from_source(source), window, cx);
            }
            TopMenuAction::OnlineSources => self.open_online_sources_tab(cx),
        }
    }

    #[cfg(not(target_os = "macos"))]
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
        let tooltip_text = match icon_name {
            "window-minimize" => tr!("最小化", "Minimize"),
            "window-maximize" => tr!("最大化", "Maximize"),
            "window-restore" => tr!("还原窗口", "Restore window"),
            _ => tr!("关闭窗口", "Close window"),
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
            .tooltip(ui::tooltip(tooltip_text))
            .hover(move |style| style.bg(rgb(hover_bg)))
            .on_click(cx.listener(on_click))
            .child(ui::icon(icon_name, 12., theme::colors().muted))
    }

    #[cfg(not(target_os = "macos"))]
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

    /// Flush every open note tab. Native close requests and the in-app close
    /// button both go through this so nothing typed in the last autosave window
    /// is lost.
    fn persist_open_notes(&mut self, cx: &mut Context<Self>) {
        let workspaces: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Some(TabContent::Note { entity, .. }) => Some(entity.clone()),
                _ => None,
            })
            .collect();
        for workspace in workspaces {
            workspace.update(cx, |workspace, cx| workspace.save(cx));
        }
        let reading: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Some(TabContent::Reading { entity, .. }) => Some(entity.clone()),
                _ => None,
            })
            .collect();
        for workspace in reading {
            workspace.update(cx, |workspace, cx| {
                let note = workspace.note().clone();
                note.update(cx, |note, cx| note.save(cx));
            });
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_open_notes(cx);
        window.remove_window();
    }
}

impl Render for OpenLiterature {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_open_settings {
            self.pending_open_settings = false;
            self.open_settings(window, cx);
        }
        if !self.update_auto_checked {
            self.update_auto_checked = true;
            if std::env::var_os("OPENLITERATURE_DISABLE_UPDATE_CHECK").is_none() {
                cx.defer_in(window, |this, _, cx| this.check_updates(true, cx));
            }
        }
        if let Some(path) = self.pending_graph_note.take() {
            self.open_graph_note(path, window, cx);
        }
        if let Some(item_id) = self.pending_reading_mode.take() {
            self.open_reading_mode(item_id, window, cx);
        }
        if self.rendered_active_tab != self.active_tab {
            self.rendered_active_tab = self.active_tab;
            if let Some(reading) = self.active_tab.and_then(|id| {
                self.tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .and_then(|tab| match &tab.content {
                        Some(TabContent::Reading { entity, .. }) => Some(entity.clone()),
                        _ => None,
                    })
            }) {
                reading.update(cx, |workspace, cx| workspace.reload_note(cx));
            }
        }
        let selected_meta = self
            .selected_item()
            .map(|item| (item.id, item.title.clone()));
        let tags = self
            .library
            .tags
            .iter()
            .map(|tag| tag.name.clone())
            .collect();
        let library_items = self.library.items.len();
        let library_root = self.library_root.clone();
        let context_changed = self.agent.update(cx, |agent, cx| {
            agent.set_context(&library_root, selected_meta, library_items, tags, cx)
        });
        if context_changed {
            cx.notify();
        }
        let page_context = self
            .current_web_page_kind()
            .map(|kind| format!("{}（{}）", kind.name(), kind.url()));
        let page_changed = self
            .agent
            .update(cx, |agent, cx| agent.set_active_page(page_context, cx));
        if page_changed {
            cx.notify();
        }
        // Any tab activation path (open_* helpers, tab clicks, closing tabs)
        // funnels through the active tab, so syncing here keeps the sidebars
        // collapsed only while the reading page is visible.
        self.sync_sidebars_with_active_tab();
        let mut body = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden();
        if self.show_sidebar {
            body = body.child(self.render_sidebar(cx));
        }
        // Layered shell: the sidebar and top bar stay on the window backdrop
        // while the workspace and the Agent panel float above it as two
        // independent rounded cards.
        let mut stage = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .gap(px(SHELL_CARD_GAP))
            .pt(px(SHELL_CARD_TOP))
            .pr(px(SHELL_CARD_SIDE))
            .pb(px(SHELL_CARD_BOTTOM))
            .pl(px(SHELL_CARD_SIDE));
        // Every pane floats on the backdrop as its own rounded card, so the
        // stage only arranges them; the cards themselves carry the shell look.
        stage = stage.child(self.render_workspace(window, cx));
        body = body.child(stage);
        if self.show_sidebar {
            body = body.child(self.render_panel_resize_handle(ResizePanel::Sidebar, cx));
        }

        let backdrop = self.render_backdrop();
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::canvas()))
            .text_color(rgb(theme::colors().text))
            .font(theme::sans_font())
            .text_size(theme::ui_text(13.))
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
            .on_action(cx.listener(Self::open_file_dialog_action))
            .on_action(cx.listener(Self::import_confirm_action))
            .on_action(cx.listener(Self::import_dismiss_action))
            .on_action(cx.listener(Self::open_note_action))
            .on_action(cx.listener(Self::save_note_action))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::palette_next))
            .on_action(cx.listener(Self::palette_prev))
            .on_action(cx.listener(Self::palette_confirm_action))
            .on_action(cx.listener(Self::palette_dismiss))
            .child(backdrop)
            .child(self.render_top_bar(window, cx))
            .child(body);

        // A drag that ends outside the workspace still has to clear its ghost,
        // so the whole window releases tab and divider drags as a fallback.
        root = root.on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                let dropped_tab = this.tab_drag.take().is_some();
                let dropped_split = this.split_drag.take().is_some();
                if dropped_tab || dropped_split {
                    cx.notify();
                }
            }),
        );
        #[cfg(target_os = "macos")]
        {
            root = root
                .on_action(cx.listener(Self::open_about_action))
                .on_action(cx.listener(Self::open_shortcuts_action))
                .on_action(cx.listener(Self::minimize_window_action))
                .on_action(cx.listener(Self::zoom_window_action))
                .on_action(cx.listener(Self::close_window_action));
        }

        if self.panel_resize.is_some() {
            root = root.child(self.render_panel_resize_overlay(cx));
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
        if self.metadata_fetch.is_some() {
            root = root.child(self.render_metadata_fetch(cx));
        }
        if self.pending_delete.is_some() {
            root = root.child(self.render_delete_confirm(cx));
        }
        if self.tree_menu.is_some() {
            root = root.child(self.render_tree_menu(cx));
        }
        if self.get_translation_menu.is_some() {
            root = root.child(self.render_get_translation_menu(window, cx));
        }
        if self.columns_menu.is_some() {
            root = root.child(self.render_columns_menu(cx));
        }
        if self.tag_menu.is_some() {
            root = root.child(self.render_tag_menu(cx));
        }
        if self.tab_menu.is_some() {
            root = root.child(self.render_tab_menu(cx));
        }
        if self.open_top_menu.is_some() {
            root = root.child(self.render_top_menu(cx));
        }
        if self.bookmark_popup.is_some() {
            root = root.child(self.render_bookmark_popup(window, cx));
        }
        if self.search_menu_open {
            root = root.child(self.render_search_menu(window, cx));
        }
        if self.tab_drag.as_ref().is_some_and(|drag| drag.started) {
            root = root.child(self.render_drag_ghost());
        }
        if self.column_resize.is_some() {
            root = root.child(self.render_column_resize_overlay(cx));
        }
        if self.shortcut_recording.is_some() {
            root = root.child(self.render_shortcut_recorder(cx));
        }
        root.into_any_element()
    }
}

impl OpenLiterature {
    fn shortcut_label(&self, action: ShortcutAction, os: OperatingSystem) -> String {
        let config = self
            .shortcuts
            .bindings
            .get(action.id())
            .cloned()
            .unwrap_or_else(|| action.primary_default().to_string());
        ShortcutCombo::from_config(&config, os)
            .map(|combo| combo.label(os))
            .unwrap_or(config)
    }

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
                    .text_size(theme::ui_text(11.))
                    .text_color(rgb(theme::colors().muted))
                    .child(name),
            );
        }
        segments
    }

    /// The single sidebar toggle: it collapses and expands the left sidebar
    /// from the top-left corner of the menu bar.
    fn sidebar_toggle_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.show_sidebar;
        div()
            .id("sidebar-toggle")
            .w(px(28.))
            .h(px(26.))
            .mr(px(2.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::RADIUS_CONTROL))
            .cursor_pointer()
            .tooltip(ui::tooltip(if open {
                tr!("收起左侧边栏", "Collapse left sidebar")
            } else {
                tr!("展开左侧边栏", "Expand left sidebar")
            }))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_sidebar = !this.show_sidebar;
                cx.notify();
            }))
            .child(ui::icon(
                if open { "panel-left" } else { "panel-right" },
                14.,
                theme::colors().muted,
            ))
    }

    fn render_top_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let search_shortcut =
            self.shortcut_label(ShortcutAction::FocusSearch, cx.platform_info().os);
        let active_kind = self.active_tab.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| &tab.kind)
        });
        let idle_menu = self.open_top_menu.is_none();
        let page_is = |kind: &PageKind| idle_menu && active_kind == Some(kind);
        let overview_active = page_is(&PageKind::Library);
        let mut menu_bar = div()
            .flex()
            .items_center()
            .gap_1()
            .on_children_prepainted({
                let cell = self.menu_width.clone();
                move |bounds, window, cx| {
                    if let (Some(first), Some(last)) = (bounds.first(), bounds.last()) {
                        let width = f32::from(last.right() - first.left());
                        // Repaint once so the bar can center the measured group.
                        if width > 0.0 && (cell.get() - width).abs() > 0.5 {
                            cell.set(width);
                            cx.notify(window.current_view());
                        }
                    }
                }
            })
            .id("menu-bar")
            .relative()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                // The moving pill only lives while the pointer stays on the bar.
                if !*hovered && this.menu_hover.get().is_some() {
                    this.menu_hover.set(None);
                    cx.notify();
                }
            }));
        menu_bar = menu_bar
            .child(self.menu_bar_button(
                "open-overview",
                tr!("总览", "Overview"),
                overview_active,
                0,
                cx,
                |this, _, _, cx| {
                    this.search_menu_open = false;
                    this.ensure_library_tab(cx);
                },
            ))
            .child(self.top_menu_button(TopMenu::View, 1, cx))
            .child(self.top_menu_button(TopMenu::Tools, 2, cx))
            .child(self.top_menu_button(TopMenu::Agent, 3, cx))
            .child(self.top_menu_button(TopMenu::Online, 4, cx))
            .child(self.top_menu_button(TopMenu::Open, 5, cx))
            .child(self.top_menu_button(TopMenu::Bookmarks, 6, cx))
            .child(self.top_menu_button(TopMenu::Settings, 7, cx));
        // macOS keeps its native traffic lights in the top-left corner: leave
        // room for them and let the system own minimize/maximize/close. Windows
        // and Linux keep the fully custom titlebar with caption buttons.
        let brand_padding = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            px(80.)
        } else {
            px(14.)
        };
        let mut top_bar = div().relative().h(theme::TOP_BAR_H).flex().items_center();
        // One moving pill follows the hovered menu, sliding from the previous
        // item instead of flashing per-button backgrounds. It is painted at the
        // bar level because the spans are recorded in window coordinates.
        if let Some((hovered, x, width)) = self.menu_hover.get() {
            // The first hover fades the pill in place; later hovers slide it
            // from the menu it just left.
            let previous = self.menu_pill.get();
            let from = if previous.1 > 0.0 {
                previous
            } else {
                (x, width)
            };
            top_bar = top_bar.child(
                // A paint-only pill: it never joins hit testing, so the menu
                // labels underneath keep receiving their own clicks.
                MenuHoverPill {
                    left: from.0,
                    width: from.1,
                }
                .with_animation(
                    ElementId::Name(format!("menu-hover-pill-{hovered}").into()),
                    Animation::new(Duration::from_millis(150)).with_easing(ease_out_quint()),
                    move |pill, t| {
                        let left = from.0 + (x - from.0) * t;
                        let width = from.1 + (width - from.1) * t;
                        pill.at(left, width)
                    },
                )
                .into_any_element(),
            );
        }
        let menu_width = self.menu_width.get();
        let menu_left = if menu_width > 0.0 {
            let viewport_width = f32::from(window.viewport_size().width);
            // Keep the centered group clear of the search field and the
            // Windows/Linux caption buttons on very narrow windows.
            let reserve_right = 272.0
                + if cfg!(target_os = "macos") {
                    0.0
                } else {
                    140.0
                };
            let max_left = (viewport_width - menu_width - reserve_right).max(0.0);
            ((viewport_width - menu_width) / 2.).clamp(0.0, max_left)
        } else {
            0.
        };
        let top_bar = top_bar
            .child(
                // Reserve the traffic-light / window-edge area without showing
                // an app icon or wordmark in the titlebar.
                div()
                    .id("titlebar-leading-space")
                    .w(brand_padding)
                    .h_full()
                    .flex_shrink_0()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(self.sidebar_toggle_button(cx))
            .child(
                div()
                    .id("titlebar-drag")
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    // macOS fills the screen on a titlebar double-click
                    // instead of entering the green button's fullscreen space.
                    .when(cfg!(target_os = "macos"), |this| {
                        this.on_double_click(|_, window, _| window.zoom_window())
                    }),
            )
            // The menu buttons themselves are centered in the titlebar. The
            // layer is as wide as the button group, so it never covers the
            // sidebar toggle or the search field.
            .child(
                div()
                    .id("titlebar-menus")
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(px(menu_left))
                    .flex()
                    .items_center()
                    .when(menu_width > 0.0, |layer| layer.w(px(menu_width)))
                    .child(menu_bar),
            )
            .child(
                // Pin the search field to the right edge on macOS. Windows and
                // Linux append minimize/maximize/close after this child, so the
                // field naturally sits just left of the caption buttons there.
                div()
                    .w(px(256.))
                    .h(theme::ui_metric(30.))
                    .mr(px(8.))
                    .on_children_prepainted({
                        let cell = self.search_anchor.clone();
                        move |bounds, _, _| {
                            if let Some(icon) = bounds.first() {
                                cell.set(Some(icon.origin.x - px(10.)));
                            }
                        }
                    })
                    .id("search-box")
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
                    .rounded(px(theme::RADIUS_CONTROL))
                    .on_click(cx.listener(|this, _, window, cx| this.open_search_menu(window, cx)))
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
                    .child(ui::keycap(&search_shortcut)),
            )
            .child(div().flex().items_center().gap_1().pr(px(8.)).when(
                update::badge_visible(self.update.phase),
                |row| {
                    row.child(
                        div()
                            .id("titlebar-update-badge")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_full()
                            .bg(rgba((theme::colors().accent << 8) | 0x20))
                            .border_1()
                            .border_color(rgba((theme::colors().accent << 8) | 0x50))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.85))
                            .tooltip(ui::tooltip(tr!(
                                "有更新，点击查看关于页",
                                "Update — open About"
                            )))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.settings_section = SettingsSection::About;
                                this.open_settings(window, cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().accent))
                                    .child(tr!("有更新", "Update")),
                            ),
                    )
                },
            ));

        #[cfg(not(target_os = "macos"))]
        let top_bar = {
            let maximized = window.is_maximized();
            top_bar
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
        };

        top_bar
    }

    fn run_tree_action(
        &mut self,
        action: TreeAction,
        path: PathBuf,
        is_dir: bool,
        item_id: Option<i64>,
        item_key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TreeAction::Open => {
                if let Some(item_id) = item_id {
                    self.open_item_tab(item_id, cx);
                } else if is_dir {
                    self.selected_dir = path.clone();
                    self.expanded_dirs.insert(path);
                    cx.notify();
                } else {
                    cx.open_with_system(&path);
                }
            }
            TreeAction::NewItem => {
                self.selected_dir = path;
                self.start_inline_create(InlineKind::NewItem, window, cx);
            }
            TreeAction::NewFolder => {
                self.selected_dir = path;
                self.start_inline_create(InlineKind::NewFolder, window, cx);
            }
            TreeAction::NewMarkdown => {
                if let Some(item_id) = item_id {
                    self.create_item_note(item_id, window, cx);
                }
            }
            TreeAction::Rename => {
                self.start_inline_rename(path, window, cx);
            }
            TreeAction::Delete => {
                self.request_delete(
                    PendingDelete {
                        path: path.clone(),
                        is_dir,
                        item_id,
                        item_key,
                        item_folder: item_id.map(|_| path),
                    },
                    cx,
                );
            }
            TreeAction::Reveal => {
                cx.open_with_system(&path);
            }
        }
    }

    fn render_tree_menu(&self, cx: &mut Context<Self>) -> Div {
        let Some(menu) = &self.tree_menu else {
            return div();
        };
        let is_dir = menu.is_dir;
        let item_id = menu.item_id;
        let mut entries: Vec<(TreeAction, &'static str, &'static str, bool)> = Vec::new();
        entries.push((TreeAction::Open, "folder-open", tr!("打开", "Open"), false));
        if is_dir && item_id.is_some() {
            entries.push((
                TreeAction::NewMarkdown,
                "file-plus",
                tr!("新建 Markdown", "New Markdown"),
                false,
            ));
        }
        if is_dir && item_id.is_none() {
            entries.push((
                TreeAction::NewItem,
                "plus",
                tr!("新建条目", "New entry"),
                false,
            ));
            entries.push((
                TreeAction::NewFolder,
                "folder-plus",
                tr!("新建文件夹", "New folder"),
                false,
            ));
        }
        entries.push((TreeAction::Rename, "pencil", tr!("重命名", "Rename"), false));
        entries.push((
            TreeAction::Delete,
            "trash",
            tr!("移入回收站", "Move to Trash"),
            true,
        ));
        entries.push((
            TreeAction::Reveal,
            "external-link",
            tr!("在资源管理器中显示", "Show in Explorer"),
            false,
        ));

        let mut panel = div()
            .id("tree-menu")
            .occlude()
            .absolute()
            .left(menu.position.x)
            .top(menu.position.y)
            .w(px(196.))
            .py(px(4.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg();
        for (index, (action, icon, label, danger)) in entries.into_iter().enumerate() {
            let path = menu.path.clone();
            let key = menu.item_key.clone();
            panel = panel.child(
                div()
                    .id(ElementId::named_usize("tree-menu-item", index))
                    .h(px(28.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tree_menu = None;
                        this.run_tree_action(
                            action,
                            path.clone(),
                            is_dir,
                            item_id,
                            key.clone(),
                            window,
                            cx,
                        );
                    }))
                    .child(ui::icon(
                        icon,
                        12.,
                        if danger {
                            theme::colors().red
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(if danger {
                                theme::colors().red
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.tree_menu = None;
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("tree-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| this.close_tree_menu(cx))),
            )
            .child(panel)
    }

    fn persist_columns(&self) {
        let prefs = self
            .columns
            .iter()
            .map(|column| config::ColumnPref {
                key: column.key.clone(),
                visible: column.visible,
                width: column.width,
            })
            .collect();
        let _ = config::save_overview_columns(prefs);
    }

    fn toggle_column(&mut self, key: String, cx: &mut Context<Self>) {
        if let Some(column) = self.columns.iter_mut().find(|column| column.key == key) {
            column.visible = !column.visible;
        }
        if !self.columns.iter().any(|column| column.visible) {
            if let Some(column) = self.columns.iter_mut().find(|column| column.key == "title") {
                column.visible = true;
            }
        }
        self.persist_columns();
        cx.notify();
    }

    fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.columns = default_columns();
        self.persist_columns();
        cx.notify();
    }

    /// Text-only dropdown shared by the titlebar menus, styled like Zed's
    /// context menus: elevated surface, compact text rows, no icons.
    fn render_top_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = self.open_top_menu else {
            return div().into_any_element();
        };
        let anchor = self
            .top_menu_anchors
            .borrow()
            .get(&menu)
            .copied()
            .unwrap_or(px(300.));
        if menu == TopMenu::Online {
            return self.render_online_menu(anchor, cx).into_any_element();
        }
        if menu == TopMenu::Bookmarks {
            return self.render_bookmarks_menu(anchor, cx).into_any_element();
        }
        let mut panel = div()
            .id("top-menu")
            .occlude()
            .absolute()
            .left(anchor)
            .top(theme::TOP_BAR_H + px(2.))
            .w(px(224.))
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_top_menu(cx);
            }));
        for (index, action) in menu.actions().iter().copied().enumerate() {
            panel = panel.child(
                div()
                    .id(ElementId::named_usize("top-menu-item", index))
                    .h(px(28.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_top_menu(cx);
                        this.run_top_menu_action(action, window, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(action.label()),
                    ),
            );
        }
        panel.into_any_element()
    }

    /// Enabled catalog entries in alphabetical order, then a separator and the
    /// always-present edit row.
    fn render_online_menu(&self, anchor: Pixels, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let sources = self.online_sources.borrow().menu_sources();
        let mut panel = div()
            .id("online-menu")
            .occlude()
            .absolute()
            .left(anchor)
            .top(theme::TOP_BAR_H + px(2.))
            .w(px(248.))
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_top_menu(cx);
            }));
        if sources.is_empty() {
            panel = panel.child(
                div()
                    .mx(px(4.))
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "尚未选择在线文献库，点下方「编辑」添加。",
                        "No online libraries selected. Use Edit below to add some."
                    )),
            );
        }
        for &source in &sources {
            panel = panel.child(
                div()
                    .id(ElementId::Name(format!("online-menu-{}", source.id).into()))
                    .h(px(28.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_top_menu(cx);
                        this.open_web_page_tab(WebPageKind::from_source(source), window, cx);
                    }))
                    .child(ui::icon(source.icon, 11., theme::colors().muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(source.name),
                    ),
            );
        }
        if !sources.is_empty() {
            panel = panel.child(
                div()
                    .h(px(1.))
                    .mx(px(8.))
                    .my(px(4.))
                    .bg(rgb(theme::colors().border)),
            );
        }
        panel.child(
            div()
                .id("online-menu-edit")
                .h(px(28.))
                .mx(px(4.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(theme::RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_top_menu(cx);
                    this.open_online_sources_tab(cx);
                }))
                .child(ui::icon("pencil", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(10.5))
                        .text_color(rgb(theme::colors().text))
                        .child(tr!("编辑", "Edit")),
                ),
        )
    }

    fn render_bookmarks_menu(&self, anchor: Pixels, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let store = self.bookmarks.borrow();
        let empty = store.is_empty();
        let busy = self.bookmark_busy;
        let mut panel = div()
            .id("bookmarks-menu")
            .occlude()
            .absolute()
            .left(anchor)
            .top(theme::TOP_BAR_H + px(2.))
            .w(px(272.))
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_top_menu(cx);
            }));
        if empty {
            panel = panel.child(self.bookmark_menu_row(
                "bookmarks-import",
                "download",
                tr!("导入浏览器书签…", "Import browser bookmarks…"),
                cx,
                |this, _window, cx| {
                    this.close_top_menu(cx);
                    this.import_browser_bookmarks(cx);
                },
            ));
        } else {
            let mut rows = div()
                .id("bookmarks-menu-scroll")
                .max_h(px(360.))
                .overflow_y_scroll()
                .flex()
                .flex_col();
            rows = self.bookmark_menu_nodes(&store.bar, 0, rows, cx);
            panel = panel.child(rows);
            panel = panel.child(
                div()
                    .h(px(1.))
                    .mx(px(8.))
                    .my(px(4.))
                    .bg(rgb(theme::colors().border)),
            );
            panel = panel.child(self.bookmark_menu_row(
                "bookmarks-sync",
                "refresh",
                if busy {
                    tr!("正在同步…", "Syncing…")
                } else {
                    tr!("同步浏览器书签", "Sync browser bookmarks")
                },
                cx,
                |this, _window, cx| {
                    this.close_top_menu(cx);
                    this.sync_browser_bookmarks(cx);
                },
            ));
        }
        panel.child(self.bookmark_menu_row(
            "bookmarks-edit",
            "pencil",
            tr!("编辑书签", "Edit bookmarks"),
            cx,
            |this, _window, cx| {
                this.close_top_menu(cx);
                this.open_bookmark_manager_tab(cx);
            },
        ))
    }

    fn bookmark_menu_nodes(
        &self,
        nodes: &[bookmarks::BookmarkNode],
        depth: usize,
        mut rows: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        for node in nodes {
            let indent = 4.0 + depth as f32 * 14.;
            if node.is_folder() {
                let id = node.id.clone();
                let expanded = self.bookmark_menu_expanded.contains(&node.id);
                let title = if node.title.trim().is_empty() {
                    tr!("未命名文件夹", "Untitled folder")
                } else {
                    node.title.as_str()
                };
                rows = rows.child(
                    div()
                        .id(ElementId::Name(format!("bookmark-menu-folder-{id}").into()))
                        .h(px(27.))
                        .mx(px(4.))
                        .pl(px(indent))
                        .pr(px(8.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.bookmark_menu_expanded.insert(id.clone()) {
                                this.bookmark_menu_expanded.remove(&id);
                            }
                            cx.notify();
                        }))
                        .child(ui::icon("folder", 11., theme::colors().muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .text_size(theme::ui_text(10.5))
                                .text_color(rgb(theme::colors().text))
                                .child(title.to_string()),
                        )
                        .child(ui::icon(
                            if expanded {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            9.,
                            theme::colors().faint,
                        )),
                );
                if expanded {
                    rows = self.bookmark_menu_nodes(&node.children, depth + 1, rows, cx);
                }
            } else {
                let url = node.url.clone().unwrap_or_default();
                let title = if node.title.trim().is_empty() {
                    url.clone()
                } else {
                    node.title.clone()
                };
                rows = rows.child(
                    div()
                        .id(ElementId::Name(format!("bookmark-menu-{}", node.id).into()))
                        .h(px(27.))
                        .mx(px(4.))
                        .pl(px(indent))
                        .pr(px(8.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_top_menu(cx);
                            this.open_browser_url(&url, window, cx);
                        }))
                        .child(ui::icon("globe", 11., theme::colors().muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .text_size(theme::ui_text(10.5))
                                .text_color(rgb(theme::colors().text))
                                .child(title),
                        ),
                );
            }
        }
        rows
    }

    fn bookmark_menu_row(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .h(px(28.))
            .mx(px(4.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_CONTROL))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(ui::icon(icon, 11., theme::colors().muted))
            .child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(theme::colors().text))
                    .child(label.to_string()),
            )
    }

    fn render_bookmark_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if std::mem::take(&mut self.bookmark_popup_focus)
            && let Some(popup) = &self.bookmark_popup
        {
            let handle = popup.title_input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        let Some(popup) = &self.bookmark_popup else {
            return div().into_any_element();
        };
        let anchor = popup.anchor;
        let url = popup.url.clone();
        let existing = popup.existing_id.is_some();
        let selected = popup.folder.clone();
        let title_input = popup.title_input.clone();
        let options = self.bookmarks.borrow().folder_options();
        let selected_label = options
            .iter()
            .find(|option| option.id == selected)
            .map(|option| option.title.clone())
            .unwrap_or_else(|| tr!("书签栏", "Bookmarks bar").to_string());
        let width = 304.0;
        let window_width = f32::from(window.bounds().size.width);
        let window_height = f32::from(window.bounds().size.height);
        let left =
            (f32::from(anchor.x) - width + 30.0).clamp(8.0, (window_width - width - 8.0).max(8.0));
        let top = (f32::from(anchor.y) + 12.0).min((window_height - 390.0).max(8.0));
        let mut folders = div()
            .id("bookmark-folder-list")
            .max_h(px(148.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for option in options {
            let id = option.id.clone();
            let checked = id == selected;
            let indent = 6.0 + option.depth as f32 * 12.0;
            folders = folders.child(
                div()
                    .id(ElementId::Name(
                        format!(
                            "bookmark-folder-option-{}",
                            id.clone().unwrap_or_else(|| "bar".to_string())
                        )
                        .into(),
                    ))
                    .h(px(25.))
                    .pl(px(indent))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(popup) = &mut this.bookmark_popup {
                            popup.folder = id.clone();
                        }
                        cx.notify();
                    }))
                    .child(ui::icon(
                        if option.id.is_none() {
                            "star"
                        } else {
                            "folder"
                        },
                        10.,
                        if checked {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(if checked {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(option.title),
                    )
                    .when(checked, |row| {
                        row.child(ui::icon("check", 9., theme::colors().accent))
                    }),
            );
        }
        let mut buttons = div().flex().items_center().gap_2().pt(px(2.));
        if existing {
            buttons = buttons.child(
                div()
                    .id("bookmark-popup-remove")
                    .h(px(27.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.remove_bookmark_popup(cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().red))
                            .child(tr!("移除", "Remove")),
                    ),
            );
        }
        buttons = buttons
            .child(div().flex_1())
            .child(
                div()
                    .id("bookmark-popup-cancel")
                    .h(px(27.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.bookmark_popup = None;
                        this.bookmark_popup_focus = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("取消", "Cancel")),
                    ),
            )
            .child(
                div()
                    .id("bookmark-popup-done")
                    .h(px(27.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.commit_bookmark_popup(cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("完成", "Done")),
                    ),
            );
        let panel = div()
            .id("bookmark-popup")
            .w(px(width))
            .p(px(14.))
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(9.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(|_, _, _| {})
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("star-filled", 13., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(if existing {
                                tr!("编辑书签", "Edit bookmark")
                            } else {
                                tr!("添加书签", "Add bookmark")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("名称", "Name")),
                    )
                    .child(
                        div()
                            .h(px(28.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(title_input),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("文件夹", "Folder")),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(selected_label),
                            ),
                    )
                    .child(folders),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .overflow_hidden()
                    .child(url),
            )
            .child(buttons);
        div()
            .id("bookmark-popup-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x00000022))
            .on_click(cx.listener(|this, _, _, cx| {
                this.bookmark_popup = None;
                this.bookmark_popup_focus = false;
                cx.notify();
            }))
            .child(div().absolute().left(px(left)).top(px(top)).child(panel))
            .into_any_element()
    }

    fn render_get_translation_menu(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = &self.get_translation_menu else {
            return div().into_any_element();
        };
        let width = 268.0;
        let window_width = f32::from(window.bounds().size.width);
        let window_height = f32::from(window.bounds().size.height);
        let left = (f32::from(menu.position.x) - width + 8.0)
            .clamp(8.0, (window_width - width - 8.0).max(8.0));
        let top = if f32::from(menu.position.y) + 168.0 > window_height {
            (f32::from(menu.position.y) - 164.0).max(8.0)
        } else {
            f32::from(menu.position.y) + 4.0
        };
        let item_id = menu.item_id;
        let mut panel = div()
            .id("get-translation-menu")
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .py(px(4.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(7.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.get_translation_menu = None;
                cx.notify();
            }));
        for (index, (icon, title, detail, action)) in [
            (
                "book-open",
                tr!("有鸭译", "YouyaTranslate"),
                tr!(
                    "保留原文版式 · 生成双语与纯译 PDF",
                    "Keep the original layout · bilingual and translated PDFs"
                ),
                GetTranslationAction::Full,
            ),
            (
                "globe",
                tr!(
                    "pdftranslator（每月免费 30 页）",
                    "pdftranslator (30 free pages / month)"
                ),
                tr!(
                    "云端免费翻译 · 英文版与中英对照版",
                    "Free cloud translation · English and bilingual PDFs"
                ),
                GetTranslationAction::PdfTranslator,
            ),
            (
                "sparkles",
                tr!("椰子翻译", "CocoTranslate"),
                tr!(
                    "云端 AI 精译 · 双语对照与纯译文",
                    "Cloud AI translation · bilingual and translated-only PDFs"
                ),
                GetTranslationAction::Coco,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            panel = panel.child(
                div()
                    .id(ElementId::named_usize("get-translation-menu-item", index))
                    .mx(px(4.))
                    .p(px(8.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.get_translation_menu = None;
                        match action {
                            GetTranslationAction::Full => this.start_full_translation(item_id, cx),
                            GetTranslationAction::PdfTranslator => {
                                this.start_pdf_translation(item_id, cx)
                            }
                            GetTranslationAction::Coco => this.start_coco_translation(item_id, cx),
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .mt(px(1.))
                            .size(px(22.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().panel_alt))
                            .child(ui::icon(icon, 11., theme::colors().accent)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .line_height(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(detail),
                            ),
                    ),
            );
        }
        panel.into_any_element()
    }

    fn render_columns_menu(&self, cx: &mut Context<Self>) -> Div {
        let Some(position) = self.columns_menu else {
            return div();
        };
        let mut panel = div()
            .id("columns-menu")
            .occlude()
            .absolute()
            .left(position.x - px(238.))
            .top(position.y + px(6.))
            .w(px(286.))
            .max_h(px(480.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .child(
                div()
                    .h(px(30.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("columns", 12., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("显示的列", "VISIBLE COLUMNS")),
                    ),
            );
        for (index, column) in self.columns.iter().enumerate() {
            let key = column.key.clone();
            let visible = column.visible;
            panel = panel.child(
                div()
                    .id(ElementId::named_usize("column-toggle", index))
                    .h(px(26.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_column(key.clone(), cx);
                    }))
                    .child(
                        div()
                            .size(px(13.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(if visible {
                                theme::colors().accent
                            } else {
                                theme::colors().border
                            }))
                            .bg(rgb(if visible {
                                theme::colors().accent
                            } else {
                                theme::colors().elevated
                            }))
                            .when(visible, |element| {
                                element.child(ui::icon("check", 9., theme::colors().bg))
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().text))
                            .child(column_label(&column.key)),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{:.0}", column.width)),
                    ),
            );
        }
        panel = panel.child(ui::divider()).child(
            div()
                .id("reset-columns")
                .h(px(28.))
                .mx(px(4.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(theme::RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(|this, _, _, cx| this.reset_columns(cx)))
                .child(ui::icon("refresh", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(10.))
                        .text_color(rgb(theme::colors().text))
                        .child(tr!("重置列宽与显示", "Reset columns")),
                ),
        );

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("columns-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.columns_menu = None;
                        cx.notify();
                    })),
            )
            .child(panel)
    }

    fn render_tag_menu(&self, cx: &mut Context<Self>) -> Div {
        let Some(position) = self.tag_menu else {
            return div();
        };
        let mut panel = div()
            .id("tag-menu")
            .occlude()
            .absolute()
            .left(position.x)
            .top(position.y)
            .w(px(238.))
            .max_h(px(380.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .child(
                div()
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("tag", 11., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("按标签筛选（多选）", "FILTER BY TAGS")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format_count(self.tag_filter.len())),
                    ),
            );
        let tags = self.library.tags.iter().collect::<Vec<_>>();
        if tags.is_empty() {
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("还没有标签", "No tags yet")),
            );
        }
        for tag in tags {
            let name = tag.name.clone();
            let tag_color = self.tag_color_for(&name);
            let selected = self.tag_filter.contains(&name);
            let filter_name = name.clone();
            panel = panel.child(
                div()
                    .id(ElementId::Name(format!("tag-toggle-{name}").into()))
                    .h(px(26.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(selected, |element| {
                        element.bg(rgb(theme::colors().selection))
                    })
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.tag_filter.remove(&filter_name) {
                            this.tag_filter.insert(filter_name.clone());
                        }
                        this.refilter(cx);
                    }))
                    .child(
                        div()
                            .size(px(13.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(if selected {
                                theme::colors().accent
                            } else {
                                theme::colors().border
                            }))
                            .bg(rgb(if selected {
                                theme::colors().accent
                            } else {
                                theme::colors().elevated
                            }))
                            .when(selected, |element| {
                                element.child(ui::icon("check", 9., theme::colors().bg))
                            }),
                    )
                    .child(ui::dot(tag_color))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format_count(tag.count)),
                    ),
            );
        }
        if !self.tag_filter.is_empty() {
            panel = panel.child(ui::divider()).child(
                div()
                    .id("clear-tag-filter")
                    .h(px(27.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tag_filter.clear();
                        this.refilter(cx);
                    }))
                    .child(ui::icon("x", 10., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("清除标签筛选", "Clear tag filter")),
                    ),
            );
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("tag-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tag_menu = None;
                        cx.notify();
                    })),
            )
            .child(panel)
    }

    fn render_tab_menu(&self, cx: &mut Context<Self>) -> Div {
        let Some(menu) = &self.tab_menu else {
            return div();
        };
        let position = menu.position;
        let tab_id = menu.tab_id;
        let tab = self.tabs.iter().find(|tab| tab.id == tab_id);
        let title = tab
            .map(|tab| self.tab_title(tab))
            .unwrap_or_else(|| tr!("标签页", "Tab").to_string());
        let can_close = tab.is_some_and(|tab| tab.kind != PageKind::Start);
        let has_others = can_close && self.tabs.len() > 1;
        let has_tabs = !self.tabs.is_empty();

        let mut panel = div()
            .id("tab-menu")
            .occlude()
            .absolute()
            .left(position.x)
            .top(position.y + px(4.))
            .w(px(220.))
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .child(
                div()
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("file-text", 11., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    ),
            )
            .child(ui::divider());

        let mut close = div()
            .id("tab-menu-close")
            .h(px(28.))
            .mx(px(4.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_CONTROL))
            .child(ui::icon(
                "x",
                11.,
                if can_close {
                    theme::colors().muted
                } else {
                    theme::colors().faint
                },
            ))
            .child(
                div()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(if can_close {
                        theme::colors().text
                    } else {
                        theme::colors().faint
                    }))
                    .child(tr!("关闭", "Close")),
            );
        if can_close {
            close = close
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_tab(tab_id, window, cx);
                }));
        }
        panel = panel.child(close);

        // Obsidian-style split entries: duplicate this tab into a new pane on
        // either side while the original stays in its strip.
        for (axis, icon, label) in [
            (
                SplitAxis::Horizontal,
                "columns",
                tr!("左右分屏", "Split left/right"),
            ),
            (
                SplitAxis::Vertical,
                "table",
                tr!("上下分屏", "Split top/bottom"),
            ),
        ] {
            let split_axis = axis;
            panel = panel.child(
                div()
                    .id(ElementId::Name(format!("tab-menu-split-{axis:?}").into()))
                    .h(px(28.))
                    .mx(px(4.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.duplicate_split(tab_id, split_axis, cx);
                    }))
                    .child(ui::icon(icon, 11., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(label),
                    ),
            );
        }
        panel = panel.child(ui::divider());

        let mut close_others = div()
            .id("tab-menu-close-others")
            .h(px(28.))
            .mx(px(4.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_CONTROL))
            .child(ui::icon(
                "panel-left",
                11.,
                if has_others {
                    theme::colors().muted
                } else {
                    theme::colors().faint
                },
            ))
            .child(
                div()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(if has_others {
                        theme::colors().text
                    } else {
                        theme::colors().faint
                    }))
                    .child(tr!("关闭其他所有标签", "Close other tabs")),
            );
        if has_others {
            close_others = close_others
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_other_tabs(tab_id, cx);
                }));
        }
        panel = panel.child(close_others).child(ui::divider());

        let mut close_all = div()
            .id("tab-menu-close-all")
            .h(px(28.))
            .mx(px(4.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_CONTROL))
            .child(ui::icon(
                "trash",
                11.,
                if has_tabs {
                    theme::colors().red
                } else {
                    theme::colors().faint
                },
            ))
            .child(
                div()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(if has_tabs {
                        theme::colors().red
                    } else {
                        theme::colors().faint
                    }))
                    .child(tr!("关闭所有标签", "Close all tabs")),
            );
        if has_tabs {
            close_all = close_all
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_all_tabs(tab_id, window, cx);
                }));
        }
        panel = panel.child(close_all);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("tab-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tab_menu = None;
                        cx.notify();
                    })),
            )
            .child(panel)
    }

    fn render_column_resize_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(resize) = &self.column_resize else {
            return div().into_any_element();
        };
        let index = resize.index;
        let start_x = resize.start_x;
        let start_width = resize.start_width;
        div()
            .id("column-resize-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some(column) = this.columns.get_mut(index) {
                    let delta = f32::from(event.position.x) - start_x;
                    column.width = (start_width + delta).clamp(44.0, 720.0);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.column_resize = None;
                    this.persist_columns();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn render_panel_resize_handle(&self, panel: ResizePanel, cx: &mut Context<Self>) -> AnyElement {
        let ResizePanel::Sidebar = panel;
        let start_width = self.sidebar_width;
        let mut handle = div()
            .id("sidebar-resize-handle")
            .absolute()
            .top_0()
            .w(px(8.))
            .h_full()
            .occlude()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .hover(|style| style.bg(rgba((theme::colors().accent << 8) | 0x22)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.panel_resize = Some(PanelResize {
                        panel,
                        start_x: f32::from(event.position.x),
                        start_width,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        // Centre the grab zone on the floating card's edge inside the shell
        // gap between the sidebar and the work area.
        handle = handle.left(px(self.sidebar_width + SHELL_CARD_SIDE - 4.));
        handle.into_any_element()
    }

    fn render_panel_resize_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(resize) = &self.panel_resize else {
            return div().into_any_element();
        };
        let panel = resize.panel;
        let start_x = resize.start_x;
        let start_width = resize.start_width;
        div()
            .id("panel-resize-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let delta = f32::from(event.position.x) - start_x;
                let ResizePanel::Sidebar = panel;
                this.sidebar_width = (start_width + delta).clamp(170.0, 480.0);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.panel_resize = None;
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> Div {
        if self.tree_dirty {
            self.rebuild_tree_rows();
        }

        let mut header = div()
            .h(theme::TAB_BAR_H)
            .flex()
            .items_center()
            .justify_between()
            .px(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("本地文献库", "LOCAL LIBRARY"))),
            );
        let mut actions = div().flex().items_center().gap_1();
        actions = actions
            .child(self.icon_button(
                "sidebar-new-item",
                "plus",
                false,
                cx,
                |this, _, window, cx| this.start_inline_create(InlineKind::NewItem, window, cx),
            ))
            .child(self.icon_button(
                "sidebar-new-folder",
                "folder-plus",
                false,
                cx,
                |this, _, window, cx| this.start_inline_create(InlineKind::NewFolder, window, cx),
            ))
            .child(self.icon_button_with_tooltip(
                "sidebar-sync",
                "refresh",
                tr!("手动同步书库", "Sync library now"),
                self.sync_busy,
                cx,
                |this, _, _, cx| this.start_sync(true, cx),
            ));
        header = header.child(actions);

        let tree_root = self.library_root.join("items");
        // Only the row under the pointer highlights; the container stays
        // neutral so the whole sidebar never turns into one drop target.
        let mut tree = div()
            .id("sidebar-tree-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .p(px(6.))
            .on_drop(cx.listener({
                let target = tree_root.clone();
                move |this, drag: &TreeDrag, _, cx| {
                    cx.stop_propagation();
                    this.move_tree_path(drag.path.clone(), target.clone(), cx);
                }
            }));
        let count = self.tree_rows.len();
        tree = tree.child(
            div().flex_1().min_h(px(0.)).w_full().child(
                uniform_list(
                    "sidebar-tree",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        range
                            .filter_map(|index| {
                                this.tree_rows
                                    .get(index)
                                    .cloned()
                                    .map(|row| this.render_tree_row(&row, cx))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&self.tree_scroll),
            ),
        );

        let trash_active = self.active_tab.is_some_and(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .is_some_and(|tab| tab.kind == PageKind::Trash)
        });
        let trash_count = self.trash_entries.len();
        let mut trash_button = div()
            .id("sidebar-trash")
            .h(px(32.))
            .mx(px(6.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(5.))
            .cursor_pointer()
            .tooltip(ui::tooltip(tr!(
                "回收站 · 删除内容保留 7 天",
                "Trash · deleted content is kept for 7 days"
            )))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(|this, _, _, cx| this.open_trash_tab(cx)))
            .child(ui::icon(
                "trash",
                13.,
                if trash_active {
                    theme::colors().accent
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(if trash_active {
                        theme::colors().accent
                    } else {
                        theme::colors().text
                    }))
                    .child(tr!("回收站", "Trash")),
            )
            .when(trash_count > 0, |element| {
                element.child(
                    div()
                        .h(px(17.))
                        .min_w(px(17.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(theme::colors().panel_alt))
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().muted))
                        .child(trash_count.to_string()),
                )
            });
        if trash_active {
            trash_button = trash_button.bg(rgb(theme::colors().selection));
        }
        let footer = div()
            .flex_shrink_0()
            .pt(px(6.))
            .pb(px(6.))
            .border_t_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(trash_button);

        div()
            .w(px(self.sidebar_width))
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(tree)
            .child(footer)
    }

    fn render_inline_row(&self, depth: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(edit) = &self.inline_edit else {
            return div().into_any_element();
        };
        let input = edit.input.clone();
        let icon = match edit.kind {
            InlineKind::NewItem => "plus",
            InlineKind::NewFolder => "folder-plus",
            InlineKind::Rename => {
                if edit.path.as_ref().is_some_and(|path| path.is_dir()) {
                    "folder"
                } else {
                    "file"
                }
            }
        };
        // The row itself becomes the editor, like Obsidian's inline rename.
        // Enter or losing focus commits; Escape cancels.
        div()
            .id("tree-inline-row")
            .h(px(25.))
            .w(px((self.sidebar_width - 12.).max(140.)))
            .flex()
            .items_center()
            .gap_1()
            .pl(px(6. + depth as f32 * 12.))
            .pr(px(6.))
            .overflow_hidden()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.commit_inline_edit_on_blur(cx);
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        this.commit_inline_edit(cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.cancel_inline_edit(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(ui::icon(icon, 12., theme::colors().accent))
            .child(
                div()
                    .h(px(22.))
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .rounded_sm()
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .child(input),
            )
            .into_any_element()
    }

    fn visible_tree_entries(&self) -> Vec<PathBuf> {
        let mut entries = Vec::new();
        collect_visible_entries(
            &self.library_root.join("items"),
            &self.expanded_dirs,
            self.expanded_item.as_deref(),
            &mut entries,
        );
        entries
    }

    fn select_tree_path(&mut self, path: &Path, shift: bool, ctrl: bool, cx: &mut Context<Self>) {
        if shift {
            if let Some(anchor) = self.tree_anchor.clone() {
                let entries = self.visible_tree_entries();
                let from = entries.iter().position(|entry| entry == &anchor);
                let to = entries.iter().position(|entry| entry == path);
                if let (Some(from), Some(to)) = (from, to) {
                    let (start, end) = if from <= to { (from, to) } else { (to, from) };
                    self.tree_selection = entries[start..=end].iter().cloned().collect();
                } else {
                    self.tree_selection.clear();
                    self.tree_selection.insert(path.to_path_buf());
                }
            } else {
                self.tree_selection.clear();
                self.tree_selection.insert(path.to_path_buf());
                self.tree_anchor = Some(path.to_path_buf());
            }
        } else if ctrl {
            if !self.tree_selection.remove(path) {
                self.tree_selection.insert(path.to_path_buf());
            }
            self.tree_anchor = Some(path.to_path_buf());
        } else {
            self.tree_selection.clear();
            self.tree_selection.insert(path.to_path_buf());
            self.tree_anchor = Some(path.to_path_buf());
        }
        self.selected_dir = path.to_path_buf();
        if !shift
            && !ctrl
            && path.is_dir()
            && path.join("metadata.json").is_file()
            && self.expanded_item.as_deref() != Some(path)
        {
            self.expanded_item = Some(path.to_path_buf());
            self.tree_dirty = true;
        }
        self.sync_agent_references(cx);
    }

    fn sync_agent_references(&mut self, cx: &mut Context<Self>) {
        let mut references = self
            .tree_selection
            .iter()
            .map(|path| {
                let name = self
                    .library
                    .items
                    .iter()
                    .find(|item| item.folder == *path)
                    .map(|item| item.title.clone())
                    .or_else(|| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .map(ToOwned::to_owned)
                    })
                    .unwrap_or_else(|| path.display().to_string());
                ReferenceTarget {
                    path: path.clone(),
                    name,
                    is_dir: path.is_dir(),
                    selection: None,
                }
            })
            .collect::<Vec<_>>();
        references.sort_by(|left, right| left.name.cmp(&right.name));
        if let Some(selection) = self.pdf_selection_reference.clone() {
            references.insert(0, selection);
        }
        self.agent
            .update(cx, |agent, cx| agent.set_references(references, cx));
    }

    fn set_pdf_selection_reference(
        &mut self,
        text: Option<String>,
        page: Option<usize>,
        title: String,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let next = text.filter(|text| !text.trim().is_empty()).map(|text| {
            let page = page.unwrap_or(1);
            let mut excerpt = text.chars().take(42).collect::<String>();
            if text.chars().count() > 42 {
                excerpt.push('…');
            }
            ReferenceTarget {
                path,
                name: format!("{} {page} · {excerpt}", tr!("第", "p.")),
                is_dir: false,
                selection: Some(SelectionReference { text, title, page }),
            }
        });
        if self.pdf_selection_reference == next {
            return;
        }
        self.pdf_selection_reference = next;
        self.sync_agent_references(cx);
    }

    fn ask_ai_about_pdf_selection(
        &mut self,
        text: String,
        page: usize,
        title: String,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let prompt = if i18n::is_zh() {
            format!(
                "我在论文《{title}》第 {page} 页选中了这句话：\n\n「{text}」\n\n请先用 pdf_search 在这篇论文中检索与这句话相关的上下文，必要时再用 pdf_read 读取该页及相邻页，然后回答：这句话是什么意思？它在论文论证中起什么作用？\n\nPDF 路径：{}",
                path.display()
            )
        } else {
            format!(
                "I selected this sentence on page {page} of “{title}”:\n\n“{text}”\n\nFirst search this paper with pdf_search for the surrounding context, then read the page and its neighbours with pdf_read if needed. Answer: what does this sentence mean, and what role does it play in the paper's argument?\n\nPDF path: {}",
                path.display()
            )
        };
        self.open_agent_tab(cx);
        self.pdf_selection_reference = None;
        self.sync_agent_references(cx);
        self.agent
            .update(cx, |agent, cx| agent.ask_about_selection(prompt, cx));
        cx.notify();
    }

    fn rebuild_tree_rows(&mut self) {
        let tree_root = self.library_root.join("items");
        let item_map = self
            .library
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.folder.clone(), index))
            .collect::<HashMap<_, _>>();
        let mut rows = Vec::new();
        if let Some(edit) = &self.inline_edit
            && edit.kind != InlineKind::Rename
            && edit.parent == tree_root
        {
            rows.push(TreeRow::InlineCreate { depth: 0 });
        }
        self.collect_tree_rows(&tree_root, 0, &item_map, &mut rows);
        self.tree_rows = rows;
        self.tree_dirty = false;
    }

    fn collect_tree_rows(
        &self,
        dir: &Path,
        depth: usize,
        item_map: &HashMap<PathBuf, usize>,
        rows: &mut Vec<TreeRow>,
    ) {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<PathBuf> = read_dir
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() || path.is_file())
            .filter(|path| {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    return false;
                };
                if name.starts_with('.') {
                    return false;
                }
                if path.is_file()
                    && (name == "metadata.json"
                        || name.ends_with(".sqlite")
                        || name.ends_with(".sqlite-wal")
                        || name.ends_with(".sqlite-shm"))
                {
                    return false;
                }
                true
            })
            .collect();
        children.sort_by(|a, b| {
            let a_dir = a.is_dir();
            let b_dir = b.is_dir();
            b_dir.cmp(&a_dir).then_with(|| {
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
            })
        });

        for child in children {
            let is_dir = child.is_dir();
            let is_item = is_dir && child.join("metadata.json").is_file();
            let item = item_map
                .get(&child)
                .map(|index| &self.library.items[*index]);
            let name = child
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file")
                .to_string();
            let display_name = item
                .map(|item| item.title.clone())
                .unwrap_or_else(|| name.clone());
            rows.push(TreeRow::Entry(TreeEntry {
                path: child.clone(),
                depth,
                name,
                display_name,
                is_dir,
                is_item,
                item_id: item.map(|item| item.id),
                item_key: item.map(|item| item.key.clone()),
            }));
            if self
                .inline_edit
                .as_ref()
                .is_some_and(|edit| edit.parent == child && edit.kind != InlineKind::Rename)
            {
                rows.push(TreeRow::InlineCreate { depth: depth + 1 });
            }
            let expanded = if is_item {
                self.expanded_item.as_deref() == Some(child.as_path())
            } else {
                self.expanded_dirs.contains(&child)
            };
            if is_dir && expanded {
                self.collect_tree_rows(&child, depth + 1, item_map, rows);
            }
        }
    }

    fn render_tree_row(&mut self, row: &TreeRow, cx: &mut Context<Self>) -> AnyElement {
        let entry = match row {
            TreeRow::InlineCreate { depth } => return self.render_inline_row(*depth, cx),
            TreeRow::Entry(entry) => entry,
        };
        let is_dir = entry.is_dir;
        let is_item = entry.is_item;
        let item_id = entry.item_id;
        let active_item = item_id.is_some_and(|id| {
            self.selected == Some(id)
                || self.active_tab.is_some_and(|tab_id| {
                    self.tabs.iter().any(|tab| {
                        tab.id == tab_id
                            && matches!(tab.kind, PageKind::Item(open_id) if open_id == id)
                    })
                })
        });
        let expanded = if is_item {
            self.expanded_item.as_deref() == Some(entry.path.as_path())
        } else {
            is_dir && self.expanded_dirs.contains(&entry.path)
        };
        let selected = self.selected_dir == entry.path;
        let tree_selected = self.tree_selection.contains(&entry.path);
        let renaming = self.inline_edit.as_ref().is_some_and(|edit| {
            edit.kind == InlineKind::Rename && edit.path.as_ref() == Some(&entry.path)
        });
        if renaming {
            return self.render_inline_row(entry.depth, cx);
        }

        let name_for_click = entry.name.clone();
        let row_path = entry.path.clone();
        let toggle_path = entry.path.clone();
        let row_id = format!("tree-{}", entry.path.display());
        let menu_path = entry.path.clone();
        let menu_item_id = item_id;
        let menu_item_key = entry.item_key.clone();

        let mut row = div()
            .id(ElementId::Name(row_id.into()))
            .h(px(25.))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .pl(px(6.))
            .pr(px(6.))
            .rounded_sm()
            .bg(if tree_selected {
                rgb(theme::colors().selection)
            } else if active_item {
                rgb(theme::colors().selection)
            } else if selected && is_dir {
                rgb(theme::colors().active)
            } else {
                rgba(0x00000000)
            })
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .cursor_pointer()
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_tree_menu(
                    event.position(),
                    menu_path.clone(),
                    is_dir,
                    menu_item_id,
                    menu_item_key.clone(),
                    cx,
                );
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.tree_menu = None;
                let modifiers = event.modifiers();
                let multi = modifiers.shift || modifiers.control;
                this.select_tree_path(&row_path, modifiers.shift, modifiers.control, cx);
                if multi {
                    cx.notify();
                    return;
                }
                if let Some(item_id) = item_id {
                    this.open_item_tab(item_id, cx);
                } else if is_dir {
                    if !this.expanded_dirs.remove(&toggle_path) {
                        this.expanded_dirs.insert(toggle_path.clone());
                    }
                    this.tree_dirty = true;
                    cx.notify();
                } else {
                    let opened = this.open_workspace_file(row_path.clone(), window, cx);
                    if !opened {
                        this.set_status(
                            if i18n::is_zh() {
                                format!("已打开 {name_for_click}")
                            } else {
                                format!("Opened {name_for_click}")
                            },
                            cx,
                        );
                    }
                }
            }));

        let drag_path = entry.path.clone();
        let drag_label = entry.display_name.clone();
        row = row.on_drag(TreeDrag { path: drag_path }, move |_drag, _, _, cx| {
            let label = drag_label.clone();
            cx.new(move |_| TreeDragChip { label })
        });
        let drop_target = if is_dir {
            Some(entry.path.clone())
        } else {
            entry.path.parent().map(Path::to_path_buf)
        };
        if let Some(target) = drop_target.clone() {
            let row_path = entry.path.clone();
            let style_path = entry.path.clone();
            let style_target = target.clone();
            let root = self.library_root.join("items");
            row = row
                .drag_over::<TreeDrag>(move |style, drag, _, _| {
                    if tree_drop_target(&root, &drag.path, &style_path, &style_target) == root {
                        style.bg(rgba((theme::colors().accent << 8) | 0x1c))
                    } else {
                        style.bg(rgb(theme::colors().selection))
                    }
                })
                .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                    cx.stop_propagation();
                    let root = this.library_root.join("items");
                    let target = tree_drop_target(&root, &drag.path, &row_path, &target);
                    this.move_tree_path(drag.path.clone(), target, cx);
                }));
        }

        for _ in 0..entry.depth {
            row = row.child(
                div()
                    .w(px(12.))
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(theme::colors().border_soft)),
            );
        }
        // Keep the chevron/icon/name in a content-width target: dropping on the
        // name keeps the row's normal folder semantics, while the rest of the
        // row (edges and trailing blank space) can act as the root target.
        let label_width = (self.sidebar_width - 57. - entry.depth as f32 * 16.).max(48.);
        let mut content = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w(px(0.))
            .flex_shrink_1()
            .rounded_sm();
        if is_dir {
            content = content.child(ui::icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                9.,
                theme::colors().faint,
            ));
        } else {
            content = content.child(div().w(px(9.)));
        }
        let icon_name = if is_item {
            "book-open"
        } else if is_dir {
            if expanded { "folder-open" } else { "folder" }
        } else if is_image_path(&entry.path) {
            "file"
        } else if is_office_path(&entry.path) {
            "file-text"
        } else {
            "file-text"
        };
        content = content
            .child(ui::icon(
                icon_name,
                12.,
                if active_item {
                    theme::colors().accent
                } else if is_dir {
                    theme::colors().faint
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .max_w(px(label_width))
                    .truncate()
                    .text_size(theme::ui_text(11.))
                    .text_color(rgb(if active_item {
                        theme::colors().text_strong
                    } else {
                        theme::colors().text
                    }))
                    .child(entry.display_name.clone()),
            );
        if let Some(target) = drop_target.clone() {
            content = content
                .drag_over::<TreeDrag>(|style, _, _, _| style.bg(rgb(theme::colors().selection)))
                .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                    cx.stop_propagation();
                    this.move_tree_path(drag.path.clone(), target.clone(), cx);
                }));
        }
        row = row.relative().child(content).child(div().flex_1());
        if let Some(target) = drop_target {
            row = row
                .child(self.tree_edge_drop(entry.path.clone(), target.clone(), true, cx))
                .child(self.tree_edge_drop(entry.path.clone(), target, false, cx));
        }
        row.into_any_element()
    }

    fn tree_edge_drop(
        &self,
        row_path: PathBuf,
        row_target: PathBuf,
        top: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.library_root.join("items");
        let style_root = root.clone();
        let style_path = row_path.clone();
        let style_target = row_target.clone();
        let drop_path = row_path;
        let drop_root = root.clone();
        let drop_target = row_target;
        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .h(px(5.))
            .when(top, |band| band.top(px(0.)))
            .when(!top, |band| band.bottom(px(0.)))
            .drag_over::<TreeDrag>(move |style, drag, _, _| {
                if tree_drop_target(&style_root, &drag.path, &style_path, &style_target)
                    == style_root
                {
                    style.bg(rgba((theme::colors().accent << 8) | 0x30))
                } else {
                    style.bg(rgba((theme::colors().selection << 8) | 0x40))
                }
            })
            .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                cx.stop_propagation();
                let target = tree_drop_target(&drop_root, &drag.path, &drop_path, &drop_target);
                this.move_tree_path(drag.path.clone(), target, cx);
            }))
            .into_any_element()
    }

    fn has_modal_overlay(&self) -> bool {
        // The Windows child web view is a native window painted above GPUI, so
        // it has to step aside while a menu or dialog is on screen.
        self.palette.is_some()
            || self.import_open
            || self.new_item_open
            || self.fs_dialog.is_some()
            || self.metadata_fetch.is_some()
            || self.pending_delete.is_some()
            || self.tree_menu.is_some()
            || self.columns_menu.is_some()
            || self.tag_menu.is_some()
            || self.tab_menu.is_some()
            || self.open_top_menu.is_some()
            || self.bookmark_popup.is_some()
            || self.shortcut_recording.is_some()
            || self.panel_resize.is_some()
            || self.search_menu_open
    }

    /// The ambient backdrop raster, rebuilt when the theme changes.
    fn backdrop_image(&mut self) -> std::sync::Arc<gpui::RenderImage> {
        let theme_id = theme::active_theme().id.to_string();
        if let Some((cached, image, ..)) = &self.backdrop_cache
            && *cached == theme_id
        {
            return image.clone();
        }
        let width = 640u32;
        let height = 400u32;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let nx = x as f32 / (width - 1) as f32;
                let ny = y as f32 / (height - 1) as f32;
                let color = theme::backdrop_sample(nx, ny);
                // GPUI uploads image frames as BGRA, so the raster must be
                // written blue-first even though `backdrop_sample` is RGB.
                pixels.extend_from_slice(&[
                    (color & 0xff) as u8,
                    ((color >> 8) & 0xff) as u8,
                    ((color >> 16) & 0xff) as u8,
                    255,
                ]);
            }
        }
        let buffer = image::RgbaImage::from_raw(width, height, pixels)
            .expect("backdrop raster is fully populated");
        let frame = image::Frame::new(buffer);
        let image = std::sync::Arc::new(gpui::RenderImage::new([frame]));
        self.backdrop_cache = Some((theme_id, image.clone()));
        image
    }

    fn render_backdrop(&mut self) -> AnyElement {
        let image = self.backdrop_image();
        div()
            .absolute()
            .inset_0()
            .child(BackdropPaint { image })
            .into_any_element()
    }

    /// Paint the four corner cut-outs of the work card with the exact backdrop
    /// color, hiding the square residue children paint over the rounded edge
    /// (GPUI clips overflow with a rectangle, not the border radius).
    fn render_card_corners(&self) -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .child(CornerMask {
                radius: SHELL_CARD_RADIUS,
            })
            .into_any_element()
    }

    /// Whether a web page kind is the active tab of some pane and no menu or
    /// drag preview covers it.
    fn pane_page_visible(&self, kind: &PageKind) -> bool {
        if self.has_modal_overlay() || self.tab_drag.as_ref().is_some_and(|drag| drag.started) {
            return false;
        }
        self.panes.iter().filter_map(|pane| pane.active).any(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .is_some_and(|tab| tab.kind == *kind)
        })
    }

    fn render_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Some((item_id, path)) = self.pending_pdf_open.take() {
            self.open_pdf_path(item_id, path, window, cx);
        }
        if let Some(url) = self.pending_browser_url.take() {
            self.open_browser_url(&url, window, cx);
        }
        if let Some(path) = self.pending_file_open.take() {
            self.open_selected_file(path, window, cx);
        }
        self.reconcile_panes();
        self.update_web_visibility(cx);
        let root = self.pane_root.clone();
        div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .on_mouse_move(cx.listener(Self::work_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::work_mouse_up))
            .child(self.render_pane_node(&root, window, cx))
    }

    /// Web pages are native child views that must be shown only where their
    /// tab is active in some pane, and hidden under menus or a drag preview.
    fn update_web_visibility(&mut self, cx: &mut Context<Self>) {
        let overlays =
            self.has_modal_overlay() || self.tab_drag.as_ref().is_some_and(|drag| drag.started);
        let active_ids: Vec<u64> = self.panes.iter().filter_map(|pane| pane.active).collect();
        let active_kinds: Vec<PageKind> = active_ids
            .iter()
            .filter_map(|id| {
                self.tabs
                    .iter()
                    .find(|tab| tab.id == *id)
                    .map(|tab| tab.kind.clone())
            })
            .collect();
        let visible =
            |kind: PageKind| !overlays && active_kinds.iter().any(|active| *active == kind);
        if let Some(page) = &self.ccfddl_page {
            page.set_visible(visible(PageKind::Ccfddl));
        }
        if let Some(page) = &self.coolpaper_page {
            page.set_visible(visible(PageKind::Coolpaper));
        }
        if let Some(page) = &self.huggingface_page {
            page.set_visible(visible(PageKind::HuggingFace));
        }
        if let Some(page) = &self.papers_with_code_page {
            page.set_visible(visible(PageKind::PapersWithCode));
        }
        if let Some(page) = &self.scholar_page {
            page.set_visible(visible(PageKind::Scholar));
        }
        if let Some(page) = &self.scopus_page {
            page.set_visible(visible(PageKind::Scopus));
        }
        if let Some(page) = &self.cvf_page {
            page.set_visible(visible(PageKind::CvfOpenAccess));
        }
        if let Some(page) = &self.arxiv_page {
            page.set_visible(visible(PageKind::Arxiv));
        }
        for (id, page) in &self.online_pages {
            let active = active_kinds
                .iter()
                .any(|kind| matches!(kind, PageKind::OnlineSource(source) if source.id == *id));
            page.set_visible(active && !overlays);
        }
        let browser_tabs = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Some(TabContent::Browser { entity, .. }) => Some((tab.id, entity.clone())),
                _ => None,
            })
            .collect::<Vec<_>>();
        for (id, entity) in browser_tabs {
            let visible = active_ids.contains(&id) && !overlays;
            entity.update(cx, |page, _| page.set_visible(visible));
        }
    }

    fn render_tab_content(
        &mut self,
        active_id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stats_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::Stats { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let citation_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::CitationGraph { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let bib_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::BibExport { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let translate_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::Translate { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let full_translate_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::FullTranslate { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let automations_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::Automations { entity }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let office_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::Office { entity }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let agent_config_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::AgentConfig { entity }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let bookmark_manager_entity = active_id.and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .and_then(|tab| match &tab.content {
                    Some(TabContent::BookmarkManager { entity, .. }) => Some(entity.clone()),
                    _ => None,
                })
        });
        let browser_entity = active_id.and_then(|id| self.browser_entity(id));
        let active_browser_tab = active_id.filter(|_| browser_entity.is_some());
        let active = active_id.and_then(|id| {
            self.tabs.iter().find(|tab| tab.id == id).map(|tab| {
                let note = match &tab.content {
                    Some(TabContent::Note { entity, .. }) => Some(entity.clone()),
                    _ => None,
                };
                let pdf = match &tab.content {
                    Some(TabContent::Pdf { entity, .. }) => Some(entity.clone()),
                    _ => None,
                };
                let graph = match &tab.content {
                    Some(TabContent::Graph { entity, .. }) => Some(entity.clone()),
                    _ => None,
                };
                let reading = match &tab.content {
                    Some(TabContent::Reading { entity, .. }) => Some(entity.clone()),
                    _ => None,
                };
                (tab.kind.clone(), note, pdf, graph, reading)
            })
        });
        let content: AnyElement = match active {
            Some((PageKind::Agent, _, _, _, _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(self.agent.clone())
                .into_any_element(),
            Some((PageKind::Home, _, _, _, _)) => self.render_home_page(cx).into_any_element(),
            Some((PageKind::Start, _, _, _, _)) => {
                self.render_start_page(window, cx).into_any_element()
            }
            Some((PageKind::Library, _, _, _, _)) => {
                self.render_library_page(window, cx).into_any_element()
            }
            Some((PageKind::Graph, _, _, Some(graph), _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(graph)
                .into_any_element(),
            Some((PageKind::LibraryStats, _, _, _, _)) => match stats_entity {
                Some(stats) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(stats)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::CitationGraph, _, _, _, _)) => match citation_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::BibExport, _, _, _, _)) => match bib_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::Translate, _, _, _, _)) => match translate_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::FullTranslate, _, _, _, _)) => match full_translate_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::Automations, _, _, _, _)) => match automations_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::AgentConfig, _, _, _, _)) => match agent_config_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::Browser, _, _, _, _)) => match browser_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::BookmarkManager, _, _, _, _)) => match bookmark_manager_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::Trash, _, _, _, _)) => self.render_trash_page(cx).into_any_element(),
            Some((PageKind::Settings, _, _, _, _)) => {
                self.render_settings_page(cx).into_any_element()
            }
            Some((PageKind::Templates, _, _, _, _)) => {
                self.render_templates_page(window, cx).into_any_element()
            }
            Some((PageKind::Prompts, _, _, _, _)) => {
                self.render_prompts_page(window, cx).into_any_element()
            }
            Some((PageKind::Models, _, _, _, _)) => {
                self.render_agent_tool_page(AgentToolPage::Models, cx)
            }
            Some((PageKind::Skills, _, _, _, _)) => {
                self.render_agent_tool_page(AgentToolPage::Skills, cx)
            }
            Some((PageKind::Mcp, _, _, _, _)) => {
                self.render_agent_tool_page(AgentToolPage::Mcp, cx)
            }
            Some((PageKind::Ccfddl, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::Ccfddl),
                    WebPageKind::Ccfddl,
                )
                .into_any_element(),
            Some((PageKind::Coolpaper, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::Coolpaper),
                    WebPageKind::Coolpaper,
                )
                .into_any_element(),
            Some((PageKind::HuggingFace, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::HuggingFace),
                    WebPageKind::HuggingFace,
                )
                .into_any_element(),
            Some((PageKind::PapersWithCode, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::PapersWithCode),
                    WebPageKind::PapersWithCode,
                )
                .into_any_element(),
            Some((PageKind::Scholar, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::Scholar),
                    WebPageKind::Scholar,
                )
                .into_any_element(),
            Some((PageKind::Scopus, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::Scopus),
                    WebPageKind::Scopus,
                )
                .into_any_element(),
            Some((PageKind::CvfOpenAccess, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::CvfOpenAccess),
                    WebPageKind::CvfOpenAccess,
                )
                .into_any_element(),
            Some((PageKind::Arxiv, _, _, _, _)) => self
                .render_web_page(
                    window,
                    cx,
                    self.pane_page_visible(&PageKind::Arxiv),
                    WebPageKind::Arxiv,
                )
                .into_any_element(),
            Some((PageKind::OnlineSource(source), _, _, _, _)) => {
                let visible = self.pane_page_visible(&PageKind::OnlineSource(source));
                self.render_web_page(window, cx, visible, WebPageKind::from_source(source))
                    .into_any_element()
            }
            Some((PageKind::OnlineSources, _, _, _, _)) => {
                self.render_online_sources_page(cx).into_any_element()
            }
            Some((PageKind::Item(item_id), _, _, _, _)) => self
                .render_item_page(item_id, window, cx)
                .into_any_element(),
            Some((PageKind::Note { .. }, Some(note), _, _, _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(note)
                .into_any_element(),
            Some((PageKind::Template(_), Some(note), _, _, _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(note)
                .into_any_element(),
            Some((PageKind::Image(path), _, _, _, _)) => {
                self.render_image_page(path.as_path()).into_any_element()
            }
            Some((PageKind::Office(_), _, _, _, _)) => match office_entity {
                Some(page) => div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .h_full()
                    .child(page)
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Some((PageKind::Pdf { .. }, _, Some(pdf), _, _)) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(pdf)
                .into_any_element(),
            Some((PageKind::Reading { .. }, _, _, _, Some(reading))) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .h_full()
                .child(reading)
                .into_any_element(),
            // Closing every tab leaves the workspace intentionally blank. The
            // home page is a normal tab and is only shown while it is open.
            _ => div().into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(content)
            .into_any_element()
    }

    /// Recursively lay out the split tree: leaves are tab groups, split nodes
    /// place two children along their axis with a draggable divider.
    fn render_pane_node(
        &mut self,
        node: &PaneNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            PaneNode::Leaf(id) => self.render_pane(*id, window, cx),
            PaneNode::Split {
                id,
                axis,
                fraction,
                first,
                second,
            } => {
                let split_id = *id;
                let axis = *axis;
                let fraction = *fraction;
                let first = self.render_pane_node(first, window, cx);
                let second = self.render_pane_node(second, window, cx);
                let cell = self.split_bounds.clone();
                let mut container = div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if bounds.len() >= 3 {
                            let (a, b) = (bounds[0], bounds[2]);
                            let total = match axis {
                                SplitAxis::Horizontal => f32::from(b.right() - a.left()),
                                SplitAxis::Vertical => f32::from(b.bottom() - a.top()),
                            };
                            if total > 0.0 {
                                cell.borrow_mut().insert(split_id, total);
                            }
                        }
                    })
                    .id(ElementId::Name(format!("pane-split-{split_id}").into()))
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .h_full();
                container = match axis {
                    SplitAxis::Horizontal => container.flex_row(),
                    SplitAxis::Vertical => container.flex_col(),
                };
                let cell = self.split_bounds.clone();
                container
                    .child(
                        div()
                            .flex()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .when(axis == SplitAxis::Horizontal, |leading| {
                                leading.h_full().w(relative(fraction))
                            })
                            .when(axis == SplitAxis::Vertical, |leading| {
                                leading.w_full().h(relative(fraction))
                            })
                            .child(first),
                    )
                    .child(self.render_split_divider(split_id, axis, cx))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .when(axis == SplitAxis::Horizontal, |trailing| trailing.h_full())
                            .when(axis == SplitAxis::Vertical, |trailing| trailing.w_full())
                            .child(second),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_split_divider(
        &self,
        split_id: u64,
        axis: SplitAxis,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cell = self.split_bounds.clone();
        let split_drag_cell = self.split_bounds.clone();
        let mut divider = div()
            .id(ElementId::Name(
                format!("pane-split-divider-{split_id}").into(),
            ))
            .relative()
            .flex_shrink_0()
            .occlude()
            .hover(|style| style.bg(rgba((theme::colors().accent << 8) | 0x22)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let total = split_drag_cell
                        .borrow()
                        .get(&split_id)
                        .copied()
                        .unwrap_or(0.);
                    let Some(fraction) = this.split_fraction(split_id) else {
                        return;
                    };
                    if total <= 0.0 {
                        return;
                    }
                    let start = match axis {
                        SplitAxis::Horizontal => f32::from(event.position.x),
                        SplitAxis::Vertical => f32::from(event.position.y),
                    };
                    this.split_drag = Some(SplitDrag {
                        id: split_id,
                        axis,
                        start,
                        fraction,
                        total,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        divider = match axis {
            // The gap between the floating pane cards doubles as the resize
            // handle, matching the shell's card spacing.
            SplitAxis::Horizontal => divider
                .w(px(SHELL_CARD_GAP))
                .h_full()
                .cursor(gpui::CursorStyle::ResizeLeftRight),
            SplitAxis::Vertical => divider
                .h(px(SHELL_CARD_GAP))
                .w_full()
                .cursor(gpui::CursorStyle::ResizeUpDown),
        };
        divider.into_any_element()
    }

    fn split_fraction(&self, split_id: u64) -> Option<f32> {
        fn find(node: &PaneNode, id: u64) -> Option<f32> {
            match node {
                PaneNode::Leaf(_) => None,
                PaneNode::Split {
                    id: node_id,
                    fraction,
                    first,
                    second,
                    ..
                } => {
                    if *node_id == id {
                        return Some(*fraction);
                    }
                    find(first, id).or_else(|| find(second, id))
                }
            }
        }
        find(&self.pane_root, split_id)
    }

    fn set_split_fraction(&mut self, split_id: u64, fraction: f32) {
        fn apply(node: &mut PaneNode, id: u64, fraction: f32) -> bool {
            match node {
                PaneNode::Leaf(_) => false,
                PaneNode::Split {
                    id: node_id,
                    fraction: node_fraction,
                    first,
                    second,
                    ..
                } => {
                    if *node_id == id {
                        *node_fraction = fraction;
                        return true;
                    }
                    apply(first, id, fraction) || apply(second, id, fraction)
                }
            }
        }
        apply(&mut self.pane_root, split_id, fraction.clamp(0.12, 0.88));
    }

    fn render_pane(
        &mut self,
        pane_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(pane) = self.pane(pane_id) else {
            return div().into_any_element();
        };
        let tabs = pane.tabs.clone();
        let active = pane.active;
        let cell = self.pane_bounds.clone();
        let mut body = div()
            .on_children_prepainted(move |bounds, _, _| {
                let mut rect: Option<Bounds<Pixels>> = None;
                for bound in bounds {
                    rect = Some(match rect {
                        Some(existing) => Bounds {
                            origin: point(
                                existing.left().min(bound.left()),
                                existing.top().min(bound.top()),
                            ),
                            size: size(
                                existing.right().max(bound.right())
                                    - existing.left().min(bound.left()),
                                existing.bottom().max(bound.bottom())
                                    - existing.top().min(bound.top()),
                            ),
                        },
                        None => bound,
                    });
                }
                if let Some(rect) = rect {
                    cell.borrow_mut().insert(pane_id, rect);
                }
            })
            .id(ElementId::Name(format!("work-pane-{pane_id}").into()))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .h_full()
            .overflow_hidden()
            .rounded(px(SHELL_CARD_RADIUS))
            .bg(rgb(theme::colors().bg))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.focus_pane(pane_id);
                    cx.notify();
                }),
            )
            .child(self.render_pane_tab_bar(pane_id, &tabs, active, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .child(self.render_tab_content(active, window, cx)),
            )
            .child(self.render_card_corners());
        if let Some(drag) = &self.tab_drag
            && drag.started
            && let Some(drop) = drag.drop
        {
            let preview = match drop {
                TabDrop::Pane(pane) if pane == pane_id => Some(div().absolute().inset_0()),
                TabDrop::Split { pane, axis, before } if pane == pane_id => {
                    let mut overlay = div().absolute();
                    overlay = match (axis, before) {
                        (SplitAxis::Horizontal, true) => {
                            overlay.top_0().bottom_0().left_0().w(relative(0.5))
                        }
                        (SplitAxis::Horizontal, false) => {
                            overlay.top_0().bottom_0().right_0().w(relative(0.5))
                        }
                        (SplitAxis::Vertical, true) => {
                            overlay.left_0().right_0().top_0().h(relative(0.5))
                        }
                        (SplitAxis::Vertical, false) => {
                            overlay.left_0().right_0().bottom_0().h(relative(0.5))
                        }
                    };
                    Some(overlay)
                }
                _ => None,
            };
            if let Some(overlay) = preview {
                body = body.child(
                    overlay
                        .rounded(px(SHELL_CARD_RADIUS))
                        .bg(rgba((theme::colors().accent << 8) | 0x1e))
                        .border_1()
                        .border_color(rgb(theme::colors().accent))
                        .opacity(0.9),
                );
            }
        }
        body.into_any_element()
    }

    fn render_pane_tab_bar(
        &self,
        pane_id: u64,
        tabs: &[u64],
        active: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut strip = div()
            .id(ElementId::Name(format!("pane-tab-strip-{pane_id}").into()))
            .flex()
            .items_center()
            .h_full()
            .flex_1()
            .min_w(px(0.))
            .gap(px(2.))
            .px(px(6.))
            .overflow_hidden();
        for (index, tab_id) in tabs.iter().enumerate() {
            let Some(tab) = self.tabs.iter().find(|tab| tab.id == *tab_id) else {
                continue;
            };
            let is_active = active == Some(*tab_id);
            // Chrome keeps narrow tabs readable by dropping the close button
            // on the crowded ones instead of squeezing the title to an ellipsis.
            let dense = tabs.len() > 7;
            let title = self.tab_title(tab);
            let icon = self.tab_icon(tab);
            let closable = tab.kind != PageKind::Start;
            let id = *tab_id;
            let next_active = tabs
                .get(index + 1)
                .is_some_and(|next| active == Some(*next));
            strip = strip.child(
                div()
                    .id(ElementId::named_usize("pane-tab", id as usize))
                    .relative()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .flex_1()
                    .min_w(px(0.))
                    .max_w(px(220.))
                    .rounded(px(theme::RADIUS_TAB))
                    .overflow_hidden()
                    .bg(if is_active {
                        rgb(theme::colors().elevated)
                    } else {
                        rgba(0x00000000)
                    })
                    .when(is_active, |tab| {
                        tab.border_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .shadow_xs()
                    })
                    // The tab strip sits on `panel_alt`, which is very close to
                    // the plain hover tone; the darker `active` step keeps the
                    // hovered tab visibly distinct from the strip behind it.
                    .when(!is_active, |tab| {
                        tab.hover(|style| style.bg(rgb(theme::colors().active)))
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let from = this.pane_of_tab(id).unwrap_or(pane_id);
                            this.tab_drag = Some(TabDrag {
                                tab_id: id,
                                from_pane: from,
                                start: event.position,
                                current: event.position,
                                started: false,
                                drop: None,
                            });
                            this.active_pane = pane_id;
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            this.tab_menu = None;
                            this.close_tab(id, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.tab_menu = Some(TabMenu {
                                position: event.position,
                                tab_id: id,
                            });
                            this.columns_menu = None;
                            this.tag_menu = None;
                            this.tree_menu = None;
                            this.open_top_menu = None;
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_tab(id);
                        let found = this.tabs.iter().find(|tab| tab.id == id).map(|tab| {
                            let item = match tab.kind {
                                PageKind::Item(item_id) => Some(item_id),
                                _ => None,
                            };
                            (item, WebPageKind::from_page_kind(&tab.kind))
                        });
                        if let Some((item, page)) = found {
                            if let Some(item_id) = item {
                                this.selected = Some(item_id);
                                this.reset_detail_scroll();
                                this.select_tree_item(item_id, cx);
                            }
                            if let Some(page) = page {
                                this.last_web_page = Some(page);
                            }
                        }
                        this.search_menu_open = false;
                        cx.notify();
                    }))
                    .child(ui::icon(
                        icon,
                        11.,
                        if is_active {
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
                            .text_size(theme::ui_text(11.))
                            .text_color(rgb(if is_active {
                                theme::colors().text_strong
                            } else {
                                theme::colors().text
                            }))
                            .child(title),
                    )
                    .when(closable && (!dense || is_active), |tab| {
                        tab.child(
                            div()
                                .id(ElementId::named_usize("pane-tab-close", id as usize))
                                .size(px(16.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .tooltip(ui::tooltip(tr!(
                                    "关闭标签页（Shift 关闭右侧全部）",
                                    "Close tab (Shift closes all to the right)"
                                )))
                                .hover(|style| style.bg(rgb(theme::colors().active)))
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        if event.modifiers().shift {
                                            this.close_tabs_after(id, cx);
                                        } else {
                                            this.close_tab(id, window, cx);
                                        }
                                    },
                                ))
                                .child(ui::icon("x", 9., theme::colors().faint)),
                        )
                    }),
            );
            if !is_active && !next_active && index + 1 < tabs.len() {
                strip = strip.child(
                    div()
                        .w(px(1.))
                        .h(px(14.))
                        .flex_shrink_0()
                        .bg(rgb(theme::colors().border_soft)),
                );
            }
        }
        div()
            .id(ElementId::Name(format!("pane-tab-bar-{pane_id}").into()))
            .flex()
            .items_center()
            .h(theme::TAB_BAR_H)
            .min_w(px(0.))
            .bg(rgb(theme::colors().panel_alt))
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(strip)
            .child(
                div()
                    .id(ElementId::Name(format!("pane-tab-new-{pane_id}").into()))
                    .size(px(26.))
                    .mx(px(6.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("新建标签页", "New tab")))
                    // Match the tab hover step so the affordance stays visible
                    // against the strip's own tone.
                    .hover(|style| style.bg(rgb(theme::colors().active)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = this.next_tab_id;
                        this.next_tab_id += 1;
                        this.tabs.push(Tab {
                            id,
                            kind: PageKind::Home,
                            content: None,
                        });
                        if let Some(pane) = this.pane_mut(pane_id) {
                            pane.tabs.push(id);
                            pane.active = Some(id);
                        }
                        this.active_pane = pane_id;
                        this.active_tab = Some(id);
                        this.search_menu_open = false;
                        cx.notify();
                    }))
                    .child(ui::icon("plus", 13., theme::colors().muted)),
            )
            .into_any_element()
    }

    fn tab_drop_at(&self, position: gpui::Point<Pixels>) -> Option<TabDrop> {
        let mut hit: Option<(u64, Bounds<Pixels>)> = None;
        for (pane, bounds) in self.pane_bounds.borrow().iter() {
            if position.x >= bounds.left()
                && position.x <= bounds.right()
                && position.y >= bounds.top()
                && position.y <= bounds.bottom()
            {
                hit = Some((*pane, *bounds));
            }
        }
        let (pane, bounds) = hit?;
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width <= 0.0 || height <= 0.0 {
            return Some(TabDrop::Pane(pane));
        }
        let left = f32::from(position.x - bounds.left());
        let top = f32::from(position.y - bounds.top());
        let right = width - left;
        let bottom = height - top;
        let edges = [
            (left, SplitAxis::Horizontal, true, width),
            (right, SplitAxis::Horizontal, false, width),
            (top, SplitAxis::Vertical, true, height),
            (bottom, SplitAxis::Vertical, false, height),
        ];
        let (distance, axis, before, span) = edges
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        if distance < span * 0.28 {
            Some(TabDrop::Split { pane, axis, before })
        } else {
            Some(TabDrop::Pane(pane))
        }
    }

    fn work_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(split) = &self.split_drag {
            let current = match split.axis {
                SplitAxis::Horizontal => f32::from(event.position.x),
                SplitAxis::Vertical => f32::from(event.position.y),
            };
            let id = split.id;
            let fraction = split.fraction + (current - split.start) / split.total.max(1.0);
            self.set_split_fraction(id, fraction);
            cx.notify();
            return;
        }
        let Some(drag) = &self.tab_drag else {
            return;
        };
        let start = drag.start;
        let started = drag.started
            || (f32::from(event.position.x) - f32::from(start.x)).powi(2)
                + (f32::from(event.position.y) - f32::from(start.y)).powi(2)
                > 36.0;
        let drop = if started {
            self.tab_drop_at(event.position)
        } else {
            None
        };
        let changed = self
            .tab_drag
            .as_ref()
            .is_some_and(|drag| drag.drop != drop || drag.started != started);
        if let Some(drag) = self.tab_drag.as_mut() {
            drag.current = event.position;
            drag.started = started;
            drag.drop = drop;
        }
        if changed || started {
            cx.notify();
        }
    }

    fn work_mouse_up(
        &mut self,
        _: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.tab_drag.take() {
            if drag.started
                && let Some(drop) = drag.drop
            {
                self.drop_tab(drag.tab_id, drop, cx);
            }
            cx.notify();
        }
        if self.split_drag.take().is_some() {
            cx.notify();
        }
    }

    fn render_drag_ghost(&self) -> AnyElement {
        let Some(drag) = &self.tab_drag else {
            return div().into_any_element();
        };
        if !drag.started {
            return div().into_any_element();
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == drag.tab_id) else {
            return div().into_any_element();
        };
        div()
            .absolute()
            .left(px(f32::from(drag.current.x) - 40.))
            .top(px(f32::from(drag.current.y) - 14.))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_TAB))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .child(ui::icon(self.tab_icon(tab), 11., theme::colors().muted))
            .child(
                div()
                    .max_w(px(180.))
                    .truncate()
                    .text_size(theme::ui_text(11.))
                    .text_color(rgb(theme::colors().text))
                    .child(self.tab_title(tab)),
            )
            .into_any_element()
    }

    fn render_library_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .child(self.render_library_results(window, cx))
    }

    fn render_library_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = tr!("总览", "Overview").to_string();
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
                    .text_size(theme::ui_text(12.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(title),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(format!(
                        "{} SHOWN · {} TOTAL",
                        format_count(shown),
                        format_count(total)
                    )),
            );

        head = head.child(div().flex_1());

        let mut active_tags = self.tag_filter.iter().cloned().collect::<Vec<_>>();
        active_tags.sort();
        for tag in active_tags {
            let filter_tag = tag.clone();
            head = head.child(
                div()
                    .id(ElementId::Name(format!("active-tag-{tag}").into()))
                    .h(px(21.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(7.))
                    .rounded_sm()
                    .bg(rgb(theme::colors().selection))
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .tooltip(ui::tooltip(tr!("移除标签筛选", "Remove tag filter")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tag_filter.remove(&filter_tag);
                        this.refilter(cx);
                    }))
                    .child(tag)
                    .child(ui::icon("x", 8., theme::colors().accent)),
            );
        }

        head = head.child(
            div()
                .id("columns-button")
                .h(px(24.))
                .px(px(7.))
                .flex()
                .items_center()
                .gap_1()
                .rounded_sm()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .cursor_pointer()
                .tooltip(ui::tooltip(tr!("选择显示的列", "Choose columns")))
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    this.columns_menu = if this.columns_menu.is_some() {
                        None
                    } else {
                        Some(event.position())
                    };
                    this.tag_menu = None;
                    cx.notify();
                }))
                .child(ui::icon("columns", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("列", "COLUMNS")),
                ),
        );

        head = head.child(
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
                .tooltip(ui::tooltip(tr!("切换排序", "Change sorting")))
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
                        .text_size(theme::ui_text(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().muted))
                        .child(format!(
                            "{} · {}",
                            tr!("排序", "SORT"),
                            self.sort.short_label().to_uppercase()
                        )),
                ),
        );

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
                    .id("library-notice")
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
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(15.))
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
                            .tooltip(ui::tooltip(tr!("关闭提示", "Dismiss notice")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notice = None;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 12., theme::colors().yellow)),
                    ),
            );
        }

        let visible_columns = self
            .columns
            .iter()
            .filter(|column| column.visible)
            .cloned()
            .map(|mut column| {
                column.width = effective_column_width(&column);
                column
            })
            .collect::<Vec<_>>();
        let total_width = visible_columns
            .iter()
            .map(|column| column.width)
            .sum::<f32>()
            .max(480.0);

        results = results.child(
            div()
                .id("overview-table-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .overflow_scroll()
                .track_scroll(&self.table_scroll)
                .child(
                    div()
                        .w(px(total_width))
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(self.render_table_header(&visible_columns, cx))
                        .child({
                            let mut area = div()
                                .relative()
                                .flex_1()
                                .min_h(px(0.))
                                .child(self.render_list(visible_columns, window, cx));
                            if self.filtered.is_empty() {
                                area = area.child(self.render_empty_state(cx));
                            }
                            area
                        }),
                ),
        );

        results
    }

    fn render_table_header(&self, columns: &[ColumnState], cx: &mut Context<Self>) -> Div {
        let mut row = div()
            .h(theme::TABLE_HEADER_H)
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border));
        for column in columns {
            let key = column.key.clone();
            let is_tags = key == "tags";
            let mut cell = div()
                .relative()
                .h_full()
                .w(px(column.width))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .px(px(10.))
                .border_r_1()
                .border_color(rgb(theme::colors().border_soft))
                .child(ui::section_label(&column_label(&key)))
                .child(div().flex_1());
            if is_tags {
                let active = !self.tag_filter.is_empty();
                cell = cell
                    .cursor_pointer()
                    .when(active, |element| element.bg(rgb(theme::colors().selection)))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.tag_menu = Some(event.position);
                            this.columns_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(ui::icon(
                        "chevron-down",
                        10.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().faint
                        },
                    ));
            }
            let resize_key = key.clone();
            cell = cell.child(
                div()
                    .id(ElementId::Name(
                        format!("column-resize-{resize_key}").into(),
                    ))
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(6.))
                    .h_full()
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .hover(|style| style.bg(rgb(theme::colors().accent)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if let Some(index) = this
                                .columns
                                .iter()
                                .position(|column| column.key == resize_key)
                            {
                                this.column_resize = Some(ColumnResize {
                                    index,
                                    start_x: f32::from(event.position.x),
                                    start_width: this.columns[index].width,
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    ),
            );
            row = row.child(cell);
        }
        row
    }

    fn render_templates_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let templates_dir = self.library_root.join("templates");
        let _ = fs::create_dir_all(&templates_dir);
        let mut files: Vec<PathBuf> = fs::read_dir(&templates_dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.is_file()
                            && path
                                .extension()
                                .and_then(|extension| extension.to_str())
                                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort_by(|left, right| {
            let left_default = self
                .default_template
                .as_ref()
                .is_some_and(|path| path == left);
            let right_default = self
                .default_template
                .as_ref()
                .is_some_and(|path| path == right);
            right_default
                .cmp(&left_default)
                .then_with(|| left.file_name().cmp(&right.file_name()))
        });
        let template_count = files.len();
        let renaming_path = self
            .template_rename
            .as_ref()
            .map(|rename| rename.path.clone());
        let mut cards = div().flex().flex_col().gap_1().max_w(px(720.));
        for path in files {
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("template.md")
                .to_string();
            let row_id = format!("template-{}", path.display());
            if renaming_path.as_ref().is_some_and(|open| open == &path) {
                let input = self
                    .template_rename
                    .as_ref()
                    .map(|rename| rename.input.clone());
                if let Some(input) = input {
                    cards = cards.child(
                        div()
                            .id(ElementId::Name(format!("{row_id}-rename").into()))
                            .h(px(36.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                match event.keystroke.key.as_str() {
                                    "enter" => {
                                        this.commit_template_rename(cx);
                                        cx.stop_propagation();
                                    }
                                    "escape" => {
                                        this.cancel_template_rename(cx);
                                        cx.stop_propagation();
                                    }
                                    _ => {}
                                }
                            }))
                            .child(ui::icon("file-text", 12., theme::colors().accent))
                            .child(
                                div()
                                    .h(px(24.))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .px(px(6.))
                                    .overflow_hidden()
                                    .rounded_sm()
                                    .bg(rgb(theme::colors().bg))
                                    .border_1()
                                    .border_color(rgb(theme::colors().accent))
                                    .child(input),
                            )
                            .child(
                                div()
                                    .id("template-rename-confirm")
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.commit_template_rename(cx);
                                    }))
                                    .child(ui::icon("check", 10., theme::colors().accent)),
                            )
                            .child(
                                div()
                                    .id("template-rename-cancel")
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_template_rename(cx);
                                    }))
                                    .child(ui::icon("x", 9., theme::colors().faint)),
                            ),
                    );
                }
                continue;
            }
            let open_path = path.clone();
            let rename_path = path.clone();
            let default_path = path.clone();
            let is_default = self
                .default_template
                .as_ref()
                .is_some_and(|default| default == &path);
            cards = cards.child(
                div()
                    .id(ElementId::Name(row_id.clone().into()))
                    .h(px(36.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_template(open_path.clone(), window, cx);
                    }))
                    .child(ui::icon("file-text", 12., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(file_name),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("{row_id}-rename-button").into()))
                            .size(px(22.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!("重命名模板", "Rename template")))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.start_template_rename(rename_path.clone(), window, cx);
                            }))
                            .child(ui::icon("pencil", 11., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("{row_id}-default-button").into()))
                            .h(px(22.))
                            .px(px(6.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(is_default, |button| {
                                button
                                    .bg(rgba((theme::colors().accent << 8) | 0x18))
                                    .border_1()
                                    .border_color(rgba((theme::colors().accent << 8) | 0x45))
                            })
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .tooltip(ui::tooltip(if is_default {
                                tr!("取消默认模板", "Clear default template")
                            } else {
                                tr!("设为默认模板", "Set as default template")
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_default_template(default_path.clone(), cx);
                            }))
                            .child(ui::icon(
                                if is_default { "check" } else { "plus" },
                                10.,
                                if is_default {
                                    theme::colors().accent
                                } else {
                                    theme::colors().muted
                                },
                            ))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(if is_default {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(if is_default {
                                        tr!("默认", "Default")
                                    } else {
                                        tr!("设为默认", "Set default")
                                    }),
                            ),
                    ),
            );
        }
        if template_count == 0 {
            cards = cards.child(
                div()
                    .p(px(12.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "还没有模板。点击“新建模板”创建，或在 templates 文件夹添加 Markdown 文件。",
                        "No templates yet. Create one here or add Markdown files to the templates folder."
                    )),
            );
        }
        div()
            .id("templates-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(19.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("模板", "Templates")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "模板保存在书库根目录的 templates 文件夹；设为默认后，新建条目会自动复制它的结构（不填入内容）。",
                                        "Templates live in the library's templates folder. The default one is copied into every new entry's note without filling it in."
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("new-template")
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let path = this.library_root.join("templates").join(format!(
                                    "{} {}.md",
                                    tr!("未命名模板", "Untitled template"),
                                    this.next_tab_id
                                ));
                                let _ = fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
                                let _ = fs::write(&path, "");
                                this.open_template(path, window, cx);
                            }))
                            .child(ui::icon("plus", 11., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("新建模板", "New template")),
                            ),
                    ),
            )
            .child(div().h(px(14.)))
            .child(cards)
            .into_any_element()
    }

    /// Edit page behind the last row of the Online menu. Every catalog entry
    /// gets a checkbox; checked entries appear in the menu in alphabetical
    /// order. The menu itself always keeps this page one click away.
    fn render_online_sources_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let store = self.online_sources.clone();
        let enabled = store.borrow().enabled.clone();
        let total = online_sources::SOURCES.len();
        let count = enabled.len();
        let mut body = div().flex().flex_col().gap_5().max_w(px(980.));
        for field in online_sources::OnlineField::ALL {
            let mut cards = div().flex().flex_wrap().items_start().gap_2();
            for source in online_sources::SOURCES
                .iter()
                .filter(|source| source.field == field)
            {
                let checked = enabled.iter().any(|id| id == source.id);
                let id = source.id;
                let toggle_store = store.clone();
                cards = cards.child(
                    div()
                        .id(ElementId::Name(
                            format!("online-source-{}", source.id).into(),
                        ))
                        .w(px(300.))
                        .min_h(theme::ui_metric(62.))
                        .flex()
                        .items_start()
                        .gap_2()
                        .p(px(10.))
                        .rounded(px(7.))
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(if checked {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .cursor_pointer()
                        .hover(|style| style.border_color(rgb(theme::colors().accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            {
                                let mut store = toggle_store.borrow_mut();
                                store.toggle(id);
                                let _ = store.save();
                            }
                            this.close_top_menu(cx);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(theme::ui_metric(15.))
                                .mt(px(1.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(3.))
                                .when(checked, |box_| box_.bg(rgb(theme::colors().accent)))
                                .when(!checked, |box_| {
                                    box_.border_1().border_color(rgb(theme::colors().muted))
                                })
                                .when(checked, |box_| {
                                    box_.child(ui::icon("check", 9., theme::colors().bg))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(ui::icon(source.icon, 11., theme::colors().muted))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(theme::ui_text(11.))
                                                .font_weight(theme::semibold())
                                                .text_color(rgb(theme::colors().text_strong))
                                                .child(source.name),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.5))
                                        .text_color(rgb(theme::colors().muted))
                                        .child(source.description()),
                                ),
                        ),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon(field.icon(), 12., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(12.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(field.label()),
                            ),
                    )
                    .child(cards),
            );
        }
        let reset_store = store.clone();
        div()
            .id("online-sources-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(19.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("在线文献库", "Online libraries")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "勾选后显示在顶部菜单中，按名称排序；菜单末尾始终保留「编辑」。各站点页面内的「导入」按钮会把论文保存到当前书库。",
                                        "Checked libraries appear in the menu sorted by name; Edit stays at the bottom. Use Import on a site to save papers into the current library."
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(if i18n::is_zh() {
                                        format!("已选 {count} / {total}")
                                    } else {
                                        format!("{count} of {total} selected")
                                    }),
                            )
                            .child(
                                div()
                                    .id("online-sources-reset")
                                    .h(px(26.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        {
                                            let mut store = reset_store.borrow_mut();
                                            *store = online_sources::OnlineSourceStore::default();
                                            let _ = store.save();
                                        }
                                        this.close_top_menu(cx);
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("恢复默认", "Restore defaults")),
                                    ),
                            ),
                    ),
            )
            .child(div().h(px(16.)))
            .child(body)
            .into_any_element()
    }

    fn render_prompts_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let prompts_dir = self.library_root.join("prompts");
        let _ = fs::create_dir_all(&prompts_dir);
        let mut files: Vec<PathBuf> = fs::read_dir(&prompts_dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.is_file()
                            && path
                                .extension()
                                .and_then(|extension| extension.to_str())
                                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort_by(|left, right| {
            let left_modified = left
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok();
            let right_modified = right
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok();
            right_modified
                .cmp(&left_modified)
                .then_with(|| left.file_name().cmp(&right.file_name()))
        });

        let editing_path = self.prompt_edit.as_ref().map(|edit| edit.path.clone());
        let mut cards = div().flex().flex_wrap().items_start().gap_3();
        for path in &files {
            let title = path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("prompt")
                .to_string();
            let row_id = format!("prompt-{}", path.display());
            if editing_path.as_ref().is_some_and(|open| open == path) {
                let input = self.prompt_edit.as_ref().map(|edit| edit.input.clone());
                if let Some(input) = input {
                    cards = cards.child(
                        div()
                            .id(ElementId::Name(format!("{row_id}-editor").into()))
                            .w(px(300.))
                            .h(px(244.))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p(px(12.))
                            .rounded(px(9.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().accent))
                            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key == "enter"
                                    && event.keystroke.modifiers.control
                                {
                                    this.save_prompt_edit(cx);
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "escape" {
                                    this.cancel_prompt_edit(cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(ui::icon("sparkles", 12., theme::colors().accent))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(11.5))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(title),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_hidden()
                                    .rounded(px(6.))
                                    .bg(rgb(theme::colors().bg))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .child(
                                        Textarea::new(&input)
                                            .appearance(false)
                                            .bordered(false)
                                            .h_full()
                                            .w_full()
                                            .p(px(8.))
                                            .text_size(theme::ui_text(11.5))
                                            .line_height(theme::ui_text(18.)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w(px(0.))
                                            .text_size(theme::ui_text(8.5))
                                            .font_family(theme::MONO)
                                            .text_color(rgb(theme::colors().faint))
                                            .child(tr!(
                                                "Ctrl+Enter 保存 · Esc 取消",
                                                "Ctrl+Enter save · Esc cancel"
                                            )),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .id(ElementId::Name(format!("{row_id}-cancel").into()))
                                            .h(px(26.))
                                            .px(px(9.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(5.))
                                            .border_1()
                                            .border_color(rgb(theme::colors().border))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_prompt_edit(cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(9.5))
                                                    .text_color(rgb(theme::colors().text))
                                                    .child(tr!("取消", "Cancel")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(format!("{row_id}-save").into()))
                                            .h(px(26.))
                                            .px(px(9.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(5.))
                                            .bg(rgb(theme::colors().accent))
                                            .cursor_pointer()
                                            .hover(|style| style.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_prompt_edit(cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(9.5))
                                                    .text_color(rgb(theme::colors().bg))
                                                    .child(tr!("保存", "Save")),
                                            ),
                                    ),
                            ),
                    );
                }
                continue;
            }

            let content = fs::read_to_string(path).unwrap_or_default();
            let preview = prompt_preview(&content);
            let edit_path = path.clone();
            let insert_content = content.clone();
            cards = cards.child(
                div()
                    .id(ElementId::Name(row_id.clone().into()))
                    .w(px(300.))
                    .h(px(216.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(12.))
                    .rounded(px(9.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("sparkles", 12., theme::colors().accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(theme::ui_text(11.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("{row_id}-edit").into()))
                                    .size(px(24.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .tooltip(ui::tooltip(tr!("编辑提示词", "Edit prompt")))
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_prompt_edit(edit_path.clone(), window, cx);
                                    }))
                                    .child(ui::icon("pencil", 11., theme::colors().muted)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(17.))
                            .text_color(if content.trim().is_empty() {
                                rgb(theme::colors().faint)
                            } else {
                                rgb(theme::colors().text)
                            })
                            .child(preview),
                    )
                    .child(
                        div().flex().items_center().child(div().flex_1()).child(
                            div()
                                .id(ElementId::Name(format!("{row_id}-insert").into()))
                                .h(px(26.))
                                .px(px(9.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(5.))
                                .bg(rgb(theme::colors().accent))
                                .cursor_pointer()
                                .hover(|style| style.opacity(0.9))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_agent_tab(cx);
                                    let content = insert_content.clone();
                                    this.agent.update(cx, |agent, cx| {
                                        agent.insert_prompt(&content, window, cx);
                                    });
                                    this.set_status(
                                        tr!(
                                            "提示词已插入 Agent 对话框",
                                            "Prompt inserted into the agent composer"
                                        ),
                                        cx,
                                    );
                                }))
                                .child(ui::icon("arrow-up", 10., theme::colors().bg))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(9.5))
                                        .text_color(rgb(theme::colors().bg))
                                        .child(tr!("插入 Agent", "Insert into Agent")),
                                ),
                        ),
                    ),
            );
        }
        if files.is_empty() {
            cards = cards.child(
                div()
                    .p(px(12.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "还没有提示词。点击“新建提示词”创建第一张卡片。",
                        "No prompts yet. Create the first card with “New prompt”."
                    )),
            );
        }

        div()
            .id("prompts-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(19.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("提示词", "Prompts")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "把常用指令保存成卡片，一键插入右侧 Agent。",
                                        "Save frequent instructions as cards and insert them into the agent."
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("new-prompt")
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_prompt(window, cx);
                            }))
                            .child(ui::icon("plus", 11., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("新建提示词", "New prompt")),
                            ),
                    ),
            )
            .child(div().h(px(14.)))
            .child(cards)
            .into_any_element()
    }

    fn render_web_page_toolbar(
        &self,
        kind: WebPageKind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let url_input = self.web_url_inputs.get(&kind).cloned();
        let url_focused = url_input
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
        let page_url = url_input
            .as_ref()
            .map(|input| input.read(cx).content().to_string())
            .unwrap_or_default();
        let bookmarked = !page_url.is_empty() && self.bookmarks.borrow().contains_url(&page_url);
        let page_title = self
            .web_page_titles
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| kind.display_name().to_string());
        let mut toolbar = div()
            .h(theme::TAB_BAR_H)
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .px(px(8.))
            .bg(rgb(theme::colors().panel))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .child(self.icon_button_with_tooltip(
                ElementId::Name(format!("{}-page-back", kind.key()).into()),
                "arrow-left",
                tr!("后退", "Back"),
                false,
                cx,
                move |this, _, _, cx| {
                    if let Some(page) = this.web_page(kind) {
                        page.go_back();
                    }
                },
            ))
            .child(self.icon_button_with_tooltip(
                ElementId::Name(format!("{}-page-forward", kind.key()).into()),
                "arrow-right",
                tr!("前进", "Forward"),
                false,
                cx,
                move |this, _, _, cx| {
                    if let Some(page) = this.web_page(kind) {
                        page.go_forward();
                    }
                },
            ))
            .child(self.icon_button_with_tooltip(
                ElementId::Name(format!("{}-page-refresh", kind.key()).into()),
                "refresh",
                tr!("刷新", "Refresh"),
                false,
                cx,
                move |this, _, _, cx| {
                    if let Some(page) = this.web_page(kind) {
                        page.reload();
                    }
                },
            ));
        if let Some(input) = url_input {
            let focus_input = input.clone();
            toolbar = toolbar.child(
                div()
                    .id(ElementId::Name(format!("{}-url-bar", kind.key()).into()))
                    .ml(px(4.))
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(8.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(if url_focused {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let focus = focus_input.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }))
                    .child(ui::icon(
                        "globe",
                        11.,
                        if url_focused {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(div().flex_1().min_w(px(0.)).child(input)),
            );
        }
        let star_url = page_url.clone();
        toolbar = toolbar.child(self.icon_button_with_tooltip(
            ElementId::Name(format!("{}-page-bookmark", kind.key()).into()),
            if bookmarked { "star-filled" } else { "star" },
            if bookmarked {
                tr!("编辑书签", "Edit bookmark")
            } else {
                tr!("添加书签", "Add bookmark")
            },
            bookmarked,
            cx,
            move |this, event, _, cx| {
                this.open_bookmark_popup(
                    star_url.clone(),
                    page_title.clone(),
                    event.position(),
                    cx,
                );
            },
        ));
        let external_url = page_url;
        toolbar = toolbar.child(self.icon_button_with_tooltip(
            ElementId::Name(format!("{}-page-open-external", kind.key()).into()),
            "external-link",
            tr!("在默认浏览器中打开", "Open in default browser"),
            false,
            cx,
            move |_, _, _, cx| {
                if ui::web_page::is_web_url(&external_url) {
                    cx.open_url(&external_url);
                }
            },
        ));
        toolbar
    }

    fn render_web_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        visible: bool,
        kind: WebPageKind,
    ) -> AnyElement {
        let name = kind.name();
        let page = div()
            .id(ElementId::Name(format!("{name}-page").into()))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg));

        if let Some(web_page) = self.web_page(kind) {
            return page
                .child(self.render_web_page_toolbar(kind, window, cx))
                .child(web_page.element(visible))
                .into_any_element();
        }

        let (title, detail) = if ui::web_page::SUPPORTED {
            match self.web_page_error(kind) {
                Some(error) => (
                    if i18n::is_zh() {
                        format!("无法加载 {name}")
                    } else {
                        format!("Could not load {name}")
                    },
                    format!(
                        "{}\n{}",
                        tr!(
                            "内嵌浏览器启动失败，请在默认浏览器中打开。",
                            "The embedded browser could not start. Open the site in your default browser instead."
                        ),
                        error
                    ),
                ),
                None => (
                    if i18n::is_zh() {
                        format!("正在打开 {name}")
                    } else {
                        format!("Opening {name}")
                    },
                    match kind {
                        WebPageKind::Ccfddl => tr!(
                            "会议截止日期页面正在加载。",
                            "The conference deadline page is loading."
                        )
                        .to_string(),
                        WebPageKind::Coolpaper => tr!(
                            "论文推荐页面正在加载，每篇论文旁会显示「导入」按钮。",
                            "Paper recommendations are loading. Each paper will get an Import button."
                        )
                        .to_string(),
                        WebPageKind::HuggingFace => tr!(
                            "每日论文页面正在加载，每篇论文旁会显示「导入」按钮。",
                            "Daily papers are loading. Each paper will get an Import button."
                        )
                        .to_string(),
                        WebPageKind::PapersWithCode => tr!(
                            "论文列表正在加载，每篇论文旁会显示「导入」按钮。",
                            "Papers are loading. Each paper will get an Import button."
                        )
                        .to_string(),
                        WebPageKind::Scholar => tr!(
                            "搜索结果加载后，每条结果下方会显示「导入」按钮。若出现人机验证，请先在页面内完成。",
                            "After results load, each result gets an Import button. Complete any human verification in the page first."
                        )
                        .to_string(),
                        WebPageKind::Scopus => tr!(
                            "搜索结果加载后，每条文献会显示「导入」按钮。机构登录或验证请在页面内完成。",
                            "Each result gets an Import button after the search loads. Complete institutional login or verification in the page."
                        )
                        .to_string(),
                        WebPageKind::CvfOpenAccess => tr!(
                            "论文列表正在加载，每篇论文旁会显示「导入」按钮。",
                            "The paper list is loading. Each paper will get an Import button."
                        )
                        .to_string(),
                        WebPageKind::Arxiv => tr!(
                            "arXiv 页面正在加载；检索或列表页的每篇论文旁会显示「导入」按钮。",
                            "arXiv is loading; search and listing pages will get an Import button for each paper."
                        )
                        .to_string(),
                        WebPageKind::Source(_) => tr!(
                            "页面正在加载；检索或列表页的论文旁会显示「导入」按钮。",
                            "The page is loading; papers in search and listing pages will get an Import button."
                        )
                        .to_string(),
                    },
                ),
            }
        } else {
            (
                tr!(
                    "当前平台不支持内嵌网页",
                    "Embedded web pages are unavailable"
                )
                .to_string(),
                if i18n::is_zh() {
                    format!("请在默认浏览器中打开 {name}。")
                } else {
                    format!("Open {name} in your default browser instead.")
                },
            )
        };

        let mut actions = div().flex().items_center().gap_2();
        if ui::web_page::SUPPORTED {
            actions = actions.child(
                div()
                    .id(ElementId::Name(format!("{name}-retry").into()))
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.retry_web_page(kind, window, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("重试", "Retry")),
                    ),
            );
        }
        actions = actions.child(
            div()
                .id(ElementId::Name(format!("{name}-open-browser").into()))
                .h(px(30.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(5.))
                .bg(rgb(theme::colors().panel_alt))
                .border_1()
                .border_color(rgb(theme::colors().border))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::colors().hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_web_page_externally(kind, cx);
                }))
                .child(ui::icon("external-link", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(10.5))
                        .text_color(rgb(theme::colors().text))
                        .child(tr!("在浏览器中打开", "Open in browser")),
                ),
        );

        page.child(
            div()
                .flex()
                .flex_1()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .size(px(52.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(14.))
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .child(ui::icon(kind.icon(), 24., theme::colors().accent)),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(16.))
                        .font_weight(theme::semibold())
                        .text_color(rgb(theme::colors().text_strong))
                        .child(name),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(12.))
                        .text_color(rgb(theme::colors().text))
                        .child(title),
                )
                .child(
                    div()
                        .max_w(px(460.))
                        .text_center()
                        .text_size(theme::ui_text(10.5))
                        .line_height(theme::ui_text(16.))
                        .text_color(rgb(theme::colors().muted))
                        .child(detail),
                )
                .child(actions)
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(kind.url()),
                ),
        )
        .into_any_element()
    }

    fn render_image_page(&self, path: &Path) -> AnyElement {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("image")
            .to_string();
        div()
            .id("image-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().panel_alt))
            .child(
                div()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("file", 13., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(path.display().to_string()),
                    ),
            )
            .child(
                div()
                    .id("image-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_scroll()
                    .p(px(20.))
                    .flex()
                    .justify_center()
                    .items_start()
                    .child(
                        gpui::img(path.to_path_buf())
                            .max_w(px(1400.))
                            .max_h(px(1400.))
                            .shadow_lg(),
                    ),
            )
            .into_any_element()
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

        // The home page doubles as the tab launcher: every page the menus can
        // open is offered here, including a blank browser tab.
        let launcher = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(self.home_action(
                "home-open-library",
                "table",
                tr!("总览", "Overview"),
                tr!("浏览与筛选全部文献", "Browse and filter every item"),
                cx,
                |this, _, _, cx| {
                    this.filter = ViewFilter::All;
                    this.ensure_library_tab(cx);
                    this.refilter(cx);
                },
            ))
            .child(self.home_action(
                "home-open-agent",
                "sparkles",
                "Agent",
                tr!("检索、写笔记与自动化", "Search, notes and automations"),
                cx,
                |this, _, _, cx| this.open_agent_tab(cx),
            ))
            .child(self.home_action(
                "home-open-browser",
                "globe",
                tr!("浏览器", "Browser"),
                tr!("空白浏览器标签页", "A blank browser tab"),
                cx,
                |this, _, window, cx| {
                    this.open_browser_tab(None, window, cx);
                },
            ))
            .child(self.home_action(
                "home-open-bookmarks",
                "star",
                tr!("书签管理器", "Bookmarks"),
                tr!("管理收藏的网页", "Manage saved web pages"),
                cx,
                |this, _, _, cx| this.open_bookmark_manager_tab(cx),
            ));

        let mut views = div().flex().flex_wrap().gap_2();
        views = views
            .child(self.home_chip(
                "home-view-stats",
                "columns",
                tr!("文献库统计图", "Library statistics"),
                cx,
                |this, _, _, cx| this.open_library_stats_tab(cx),
            ))
            .child(self.home_chip(
                "home-view-graph",
                "network",
                tr!("双链关系图", "Backlink graph"),
                cx,
                |this, _, _, cx| this.open_graph_tab(cx),
            ))
            .child(self.home_chip(
                "home-view-citation",
                "network",
                tr!("引用关系图", "Citation graph"),
                cx,
                |this, _, _, cx| this.open_citation_graph_tab(cx),
            ));

        let mut tools = div().flex().flex_wrap().gap_2();
        tools = tools
            .child(self.home_chip(
                "home-tool-autodl",
                "globe",
                "AutoDL",
                cx,
                |this, _, window, cx| {
                    this.open_browser_url("https://www.autodl.com/login", window, cx);
                },
            ))
            .child(self.home_chip(
                "home-tool-overleaf",
                "globe",
                "Overleaf",
                cx,
                |this, _, window, cx| {
                    this.open_browser_url("https://cn.overleaf.com/login", window, cx);
                },
            ))
            .child(self.home_chip(
                "home-tool-ccfddl",
                "globe",
                "CCFDDL",
                cx,
                |this, _, window, cx| {
                    this.open_web_page_tab(WebPageKind::Ccfddl, window, cx);
                },
            ))
            .child(self.home_chip(
                "home-tool-bib",
                "download",
                tr!("导出 BibTeX", "Export BibTeX"),
                cx,
                |this, _, _, cx| this.open_bib_export_tab(cx),
            ));

        let mut settings = div().flex().flex_wrap().gap_2();
        settings = settings
            .child(self.home_chip(
                "home-set-settings",
                "settings",
                tr!("OpenLiterature 设置", "Settings"),
                cx,
                |this, _, window, cx| this.open_settings(window, cx),
            ))
            .child(self.home_chip(
                "home-set-templates",
                "file-plus",
                tr!("笔记模板", "Note templates"),
                cx,
                |this, _, _, cx| this.open_templates_tab(cx),
            ))
            .child(self.home_chip(
                "home-set-translate",
                "globe",
                tr!("划词翻译", "Selection translation"),
                cx,
                |this, _, _, cx| this.open_translate_tab(cx),
            ))
            .child(self.home_chip(
                "home-set-fulltranslate",
                "book-open",
                tr!("全文翻译", "Full translation"),
                cx,
                |this, _, _, cx| this.open_full_translate_tab(cx),
            ))
            .child(self.home_chip(
                "home-set-agent",
                "plug",
                tr!("Agent 配置", "Agent setup"),
                cx,
                |this, _, _, cx| this.open_agent_config_tab(cx),
            ))
            .child(self.home_chip(
                "home-set-automations",
                "clock",
                tr!("自动化任务", "Automations"),
                cx,
                |this, _, window, cx| this.open_automations_tab(window, cx),
            ))
            .child(self.home_chip(
                "home-set-prompts",
                "sparkles",
                tr!("提示词", "Prompts"),
                cx,
                |this, _, _, cx| this.open_prompts_tab(cx),
            ))
            .child(self.home_chip(
                "home-set-skills",
                "book-open",
                tr!("技能", "Skills"),
                cx,
                |this, _, _, cx| this.open_agent_tool_page(AgentToolPage::Skills, cx),
            ))
            .child(
                self.home_chip("home-set-mcp", "network", "MCP", cx, |this, _, _, cx| {
                    this.open_agent_tool_page(AgentToolPage::Mcp, cx)
                }),
            )
            .child(self.home_chip(
                "home-set-models",
                "sparkles",
                tr!("模型", "Models"),
                cx,
                |this, _, _, cx| this.open_agent_tool_page(AgentToolPage::Models, cx),
            ));

        // Every enabled online library is a page of its own in the menus, so
        // the launcher lists them individually next to the editor.
        let sources = self.online_sources.borrow().menu_sources();
        let mut online = div().flex().flex_wrap().gap_2();
        for source in sources {
            online = online.child(self.home_chip(
                ElementId::Name(format!("home-source-{}", source.id).into()),
                source.icon,
                source.name,
                cx,
                move |this, _, window, cx| {
                    this.open_web_page_tab(WebPageKind::from_source(source), window, cx);
                },
            ));
        }
        online = online.child(self.home_chip(
            "home-sources-edit",
            "pencil",
            tr!("编辑在线文献库", "Edit online libraries"),
            cx,
            |this, _, _, cx| this.open_online_sources_tab(cx),
        ));

        card = card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        gpui::img("branding/icon-256.png".to_string())
                            .size(px(52.))
                            .rounded(px(12.))
                            .overflow_hidden(),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(22.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child("OpenLiterature"),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.5))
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
                    .text_size(theme::ui_text(9.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(self.library_root.display().to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(ui::section_label(tr!("打开标签页", "OPEN A TAB")))
                    .child(launcher)
                    .child(ui::section_label(tr!("视图", "VIEWS")))
                    .child(views)
                    .child(ui::section_label(tr!("在线文献库", "ONLINE LIBRARIES")))
                    .child(online)
                    .child(ui::section_label(tr!("工具", "TOOLS")))
                    .child(tools)
                    .child(ui::section_label(tr!("设置", "SETTINGS")))
                    .child(settings),
            );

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
                                .text_size(theme::ui_text(11.))
                                .text_color(rgb(theme::colors().text))
                                .child(item.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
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
                            .text_size(theme::ui_text(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(detail),
                    ),
            )
    }

    /// A compact launcher entry for one openable tab on the home page.
    fn home_chip(
        &self,
        id: impl Into<ElementId>,
        icon_name: &'static str,
        title: &'static str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(theme::RADIUS_CONTROL))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .hover(|style| {
                style
                    .border_color(rgb(theme::colors().accent))
                    .bg(rgb(theme::colors().hover))
            })
            .cursor_pointer()
            .on_click(cx.listener(on_click))
            .child(ui::icon(icon_name, 12., theme::colors().muted))
            .child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(theme::colors().text))
                    .child(title),
            )
    }

    fn home_stat(&self, value: String, label: &'static str) -> impl IntoElement {
        div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(
                div()
                    .text_size(theme::ui_text(20.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(value),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(label),
            )
    }

    fn render_list(
        &mut self,
        columns: Vec<ColumnState>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = self.filtered.len();
        div().absolute().top_0().left_0().size_full().child(
            uniform_list(
                "library-items",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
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
                        let mut row = div()
                            .id(ElementId::named_usize("item-row", index))
                            .h(px(34.))
                            .w_full()
                            .flex()
                            .items_center()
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
                                this.open_item_tab(item_id, cx);
                            }));
                        for column in &columns {
                            let width = column.width;
                            let key = column.key.as_str();
                            let cell = if key == "title" {
                                div()
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .min_w(px(0.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px(px(10.))
                                    .child(
                                        div()
                                            .w(px(3.))
                                            .h(px(16.))
                                            .flex_shrink_0()
                                            .rounded_sm()
                                            .bg(rgb(type_color)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(11.5))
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
                                    .child(if pdf {
                                        ui::icon("paperclip", 11., theme::colors().faint)
                                            .into_any_element()
                                    } else {
                                        div().into_any_element()
                                    })
                            } else if key == "tags" {
                                let mut tags = div()
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .min_w(px(0.))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px(px(10.))
                                    .overflow_hidden();
                                for (tag_index, tag) in item.tags.iter().enumerate() {
                                    let tag_name = tag.clone();
                                    let tag_color = this.tag_color_for(tag);
                                    tags = tags.child(
                                        ui::tag_chip(tag, tag_color)
                                            .id(ElementId::Name(
                                                format!("overview-tag-{index}-{tag_index}").into(),
                                            ))
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .hover(|style| {
                                                style.border_color(rgb(theme::colors().accent))
                                            })
                                            .tooltip(ui::tooltip(tr!(
                                                "按此标签筛选",
                                                "Filter by this tag"
                                            )))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.apply_tag_filter(tag_name.clone(), cx);
                                            })),
                                    );
                                }
                                if item.tags.is_empty() {
                                    tags = tags.child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .text_color(rgb(theme::colors().faint))
                                            .child("—"),
                                    );
                                }
                                tags
                            } else {
                                let (text, color, mono) = this.column_cell(item, key, selected);
                                let empty = text.trim().is_empty();
                                div()
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .min_w(px(0.))
                                    .truncate()
                                    .px(px(10.))
                                    .text_size(theme::ui_text(10.))
                                    .line_height(theme::ui_text(14.))
                                    .when(mono, |element| element.font_family(theme::MONO))
                                    .text_color(rgb(if empty {
                                        theme::colors().faint
                                    } else {
                                        color
                                    }))
                                    .child(if empty { "—".to_string() } else { text })
                            };
                            row = row.child(cell);
                        }
                        rows.push(row);
                    }
                    rows
                }),
            )
            .size_full()
            .track_scroll(&self.scroll_handle),
        )
    }

    fn column_cell(&self, item: &Item, key: &str, selected: bool) -> (String, u32, bool) {
        let text_color = if selected {
            theme::colors().text
        } else {
            theme::colors().muted
        };
        let value = match key {
            "creators" => item.creator_summary(3),
            "itemType" => item.type_label().to_string(),
            "year" => item.year_label(),
            "date" => item.date.clone(),
            "publication" => item.publication.clone(),
            "tags" => item.tags.join(", "),
            "abstractNote" => item.abstract_note.replace(['\n', '\r'], " "),
            "key" => item.key.clone(),
            "doi" | "url" | "isbn" | "issn" => item.metadata_value(key),
            _ => item.metadata_value(key),
        };
        let mono = matches!(key, "year" | "doi" | "url" | "isbn" | "issn" | "key");
        (value, text_color, mono)
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> Div {
        let has_query = !self.query.is_empty();
        let has_tags = !self.tag_filter.is_empty();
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
                    .text_size(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().text))
                    .child(if has_query {
                        tr!("没有匹配的文献", "No items match this search")
                    } else if has_tags {
                        tr!("没有符合标签筛选的文献", "No items match these tags")
                    } else {
                        tr!("此视图暂无文献", "This view has no items")
                    }),
            )
            .child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(if has_query {
                        tr!(
                            "试试更短的关键词、标签或作者名。",
                            "Try a shorter query, a tag, or an author name."
                        )
                    } else if has_tags {
                        tr!(
                            "减少选中的标签，或清除标签筛选。",
                            "Select fewer tags or clear the tag filter."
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
                            .text_size(theme::ui_text(10.))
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

    fn render_field_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = &self.field_editor else {
            return div().into_any_element();
        };
        if editor.field == EditField::ItemType {
            return self.render_item_type_editor(editor.item_id, cx);
        }
        match &editor.input {
            FieldInput::Single(input) => {
                let input = input.clone();
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.submit_field_edit_on_blur(cx);
                    }))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => {
                                this.submit_field_edit(cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.cancel_field_edit(cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(div().flex_1().min_w(px(0.)).child(input))
                    .into_any_element()
            }
            FieldInput::Multi(input) => {
                let input = input.clone();
                let authors = editor.field == EditField::Authors;
                let guidance = if authors {
                    tr!(
                        "每行一位作者 · 失焦或 Ctrl+Enter 保存 · Esc 取消",
                        "One author per line · Blur or Ctrl+Enter saves · Esc cancels"
                    )
                    .to_string()
                } else {
                    tr!(
                        "失焦或 Ctrl+Enter 保存 · Esc 取消",
                        "Blur or Ctrl+Enter saves · Esc cancels"
                    )
                    .to_string()
                };
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(6.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.submit_field_edit_on_blur(cx);
                    }))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" if event.keystroke.modifiers.control => {
                                this.submit_field_edit(cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.cancel_field_edit(cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(
                        div()
                            .w_full()
                            .h(if authors {
                                theme::ui_metric(180.)
                            } else {
                                px(210.)
                            })
                            .min_w(px(0.))
                            .child(
                                Textarea::new(&input)
                                    .appearance(false)
                                    .bordered(false)
                                    .h_full()
                                    .w_full()
                                    .p(px(4.))
                                    .text_size(theme::ui_text(11.5))
                                    .line_height(theme::ui_text(19.)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(guidance),
                    )
                    .into_any_element()
            }
            FieldInput::Tags { input, tags } => {
                let input = input.clone();
                let tags = tags.clone();
                let mut panel = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p(px(8.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().accent))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.submit_field_edit_on_blur(cx);
                    }))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" {
                            this.cancel_field_edit(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::section_label(tr!("当前标签", "CURRENT TAGS")))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(format_count(tags.len())),
                            ),
                    );
                if tags.is_empty() {
                    panel = panel.child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("尚未添加标签", "No tags yet")),
                    );
                } else {
                    let mut selected = div().flex().flex_wrap().gap_1();
                    for (index, tag) in tags.iter().enumerate() {
                        let name = tag.clone();
                        let filter_tag = tag.clone();
                        let tag_color = self.tag_color_for(tag);
                        selected = selected.child(
                            div()
                                .id(ElementId::named_usize("editor-tag", index))
                                .h(px(22.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(4.))
                                .bg(rgba((tag_color << 8) | 0x18))
                                .border_1()
                                .border_color(rgba((tag_color << 8) | 0x55))
                                .cursor_pointer()
                                .tooltip(ui::tooltip(tr!("移除标签", "Remove tag")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_editor_tag(filter_tag.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(10.))
                                        .text_color(rgb(tag_color))
                                        .child(name),
                                )
                                .child(ui::icon("x", 8., tag_color)),
                        );
                    }
                    panel = panel.child(selected);
                }
                panel = panel
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(theme::colors().panel))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(div().flex_1().min_w(px(0.)).child(input))
                            .child(
                                div()
                                    .id("editor-add-tag")
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .tooltip(ui::tooltip(tr!("添加自定义标签", "Add custom tag")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.add_tag_from_input(cx);
                                    }))
                                    .child(ui::icon("plus", 11., theme::colors().accent)),
                            ),
                    )
                    .child(ui::section_label(tr!("选择已有标签", "CHOOSE EXISTING")))
                    .child({
                        let mut existing = div().flex().flex_wrap().gap_1();
                        let mut count = 0;
                        for tag in &self.library.tags {
                            if tags.iter().any(|selected| selected == &tag.name) {
                                continue;
                            }
                            count += 1;
                            let name = tag.name.clone();
                            let add_tag = tag.name.clone();
                            existing = existing.child(
                                div()
                                    .id(ElementId::Name(format!("library-tag-{name}").into()))
                                    .h(px(22.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(4.))
                                    .bg(rgb(theme::colors().elevated))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .cursor_pointer()
                                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_editor_tag(add_tag.clone(), cx);
                                    }))
                                    .child(ui::icon("plus", 8., theme::colors().muted))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .text_color(rgb(theme::colors().text))
                                            .child(name),
                                    ),
                            );
                        }
                        if count == 0 {
                            existing = existing.child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("没有其他已有标签", "No other existing tags")),
                            );
                        }
                        existing
                    })
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "输入后回车添加到上方 · 失焦保存",
                                "Type and press Enter to add · Blur saves"
                            )),
                    );
                panel.into_any_element()
            }
        }
    }

    fn render_item_type_editor(&self, item_id: i64, cx: &mut Context<Self>) -> AnyElement {
        let current = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(|item| item.item_type.clone())
            .unwrap_or_default();
        let mut chips = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .p(px(3.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.cancel_field_edit(cx)));
        for item_type in ITEM_TYPE_CHOICES {
            let selected = current == *item_type;
            let item_type = item_type.to_string();
            let choice = item_type.clone();
            chips = chips.child(
                div()
                    .id(ElementId::Name(format!("type-choice-{choice}").into()))
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .bg(rgb(if selected {
                        theme::colors().selection
                    } else {
                        theme::colors().elevated
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_item_type(item_id, item_type.clone(), cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(if selected {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(item_type_label(&choice)),
                    ),
            );
        }
        chips.into_any_element()
    }

    fn apply_item_type(&mut self, item_id: i64, item_type: String, cx: &mut Context<Self>) {
        self.field_editor = None;
        let Some(item) = self
            .library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
        else {
            return;
        };
        if item.item_type == item_type {
            cx.notify();
            return;
        }
        let mut fields = library_db::ItemFields::from_item(&item);
        fields.item_type = item_type;
        self.save_item_fields(item_id, fields, cx);
    }

    fn editable_field(
        &self,
        item_id: i64,
        field: EditField,
        inner: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .field_editor
            .as_ref()
            .is_some_and(|editor| editor.item_id == item_id && editor.field == field)
        {
            return self.render_field_editor(cx);
        }
        let field_id = format!("edit-{field:?}-{item_id}");
        div()
            .id(ElementId::Name(field_id.into()))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px(px(4.))
            .py(px(2.))
            .rounded(px(4.))
            .cursor_pointer()
            .tooltip(ui::tooltip(tr!("双击编辑", "Double-click to edit")))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() >= 2 {
                    this.start_field_edit(item_id, field, window, cx);
                }
            }))
            .child(div().flex_1().min_w(px(0.)).child(inner))
            .child(ui::icon("pencil", 10., theme::colors().faint))
            .into_any_element()
    }

    /// Toggle for a long author list. The expanded control is rendered above
    /// the list so it stays reachable without scrolling to the bottom.
    fn authors_toggle(
        &self,
        item_id: i64,
        author_count: usize,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if expanded {
            tr!("收起作者列表", "Collapse authors").to_string()
        } else if i18n::is_zh() {
            format!("展开全部 {author_count} 位作者")
        } else {
            format!("Show all {author_count} authors")
        };
        div()
            .id(ElementId::Name(format!("authors-toggle-{item_id}").into()))
            .h(px(20.))
            .px(px(4.))
            .flex()
            .items_center()
            .gap_1()
            .rounded_sm()
            .cursor_pointer()
            .text_size(theme::ui_text(9.5))
            .text_color(rgb(theme::colors().accent))
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .tooltip(ui::tooltip(if expanded {
                tr!("折叠作者列表", "Collapse the author list")
            } else {
                tr!("展开完整作者列表", "Show the full author list")
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.expanded_authors.insert(item_id) {
                    this.expanded_authors.remove(&item_id);
                }
                cx.notify();
            }))
            .child(ui::icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                9.,
                theme::colors().accent,
            ))
            .child(label)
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
                        .text_size(theme::ui_text(12.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("该条目已不存在", "This item no longer exists")),
                )
                .into_any_element();
        };

        let paper_url = item_paper_url(&item);
        let code_url = item_code_url(&item);
        let project_url = item_project_url(&item);
        let note_path = item
            .note_path
            .clone()
            .or_else(|| item.notes.iter().find_map(|note| note.path.clone()))
            .unwrap_or_else(|| item.folder.join("notes.md"));
        let files = scan_item_files(&item.folder);
        let reading_pdf = item_pdf_path(&item);

        let mut page = div()
            .id("item-page-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .p(px(26.));
        let inner = div().w_full().max_w(px(900.)).flex().flex_col().gap_3();

        let colors = theme::colors();
        // Each action gets its own icon and hue so the row reads at a glance.
        let action_button =
            |id: &'static str, label: &'static str, icon: &'static str, color: u32| {
                div()
                    .id(id)
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .bg(rgba((color << 8) | 0x14))
                    .border_1()
                    .border_color(rgba((color << 8) | 0x45))
                    .hover(move |style| style.bg(rgba((color << 8) | 0x24)))
                    .cursor_pointer()
                    .child(ui::icon(icon, 12., color))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::medium())
                            .text_color(rgb(color))
                            .child(label),
                    )
            };
        let mut actions = div().flex().flex_wrap().items_center().gap_1();
        for (id, label, icon, color, link) in [
            (
                "open-paper-link",
                "Paper",
                "book-open",
                colors.accent,
                paper_url,
            ),
            ("open-code-link", "Code", "code", colors.purple, code_url),
            (
                "open-project-link",
                "Project",
                "globe",
                colors.orange,
                project_url,
            ),
        ] {
            if link.is_empty() {
                continue;
            }
            actions = actions.child(action_button(id, label, icon, color).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_browser_url(&link, window, cx);
                },
            )));
        }
        actions = actions
            .child(
                action_button(
                    "open-note-detail",
                    tr!("笔记", "Notes"),
                    "file-text",
                    colors.green,
                )
                .on_click(cx.listener({
                    let note_path = note_path.clone();
                    move |this, _, window, cx| {
                        this.open_note_path(item_id, note_path.clone(), window, cx);
                    }
                })),
            )
            .child(
                action_button(
                    "open-item-folder",
                    tr!("文件夹", "Folder"),
                    "folder-open",
                    colors.cyan,
                )
                .on_click(cx.listener({
                    let folder = item.folder.clone();
                    move |this, _, _, cx| {
                        cx.open_with_system(&folder);
                        this.set_status(tr!("已打开条目文件夹", "Opened item folder"), cx);
                    }
                })),
            )
            .child(
                action_button(
                    "copy-citation-detail",
                    tr!("复制引用", "Copy citation"),
                    "copy",
                    colors.yellow,
                )
                .tooltip(ui::tooltip(tr!("复制引用", "Copy citation")))
                .on_click(cx.listener(|this, _, _, cx| this.copy_citation(cx))),
            );
        if reading_pdf.is_some() {
            actions = actions.child(
                action_button(
                    "open-reading-mode",
                    tr!("阅读模式", "Reading"),
                    "columns",
                    colors.red,
                )
                .tooltip(ui::tooltip(tr!(
                    "左侧 PDF、右侧 Markdown 并排阅读",
                    "Read the PDF and Markdown side by side"
                )))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_reading_mode(item_id, window, cx);
                })),
            );
        }

        let authors = item.authors();
        let author_count = authors.len();
        let authors_expanded = self.expanded_authors.contains(&item_id);
        let authors_text = if author_count > AUTHOR_PREVIEW_LIMIT && !authors_expanded {
            let names = authors
                .iter()
                .take(AUTHOR_PREVIEW_LIMIT)
                .map(|creator| creator.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            if i18n::is_zh() {
                format!("{names} 等 {author_count} 位作者")
            } else {
                format!(
                    "{names} and {} more authors",
                    author_count - AUTHOR_PREVIEW_LIMIT
                )
            }
        } else {
            item.authors_line()
        };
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
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(item_type_label(&item.item_type).to_uppercase()),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(item.year_label()),
                    )
                    .child(div().flex_1())
                    .child(actions),
            )
            .child(
                self.editable_field(
                    item_id,
                    EditField::Title,
                    div()
                        .text_size(theme::ui_text(24.))
                        .line_height(theme::ui_text(30.))
                        .font_weight(theme::semibold())
                        .text_color(rgb(theme::colors().text_strong))
                        .child(item.title.clone()),
                    cx,
                ),
            );
        let show_authors_toggle = author_count > AUTHOR_PREVIEW_LIMIT;
        if show_authors_toggle && authors_expanded {
            inner = inner.child(self.authors_toggle(item_id, author_count, true, cx));
        }
        inner = inner.child(
            self.editable_field(
                item_id,
                EditField::Authors,
                div()
                    .text_size(theme::ui_text(12.))
                    .line_height(theme::ui_text(17.))
                    .text_color(rgb(theme::colors().text))
                    .child(authors_text),
                cx,
            ),
        );
        if show_authors_toggle && !authors_expanded {
            inner = inner.child(self.authors_toggle(item_id, author_count, false, cx));
        }

        let editors = item.editors();
        if !editors.is_empty() {
            let names = editors
                .iter()
                .map(|creator| creator.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            inner = inner.child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(theme::colors().muted))
                    .child(if i18n::is_zh() {
                        format!("编辑：{names}")
                    } else {
                        format!("Editors: {names}")
                    }),
            );
        }

        let publication = item.publication_line();
        let publication_text = if publication.is_empty() {
            tr!("添加来源", "Add publication").to_string()
        } else {
            publication
        };
        inner = inner.child(
            self.editable_field(
                item_id,
                EditField::Publication,
                div()
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(if item.publication.is_empty() {
                        theme::colors().faint
                    } else {
                        theme::colors().muted
                    }))
                    .child(publication_text),
                cx,
            ),
        );

        let mut links = div().flex().flex_wrap().gap_1();
        for (index, tag) in item.tags.iter().enumerate() {
            let tag_name = tag.clone();
            let tag_color = self.tag_color_for(tag);
            links = links.child(
                ui::tag_chip(tag, tag_color)
                    .id(ElementId::named_usize("detail-tag", index))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(theme::colors().accent)))
                    .tooltip(ui::tooltip(tr!("按此标签筛选", "Filter by this tag")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_tag_filter(tag_name.clone(), cx);
                    })),
            );
        }
        if !item.tags.is_empty() {
            inner = inner.child(links);
        }

        let translation_job = self.pdf_translation.get(&item_id).cloned();
        let translation_active = translation_job
            .as_ref()
            .is_some_and(PdfTranslationJob::active);
        let translation_badge = translation_job.as_ref().map(|job| {
            let color = match job.phase {
                PdfTranslationPhase::Done => theme::colors().green,
                PdfTranslationPhase::Failed => theme::colors().red,
                PdfTranslationPhase::QuotaExhausted => theme::colors().orange,
                _ => theme::colors().accent,
            };
            let badge = div()
                .id("item-pdf-translate-status")
                .max_w(px(210.))
                .overflow_hidden()
                .text_size(theme::ui_text(9.))
                .font_family(theme::MONO)
                .text_color(rgb(color))
                .child(pdf_translation_label(job));
            let hint = job.error.clone().or_else(|| {
                job.active().then(|| {
                    if job.engine == PdfTranslationEngine::YouyaYi {
                        tr!(
                            "有鸭译正在本地排版并逐页翻译，进度会实时更新",
                            "YouyaTranslate is translating page by page and laying out the result locally"
                        )
                        .to_string()
                    } else if job.engine == PdfTranslationEngine::Coco {
                        tr!(
                            "椰子翻译正在云端处理，排队和进度会实时更新",
                            "CocoTranslate is processing in the cloud; queue and progress update live"
                        )
                        .to_string()
                    } else {
                        tr!(
                            "正在通过 pdftranslator.org 免费翻译，排队位置会实时更新",
                            "Free translation via pdftranslator.org; the queue position updates live"
                        )
                        .to_string()
                    }
                })
            });
            match hint {
                Some(hint) => badge.tooltip(ui::tooltip(hint)),
                None => badge,
            }
        });

        inner = inner.child(ui::divider()).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::section_label(tr!("文件夹内容", "FOLDER CONTENTS")))
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format_count(files.len())),
                )
                .child(div().flex_1())
                .when_some(translation_badge, |row, badge| row.child(badge))
                .child(
                    div()
                        .id("item-pdf-translate")
                        .h(px(22.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .opacity(if translation_active { 0.55 } else { 1.0 })
                        .tooltip(ui::tooltip(tr!(
                            "选择有鸭译、pdftranslator 或椰子翻译获取全文翻译",
                            "Get full-document translation with YouyaTranslate, pdftranslator or CocoTranslate"
                        )))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            let open = this
                                .get_translation_menu
                                .as_ref()
                                .is_some_and(|menu| menu.item_id == item_id);
                            this.get_translation_menu = if open {
                                None
                            } else {
                                Some(GetTranslationMenu {
                                    position: event.position(),
                                    item_id,
                                })
                            };
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("获取全文翻译", "GET FULL TRANSLATION")),
                        )
                        .child(ui::icon("chevron-down", 8., theme::colors().muted)),
                )
                .child(
                    div()
                        .id("item-new-note")
                        .h(px(22.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(rgb(theme::colors().panel_alt))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.create_item_note(item_id, window, cx);
                        }))
                        .child(ui::icon("file-plus", 11., theme::colors().accent))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!("新建 Markdown", "NEW MARKDOWN")),
                        ),
                )
                .child(
                    div()
                        .id("item-folder-open-inline")
                        .text_size(theme::ui_text(9.))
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
                    .text_size(theme::ui_text(10.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "这个文件夹还是空的。可以把 PDF 或其他文件拖进该目录。",
                        "This folder is empty. Drop a PDF or another file here."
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
                    "xlsx" | "xlsm" | "xls" => "table",
                    "pptx" | "pptm" | "ppt" => "columns",
                    _ => "file",
                };
                let icon_color = match ext.as_str() {
                    "pdf" => theme::colors().red,
                    "md" => theme::colors().accent,
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => theme::colors().green,
                    "docx" | "docm" | "doc" => theme::colors().accent,
                    "xlsx" | "xlsm" | "xls" => theme::colors().green,
                    "pptx" | "pptm" | "ppt" => theme::colors().orange,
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
                                    this.open_pdf_path(item_id, path_for_click.clone(), window, cx);
                                }
                                _ if is_image_path(&path_for_click) => {
                                    this.open_image(path_for_click.clone(), cx);
                                }
                                _ if is_office_path(&path_for_click) => {
                                    this.open_office_view(path_for_click.clone(), cx);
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
                                .text_size(theme::ui_text(10.5))
                                .text_color(rgb(theme::colors().text))
                                .child(relative),
                        )
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(kind),
                        )
                        .child(
                            div()
                                .id(ElementId::named_usize("item-file-delete", index))
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .tooltip(ui::tooltip(tr!("移入回收站", "Move to Trash")))
                                .hover(|style| style.bg(rgb(theme::colors().warning_bg)))
                                .on_click(cx.listener({
                                    let path = path.clone();
                                    let key = item.key.clone();
                                    let folder = item.folder.clone();
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.request_delete(
                                            PendingDelete {
                                                path: path.clone(),
                                                is_dir: false,
                                                item_id: None,
                                                item_key: Some(key.clone()),
                                                item_folder: Some(folder.clone()),
                                            },
                                            cx,
                                        );
                                    }
                                }))
                                .child(ui::icon("trash", 11., theme::colors().faint)),
                        ),
                );
            }
        }

        inner = inner
            .child(ui::divider())
            .child(ui::section_label(tr!("摘要", "ABSTRACT")))
            .child(
                self.editable_field(
                    item_id,
                    EditField::Abstract,
                    div()
                        .text_size(theme::ui_text(11.5))
                        .line_height(theme::ui_text(18.))
                        .text_color(rgb(if item.abstract_note.is_empty() {
                            theme::colors().faint
                        } else {
                            theme::colors().text
                        }))
                        .child(if item.abstract_note.is_empty() {
                            tr!("暂无摘要，点击添加。", "No abstract. Click to add.").to_string()
                        } else {
                            item.abstract_note.clone()
                        }),
                    cx,
                ),
            )
            .child(ui::divider())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::section_label(tr!("元数据", "METADATA")))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("fetch-metadata")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_metadata_fetch(item_id, window, cx);
                            }))
                            .child(ui::icon("download", 11., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("抓取元数据", "FETCH METADATA")),
                            ),
                    ),
            );

        let mut metadata: Vec<(Option<EditField>, String, String)> = Vec::new();
        metadata.push((
            Some(EditField::ItemType),
            tr!("类型", "Type").into(),
            item_type_label(&item.item_type).to_string(),
        ));
        metadata.push((
            Some(EditField::Date),
            tr!("日期", "Date").into(),
            item.date.clone(),
        ));
        metadata.push((
            Some(EditField::Volume),
            tr!("卷", "Volume").into(),
            item.volume.clone(),
        ));
        metadata.push((
            Some(EditField::Issue),
            tr!("期", "Issue").into(),
            item.issue.clone(),
        ));
        metadata.push((
            Some(EditField::Pages),
            tr!("页码", "Pages").into(),
            item.pages.clone(),
        ));
        metadata.push((
            Some(EditField::Publication),
            tr!("来源", "Publication").into(),
            item.publication.clone(),
        ));
        metadata.push((
            Some(EditField::Publisher),
            tr!("出版社", "Publisher").into(),
            item.publisher.clone(),
        ));
        metadata.push((
            Some(EditField::Language),
            tr!("语言", "Language").into(),
            item.language.clone(),
        ));
        metadata.push((Some(EditField::Doi), "DOI".into(), item.doi.clone()));
        metadata.push((
            Some(EditField::PaperUrl),
            tr!("Paper URL", "Paper URL").into(),
            item_paper_url(&item),
        ));
        metadata.push((
            Some(EditField::CodeUrl),
            tr!("Code URL", "Code URL").into(),
            item_code_url(&item),
        ));
        metadata.push((
            Some(EditField::ProjectUrl),
            tr!("Project URL", "Project URL").into(),
            item_project_url(&item),
        ));
        metadata.push((
            Some(EditField::Tags),
            tr!("标签", "Tags").into(),
            item.tags.join(", "),
        ));
        metadata.push((Some(EditField::Issn), "ISSN".into(), item.issn.clone()));
        metadata.push((Some(EditField::Isbn), "ISBN".into(), item.isbn.clone()));
        metadata.push((None, tr!("文献标识", "Item key").into(), item.key.clone()));
        metadata.push((
            None,
            tr!("文件夹", "Folder").into(),
            item.folder.display().to_string(),
        ));
        metadata.push((
            None,
            tr!("添加时间", "Added").into(),
            friendly_date(&item.date_added),
        ));
        metadata.push((
            None,
            tr!("修改时间", "Modified").into(),
            friendly_date(&item.date_modified),
        ));
        for (key, zh, en) in meta::EXTRA_FIELDS {
            metadata.push((
                Some(EditField::Metadata(key)),
                if i18n::is_zh() { *zh } else { *en }.into(),
                item.metadata_value(key),
            ));
        }
        for (label, value) in &item.extra {
            metadata.push((None, label.clone(), value.clone()));
        }

        let mut meta_rows = div().flex().flex_col().gap_2();
        for (field, label, value) in metadata {
            let editing = field.is_some_and(|field| {
                self.field_editor
                    .as_ref()
                    .is_some_and(|editor| editor.item_id == item_id && editor.field == field)
            });
            let label_element = div()
                .w(px(96.))
                .flex_shrink_0()
                .text_size(theme::ui_text(8.5))
                .font_family(theme::MONO)
                .text_color(rgb(theme::colors().faint))
                .child(label.to_uppercase());
            if editing {
                meta_rows = meta_rows.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(label_element)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(self.render_field_editor(cx)),
                        ),
                );
                continue;
            }
            let empty = value.trim().is_empty();
            let display = if empty {
                tr!("—", "—").to_string()
            } else {
                value
            };
            let value_row = div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_size(theme::ui_text(10.5))
                        .line_height(theme::ui_text(15.))
                        .text_color(rgb(if empty {
                            theme::colors().faint
                        } else {
                            theme::colors().text
                        }))
                        .child(display),
                );
            if let Some(field) = field {
                let field_id = format!("meta-field-{field:?}-{item_id}");
                meta_rows = meta_rows.child(
                    div()
                        .id(ElementId::Name(field_id.into()))
                        .flex()
                        .items_start()
                        .gap_3()
                        .px(px(4.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .tooltip(ui::tooltip(tr!("双击编辑", "Double-click to edit")))
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            if event.click_count() >= 2 {
                                this.start_field_edit(item_id, field, window, cx);
                            }
                        }))
                        .child(label_element)
                        .child(value_row.child(ui::icon("pencil", 9., theme::colors().faint))),
                );
            } else {
                meta_rows = meta_rows.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(label_element)
                        .child(value_row),
                );
            }
        }
        inner = inner.child(meta_rows);

        page = page.child(div().w_full().flex().justify_center().child(inner));
        page.into_any_element()
    }

    fn render_search_menu(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.search_menu_open {
            return div().into_any_element();
        }
        let hits = self.search_hits();
        let result_count = hits.len();
        let selected_index = self.search_result_index.min(result_count.saturating_sub(1));
        let has_query = !Self::search_tokens(&self.query).is_empty();
        let anchor = f32::from(self.search_anchor.get().unwrap_or(px(300.)));
        let viewport = f32::from(window.viewport_size().width);
        let left = px(anchor.clamp(8.0, (viewport - 576.0).max(8.0)));
        let mut panel = div()
            .id("search-menu-panel")
            .occlude()
            .absolute()
            .left(left)
            .top(px(6.))
            .w(px(560.))
            .max_h(px(430.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(theme::colors().border))
                    .child(ui::icon("search", 12., theme::colors().accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("搜索结果", "SEARCH RESULTS")),
                    )
                    .when(has_query, |head| {
                        head.child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format_count(result_count)),
                        )
                    }),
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
        if !has_query {
            rows = rows.child(
                div()
                    .p(px(12.))
                    .text_size(theme::ui_text(10.))
                    .line_height(theme::ui_text(16.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!(
                        "输入关键词，搜索条目名、PDF 文件名，以及 Markdown 笔记名与正文。",
                        "Type to search entry names, PDF filenames, and Markdown note names and contents."
                    )),
            );
        } else if hits.is_empty() {
            rows = rows.child(
                div()
                    .p(px(12.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("没有找到匹配内容。", "No matching results.")),
            );
        } else {
            for (index, hit) in hits.into_iter().enumerate() {
                let selected = index == selected_index;
                let color = hit.kind.color();
                let secondary = match &hit.snippet {
                    Some(snippet) => format!("{} · {}", hit.subtitle, snippet),
                    None => hit.subtitle.clone(),
                };
                let hit_for_click = hit.clone();
                rows = rows.child(
                    div()
                        .id(ElementId::named_usize("search-result", index))
                        // The list scrolls, so rows must keep their two-line
                        // content height instead of shrinking to `min_h` and
                        // clipping the preview line.
                        .flex_shrink_0()
                        .min_h(px(44.))
                        .px(px(8.))
                        .py(px(5.))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_1()
                        .rounded_sm()
                        .bg(if selected {
                            rgb(theme::colors().selection)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_search_hit(hit_for_click.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .h(px(15.))
                                        .px(px(5.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(3.))
                                        .bg(rgba((color << 8) | 0x18))
                                        .text_size(theme::ui_text(8.))
                                        .font_family(theme::MONO)
                                        .font_weight(theme::semibold())
                                        .text_color(rgb(color))
                                        .child(hit.kind.label()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(theme::ui_text(11.))
                                        .line_height(theme::ui_text(14.))
                                        .text_color(rgb(if selected {
                                            theme::colors().text_strong
                                        } else {
                                            theme::colors().text
                                        }))
                                        .child(hit.title),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(theme::ui_text(9.5))
                                .line_height(theme::ui_text(13.))
                                .text_color(rgb(theme::colors().muted))
                                .child(secondary),
                        ),
                );
            }
        }
        panel = panel.child(rows).child(
            div()
                .h(px(26.))
                .px(px(12.))
                .flex()
                .items_center()
                .border_t_1()
                .border_color(rgb(theme::colors().border_soft))
                .text_size(theme::ui_text(8.5))
                .font_family(theme::MONO)
                .text_color(rgb(theme::colors().faint))
                .child(tr!(
                    "↑↓ 选择 · Enter 打开 · Esc 关闭",
                    "↑↓ select · Enter open · Esc close"
                )),
        );
        div()
            .absolute()
            .top(theme::TOP_BAR_H)
            .left_0()
            .size_full()
            .child(
                div()
                    .id("search-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_menu_open = false;
                        this.search_result_index = 0;
                        cx.notify();
                    })),
            )
            .child(panel)
            .into_any_element()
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
            .rounded(px(theme::RADIUS_POPUP))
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
                            .text_size(theme::ui_text(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("新建条目", "New entry")),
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
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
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
                                            .text_size(theme::ui_text(10.5))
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
                                            .text_size(theme::ui_text(10.5))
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
                    .text_size(theme::ui_text(9.5))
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

    fn render_metadata_fetch(&self, cx: &mut Context<Self>) -> Div {
        let Some(fetch) = &self.metadata_fetch else {
            return div();
        };
        let item_title = self
            .library
            .items
            .iter()
            .find(|item| item.id == fetch.item_id)
            .map(|item| item.title.clone())
            .unwrap_or_default();
        let input = fetch.input.clone();
        let busy = fetch.busy;
        let mut panel = div()
            .id("metadata-fetch-panel")
            .occlude()
            .mt(px(110.))
            .w(px(520.))
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .rounded(px(theme::RADIUS_POPUP))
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
                    .child(ui::icon("download", 14., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("抓取元数据", "Fetch metadata")),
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
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().muted))
                            .child(if item_title.is_empty() {
                                tr!(
                                    "输入 arXiv ID、DOI 或论文链接，用抓取结果覆盖当前字段。",
                                    "Enter an arXiv ID, DOI or paper URL to replace the current fields."
                                )
                                .to_string()
                            } else {
                                format!(
                                    "{}「{}」",
                                    tr!("为", "Fetch metadata for"),
                                    item_title
                                )
                            }),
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
                            .child(input),
                    )
                    .child({
                        let mut row = div().flex().items_center().gap_2();
                        if let Some(error) = &fetch.error {
                            row = row.child(
                                div()
                                    .flex_1()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().red))
                                    .child(error.clone()),
                            );
                        } else {
                            row = row.child(
                                div()
                                    .flex_1()
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(if busy {
                                        tr!("正在抓取…", "FETCHING…")
                                    } else {
                                        tr!("支持 arXiv ID、DOI 或链接", "ARXIV ID, DOI OR URL")
                                    }),
                            );
                        }
                        row.child(
                            div()
                                .id("metadata-fetch-cancel")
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
                                    this.close_metadata_fetch(window, cx);
                                }))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(10.5))
                                        .text_color(rgb(theme::colors().text))
                                        .child(tr!("取消", "Cancel")),
                                ),
                        )
                        .child(
                            div()
                                .id("metadata-fetch-confirm")
                                .h(px(30.))
                                .px(px(12.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(5.))
                                .bg(if busy {
                                    rgb(theme::colors().panel_alt)
                                } else {
                                    rgb(theme::colors().accent)
                                })
                                .cursor_pointer()
                                .when(!busy, |element| {
                                    element.hover(|style| style.opacity(0.9))
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_metadata_fetch(cx);
                                }))
                                .child(ui::icon(
                                    "download",
                                    12.,
                                    if busy {
                                        theme::colors().muted
                                    } else {
                                        theme::colors().bg
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(theme::ui_text(10.5))
                                        .font_weight(theme::semibold())
                                        .text_color(rgb(if busy {
                                            theme::colors().muted
                                        } else {
                                            theme::colors().bg
                                        }))
                                        .child(if busy {
                                            tr!("抓取中…", "Fetching…")
                                        } else {
                                            tr!("抓取", "Fetch")
                                        }),
                                ),
                        )
                    }),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .key_context("MetadataFetch")
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        this.submit_metadata_fetch(cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.close_metadata_fetch(window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("metadata-fetch-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_metadata_fetch(window, cx);
                    })),
            )
            .child(panel)
    }

    fn render_shortcut_recorder(&self, cx: &mut Context<Self>) -> Div {
        let Some(action) = self.shortcut_recording else {
            return div();
        };
        let os = cx.platform_info().os;
        let current = self.shortcut_label(action, os);
        let error = self.shortcut_error.clone();
        let cancel_button = div()
            .id("shortcut-recorder-cancel")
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
            .on_click(cx.listener(|this, _, _, cx| {
                this.cancel_shortcut_recording(cx);
            }))
            .child(
                div()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().text))
                    .child(tr!("取消", "Cancel")),
            );

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("shortcut-recorder-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_shortcut_recording(cx);
                    })),
            )
            .child(
                div()
                    .id("shortcut-recorder")
                    .occlude()
                    .w(px(430.))
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .rounded(px(theme::RADIUS_POPUP))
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
                            .child(ui::icon("command", 14., theme::colors().accent))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(theme::ui_text(12.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("设置快捷键", "Set shortcut")),
                            )
                            .child(
                                div()
                                    .id("shortcut-recorder-close")
                                    .size(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_shortcut_recording(cx);
                                    }))
                                    .child(ui::icon("x", 11., theme::colors().muted)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p(px(18.))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.5))
                                    .line_height(theme::ui_text(17.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!(
                                        format!("为「{}」按下新的组合键", action.label()),
                                        format!("Press a new combination for “{}”", action.label())
                                    )),
                            )
                            .child(
                                div()
                                    .h(px(92.))
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_dashed()
                                    .border_color(rgb(if error.is_some() {
                                        theme::colors().red
                                    } else {
                                        theme::colors().accent
                                    }))
                                    .bg(rgb(theme::colors().bg))
                                    .when_some(error.clone(), |panel, message| {
                                        panel.child(
                                            div()
                                                .px(px(12.))
                                                .text_center()
                                                .text_size(theme::ui_text(10.5))
                                                .line_height(theme::ui_text(16.))
                                                .text_color(rgb(theme::colors().red))
                                                .child(message),
                                        )
                                    })
                                    .when(error.is_none(), |panel| {
                                        panel
                                            .child(ui::icon("command", 18., theme::colors().muted))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(10.5))
                                                    .text_color(rgb(theme::colors().text))
                                                    .child(tr!(
                                                        "请按下新的组合键…",
                                                        "Press a new combination…"
                                                    )),
                                            )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(theme::colors().faint))
                                            .child(tr!("当前", "Current")),
                                    )
                                    .child(ui::keycap(&current)),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .line_height(theme::ui_text(15.))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!(
                                        "需包含 Ctrl/Cmd、Alt 或 Shift；Esc 取消。",
                                        "Include Ctrl/Cmd, Alt or Shift. Esc cancels."
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .pt(px(2.))
                                    .child(cancel_button),
                            ),
                    ),
            )
    }

    fn render_delete_confirm(&self, cx: &mut Context<Self>) -> Div {
        let Some(pending) = &self.pending_delete else {
            return div();
        };
        let is_dir = pending.is_dir;
        let is_item = pending.item_id.is_some();
        let display = pending.path.display().to_string();
        let name = pending
            .item_id
            .and_then(|id| self.library.items.iter().find(|item| item.id == id))
            .map(|item| item.title.clone())
            .or_else(|| {
                pending
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        this.confirm_delete(cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.cancel_delete(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("delete-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_delete(cx))),
            )
            .child(
                div()
                    .id("delete-panel")
                    .occlude()
                    .mt(px(140.))
                    .w(px(460.))
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .rounded(px(theme::RADIUS_POPUP))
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
                            .child(ui::icon("trash", 14., theme::colors().red))
                            .child(
                                div()
                                    .text_size(theme::ui_text(12.5))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(if is_item {
                                        tr!("移入回收站：条目", "Move entry to Trash")
                                    } else if is_dir {
                                        tr!("移入回收站：文件夹", "Move folder to Trash")
                                    } else {
                                        tr!("移入回收站：文件", "Move file to Trash")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p(px(18.))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.5))
                                    .line_height(theme::ui_text(17.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(format!(
                                        "{}「{}」？",
                                        tr!("将以下内容移入回收站", "Move to Trash"),
                                        name
                                    )),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(display),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().yellow))
                                    .child(tr!(
                                        "内容会保留 7 天，期间可在回收站恢复；到期后永久删除。",
                                        "It stays in Trash for 7 days and can be restored; after that it is permanently deleted."
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("delete-cancel")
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
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_delete(cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(10.5))
                                                    .text_color(rgb(theme::colors().text))
                                                    .child(tr!("取消", "Cancel")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("delete-confirm")
                                            .h(px(30.))
                                            .px(px(12.))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .rounded(px(5.))
                                            .bg(rgb(theme::colors().warning_bg))
                                            .border_1()
                                            .border_color(rgb(theme::colors().warning_border))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.confirm_delete(cx);
                                            }))
                                            .child(ui::icon("trash", 12., theme::colors().red))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(10.5))
                                                    .font_weight(theme::semibold())
                                                    .text_color(rgb(theme::colors().red))
                                                    .child(tr!("移入回收站", "Move to Trash")),
                                            ),
                                    ),
                            ),
                    ),
            )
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
            .rounded(px(theme::RADIUS_POPUP))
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
                    .child(ui::icon("folder-plus", 14., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(12.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("新建文件夹", "New folder")),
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
                                    .text_size(theme::ui_text(9.5))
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
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.))
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!(
                                        "创建在左侧所选目录下",
                                        "CREATED IN THE SELECTED FOLDER"
                                    )),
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
                                            .text_size(theme::ui_text(10.5))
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
                                    .child(ui::icon("folder-plus", 12., theme::colors().bg))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.5))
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
                    .text_size(theme::ui_text(9.5))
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

    fn render_settings_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut nav = div().flex().flex_col().gap(px(1.)).px(px(8.));
        for section in SettingsSection::ALL {
            let active = self.settings_section == section;
            nav = nav.child(
                div()
                    .id(ElementId::Name(format!("settings-nav-{section:?}").into()))
                    .h(px(31.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(5.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_section = section;
                        cx.notify();
                    }))
                    .child(ui::icon(
                        section.icon(),
                        11.,
                        if active {
                            theme::colors().accent
                        } else {
                            theme::colors().muted
                        },
                    ))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(section.label()),
                    ),
            );
        }

        div()
            .w(px(196.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel_alt))
            .border_r_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h(px(52.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("settings", 13., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(12.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("设置", "Settings")),
                    ),
            )
            .child(nav)
            .child(div().flex_1())
            .child(
                div()
                    .px(px(14.))
                    .pb(px(12.))
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("Ctrl+, 打开 · Esc 关闭", "Ctrl+, open · Esc close")),
            )
    }

    fn check_updates(&mut self, auto: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update.phase,
            update::UpdatePhase::Checking
                | update::UpdatePhase::Downloading
                | update::UpdatePhase::Installing
        ) {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        let generation = self.update_generation;
        self.update.phase = update::UpdatePhase::Checking;
        self.update.message = if auto {
            tr!("启动时自动检查更新…", "Checking for updates…").to_string()
        } else {
            tr!("正在检查更新…", "Checking for updates…").to_string()
        };
        self.update.latest = None;
        self.update.notes.clear();
        self.update.release_url.clear();
        self.update.asset_name = None;
        self.update.asset_url = None;
        self.update.asset_size = 0;
        self.update.downloaded = 0;
        self.update.downloaded_path = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { update::check_latest() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.update_generation {
                    return;
                }
                match result {
                    Ok(update::CheckResult::NoRelease) => {
                        this.update.phase = update::UpdatePhase::NoRelease;
                        this.update.message = tr!(
                            "项目尚未发布任何版本，发版后可在这里检查更新。",
                            "No release has been published yet; updates will appear here after the first release."
                        )
                        .to_string();
                        cx.notify();
                    }
                    Ok(update::CheckResult::UpToDate { version }) => {
                        this.update.phase = update::UpdatePhase::UpToDate;
                        this.update.latest = Some(version.clone());
                        this.update.message = tr!(
                            format!("当前已是最新版本（v{version}）"),
                            format!("You are on the latest version (v{version})")
                        );
                        cx.notify();
                    }
                    Ok(update::CheckResult::Available(candidate)) => {
                        let version = candidate.version.clone();
                        this.update.phase = update::UpdatePhase::Available;
                        this.update.latest = Some(version.clone());
                        this.update.notes = candidate.notes.clone();
                        this.update.release_url = candidate.release_url.clone();
                        this.update.asset_name = Some(candidate.asset.name.clone());
                        this.update.asset_url = Some(candidate.asset.url.clone());
                        this.update.asset_size = candidate.asset.size;
                        this.update.message = format!(
                            "{} v{version}，{}",
                            tr!("发现新版本", "Update available:"),
                            tr!("正在自动下载…", "downloading automatically…")
                        );
                        cx.notify();
                        this.begin_update_download(candidate, cx);
                    }
                    Err(error) => {
                        this.update.phase = update::UpdatePhase::Error;
                        let current = this.update.current.clone();
                        this.update.message = tr!(
                            format!("暂时无法检查更新（当前 v{current}）：{error}"),
                            format!("Could not check for updates (current v{current}): {error}")
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn begin_update_download(
        &mut self,
        candidate: update::UpdateCandidate,
        cx: &mut Context<Self>,
    ) {
        let generation = self.update_generation;
        self.update.phase = update::UpdatePhase::Downloading;
        self.update.downloaded = 0;
        self.update.asset_size = candidate.asset.size;
        self.update.asset_name = Some(candidate.asset.name.clone());
        self.update.message = format!(
            "{} v{}，{}",
            tr!("正在下载更新", "Downloading update"),
            candidate.version,
            tr!(
                "下载完成后点击“安装更新”；macOS 与 Windows 会自动关闭并重启。",
                "Click “Install update” when the download finishes; on macOS and Windows the app closes and reopens automatically."
            )
        );
        cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::unbounded::<u64>();
            let drain_this = this.clone();
            let drain = cx.spawn(async move |cx| {
                while let Ok(downloaded) = rx.recv().await {
                    let _ = drain_this.update(cx, |this, cx| {
                        if generation == this.update_generation {
                            this.update.downloaded = downloaded;
                            cx.notify();
                        }
                    });
                }
            });
            let worker_candidate = candidate.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    update::download(&worker_candidate, move |downloaded, _total| {
                        let _ = tx.send_blocking(downloaded);
                    })
                })
                .await;
            let _ = drain.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.update_generation {
                    return;
                }
                match outcome {
                    Ok(path) => {
                        this.update.phase = update::UpdatePhase::Ready;
                        this.update.downloaded = this.update.asset_size;
                        this.update.downloaded_path = Some(path);
                        this.update.message = format!(
                            "{} v{}。{}",
                            tr!("更新已下载", "Update downloaded"),
                            this.update.latest.clone().unwrap_or_default(),
                            tr!(
                                "点击“安装更新”；macOS 与 Windows 会自动关闭、安装并重新打开。",
                                "Click “Install update”; on macOS and Windows the app closes, installs, and reopens automatically."
                            )
                        );
                    }
                    Err(error) => {
                        this.update.phase = update::UpdatePhase::Error;
                        this.update.message =
                            format!("{}：{}", tr!("自动下载失败", "Download failed"), error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.update.downloaded_path.clone() else {
            self.update.phase = update::UpdatePhase::Error;
            self.update.message = tr!(
                "没有可安装的更新，请先检查更新",
                "No downloaded update; check again"
            )
            .to_string();
            cx.notify();
            return;
        };
        self.update.phase = update::UpdatePhase::Installing;
        self.update.message = tr!(
            "正在保存笔记并准备安装…",
            "Saving notes and preparing installation…"
        )
        .to_string();
        self.persist_open_notes(cx);
        match update::install(&path) {
            Ok(quit) => {
                if quit {
                    self.update.message = tr!(
                        "正在关闭应用并安装更新，完成后会自动重新打开…",
                        "Closing the app to install the update; it will reopen automatically…"
                    )
                    .to_string();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(400))
                            .await;
                        let _ = this.update(cx, |_, cx| cx.quit());
                    })
                    .detach();
                } else {
                    self.update.message = tr!(
                        "已启动安装程序，请按提示完成安装。",
                        "The installer is open; follow its steps to finish."
                    )
                    .to_string();
                }
            }
            Err(error) => {
                self.update.phase = update::UpdatePhase::Error;
                self.update.message =
                    format!("{}：{}", tr!("安装更新失败", "Install failed"), error);
            }
        }
        cx.notify();
    }

    fn render_update_section(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.update;
        let busy = matches!(
            state.phase,
            update::UpdatePhase::Checking
                | update::UpdatePhase::Downloading
                | update::UpdatePhase::Installing
        );
        let (status, color) = match state.phase {
            update::UpdatePhase::Idle => (tr!("未检查", "NOT CHECKED"), theme::colors().faint),
            update::UpdatePhase::Checking => (tr!("检查中", "CHECKING"), theme::colors().yellow),
            update::UpdatePhase::NoRelease => {
                (tr!("无发布版本", "NO RELEASE"), theme::colors().faint)
            }
            update::UpdatePhase::UpToDate => (tr!("已是最新", "UP TO DATE"), theme::colors().green),
            update::UpdatePhase::Available => {
                (tr!("有新版本", "AVAILABLE"), theme::colors().yellow)
            }
            update::UpdatePhase::Downloading => {
                (tr!("下载中", "DOWNLOADING"), theme::colors().yellow)
            }
            update::UpdatePhase::Ready => (tr!("可安装", "READY"), theme::colors().accent),
            update::UpdatePhase::Installing => {
                (tr!("安装中", "INSTALLING"), theme::colors().accent)
            }
            update::UpdatePhase::Error => (tr!("无法检查", "UNAVAILABLE"), theme::colors().yellow),
        };
        let check_id = if busy {
            "update-check-busy"
        } else {
            "update-check"
        };
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p(px(12.))
            .rounded(px(7.))
            .bg(rgb(theme::colors().panel_alt))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon("download", 14., theme::colors().accent))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("软件更新", "Software update")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("v{}", state.current)),
                    )
                    .child(div().flex_1())
                    .child(ui::chip(status, color)),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(match state.phase {
                        update::UpdatePhase::Error => theme::colors().red,
                        _ => theme::colors().muted,
                    }))
                    .child(if state.message.is_empty() {
                        tr!(
                            "检查 GitHub Releases 上的最新版本，发现更新后会自动下载。",
                            "Check the latest GitHub release; new versions are downloaded automatically."
                        )
                        .to_string()
                    } else {
                        state.message.clone()
                    }),
            );
        if let Some(latest) = &state.latest {
            if matches!(
                state.phase,
                update::UpdatePhase::Available
                    | update::UpdatePhase::Downloading
                    | update::UpdatePhase::Ready
                    | update::UpdatePhase::Installing
            ) {
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(theme::ui_text(9.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().text))
                        .child(format!("v{} → v{}", state.current, latest))
                        .when(!state.release_url.is_empty(), |row| {
                            row.child(div().flex_1()).child(
                                div()
                                    .id("update-release-notes")
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().accent))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_url(this.update.release_url.clone(), cx);
                                    }))
                                    .child(if state.notes.is_empty() {
                                        tr!("打开发布页", "Open release page")
                                    } else {
                                        tr!("发布说明", "Release notes")
                                    }),
                            )
                        }),
                );
            }
        }
        if matches!(state.phase, update::UpdatePhase::Downloading) && state.asset_size > 0 {
            let progress = state.progress();
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .h(px(4.))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(theme::colors().active))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress))
                                    .rounded_full()
                                    .bg(rgb(theme::colors().accent)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!(
                                "{:.0}% · {} / {}",
                                progress * 100.0,
                                format_bytes(state.downloaded),
                                format_bytes(state.asset_size)
                            )),
                    ),
            );
        }
        if !state.notes.is_empty()
            && matches!(
                state.phase,
                update::UpdatePhase::Available | update::UpdatePhase::Ready
            )
        {
            let notes: String = state.notes.chars().take(600).collect();
            card = card.child(
                div()
                    .max_h(px(120.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().faint))
                    .child(notes),
            );
        }
        let mut actions = div().flex().items_center().gap_2().child(
            div()
                .id(check_id)
                .h(px(27.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .bg(rgb(if busy {
                    theme::colors().active
                } else {
                    theme::colors().elevated
                }))
                .border_1()
                .border_color(rgb(theme::colors().border))
                .when(!busy, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.check_updates(false, cx);
                        }))
                })
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .text_color(rgb(if busy {
                            theme::colors().faint
                        } else {
                            theme::colors().text
                        }))
                        .child(if busy {
                            tr!("请稍候…", "Working…")
                        } else {
                            tr!("检查更新", "Check for updates")
                        }),
                ),
        );
        if matches!(state.phase, update::UpdatePhase::Ready) {
            actions = actions.child(
                div()
                    .id("update-install")
                    .h(px(27.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().accent))
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.install_update(cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().bg))
                            .child(tr!("安装更新", "Install update")),
                    ),
            );
        }
        card = card.child(actions).child(
            div()
                .text_size(theme::ui_text(8.5))
                .line_height(theme::ui_text(13.))
                .text_color(rgb(theme::colors().faint))
                .child(tr!(
                    "发现新版本后会后台自动下载；macOS 与 Windows 会先保存笔记，再关闭应用、静默升级并自动重新打开。",
                    "New versions download in the background. On macOS and Windows, installing saves your notes, closes the app, upgrades silently, and reopens it automatically."
                )),
        );
        card
    }

    /// Standalone workspace page for the agent tools that used to live inside
    /// Settings. They keep the same content but are opened as their own tabs.
    fn render_agent_tool_page(&self, page: AgentToolPage, cx: &mut Context<Self>) -> AnyElement {
        let (id, title, detail) = match page {
            AgentToolPage::Models => (
                "models-page",
                tr!("模型", "Models"),
                tr!(
                    "配置右侧栏 Agent 使用的供应商与模型；API Key 只保存在本机。",
                    "Providers and models for the sidebar agent. API keys stay on this machine."
                ),
            ),
            AgentToolPage::Skills => (
                "skills-page",
                tr!("技能", "Skills"),
                tr!(
                    "从本机文件夹或 Markdown 文件导入 SKILL.md，Agent 会在对话中自动发现这些技能。",
                    "Import SKILL.md files from local folders or Markdown files. The agent discovers them automatically."
                ),
            ),
            AgentToolPage::Mcp => (
                "mcp-page",
                tr!("MCP", "MCP"),
                tr!(
                    "导入 Claude Desktop、VS Code 或通用的 MCP JSON 配置。支持本地 stdio 与远程 streamable HTTP。",
                    "Import Claude Desktop, VS Code or generic MCP JSON configs. Supports local stdio and remote streamable HTTP."
                ),
            ),
        };
        let content = match page {
            AgentToolPage::Models => self
                .agent
                .update(cx, |agent, cx| agent.render_settings_section(cx)),
            AgentToolPage::Skills => self
                .agent
                .update(cx, |agent, cx| agent.render_skills_settings(cx)),
            AgentToolPage::Mcp => self
                .agent
                .update(cx, |agent, cx| agent.render_mcp_settings(cx)),
        };
        let mut page_view = div()
            .id(id)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .id(ElementId::Name(format!("{id}-scroll").into()))
                    .absolute()
                    .inset_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(920.))
                            .p(px(26.))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(19.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.5))
                                            .line_height(theme::ui_text(16.))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(detail),
                                    ),
                            )
                            .child(content),
                    ),
            );
        if page == AgentToolPage::Models {
            page_view = page_view.child(
                self.agent
                    .update(cx, |agent, cx| agent.render_model_test_feedback(cx)),
            );
        }
        page_view.into_any_element()
    }

    fn render_trash_page(&mut self, cx: &mut Context<Self>) -> Div {
        let entries = self.trash_entries.clone();
        let now = unix_now();
        let error = self.trash_error.clone();
        let confirm_empty = self.trash_confirm_empty;
        let count_label = if entries.is_empty() {
            tr!("空", "EMPTY").to_string()
        } else if entries.len() == 1 {
            format!("1 {}", tr!("项", "ITEM"))
        } else {
            format!("{} {}", entries.len(), tr!("项", "ITEMS"))
        };
        let mut page = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .px(px(24.))
                    .pt(px(22.))
                    .pb(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(24.))
                                    .line_height(theme::ui_text(28.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("回收站", "Trash")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.5))
                                    .line_height(theme::ui_text(16.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!(
                                        "删除的条目、文件夹和文件会在这里保留 7 天，到期后自动永久删除。",
                                        "Deleted entries, folders and files stay here for 7 days, then are permanently deleted."
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::chip(
                                &count_label,
                                if entries.is_empty() {
                                    theme::colors().faint
                                } else {
                                    theme::colors().orange
                                },
                            ))
                            .when(confirm_empty, |element| {
                                element
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(theme::colors().red))
                                            .child(tr!("确定清空？", "Clear all?")),
                                    )
                                    .child(
                                        div()
                                            .id("trash-empty-cancel")
                                            .h(px(28.))
                                            .px(px(9.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(5.))
                                            .border_1()
                                            .border_color(rgb(theme::colors().border))
                                            .bg(rgb(theme::colors().panel_alt))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.trash_confirm_empty = false;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(9.5))
                                                    .text_color(rgb(theme::colors().text))
                                                    .child(tr!("取消", "Cancel")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("trash-empty-confirm")
                                            .h(px(28.))
                                            .px(px(9.))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .rounded(px(5.))
                                            .bg(rgb(theme::colors().warning_bg))
                                            .border_1()
                                            .border_color(rgb(theme::colors().warning_border))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.empty_trash(cx);
                                            }))
                                            .child(ui::icon("trash", 11., theme::colors().red))
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(9.5))
                                                    .font_weight(theme::semibold())
                                                    .text_color(rgb(theme::colors().red))
                                                    .child(tr!("全部删除", "Delete all")),
                                            ),
                                    )
                            })
                            .when(!confirm_empty && !entries.is_empty(), |element| {
                                element.child(
                                    div()
                                        .id("trash-empty")
                                        .h(px(28.))
                                        .px(px(9.))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(rgb(theme::colors().border))
                                        .bg(rgb(theme::colors().panel_alt))
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trash_confirm_empty = true;
                                            cx.notify();
                                        }))
                                        .child(ui::icon("trash", 11., theme::colors().muted))
                                        .child(
                                            div()
                                                .text_size(theme::ui_text(9.5))
                                                .text_color(rgb(theme::colors().text))
                                                .child(tr!("清空回收站", "Empty Trash")),
                                        ),
                                )
                            }),
                    ),
            );
        if let Some(error) = error {
            page = page.child(
                div()
                    .mx(px(24.))
                    .mb(px(10.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel_alt))
                    .border_1()
                    .border_color(rgb(theme::colors().red))
                    .child(ui::icon("info", 13., theme::colors().red))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(theme::colors().red))
                            .child(error),
                    ),
            );
        }
        if entries.is_empty() {
            return page.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(ui::icon("trash", 42., theme::colors().faint))
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(theme::ui_text(14.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("回收站是空的", "Trash is empty")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "删除条目、文件夹或文件后，可以在这里恢复。",
                                "Deleted entries, folders or files can be restored here."
                            )),
                    ),
            );
        }

        let mut rows = div().flex().flex_col().gap_2().pb(px(24.));
        for entry in &entries {
            let id = entry.id.clone();
            let pending = self.trash_pending_delete.as_deref() == Some(id.as_str());
            let (icon, color, kind_label) = match entry.kind {
                trash::TrashKind::Item => {
                    ("book-open", theme::colors().accent, tr!("条目", "Entry"))
                }
                trash::TrashKind::Folder => {
                    ("folder", theme::colors().orange, tr!("文件夹", "Folder"))
                }
                trash::TrashKind::File => ("file", theme::colors().muted, tr!("文件", "File")),
            };
            let mut actions = div().flex().items_center().gap_1();
            if pending {
                actions = actions
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().red))
                            .child(tr!("永久删除？", "Delete forever?")),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("trash-delete-cancel-{id}").into()))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().panel_alt))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trash_pending_delete = None;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("取消", "Cancel")),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("trash-delete-confirm-{id}").into()))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().warning_bg))
                            .border_1()
                            .border_color(rgb(theme::colors().warning_border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    this.permanently_delete_trash_entry(&id, cx);
                                }
                            }))
                            .child(ui::icon("trash", 10., theme::colors().red))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().red))
                                    .child(tr!("永久删除", "Delete forever")),
                            ),
                    );
            } else {
                actions = actions
                    .child(
                        div()
                            .id(ElementId::Name(format!("trash-restore-{id}").into()))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().panel_alt))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    this.restore_trash_entry(&id, cx);
                                }
                            }))
                            .child(ui::icon("arrow-up", 10., theme::colors().green))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("恢复", "Restore")),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("trash-delete-{id}").into()))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().warning_bg)))
                            .tooltip(ui::tooltip(tr!("永久删除", "Delete permanently")))
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    this.trash_pending_delete = Some(id.clone());
                                    cx.notify();
                                }
                            }))
                            .child(ui::icon("trash", 10., theme::colors().faint)),
                    );
            }
            let remaining = entry.remaining_secs(now);
            let remaining_label = if remaining == 0 {
                tr!("即将永久删除", "Deleting soon").to_string()
            } else {
                let days = remaining.div_ceil(24 * 60 * 60);
                tr!(
                    format!("{days} 天后自动删除"),
                    format!("Auto-deletes in {days} d")
                )
            };
            rows = rows.child(
                div()
                    .id(ElementId::Name(format!("trash-row-{id}").into()))
                    .flex()
                    .items_center()
                    .gap_3()
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(rgb(theme::colors().panel))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(
                        div()
                            .size(px(34.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(rgb(theme::colors().panel_alt))
                            .child(ui::icon(icon, 16., color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(theme::ui_text(11.5))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(entry.name.clone()),
                                    )
                                    .child(ui::chip(kind_label, color)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::ui_text(9.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(entry.original_path.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(format_bytes(entry.size))
                                    .child("·")
                                    .child(relative_time(entry.deleted_at))
                                    .child("·")
                                    .child(
                                        div()
                                            .text_color(rgb(if remaining <= 24 * 60 * 60 {
                                                theme::colors().red
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(remaining_label),
                                    ),
                            ),
                    )
                    .child(actions),
            );
        }

        page.child(
            div()
                .id("trash-scroll")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .px(px(24.))
                .child(rows),
        )
    }

    fn render_language_select(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = i18n::lang();
        let weak = cx.weak_entity();
        Button::new("language-select")
            .label(current.native())
            .dropdown_caret(true)
            .with_variant(ButtonVariant::Ghost)
            .w(px(240.))
            .h(theme::ui_metric(34.))
            .px(px(10.))
            .rounded(px(5.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .text_size(theme::ui_text(11.))
            .text_color(rgb(theme::colors().text))
            .dropdown_menu(move |mut menu, _, _| {
                for option in i18n::LANGUAGES {
                    let lang = option.lang;
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(option.native)
                            .checked(lang == current)
                            .on_click(move |_, window, app| {
                                let _ = weak.update(app, |this, cx| {
                                    this.set_language(lang, window, cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn render_settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let heading = |title: &'static str, detail: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb(px(2.))
                .child(
                    div()
                        .text_size(theme::ui_text(19.))
                        .font_weight(theme::semibold())
                        .text_color(rgb(theme::colors().text_strong))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(10.5))
                        .line_height(theme::ui_text(16.))
                        .text_color(rgb(theme::colors().muted))
                        .child(detail),
                )
        };
        let hint = |text: String| {
            div()
                .text_size(theme::ui_text(9.5))
                .line_height(theme::ui_text(15.))
                .text_color(rgb(theme::colors().faint))
                .child(text)
        };
        let shortcut = |keys: &'static str, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .py(px(5.))
                .child(
                    div()
                        .w(px(96.))
                        .flex_shrink_0()
                        .text_size(theme::ui_text(9.))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().text))
                        .child(keys),
                )
                .child(
                    div()
                        .text_size(theme::ui_text(10.))
                        .text_color(rgb(theme::colors().muted))
                        .child(label),
                )
        };

        let mut content = div()
            .w_full()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_3()
            .pb(px(24.));

        match self.settings_section {
            SettingsSection::General => {
                content = content
                    .child(heading(
                        tr!("通用", "General"),
                        tr!(
                            "界面语言、界面字号、字体方案与阅读排版。",
                            "Interface language, UI size, font scheme and reading typography."
                        ),
                    ))
                    .child(ui::section_label(tr!("界面语言", "LANGUAGE")))
                    .child(self.render_language_select(cx))
                    .child(
                        hint(tr!(
                            "界面文案会立即切换，语言偏好保存在当前书库的 config/config.json。",
                            "Interface copy switches immediately; the preference is saved in this workspace's config/config.json."
                        )
                        .to_string()),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("界面字号", "INTERFACE SIZE")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(160.))
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("整体字号", "UI font size")),
                            )
                            .child(
                                div()
                                    .id("ui-font-size-minus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_ui_size(-1.0, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("−"),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w(px(58.))
                                    .text_center()
                                    .text_size(theme::ui_text(10.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(format!("{:.0} px", self.ui.ui_font_size)),
                            )
                            .child(
                                div()
                                    .id("ui-font-size-plus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_ui_size(1.0, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("+"),
                                    ),
                            ),
                    )
                    .child(
                        hint(tr!(
                            "影响菜单、列表、侧栏、对话框和 Agent 等整个应用界面，默认 14 px，可调范围 12–20 px；阅读区字号在下方单独设置。",
                            "Applies to menus, lists, the sidebar, dialogs and the agent across the app. Default 14 px, range 12–20 px. Reading text is set separately below."
                        )
                        .to_string()),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("字体方案", "FONT SCHEME")))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(theme::FONT_SCHEMES.iter().map(|scheme| {
                                let family = scheme.family;
                                let detail = scheme.detail();
                                let active = self.ui.font_family == family;
                                div()
                                    .id(ElementId::Name(
                                        format!("font-scheme-{family}").into(),
                                    ))
                                    .w(px(220.))
                                    .h(theme::ui_metric(48.))
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .gap_1()
                                    .px(px(10.))
                                    .rounded(px(6.))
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
                                    .hover(|style| {
                                        style.border_color(rgb(theme::colors().accent))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.choose_ui_font(family, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(11.5))
                                                    .font_family(family.to_string())
                                                    .font_weight(theme::semibold())
                                                    .text_color(rgb(
                                                        theme::colors().text_strong,
                                                    ))
                                                    .child(scheme.label()),
                                            )
                                            .child(div().flex_1())
                                            .when(active, |row| {
                                                row.child(ui::icon(
                                                    "check",
                                                    11.,
                                                    theme::colors().accent,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(8.5))
                                            .text_color(rgb(theme::colors().muted))
                                            .child(detail),
                                    )
                            })),
                    )
                    .child(
                        hint(tr!(
                            "界面与阅读共用所选字体；系统字体需本机已安装，缺失时会回退到内置的 IBM Plex Sans 与中文字体。",
                            "The interface and reading view share the selected family. System fonts must be installed; missing families fall back to the bundled IBM Plex Sans and CJK fonts."
                        )
                        .to_string()),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("阅读排版", "READING TYPOGRAPHY")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(80.))
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("阅读字号", "Reading size")),
                            )
                            .child(
                                div()
                                    .id("font-size-minus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_reading_size(-1.0, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("−"),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w(px(58.))
                                    .text_center()
                                    .text_size(theme::ui_text(10.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(format!("{:.0} px", self.ui.font_size)),
                            )
                            .child(
                                div()
                                    .id("font-size-plus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_reading_size(1.0, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("+"),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .w(px(80.))
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("行距", "Line height")),
                            )
                            .child(
                                div()
                                    .id("line-height-minus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_line_height(-0.1, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("−"),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w(px(44.))
                                    .text_center()
                                    .text_size(theme::ui_text(10.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().muted))
                                    .child(format!("{:.1}", self.ui.line_height)),
                            )
                            .child(
                                div()
                                    .id("line-height-plus")
                                    .size(theme::ui_text(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_line_height(0.1, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(13.))
                                            .text_color(rgb(theme::colors().text))
                                            .child("+"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(12.))
                            .rounded(px(6.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border_soft))
                            .font(theme::sans_font())
                            .text_size(theme::reading_font_size())
                            .line_height(theme::reading_line_height())
                            .text_color(rgb(theme::colors().text))
                            .child(tr!(
                                "预览：好的排版让长文阅读更安静。The quick brown fox jumps over the lazy dog. 0123456789",
                                "Preview: good typography keeps long reading calm. The quick brown fox jumps over the lazy dog. 0123456789"
                            )),
                    )
                    .child(
                        hint(tr!(
                            "字体、字号与行距会应用到笔记、模板和 Agent 阅读区。字体未安装时会自动回退到系统中文字体。",
                            "Font, size and line height apply to notes, templates and the agent reading area. Missing fonts fall back to a system CJK face."
                        )
                        .to_string()),
                    );
            }
            SettingsSection::Shortcuts => {
                let os = cx.platform_info().os;
                let custom_count = self.shortcuts.bindings.len();
                let mut rows = div().flex().flex_col();
                for (index, action) in ShortcutAction::ALL.into_iter().enumerate() {
                    if index > 0 {
                        rows = rows.child(ui::divider());
                    }
                    let custom = self.shortcuts.bindings.get(action.id());
                    let display = self.shortcut_label(action, os);
                    let is_custom = custom.is_some();
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .py(px(9.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(theme::ui_text(10.5))
                                    .text_color(rgb(theme::colors().text))
                                    .child(action.label()),
                            )
                            .when(is_custom, |row| {
                                row.child(ui::chip(tr!("自定义", "CUSTOM"), theme::colors().accent))
                            })
                            .child(
                                div()
                                    .h(px(25.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().bg))
                                    .child(
                                        div()
                                            .font_family(theme::MONO)
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(if is_custom {
                                                theme::colors().accent
                                            } else {
                                                theme::colors().text
                                            }))
                                            .child(display),
                                    ),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("shortcut-edit-{}", action.id()).into(),
                                    ))
                                    .h(px(26.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.begin_shortcut_recording(action, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("更改", "Change")),
                                    ),
                            )
                            .when(is_custom, |row| {
                                row.child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("shortcut-reset-{}", action.id()).into(),
                                        ))
                                        .h(px(26.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.reset_shortcut(action, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(theme::ui_text(9.5))
                                                .text_color(rgb(theme::colors().red))
                                                .child(tr!("重置", "Reset")),
                                        ),
                                )
                            }),
                    );
                }
                content = content
                    .child(heading(
                        tr!("快捷键", "Shortcuts"),
                        tr!(
                            "这些快捷键在整个工作区生效。",
                            "These shortcuts work across the workspace."
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::section_label(tr!("全局快捷键", "GLOBAL SHORTCUTS")))
                            .when(custom_count > 0, |row| {
                                row.child(ui::chip(
                                    &custom_count.to_string(),
                                    theme::colors().faint,
                                ))
                            })
                            .child(div().flex_1())
                            .when(custom_count > 0, |row| {
                                row.child(
                                    div()
                                        .id("shortcut-reset-all")
                                        .h(px(26.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_all_shortcuts(cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(theme::ui_text(9.5))
                                                .text_color(rgb(theme::colors().muted))
                                                .child(tr!("全部恢复默认", "Reset all")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(14.))
                            .rounded(px(8.))
                            .bg(rgb(theme::colors().panel_alt))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(rows),
                    )
                    .child(hint(tr!(
                        "点击“更改”后按下新的组合键，Esc 取消。自定义结果保存在当前书库的 config/config.json 中；跨设备同步时 Command 与 Ctrl 会自动对应。",
                        "Click Change, then press a new combination. Esc cancels. Overrides are stored in the workspace config/config.json; Command and Ctrl map automatically across devices."
                    )
                    .to_string()));
            }
            SettingsSection::Appearance => {
                let active_theme_id = theme::active_theme().id;
                content = content
                    .child(heading(
                        tr!("外观", "Appearance"),
                        tr!(
                            "选择配色主题，设置会立即应用到整个工作区。",
                            "Choose a color theme; changes apply across the workspace immediately."
                        ),
                    ))
                    .child(ui::section_label(tr!("主题", "THEME")))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(theme::THEMES.iter().map(|choice| {
                                let theme_id = choice.id;
                                let name = choice.name();
                                let palette = choice.palette;
                                let active = active_theme_id == theme_id;
                                let swatch = |color: u32, border: u32| {
                                    div()
                                        .size(px(16.))
                                        .rounded(px(3.))
                                        .bg(rgb(color))
                                        .border_1()
                                        .border_color(rgb(border))
                                };
                                div()
                                    .id(ElementId::Name(
                                        format!("theme-{theme_id}").into(),
                                    ))
                                    .w(px(220.))
                                    .h(theme::ui_metric(76.))
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .gap_1()
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .bg(rgb(palette.bg))
                                    .border_1()
                                    .border_color(rgb(if active {
                                        palette.accent
                                    } else {
                                        palette.border
                                    }))
                                    .cursor_pointer()
                                    .hover(move |style| {
                                        style.border_color(rgb(palette.accent))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_theme(theme_id, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(10.5))
                                                    .font_weight(theme::semibold())
                                                    .text_color(rgb(palette.text_strong))
                                                    .child(name),
                                            )
                                            .child(div().flex_1())
                                            .when(active, |row| {
                                                row.child(ui::icon(
                                                    "check",
                                                    11.,
                                                    palette.accent,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(swatch(
                                                palette.panel_alt,
                                                palette.border,
                                            ))
                                            .child(swatch(
                                                palette.tab_active,
                                                palette.border,
                                            ))
                                            .child(swatch(palette.accent, palette.border))
                                            .child(swatch(
                                                palette.text_strong,
                                                palette.border,
                                            ))
                                            .child(swatch(
                                                palette.orange,
                                                palette.border,
                                            ))
                                            .child(swatch(
                                                palette.cyan,
                                                palette.border,
                                            )),
                                    )
                            })),
                    )
                    .child(
                        hint(tr!(
                            "主题会同时应用到书库、笔记、PDF、图表与右侧 Agent；暗色主题会自动切换 Markdown 与 PDF 的深色渲染。",
                            "The theme applies to the library, notes, PDFs, graphs and the agent sidebar; dark themes also switch Markdown and PDF rendering."
                        )
                        .to_string()),
                    );
            }
            SettingsSection::Library => {
                content = content
                    .child(heading(
                        tr!("书库", "Library"),
                        tr!(
                            "选择书库根目录；每篇文献保存在独立文件夹中。",
                            "Choose the library root; each paper lives in its own folder."
                        ),
                    ))
                    .child(ui::section_label(tr!("书库文件夹", "LIBRARY FOLDER")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("folder-open", 14., theme::colors().muted))
                            .child(
                                div()
                                    .h(px(34.))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .px(px(9.))
                                    .rounded(px(6.))
                                    .bg(rgb(theme::colors().bg))
                                    .border_1()
                                    .border_color(rgb(theme::colors().accent))
                                    .capture_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, window, cx| {
                                            match event.keystroke.key.as_str() {
                                                "enter" => {
                                                    this.apply_settings_library(window, cx);
                                                    cx.stop_propagation();
                                                }
                                                "escape" => {
                                                    this.close_settings(window, cx);
                                                    cx.stop_propagation();
                                                }
                                                _ => {}
                                            }
                                        },
                                    ))
                                    .child(self.settings_path_input.clone()),
                            )
                            .child(
                                div()
                                    .id("settings-browse-folder")
                                    .h(px(34.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().panel_alt))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.browse_settings_library(cx);
                                    }))
                                    .child(ui::icon("folder", 12., theme::colors().muted))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .text_color(rgb(theme::colors().text))
                                            .child(tr!("浏览", "Browse")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-apply-folder")
                                    .h(px(34.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(6.))
                                    .bg(rgb(theme::colors().accent))
                                    .cursor_pointer()
                                    .hover(|style| style.opacity(0.9))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_settings_library(window, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().bg))
                                            .child(tr!("应用", "Apply")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .line_height(theme::ui_text(15.))
                            .text_color(rgb(if self.settings_path_error.is_some() {
                                theme::colors().red
                            } else {
                                theme::colors().faint
                            }))
                            .child(if let Some(error) = &self.settings_path_error {
                                error.clone()
                            } else {
                                tr!(
                                    "切换后会在新文件夹中创建或载入书库；当前打开的标签页会关闭。",
                                    "Switching creates or opens a library there; open tabs will be closed."
                                )
                                .to_string()
                            }),
                    )
                    .child(
                        hint(tr!(
                            "每篇文献都保存在独立文件夹中：paper.pdf、notes.md、images/ 与 metadata.json。",
                            "Every paper lives in its own folder: paper.pdf, notes.md, images/ and metadata.json."
                        )
                        .to_string()),
                    );
            }
            SettingsSection::Sync => {
                let enabled = self.sync_config.enabled;
                let busy = self.sync_busy;
                let backend = self.sync_backend;
                let draft_identity = crate::sync::secret_identity(&self.draft_sync_settings(cx));
                let secret_saved =
                    self.sync_secret_saved_identity.as_deref() == Some(draft_identity.as_str());
                let path_style = self.sync_s3_path_style;
                let button = |id: &'static str, label: &'static str, primary: bool| {
                    div()
                        .id(id)
                        .h(px(34.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(rgb(if primary {
                            theme::colors().accent
                        } else {
                            theme::colors().panel_alt
                        }))
                        .border_1()
                        .border_color(rgb(if primary {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(if primary {
                                    theme::colors().bg
                                } else {
                                    theme::colors().text
                                }))
                                .child(label),
                        )
                };

                content = content
                    .child(heading(
                        tr!("同步", "Sync"),
                        tr!(
                            "用 Git 仓库、WebDAV 目录或 S3 兼容对象存储在多台设备之间同步整个书库。",
                            "Sync the whole library across devices with a Git repository, a WebDAV collection, or S3-compatible object storage."
                        ),
                    ))
                    .child(ui::section_label(tr!("同步渠道", "SYNC CHANNEL")))
                    .child(
                        div()
                            .flex()
                            .items_stretch()
                            .gap_2()
                            .child(self.sync_channel_card(
                                crate::sync::SyncBackend::Git,
                                "sync-backend-git",
                                "Git",
                                tr!("GitHub 仓库", "GitHub repository"),
                                "network",
                                cx,
                            ))
                            .child(self.sync_channel_card(
                                crate::sync::SyncBackend::WebDav,
                                "sync-backend-webdav",
                                "WebDAV",
                                tr!("坚果云、Nextcloud", "Nextcloud, Nutstore"),
                                "globe",
                                cx,
                            ))
                            .child(self.sync_channel_card(
                                crate::sync::SyncBackend::S3,
                                "sync-backend-s3",
                                "S3",
                                tr!("R2、MinIO、AWS", "R2, MinIO, AWS"),
                                "database",
                                cx,
                            )),
                    )
                    .child(ui::divider());

                match backend {
                    crate::sync::SyncBackend::Git => {
                        content = content
                            .child(ui::section_label(tr!("GITHUB 仓库", "GITHUB REPOSITORY")))
                            .child(self.sync_input_row(
                                tr!("仓库链接", "Repository URL"),
                                "network",
                                self.sync_repo_input.clone(),
                                false,
                                cx,
                            ))
                            .child(hint(tr!(
                                "使用 HTTPS 链接，例如 https://github.com/user/library.git；空仓库或有内容的仓库都可以。",
                                "Use an HTTPS URL such as https://github.com/user/library.git; empty and existing repositories both work."
                            )
                            .to_string()))
                            .child(ui::section_label(tr!("访问令牌", "ACCESS TOKEN")))
                            .child(self.sync_input_row(
                                tr!("Token", "Token"),
                                "database",
                                self.sync_token_input.clone(),
                                secret_saved,
                                cx,
                            ))
                            .child(hint(tr!(
                                "token 只保存在本机应用配置目录，不会写进书库或 Git 远程地址。",
                                "The token is stored only in the local app config directory, never in the library or the Git remote URL."
                            )
                            .to_string()));
                    }
                    crate::sync::SyncBackend::WebDav => {
                        content = content
                            .child(ui::section_label(tr!("WEBDAV 目录", "WEBDAV COLLECTION")))
                            .child(self.sync_input_row(
                                tr!("目录地址", "Collection URL"),
                                "globe",
                                self.sync_webdav_url_input.clone(),
                                false,
                                cx,
                            ))
                            .child(hint(tr!(
                                "必须填写已经创建好的目录，OpenLiterature 不会自动创建；请使用支持 ETag 与条件写入的标准 WebDAV 服务。",
                                "Enter an existing collection; OpenLiterature does not create it. Use a standard WebDAV service that supports ETag and conditional writes."
                            )
                            .to_string()))
                            .child(ui::section_label(tr!("账号", "ACCOUNT")))
                            .child(self.sync_input_row(
                                tr!("用户名", "Username"),
                                "file-text",
                                self.sync_webdav_username_input.clone(),
                                false,
                                cx,
                            ))
                            .child(self.sync_input_row(
                                tr!("密码或应用密码", "Password or app password"),
                                "database",
                                self.sync_webdav_password_input.clone(),
                                secret_saved,
                                cx,
                            ))
                            .child(hint(tr!(
                                "密码只保存在本机应用配置目录，不会写进书库。",
                                "The password is stored only in the local app config directory, never in the library."
                            )
                            .to_string()));
                    }
                    crate::sync::SyncBackend::S3 => {
                        content = content
                            .child(ui::section_label(tr!("S3 兼容存储", "S3-COMPATIBLE STORAGE")))
                            .child(self.sync_input_row(
                                tr!("Endpoint", "Endpoint"),
                                "globe",
                                self.sync_s3_endpoint_input.clone(),
                                false,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .child(self.sync_input_row(
                                                tr!("区域", "Region"),
                                                "globe",
                                                self.sync_s3_region_input.clone(),
                                                false,
                                                cx,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .child(self.sync_input_row(
                                                tr!("Bucket", "Bucket"),
                                                "database",
                                                self.sync_s3_bucket_input.clone(),
                                                false,
                                                cx,
                                            )),
                                    ),
                            )
                            .child(self.sync_input_row(
                                tr!("路径前缀（可选）", "Prefix (optional)"),
                                "folder",
                                self.sync_s3_prefix_input.clone(),
                                false,
                                cx,
                            ))
                            .child(self.sync_input_row(
                                tr!("Access Key ID", "Access Key ID"),
                                "file-text",
                                self.sync_s3_access_key_input.clone(),
                                false,
                                cx,
                            ))
                            .child(self.sync_input_row(
                                tr!("Secret Access Key", "Secret Access Key"),
                                "database",
                                self.sync_s3_secret_input.clone(),
                                secret_saved,
                                cx,
                            ))
                            .child(
                                div()
                                    .id("sync-s3-path-style-row")
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_size(theme::ui_text(11.))
                                                    .font_weight(theme::semibold())
                                                    .text_color(rgb(theme::colors().text_strong))
                                                    .child(tr!(
                                                        "Path-style 访问",
                                                        "Path-style requests"
                                                    )),
                                            )
                                            .child(hint(tr!(
                                                "R2、MinIO 与大多数网关需要开启；AWS S3 可按 Bucket 域名关闭。",
                                                "Enable for R2, MinIO and most gateways; disable for virtual-hosted AWS S3 buckets."
                                            )
                                            .to_string())),
                                    )
                                    .child(
                                        div()
                                            .id("sync-s3-path-style")
                                            .w(px(36.))
                                            .h(px(20.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(rgb(if path_style {
                                                theme::colors().accent
                                            } else {
                                                theme::colors().border
                                            }))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_s3_path_style(!this.sync_s3_path_style, cx);
                                            }))
                                            .child(
                                                div()
                                                    .mt(px(3.))
                                                    .ml(px(if path_style { 19. } else { 3. }))
                                                    .size(px(14.))
                                                    .rounded_full()
                                                    .bg(rgb(theme::colors().bg)),
                                            ),
                                    ),
                            )
                            .child(hint(tr!(
                                "文件以内容哈希命名并保持不可变；凭据只保存在本机应用配置目录，不会写进书库。",
                                "Files are content-addressed and immutable; credentials stay in the local app config directory and never enter the library."
                            )
                            .to_string()));
                    }
                }

                content = content
                    .child(ui::divider())
                    .child(ui::section_label(tr!("自动同步", "AUTOMATIC SYNC")))
                    .child(
                        div()
                            .id("sync-toggle-row")
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_sync_enabled(!enabled, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(11.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(tr!(
                                                "应用打开时自动同步",
                                                "Sync automatically while the app is open"
                                            )),
                                    )
                                    .child(hint(tr!(
                                        "启动时和间隔到期后，自动上传本地修改并拉取远端更新。",
                                        "On launch and when the interval elapses, upload local changes and pull remote updates."
                                    )
                                    .to_string())),
                            )
                            .child(
                                div()
                                    .id("sync-toggle")
                                    .w(px(36.))
                                    .h(px(20.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(if enabled {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().border
                                    }))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .mt(px(3.))
                                            .ml(px(if enabled { 19. } else { 3. }))
                                            .size(px(14.))
                                            .rounded_full()
                                            .bg(rgb(theme::colors().bg)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("同步间隔", "Interval")),
                            )
                            .children([5u32, 15, 30, 60].into_iter().map(|minutes| {
                                let active = self.sync_config.interval_minutes == minutes;
                                let id = match minutes {
                                    5 => "sync-interval-5",
                                    15 => "sync-interval-15",
                                    30 => "sync-interval-30",
                                    _ => "sync-interval-60",
                                };
                                div()
                                    .id(id)
                                    .h(px(26.))
                                    .min_w(px(50.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_sync_interval(minutes, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(9.5))
                                            .text_color(rgb(if active {
                                                theme::colors().text_strong
                                            } else {
                                                theme::colors().muted
                                            }))
                                            .child(if minutes == 60 {
                                                tr!("1 小时", "1 hour").to_string()
                                            } else {
                                                format!("{minutes} {}", tr!("分钟", "min"))
                                            }),
                                    )
                            })),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("手动同步", "MANUAL SYNC")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(11.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(tr!(
                                                "立即执行一次同步",
                                                "Run a sync now"
                                            )),
                                    )
                                    .child(hint(tr!(
                                        "使用已保存的渠道与凭据，不受自动同步开关和间隔影响。",
                                        "Uses the saved channel and credentials, independent of the automatic sync switch and interval."
                                    )
                                    .to_string())),
                            )
                            .child(
                                div()
                                    .id("sync-manual")
                                    .h(px(34.))
                                    .px(px(12.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .rounded(px(6.))
                                    .bg(rgb(if busy {
                                        theme::colors().panel_alt
                                    } else {
                                        theme::colors().accent
                                    }))
                                    .border_1()
                                    .border_color(rgb(if busy {
                                        theme::colors().border
                                    } else {
                                        theme::colors().accent
                                    }))
                                    .when(!busy, |element| {
                                        element.cursor_pointer().hover(|style| style.opacity(0.9))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_sync(true, cx);
                                    }))
                                    .child(ui::icon(
                                        "refresh",
                                        12.,
                                        if busy {
                                            theme::colors().muted
                                        } else {
                                            theme::colors().bg
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(if busy {
                                                theme::colors().muted
                                            } else {
                                                theme::colors().bg
                                            }))
                                            .child(if busy {
                                                tr!("正在同步…", "Syncing…")
                                            } else {
                                                tr!("手动同步", "Sync now")
                                            }),
                                    ),
                            ),
                    )
                    .child(ui::divider())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(hint(tr!(
                                "保存后会立即同步一次，并开启自动同步。",
                                "Saving syncs once and enables automatic sync."
                            )
                            .to_string()))
                            .child(
                                button("sync-save", tr!("保存并同步", "Save and sync"), true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_sync_settings(Some(true), true, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .when(busy || self.sync_status.is_some() || self.sync_error.is_some(), |element| {
                                element.child(ui::divider())
                            })
                            .when_some(self.sync_error.clone(), |element, error| {
                                element.child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap_2()
                                        .px(px(10.))
                                        .py(px(8.))
                                        .rounded(px(6.))
                                        .bg(rgb(theme::colors().panel_alt))
                                        .border_1()
                                        .border_color(rgb(theme::colors().red))
                                        .child(ui::icon("info", 13., theme::colors().red))
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_size(theme::ui_text(9.5))
                                                .line_height(theme::ui_text(15.))
                                                .text_color(rgb(theme::colors().red))
                                                .child(error),
                                        ),
                                )
                            })
                            .when(self.sync_error.is_none(), |element| {
                                element.when_some(self.sync_status.clone(), |element, status| {
                                    element.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .rounded(px(6.))
                                            .bg(rgb(theme::colors().panel_alt))
                                            .border_1()
                                            .border_color(rgb(theme::colors().border))
                                            .child(ui::icon(
                                                if busy { "refresh" } else { "check" },
                                                13.,
                                                if busy {
                                                    theme::colors().accent
                                                } else {
                                                    theme::colors().green
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .text_size(theme::ui_text(9.5))
                                                    .line_height(theme::ui_text(15.))
                                                    .text_color(rgb(theme::colors().text))
                                                    .child(status),
                                            ),
                                    )
                                })
                            }),
                    )
                    .when_some(self.sync_last_success, |element, timestamp| {
                        element.child(hint(format!(
                            "{} {}",
                            tr!("上次成功同步：", "Last successful sync:"),
                            relative_time(timestamp)
                        )))
                    })
                    .child(ui::divider())
                    .child(hint(tr!(
                        "同步以整个书库文件夹为单位；WebDAV 与 S3 会按文件内容做三方合并，同一文件在两端都被修改时停止同步并提示冲突，不会静默覆盖。",
                        "Sync covers the whole library folder. WebDAV and S3 perform a three-way merge by file content; if the same file changed on both sides, sync stops and reports the conflict instead of overwriting silently."
                    )
                    .to_string()));
            }
            SettingsSection::Network => {
                let enabled = self.network.enabled;
                let app_use_proxy = self.network.app_use_proxy;
                let agent_use_proxy = self.network.agent_use_proxy;
                let update_use_proxy = self.network.update_use_proxy;
                let notice = self.network_message.clone();
                let input_box = |element: gpui::Div| {
                    element
                        .h(px(34.))
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .px(px(9.))
                        .rounded(px(6.))
                        .bg(rgb(theme::colors().bg))
                        .border_1()
                        .border_color(rgb(theme::colors().border))
                };
                let button = |id: &'static str, label: &'static str, primary: bool| {
                    div()
                        .id(id)
                        .h(px(34.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(rgb(if primary {
                            theme::colors().accent
                        } else {
                            theme::colors().panel_alt
                        }))
                        .border_1()
                        .border_color(rgb(if primary {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .child(
                            div()
                                .text_size(theme::ui_text(10.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(if primary {
                                    theme::colors().bg
                                } else {
                                    theme::colors().text
                                }))
                                .child(label),
                        )
                };
                let switch = |on: bool| {
                    div()
                        .w(px(36.))
                        .h(px(20.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(if on {
                            theme::colors().accent
                        } else {
                            theme::colors().border
                        }))
                        .cursor_pointer()
                        .child(
                            div()
                                .mt(px(3.))
                                .ml(px(if on { 19. } else { 3. }))
                                .size(px(14.))
                                .rounded_full()
                                .bg(rgb(theme::colors().bg)),
                        )
                };
                let toggle_row =
                    |id: &'static str, title: &'static str, detail: String, on: bool| {
                        div()
                            .id(id)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(11.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().text_strong))
                                            .child(title),
                                    )
                                    .child(hint(detail)),
                            )
                            .child(switch(on))
                    };

                content = content
                    .child(heading(
                        tr!("网络", "Network"),
                        tr!(
                            "为网页、导入和更新配置代理，并决定 Agent 请求是否跟随。",
                            "Configure a proxy for pages, imports and updates, and choose whether Agent requests follow it."
                        ),
                    ))
                    .child(ui::section_label(tr!("代理服务器", "PROXY SERVER")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("globe", 14., theme::colors().muted))
                            .child(
                                input_box(div())
                                    .capture_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, window, cx| {
                                            match event.keystroke.key.as_str() {
                                                "enter" => {
                                                    this.save_network_proxy(window, cx);
                                                    cx.stop_propagation();
                                                }
                                                "escape" => {
                                                    this.close_settings(window, cx);
                                                    cx.stop_propagation();
                                                }
                                                _ => {}
                                            }
                                        },
                                    ))
                                    .child(self.network_proxy_input.clone()),
                            )
                            .child(
                                button("network-save", tr!("保存", "Save"), true).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.save_network_proxy(window, cx);
                                    }),
                                ),
                            )
                            .child(
                                button(
                                    "network-clash",
                                    tr!("从 Clash 导入", "Import from Clash"),
                                    false,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.import_clash_proxy(window, cx);
                                })),
                            ),
                    )
                    .child(hint(tr!(
                        "支持 http:// 与 socks5:// 地址，例如 http://127.0.0.1:7897。导入只读取 Clash 的本地端口，不会复制订阅或节点密码。",
                        "Supports http:// and socks5:// addresses, for example http://127.0.0.1:7897. Import only reads local Clash ports, never subscriptions or proxy passwords."
                    )
                    .to_string()))
                    .when_some(notice, |element, (ok, text)| {
                        element.child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .rounded(px(6.))
                                .bg(rgb(theme::colors().panel_alt))
                                .border_1()
                                .border_color(rgb(theme::colors().border))
                                .p(px(8.))
                                .child(ui::icon(
                                    if ok { "check" } else { "info" },
                                    13.,
                                    if ok {
                                        theme::colors().green
                                    } else {
                                        theme::colors().red
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme::ui_text(9.5))
                                        .line_height(theme::ui_text(15.))
                                        .text_color(rgb(if ok {
                                            theme::colors().text
                                        } else {
                                            theme::colors().red
                                        }))
                                        .child(text),
                                ),
                        )
                    })
                    .child(ui::divider())
                    .child(ui::section_label(tr!("代理开关", "PROXY SWITCH")))
                    .child(
                        toggle_row(
                            "network-enabled",
                            tr!("使用代理", "Use proxy"),
                            tr!(
                                "代理总开关；关闭后下方所有请求都恢复直连。",
                                "Master switch; turning it off makes every request go direct."
                            )
                            .to_string(),
                            enabled,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_network_enabled(!enabled, window, cx);
                        })),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("请求分流", "TRAFFIC ROUTING")))
                    .child(
                        toggle_row(
                            "network-app",
                            tr!("浏览器页面与下载", "Pages and downloads"),
                            tr!(
                                "内嵌网页、网页导入、PDF 下载、GitHub 同步与 PDF 翻译。默认开启。",
                                "Embedded pages, web imports, PDF downloads, GitHub sync and PDF translation. On by default."
                            )
                            .to_string(),
                            app_use_proxy,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_app_proxy_enabled(!app_use_proxy, window, cx);
                        })),
                    )
                    .child(
                        toggle_row(
                            "network-agent",
                            tr!("Agent 请求", "Agent requests"),
                            tr!(
                                "模型 API、MCP 与 Agent 工具的网络请求。默认关闭。",
                                "Model API, MCP and Agent tool requests. Off by default."
                            )
                            .to_string(),
                            agent_use_proxy,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_agent_proxy_enabled(!agent_use_proxy, cx);
                        })),
                    )
                    .child(
                        toggle_row(
                            "network-update",
                            tr!("软件更新", "Software updates"),
                            tr!(
                                "检查新版本与下载安装包。默认开启。",
                                "Release checks and installer downloads. On by default."
                            )
                            .to_string(),
                            update_use_proxy,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_update_proxy_enabled(!update_use_proxy, cx);
                        })),
                    )
                    .child(ui::divider())
                    .child(hint(tr!(
                        "代理地址与分流开关只保存在本机应用配置目录，不会写入书库，也不会随 GitHub 同步上传。",
                        "The proxy address and routing switches stay in the local app config directory; they are never written to the library or synced to GitHub."
                    )
                    .to_string()))
                    .child(ui::divider())
                    .child(hint({
                        #[cfg(target_os = "macos")]
                        {
                            tr!(
                                "内嵌网页代理需要 macOS 14 及以上；更早的系统会继续使用系统代理。",
                                "Embedded page proxying requires macOS 14 or newer; older systems keep using the system proxy."
                            )
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            tr!(
                                "代理设置会立即应用到新打开的网页；已打开的网页会自动重建。",
                                "Proxy changes apply immediately; open pages are recreated."
                            )
                        }
                    }
                    .to_string()));
            }
            SettingsSection::About => {
                content = content
                    .child(heading(
                        tr!("关于", "About"),
                        tr!(
                            "本机文献库与写作工作区。",
                            "A local-first library and writing workspace."
                        ),
                    ))
                    .child(ui::section_label(tr!("版本", "VERSION")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("library", 15., theme::colors().accent))
                            .child(
                                div()
                                    .text_size(theme::ui_text(11.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child("OpenLiterature"),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(format!("v{}", crate::version())),
                            ),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("软件更新", "SOFTWARE UPDATES")))
                    .child(self.render_update_section(cx))
                    .child(ui::divider())
                    .child(ui::section_label(tr!("本地数据", "LOCAL DATA")))
                    .child(hint(format!(
                        "{} {}",
                        tr!("当前书库：", "Current library:"),
                        self.library_root.display()
                    )))
                    .child(
                        hint(tr!(
                            "所有文献、笔记与 PDF 都保存在本机；设置与模型供应商配置保存在应用配置目录。",
                            "Papers, notes and PDFs stay on this machine; settings and model providers live in the app config directory."
                        )
                        .to_string()),
                    )
                    .child(ui::divider())
                    .child(ui::section_label(tr!("提示", "TIPS")))
                    .child(shortcut("Ctrl+,", tr!("打开设置", "Open settings")))
                    .child(shortcut("Esc", tr!("关闭设置", "Close settings")));
            }
        }

        if let Some(notice) = &self.notice {
            content = content.child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(5.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .text_size(theme::ui_text(9.5))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().yellow))
                    .child(notice.text().to_string()),
            );
        }

        let sidebar = self.render_settings_sidebar(cx);
        div()
            .id("settings-page")
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg))
            .key_context("Settings")
            .child(sidebar)
            .child(
                div()
                    .id("settings-content-scroll")
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .child(div().w_full().px(px(28.)).py(px(26.)).child(content)),
            )
            .into_any_element()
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
            .rounded(px(theme::RADIUS_POPUP))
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
                            .text_size(theme::ui_text(12.5))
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
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(16.))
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
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.))
                                    .text_size(theme::ui_text(9.5))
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
                                            .text_size(theme::ui_text(10.5))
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
                                            .text_size(theme::ui_text(10.5))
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
                    .text_size(theme::ui_text(10.))
                    .line_height(theme::ui_text(15.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        if busy {
            panel = panel.child(
                div()
                    .mx(px(18.))
                    .mb(px(16.))
                    .text_size(theme::ui_text(10.))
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
            .rounded(px(theme::RADIUS_POPUP))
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
                                                .text_size(theme::ui_text(11.5))
                                                .text_color(rgb(theme::colors().text_strong))
                                                .child(command.name()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(theme::ui_text(9.5))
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
                                                .text_size(theme::ui_text(11.5))
                                                .text_color(rgb(theme::colors().text_strong))
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(theme::ui_text(9.5))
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
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("导航", "navigate")),
                )
                .child(ui::keycap("↵"))
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
                        .text_color(rgb(theme::colors().muted))
                        .child(tr!("选择", "select")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme::ui_text(9.))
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

#[cfg(target_os = "windows")]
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

fn default_columns() -> Vec<ColumnState> {
    let mut columns = CORE_COLUMNS
        .iter()
        .map(|column| ColumnState {
            key: column.key.to_string(),
            visible: column.visible,
            width: column.width,
        })
        .collect::<Vec<_>>();
    for (key, _, _) in meta::EXTRA_FIELDS {
        columns.push(ColumnState {
            key: (*key).to_string(),
            visible: false,
            width: 110.0,
        });
    }
    columns
}

fn load_columns() -> Vec<ColumnState> {
    let mut columns = default_columns();
    let prefs = config::load().overview_columns;
    for pref in prefs {
        if let Some(column) = columns.iter_mut().find(|column| column.key == pref.key) {
            column.visible = pref.visible;
            column.width = pref.width.clamp(44.0, 720.0);
        }
    }
    columns
}

/// Fixed-content columns must grow with the interface font so years, issue
/// numbers and tag pills stay readable. User-resized widths are still honored
/// when they are wider than this floor.
fn effective_column_width(column: &ColumnState) -> f32 {
    let scale = theme::ui_font_size() / theme::UI_FONT_DEFAULT;
    let min = match column.key.as_str() {
        "year" | "volume" | "issue" => 56.0,
        "date" => 92.0,
        "itemType" => 80.0,
        "pages" => 70.0,
        "tags" => 170.0,
        _ => 44.0,
    };
    column.width.max(min * scale)
}

fn column_label(key: &str) -> String {
    if let Some(column) = CORE_COLUMNS.iter().find(|column| column.key == key) {
        return i18n::translate(column.zh, column.en).to_string();
    }
    if let Some((zh, en)) = meta::extra_field_label(key) {
        return i18n::translate(zh, en).to_string();
    }
    match key {
        "title" => tr!("标题", "Title"),
        "creators" => tr!("作者", "Creators"),
        "itemType" => tr!("类型", "Type"),
        "year" => tr!("年份", "Year"),
        "date" => tr!("日期", "Date"),
        "publication" => tr!("来源", "Publication"),
        "volume" => tr!("卷", "Volume"),
        "issue" => tr!("期", "Issue"),
        "pages" => tr!("页码", "Pages"),
        "publisher" => tr!("出版社", "Publisher"),
        "doi" => "DOI",
        "url" => "URL",
        "isbn" => "ISBN",
        "issn" => "ISSN",
        "language" => tr!("语言", "Language"),
        "tags" => tr!("标签", "Tags"),
        "abstractNote" => tr!("摘要", "Abstract"),
        "key" => tr!("文献标识", "Item Key"),
        _ => key,
    }
    .to_string()
}

fn field_label(field: EditField) -> &'static str {
    match field {
        EditField::Title => tr!("标题", "Title"),
        EditField::Authors => tr!("作者", "Authors"),
        EditField::ItemType => tr!("类型", "Type"),
        EditField::Date => tr!("日期", "Date"),
        EditField::Publication => tr!("来源", "Publication"),
        EditField::Volume => tr!("卷", "Volume"),
        EditField::Issue => tr!("期", "Issue"),
        EditField::Pages => tr!("页码", "Pages"),
        EditField::Doi => "DOI",
        EditField::PaperUrl => tr!("Paper URL", "Paper URL"),
        EditField::CodeUrl => tr!("Code URL", "Code URL"),
        EditField::ProjectUrl => tr!("Project URL", "Project URL"),
        EditField::Publisher => tr!("出版社", "Publisher"),
        EditField::Language => tr!("语言", "Language"),
        EditField::Tags => tr!("标签", "Tags"),
        EditField::Issn => "ISSN",
        EditField::Isbn => "ISBN",
        EditField::Metadata(key) => meta::extra_field_label(key)
            .map(|(zh, en)| i18n::translate(zh, en))
            .unwrap_or(key),
        EditField::Abstract => tr!("摘要", "Abstract"),
    }
}

fn field_value(item: &Item, field: EditField) -> String {
    match field {
        EditField::Title => item.title.clone(),
        EditField::Authors => item
            .creators
            .iter()
            .map(|creator| {
                if creator.first_name.is_empty() {
                    creator.last_name.clone()
                } else {
                    format!("{} {}", creator.first_name, creator.last_name)
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        EditField::ItemType => item.item_type.clone(),
        EditField::Date => item.date.clone(),
        EditField::Publication => item.publication.clone(),
        EditField::Volume => item.volume.clone(),
        EditField::Issue => item.issue.clone(),
        EditField::Pages => item.pages.clone(),
        EditField::Doi => item.doi.clone(),
        EditField::PaperUrl => item_paper_url(&item),
        EditField::CodeUrl => item_code_url(&item),
        EditField::ProjectUrl => item_project_url(&item),
        EditField::Publisher => item.publisher.clone(),
        EditField::Language => item.language.clone(),
        EditField::Tags => item.tags.join(", "),
        EditField::Issn => item.issn.clone(),
        EditField::Isbn => item.isbn.clone(),
        EditField::Metadata(key) => item.metadata_value(key),
        EditField::Abstract => item.abstract_note.clone(),
    }
}

fn apply_field(fields: &mut library_db::ItemFields, field: EditField, value: &str) {
    let value = value.trim();
    match field {
        EditField::Title => fields.title = value.to_string(),
        EditField::ItemType => fields.item_type = value.to_string(),
        EditField::Authors => {
            fields.creators = value
                .split([',', ';', '，', '\n'])
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(split_creator_name)
                .collect()
        }
        EditField::Date => fields.date = value.to_string(),
        EditField::Publication => fields.publication = value.to_string(),
        EditField::Volume => fields.volume = value.to_string(),
        EditField::Issue => fields.issue = value.to_string(),
        EditField::Pages => fields.pages = value.to_string(),
        EditField::Doi => fields.doi = value.to_string(),
        EditField::PaperUrl => {
            fields.url = value.to_string();
            fields
                .metadata
                .insert(PAPER_URL_FIELD.to_string(), value.to_string());
        }
        EditField::CodeUrl => {
            fields
                .metadata
                .insert(CODE_URL_FIELD.to_string(), value.to_string());
        }
        EditField::ProjectUrl => {
            fields
                .metadata
                .insert(PROJECT_URL_FIELD.to_string(), value.to_string());
        }
        EditField::Publisher => fields.publisher = value.to_string(),
        EditField::Language => fields.language = value.to_string(),
        EditField::Tags => {
            fields.tags = value
                .split([',', ';', '，'])
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        }
        EditField::Issn => fields.issn = value.to_string(),
        EditField::Isbn => fields.isbn = value.to_string(),
        EditField::Metadata(key) => {
            if value.is_empty() {
                fields.metadata.remove(key);
            } else {
                fields.metadata.insert(key.to_string(), value.to_string());
            }
        }
        EditField::Abstract => fields.abstract_note = value.to_string(),
    }
}

fn split_creator_name(name: &str) -> (String, String) {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match name.rsplit_once(' ') {
        Some((first, last)) => (first.to_string(), last.to_string()),
        None => (String::new(), name),
    }
}

fn next_markdown_path(folder: &Path) -> PathBuf {
    let base = folder.join("note.md");
    if !base.exists() {
        return base;
    }
    let mut index = 2;
    loop {
        let path = folder.join(format!("note-{index}.md"));
        if !path.exists() {
            return path;
        }
        index += 1;
    }
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// First PDF attachment of an item, falling back to files under its folder.
fn item_pdf_path(item: &Item) -> Option<PathBuf> {
    item.attachments
        .iter()
        .filter_map(|attachment| attachment.path.clone())
        .find(|path| is_pdf_path(path) && path.is_file())
        .or_else(|| {
            scan_item_files(&item.folder)
                .into_iter()
                .find(|path| is_pdf_path(path))
        })
}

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

fn coco_task_failure(code: &str) -> String {
    let detail = match code {
        "NO_TRANSLATABLE_TEXT" | "SCANNED_PDF" => tr!(
            "PDF 中没有可翻译的文字，可能是扫描件",
            "The PDF has no translatable text; it may be a scan"
        ),
        "UNDECODABLE_CHARS" => tr!(
            "PDF 文字无法被正确解码",
            "The PDF text could not be decoded"
        ),
        "ALREADY_TRANSLATED" => {
            tr!("这份 PDF 已经是译文", "This PDF is already a translation")
        }
        "AUTH_FAILED" => tr!(
            "椰子翻译账号鉴权失败，请重新登录",
            "CocoTranslate authentication failed; sign in again"
        ),
        "SERVICE_UNAVAILABLE" => tr!(
            "椰子翻译服务暂时不可用，请稍后重试",
            "CocoTranslate is temporarily unavailable; try again later"
        ),
        _ => tr!(
            "椰子翻译任务失败，请稍后重试",
            "CocoTranslate failed; try again later"
        ),
    };
    if code.is_empty() {
        detail.to_string()
    } else {
        format!("{detail}（{code}）")
    }
}

fn pdf_translation_label(job: &PdfTranslationJob) -> String {
    let prefix = if job.file_count > 1 {
        format!("{}/{} · ", job.file_index, job.file_count)
    } else {
        String::new()
    };
    match job.phase {
        PdfTranslationPhase::Preparing => {
            format!("{prefix}{}", tr!("准备中…", "Preparing…"))
        }
        PdfTranslationPhase::Uploading => {
            format!("{prefix}{}", tr!("上传中…", "Uploading…"))
        }
        PdfTranslationPhase::Inspecting => {
            format!("{prefix}{}", tr!("检查 PDF…", "Checking…"))
        }
        PdfTranslationPhase::Queued { position, total } => {
            if total > 0 {
                format!("{prefix}{} {position}/{total}", tr!("排队", "Queued"))
            } else if position > 0 {
                format!("{prefix}{} {position}", tr!("排队", "Queued"))
            } else {
                format!("{prefix}{}", tr!("排队中…", "Queued…"))
            }
        }
        PdfTranslationPhase::Translating { percent } => {
            format!("{prefix}{} {percent}%", tr!("翻译", "Translating"))
        }
        PdfTranslationPhase::TranslatingPage { page, total } => {
            format!(
                "{prefix}{} {page}/{total}",
                tr!("翻译页面", "Translating page")
            )
        }
        PdfTranslationPhase::Rendering => {
            format!("{prefix}{}", tr!("排版输出…", "Building PDF…"))
        }
        PdfTranslationPhase::Downloading => {
            format!("{prefix}{}", tr!("下载中…", "Downloading…"))
        }
        PdfTranslationPhase::Done => tr!("已完成", "Done").to_string(),
        PdfTranslationPhase::Failed => tr!("翻译失败", "Translation failed").to_string(),
        PdfTranslationPhase::QuotaExhausted => {
            tr!("本月额度已用完", "Monthly quota used up").to_string()
        }
    }
}

const DEFAULT_TEMPLATE: &str = r#"### [论文题目](论文链接)
- 发表期刊或会议、发表年份
- 所属方向

### 研究背景与动机
(此段需说明当前领域已有的主流方案是什么，现有方法存在哪些缺陷，为什么要做这篇工作，本文要解决的具体问题是什么。)

### 相关工作
(此段不要摘抄，分析现有工作分哪几类，本文和前人工作的本质区别，突出本文的定位。)

### 核心方法
(此段总结关键创新模块，每个组件的作用，关键公式。)

### 结论
(此段总结核心实验结果，关键指标的提升，本文得出的核心结论。)

### 创新点
(此段以`- `无序列表语法分条列出本文的创新点或贡献。)

### 局限性
(此段以`- `无序列表语法分条列出本文的局限性。)

### 未来工作
(此段发散性思考本文对未来工作有哪些启发，还有哪些可以研究的缺口)"#;

fn prompt_preview(content: &str) -> String {
    let content = content.trim();
    if content.is_empty() {
        return tr!(
            "空提示词，点击铅笔编辑",
            "Empty prompt — click the pencil to edit"
        )
        .to_string();
    }
    let mut preview = content.chars().take(220).collect::<String>();
    if content.chars().count() > 220 {
        preview.push('…');
    }
    preview
}

/// Resolve the workspace-relative default template stored in config. A missing
/// file behaves like no default template, so creating items still works after
/// the template is deleted outside the app.
fn resolve_default_template(root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.trim();
    if relative.is_empty() {
        return None;
    }
    let path = root.join(relative);
    path.is_file().then_some(path)
}

fn workspace_relative(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
}

fn ensure_default_templates(root: &Path) {
    let dir = root.join("templates");
    if dir.is_dir() {
        return;
    }
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(dir.join(tr!("模板.md", "Template.md")), DEFAULT_TEMPLATE);
    }
}

fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg"
            )
        })
}

fn is_office_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm" | "doc" | "xls" | "ppt"
            )
        })
}

/// App-data folder for annotations of a PDF opened from outside the library.
/// The stable hash keeps each file's annotations separate without writing into
/// the user's own folder.
fn external_document_folder(path: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    crate::config::app_config_dir()
        .join("external_documents")
        .join(format!("{hash:016x}"))
}

/// Resolve where a sidebar drop lands. Rows inside the dragged item's current
/// folder keep their normal target; the blank part of a row outside that folder
/// means the library root, so users do not have to scroll to the empty space
/// below the whole tree to move an item out of a folder.
fn tree_drop_target(root: &Path, source: &Path, row_path: &Path, row_target: &Path) -> PathBuf {
    if let Some(parent) = source.parent()
        && parent != root
        && !row_path.starts_with(parent)
    {
        return root.to_path_buf();
    }
    row_target.to_path_buf()
}

fn collect_visible_entries(
    dir: &Path,
    expanded: &HashSet<PathBuf>,
    expanded_item: Option<&Path>,
    entries: &mut Vec<PathBuf>,
) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = read_dir
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return false;
            };
            if name.starts_with('.') {
                return false;
            }
            if path.is_file()
                && (name == "metadata.json"
                    || name.ends_with(".sqlite")
                    || name.ends_with(".sqlite-wal")
                    || name.ends_with(".sqlite-shm"))
            {
                return false;
            }
            true
        })
        .collect();
    children.sort_by(|a, b| {
        let a_dir = a.is_dir();
        let b_dir = b.is_dir();
        b_dir.cmp(&a_dir).then_with(|| {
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
        })
    });
    for child in children {
        entries.push(child.clone());
        if child.is_dir() {
            let is_item = child.join("metadata.json").is_file();
            let expand = if is_item {
                expanded_item == Some(child.as_path())
            } else {
                expanded.contains(&child)
            };
            if expand {
                collect_visible_entries(&child, expanded, expanded_item, entries);
            }
        }
    }
}

fn palette_empty(text: &str) -> Div {
    div()
        .h(px(52.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme::ui_text(10.5))
        .text_color(rgb(theme::colors().muted))
        .child(text.to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1_024 {
        format!("{:.0} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{bytes} B")
    }
}

fn relative_time(timestamp: u64) -> String {
    let seconds = unix_now().saturating_sub(timestamp);
    if seconds < 60 {
        return tr!("刚刚", "just now").to_string();
    }
    if seconds < 3600 {
        let minutes = seconds / 60;
        return if i18n::is_zh() {
            format!("{minutes} 分钟前")
        } else {
            format!("{minutes} min ago")
        };
    }
    if seconds < 86_400 {
        let hours = seconds / 3600;
        return if i18n::is_zh() {
            format!("{hours} 小时前")
        } else {
            format!("{hours} h ago")
        };
    }
    let days = seconds / 86_400;
    if i18n::is_zh() {
        format!("{days} 天前")
    } else {
        format!("{days} d ago")
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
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

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn web_url_bar_normalizes_and_rejects_non_web_schemes() {
        assert_eq!(
            normalize_web_url("example.org/paper"),
            Some("https://example.org/paper".to_string())
        );
        assert_eq!(
            normalize_web_url("https://example.org"),
            Some("https://example.org".to_string())
        );
        assert_eq!(
            normalize_web_url("example.org:8080/a"),
            Some("https://example.org:8080/a".to_string())
        );
        assert_eq!(normalize_web_url("javascript:alert(1)"), None);
        assert_eq!(normalize_web_url("file:///etc/passwd"), None);
        assert_eq!(normalize_web_url("   "), None);
    }

    #[test]
    fn workspace_file_types_cover_images_and_office_documents() {
        for name in [
            "cover.png",
            "photo.JPG",
            "scan.jpeg",
            "plot.webp",
            "figure.svg",
        ] {
            assert!(is_image_path(Path::new(name)), "{name}");
        }
        for name in [
            "paper.docx",
            "paper.docm",
            "data.xlsx",
            "data.xlsm",
            "deck.pptx",
            "deck.pptm",
            "legacy.doc",
            "legacy.xls",
            "legacy.ppt",
        ] {
            assert!(is_office_path(Path::new(name)), "{name}");
        }
        assert!(!is_office_path(Path::new("notes.md")));
        assert!(!is_image_path(Path::new("paper.pdf")));
    }

    #[test]
    fn tools_menu_keeps_ccfddl_and_bib_export() {
        assert_eq!(
            TopMenu::Tools.actions(),
            &[
                TopMenuAction::AutoDl,
                TopMenuAction::Overleaf,
                TopMenuAction::Ccfddl,
                TopMenuAction::ExportBib,
            ]
        );
    }

    #[test]
    fn open_menu_has_browser_then_open_file() {
        assert_eq!(
            TopMenu::Open.actions(),
            &[TopMenuAction::Browser, TopMenuAction::OpenFile]
        );
        assert_eq!(
            TopMenuAction::OpenFile.label(),
            tr!("打开文件", "Open file")
        );
    }

    #[test]
    fn external_documents_get_a_stable_per_path_folder() {
        let first = external_document_folder(Path::new("/tmp/example/paper.pdf"));
        assert_eq!(
            first,
            external_document_folder(Path::new("/tmp/example/paper.pdf"))
        );
        assert_ne!(
            first,
            external_document_folder(Path::new("/tmp/example/other.pdf"))
        );
        assert!(first.starts_with(crate::config::app_config_dir()));
    }

    #[test]
    fn settings_menu_starts_with_settings_and_holds_page_settings() {
        assert_eq!(
            TopMenu::Settings.actions(),
            &[
                TopMenuAction::Settings,
                TopMenuAction::Templates,
                TopMenuAction::Translate,
                TopMenuAction::FullTranslate,
            ]
        );
    }

    #[test]
    fn online_menu_is_built_from_enabled_catalog_entries() {
        // The popover is built at render time from the store, so the static
        // action list is intentionally empty.
        assert!(TopMenu::Online.actions().is_empty());
        let store = online_sources::OnlineSourceStore::default();
        let names: Vec<&str> = store.menu_sources().iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            vec![
                "arXiv",
                "CVF Open Access",
                "Google Scholar",
                "Hugging Face Daily Papers",
                "Papers.cool",
                "Papers with Code",
                "Scopus",
            ]
        );
        let mut store = store;
        store.toggle("pubmed");
        store.toggle("nber");
        let names: Vec<&str> = store.menu_sources().iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            vec![
                "arXiv",
                "CVF Open Access",
                "Google Scholar",
                "Hugging Face Daily Papers",
                "NBER",
                "Papers.cool",
                "Papers with Code",
                "PubMed",
                "Scopus",
            ]
        );
        // The edit row is not part of the catalog; it is appended last and
        // always present.
        assert_eq!(TopMenuAction::OnlineSources.label(), tr!("编辑", "Edit"));
        assert!(
            store
                .menu_sources()
                .iter()
                .all(|source| source.name != TopMenuAction::OnlineSources.label())
        );
    }

    #[test]
    fn agent_page_ids_resolve_catalog_sources() {
        let openreview = online_sources::source("openreview").unwrap();
        assert_eq!(
            WebPageKind::from_key("OpenReview"),
            Some(WebPageKind::Source(openreview))
        );
        assert_eq!(
            WebPageKind::from_key("PubMed"),
            Some(WebPageKind::Source(
                online_sources::source("pubmed").unwrap()
            ))
        );
        assert!(WebPageKind::from_key("not-a-library").is_none());
    }

    #[test]
    fn translation_label_shows_queue_position_and_progress() {
        let job = PdfTranslationJob {
            engine: PdfTranslationEngine::PdfTranslator,
            generation: 1,
            file_index: 2,
            file_count: 3,
            phase: PdfTranslationPhase::Queued {
                position: 4,
                total: 9,
            },
            error: None,
        };
        let label = pdf_translation_label(&job);
        assert!(label.contains("2/3"), "{label}");
        assert!(label.contains("4/9"), "{label}");

        let job = PdfTranslationJob {
            phase: PdfTranslationPhase::Translating { percent: 42 },
            ..job
        };
        let label = pdf_translation_label(&job);
        assert!(label.contains("42%"), "{label}");

        let job = PdfTranslationJob {
            phase: PdfTranslationPhase::Done,
            ..job
        };
        let label = pdf_translation_label(&job);
        assert!(!label.contains('/'), "{label}");

        let job = PdfTranslationJob {
            phase: PdfTranslationPhase::QuotaExhausted,
            ..job
        };
        let label = pdf_translation_label(&job);
        assert!(label.contains("额度"), "{label}");
    }

    #[test]
    fn secondary_shortcuts_are_portable_and_display_natively() {
        let mac = ShortcutCombo::from_config("secondary-shift-p", OperatingSystem::Mac).unwrap();
        assert!(mac.secondary);
        assert!(mac.shift);
        assert!(!mac.control);
        assert_eq!(mac.to_config(), "secondary-shift-p");
        assert_eq!(mac.label(OperatingSystem::Mac), "⇧⌘P");

        let windows =
            ShortcutCombo::from_config("secondary-shift-p", OperatingSystem::Windows).unwrap();
        assert!(windows.secondary);
        assert!(windows.shift);
        assert!(!windows.control);
        assert_eq!(windows.to_config(), "secondary-shift-p");
        assert_eq!(windows.label(OperatingSystem::Windows), "Ctrl+Shift+P");
    }

    #[test]
    fn mac_control_and_command_remain_distinct() {
        let control = ShortcutCombo::from_config("ctrl-f", OperatingSystem::Mac).unwrap();
        assert!(control.control);
        assert!(!control.secondary);
        assert_eq!(control.to_config(), "ctrl-f");

        let command = ShortcutCombo::from_config("cmd-f", OperatingSystem::Mac).unwrap();
        assert!(!command.control);
        assert!(command.secondary);
        assert_eq!(command.to_config(), "secondary-f");
    }

    #[test]
    fn conflicts_use_effective_bindings() {
        let os = OperatingSystem::Mac;
        let quick_open = ShortcutCombo::from_config("secondary-p", os).expect("valid shortcut");
        assert!(
            shortcut_conflict(
                ShortcutAction::FocusSearch,
                &quick_open,
                &BTreeMap::new(),
                os
            )
            .is_some()
        );

        let overrides = BTreeMap::from([(
            ShortcutAction::OpenQuickOpen.id().to_string(),
            "secondary-shift-p".to_string(),
        )]);
        assert!(
            shortcut_conflict(ShortcutAction::FocusSearch, &quick_open, &overrides, os).is_none()
        );
    }

    #[test]
    fn tree_drop_outside_the_source_folder_targets_the_root() {
        let root = Path::new("/library/items");
        let source = Path::new("/library/items/a/item");
        let sibling = Path::new("/library/items/a/other");
        let top_folder = Path::new("/library/items/b");

        assert_eq!(tree_drop_target(root, source, top_folder, top_folder), root);
        assert_eq!(
            tree_drop_target(root, source, sibling, source.parent().unwrap()),
            source.parent().unwrap()
        );
        // A top-level source keeps the previous folder/file semantics.
        let top_source = Path::new("/library/items/item");
        assert_eq!(
            tree_drop_target(root, top_source, top_folder, top_folder),
            top_folder
        );
    }

    #[test]
    fn search_tokens_keep_quoted_phrases_and_terms() {
        assert_eq!(
            OpenLiterature::search_tokens("metric \"preference intensities\" ai"),
            vec![
                "metric".to_string(),
                "preference intensities".to_string(),
                "ai".to_string()
            ]
        );
        assert!(OpenLiterature::search_tokens("   ").is_empty());
    }

    #[test]
    fn search_snippets_keep_context_around_the_match() {
        let text = "前言 ".repeat(30) + "量子纠缠实验" + &" 后记".repeat(60);
        let snippet =
            OpenLiterature::search_snippet(&text, &["量子纠缠".to_string()]).expect("snippet");
        assert!(snippet.contains("量子纠缠实验"));
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));
        assert!(OpenLiterature::search_snippet("short note", &["missing".to_string()]).is_none());
    }

    #[test]
    fn reserved_and_unmodified_shortcuts_are_rejected() {
        let os = OperatingSystem::Mac;
        let save = ShortcutCombo::from_config("secondary-s", os).unwrap();
        assert!(
            shortcut_conflict(ShortcutAction::FocusSearch, &save, &BTreeMap::new(), os).is_some()
        );

        let plain = ShortcutCombo::from_config("f", os).unwrap();
        assert!(!plain.modified());
        assert!(!plain.has_command_modifier());
    }

    #[test]
    fn sidebars_only_collapse_while_a_reading_page_is_active() {
        use ReadingSidebarSync::{Hide, None, Restore};
        // Entering the reading page hides both sidebars once and remembers the
        // previous state.
        assert_eq!(reading_sidebar_sync(true, false), Hide);
        // Staying on reading pages (or manually re-opening a sidebar) does not
        // fight the user.
        assert_eq!(reading_sidebar_sync(true, true), None);
        // Switching to any other page restores the sidebars.
        assert_eq!(reading_sidebar_sync(false, true), Restore);
        // Normal pages with visible sidebars need no change.
        assert_eq!(reading_sidebar_sync(false, false), None);
    }

    #[test]
    fn author_editor_accepts_one_author_per_line() {
        let mut fields = library_db::ItemFields::default();
        apply_field(
            &mut fields,
            EditField::Authors,
            "Ada Lovelace\nAlan Turing; Grace Hopper，Katherine Johnson\n",
        );
        assert_eq!(
            fields.creators,
            vec![
                ("Ada".to_string(), "Lovelace".to_string()),
                ("Alan".to_string(), "Turing".to_string()),
                ("Grace".to_string(), "Hopper".to_string()),
                ("Katherine".to_string(), "Johnson".to_string()),
            ]
        );

        let mut item = Item::default();
        item.creators = fields
            .creators
            .iter()
            .map(|(first, last)| crate::data::model::Creator {
                first_name: first.clone(),
                last_name: last.clone(),
                creator_type: "author".to_string(),
                field_mode: 0,
            })
            .collect();
        assert_eq!(
            field_value(&item, EditField::Authors),
            "Ada Lovelace\nAlan Turing\nGrace Hopper\nKatherine Johnson"
        );
    }
}

/// Paints the moving highlight behind the hovered titlebar menu.
///
/// It is a raw element rather than a div on purpose: a div would register a
/// hitbox on top of the menu label and swallow its clicks while the pointer
/// hovers the bar.
struct MenuHoverPill {
    left: f32,
    width: f32,
}

impl MenuHoverPill {
    fn at(mut self, left: f32, width: f32) -> Self {
        self.left = left;
        self.width = width;
        self
    }
}

impl gpui::Element for MenuHoverPill {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui::Style::default();
        style.position = gpui::Position::Absolute;
        style.inset.left = px(self.left).into();
        style.inset.top = px(9.).into();
        style.size.width = px(self.width.max(0.0)).into();
        style.size.height = px(27.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        window.paint_quad(gpui::quad(
            bounds,
            gpui::Corners::all(px(theme::RADIUS_CONTROL)),
            // The bar itself is white in light themes, so the indicator uses
            // the soft hover tone instead of `elevated` to stay visible.
            rgb(theme::colors().hover),
            gpui::Edges::<Pixels>::default(),
            gpui::transparent_black(),
            gpui::BorderStyle::default(),
        ));
    }
}

/// Paints the ambient backdrop raster stretched across the shell.
struct BackdropPaint {
    image: std::sync::Arc<gpui::RenderImage>,
}

impl gpui::Element for BackdropPaint {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui::Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let _ = window.paint_image(
            bounds,
            bounds,
            gpui::Corners::default(),
            self.image.clone(),
            0,
            false,
        );
    }
}

/// Fills the square area outside the card's rounded corners with the exact
/// backdrop gradient, so child surfaces cannot leave square residue on the
/// rounded edge while the corners still blend into the ambient field.
struct CornerMask {
    radius: f32,
}

/// Cached per-corner cut-out rasters. They depend on the card's screen rect,
/// the viewport, the display scale and the active theme, so any of those
/// changing regenerates them.
struct CornerMaskState {
    key: Option<CornerMaskKey>,
    images: [Option<std::sync::Arc<gpui::RenderImage>>; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CornerMaskKey {
    card: [i32; 4],
    viewport: [i32; 2],
    scale: u32,
    theme: u64,
}

impl CornerMask {
    fn corner_rects(&self, bounds: Bounds<Pixels>) -> [(Bounds<Pixels>, (f32, f32)); 4] {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let r = self.radius.min(w / 2.).min(h / 2.);
        let left = bounds.origin.x;
        let top = bounds.origin.y;
        let right = bounds.origin.x + px(w);
        let bottom = bounds.origin.y + px(h);
        let corner = |x: Pixels, y: Pixels, cx: f32, cy: f32| {
            (
                Bounds {
                    origin: point(x, y),
                    size: size(px(r), px(r)),
                },
                (cx, cy),
            )
        };
        [
            corner(left, top, f32::from(left) + r, f32::from(top) + r),
            corner(right - px(r), top, f32::from(right) - r, f32::from(top) + r),
            corner(
                right - px(r),
                bottom - px(r),
                f32::from(right) - r,
                f32::from(bottom) - r,
            ),
            corner(
                left,
                bottom - px(r),
                f32::from(left) + r,
                f32::from(bottom) - r,
            ),
        ]
    }
}

impl gpui::Element for CornerMask {
    type RequestLayoutState = CornerMaskState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui::Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (
            window.request_layout(style, [], cx),
            CornerMaskState {
                key: None,
                images: [None, None, None, None],
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let scale = window.scale_factor().max(1.0);
        let viewport = window.viewport_size();
        let key = CornerMaskKey {
            card: [
                (f32::from(bounds.left()) * scale).round() as i32,
                (f32::from(bounds.top()) * scale).round() as i32,
                (f32::from(bounds.right()) * scale).round() as i32,
                (f32::from(bounds.bottom()) * scale).round() as i32,
            ],
            viewport: [
                f32::from(viewport.width).round() as i32,
                f32::from(viewport.height).round() as i32,
            ],
            scale: scale.to_bits(),
            theme: {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                theme::active_theme().id.hash(&mut hasher);
                hasher.finish()
            },
        };
        if state.key == Some(key) {
            return;
        }
        let vw = f32::from(viewport.width).max(1.0);
        let vh = f32::from(viewport.height).max(1.0);
        let r = self
            .radius
            .min(f32::from(bounds.size.width) / 2.)
            .min(f32::from(bounds.size.height) / 2.);
        for (slot, (corner, center)) in state.images.iter_mut().zip(self.corner_rects(bounds)) {
            *slot = corner_mask_image(corner, center, r, scale, vw, vh);
        }
        state.key = Some(key);
    }

    fn paint(
        &mut self,
        _id: Option<&gpui::GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        for (image, (corner, _)) in state.images.iter().zip(self.corner_rects(bounds)) {
            let Some(image) = image else {
                continue;
            };
            let _ = window.paint_image(
                corner,
                corner,
                gpui::Corners::default(),
                image.clone(),
                0,
                false,
            );
        }
    }
}

/// Rasterize one corner cut-out: backdrop gradient colours everywhere the
/// corner square lies outside the rounded edge, fully transparent inside it,
/// with a one-device-pixel anti-aliased rim.
fn corner_mask_image(
    corner: Bounds<Pixels>,
    center: (f32, f32),
    radius: f32,
    scale: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Option<std::sync::Arc<gpui::RenderImage>> {
    let width = (f32::from(corner.size.width) * scale).round() as u32;
    let height = (f32::from(corner.size.height) * scale).round() as u32;
    if width == 0 || height == 0 {
        return None;
    }
    let origin_x = f32::from(corner.origin.x);
    let origin_y = f32::from(corner.origin.y);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let wx = origin_x + (x as f32 + 0.5) / scale;
            let wy = origin_y + (y as f32 + 0.5) / scale;
            let dx = wx - center.0;
            let dy = wy - center.1;
            let distance = (dx * dx + dy * dy).sqrt();
            let alpha = (((distance - radius) * scale) + 0.5).clamp(0.0, 1.0);
            let color = theme::backdrop_sample(
                (wx / viewport_width).clamp(0.0, 1.0),
                (wy / viewport_height).clamp(0.0, 1.0),
            );
            // GPUI uploads frames as BGRA.
            pixels.extend_from_slice(&[
                (color & 0xff) as u8,
                ((color >> 8) & 0xff) as u8,
                ((color >> 16) & 0xff) as u8,
                (alpha * 255.0).round() as u8,
            ]);
        }
    }
    let buffer = image::RgbaImage::from_raw(width, height, pixels)
        .expect("corner mask raster is fully populated");
    let frame = image::Frame::new(buffer);
    Some(std::sync::Arc::new(gpui::RenderImage::new([frame])))
}
