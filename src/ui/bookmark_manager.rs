//! Bookmark manager page: folders, drag-and-drop organization, import/export.
//!
//! The page works on the same shared store as the titlebar menu and browser
//! stars, then saves `bookmarks.json` and emits [`BookmarkManagerEvent::Changed`]
//! so the rest of the app can refresh.

use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{
    ClickEvent, Context, Div, ElementId, EventEmitter, PathPromptOptions, Render, Window, div,
    prelude::*, px, rgb,
};

use crate::{
    bookmarks::{self, BookmarkNode, BookmarkStore},
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Debug)]
pub enum BookmarkManagerEvent {
    Changed,
    OpenUrl(String),
}

impl EventEmitter<BookmarkManagerEvent> for BookmarkManagerPage {}

#[derive(Clone)]
struct BookmarkDrag {
    id: String,
}

struct BookmarkDragChip {
    label: String,
}

impl Render for BookmarkDragChip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(9.))
            .py(px(4.))
            .rounded(px(5.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().accent))
            .shadow_sm()
            .text_size(theme::ui_text(10.))
            .text_color(rgb(theme::colors().text))
            .child(self.label.clone())
    }
}

struct EditState {
    /// `None` creates a folder under `parent`.
    id: Option<String>,
    parent: Option<String>,
    title_input: gpui::Entity<TextInput>,
    url_input: Option<gpui::Entity<TextInput>>,
}

pub struct BookmarkManagerPage {
    store: Rc<RefCell<BookmarkStore>>,
    selected_folder: Option<String>,
    collapsed: HashSet<String>,
    selected: Option<String>,
    edit: Option<EditState>,
    notice: Option<String>,
    error: Option<String>,
    busy: bool,
}

impl BookmarkManagerPage {
    pub fn new(store: Rc<RefCell<BookmarkStore>>, _cx: &mut Context<Self>) -> Self {
        Self {
            store,
            selected_folder: None,
            collapsed: HashSet::new(),
            selected: None,
            edit: None,
            notice: None,
            error: None,
            busy: false,
        }
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let saved = self.store.borrow().save();
        if let Err(error) = saved {
            self.error = Some(tr!(
                format!("保存书签失败：{error:#}"),
                format!("Could not save bookmarks: {error:#}")
            ));
        }
        if self
            .selected_folder
            .as_deref()
            .is_some_and(|id| self.store.borrow().node(id).is_none())
        {
            self.selected_folder = None;
        }
        if self
            .selected
            .as_deref()
            .is_some_and(|id| self.store.borrow().node(id).is_none())
        {
            self.selected = None;
        }
        cx.emit(BookmarkManagerEvent::Changed);
        cx.notify();
    }

    fn start_edit(&mut self, node: &BookmarkNode, cx: &mut Context<Self>) {
        let title_input =
            cx.new(|cx| TextInput::with_content(tr!("名称", "Name"), node.title.clone(), cx));
        let url_input = node
            .url
            .clone()
            .map(|url| cx.new(|cx| TextInput::with_content("https://...", url, cx)));
        self.edit = Some(EditState {
            id: Some(node.id.clone()),
            parent: self.store.borrow().parent_of(&node.id).flatten(),
            title_input,
            url_input,
        });
        self.error = None;
        self.notice = None;
        cx.notify();
    }

    fn start_new_folder(&mut self, cx: &mut Context<Self>) {
        let title_input = cx.new(|cx| TextInput::new(tr!("文件夹名称", "Folder name"), cx));
        self.edit = Some(EditState {
            id: None,
            parent: self.selected_folder.clone(),
            title_input,
            url_input: None,
        });
        self.error = None;
        self.notice = None;
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.edit else {
            return;
        };
        let title = edit.title_input.read(cx).content().trim().to_string();
        if title.is_empty() {
            self.error = Some(tr!("名称不能为空", "The name cannot be empty").to_string());
            cx.notify();
            return;
        }
        let url = edit
            .url_input
            .as_ref()
            .map(|input| input.read(cx).content().trim().to_string());
        if let Some(url) = &url
            && crate::ui::web_page::normalize_web_url(url).is_none()
        {
            self.error =
                Some(tr!("请输入有效的 http(s) 网址", "Enter a valid http(s) URL").to_string());
            cx.notify();
            return;
        }
        let changed = {
            let mut store = self.store.borrow_mut();
            match (&edit.id, &url) {
                (Some(id), Some(url)) => {
                    let url = crate::ui::web_page::normalize_web_url(url).unwrap_or_default();
                    let renamed = store.rename(id, &title);
                    let updated = store.set_url(id, &url);
                    renamed && updated
                }
                (Some(id), None) => store.rename(id, &title),
                (None, _) => store.add_folder(&title, edit.parent.as_deref()).is_some(),
            }
        };
        if changed {
            self.notice = Some(tr!("已保存", "Saved").to_string());
            self.edit = None;
            self.commit(cx);
        }
    }

    fn delete_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let removed = self.store.borrow_mut().remove(id).is_some();
        if removed {
            self.notice = Some(tr!("已删除", "Deleted").to_string());
            self.selected = None;
            self.commit(cx);
        }
    }

    fn move_node(&mut self, id: &str, parent: Option<&str>, index: usize, cx: &mut Context<Self>) {
        let moved = self.store.borrow_mut().move_node(id, parent, index);
        if moved {
            self.notice = Some(tr!("已移动", "Moved").to_string());
            self.error = None;
            self.commit(cx);
        } else {
            self.error = Some(
                tr!(
                    "不能把文件夹移动到它自己或子文件夹中",
                    "A folder cannot move into itself or one of its descendants"
                )
                .to_string(),
            );
            cx.notify();
        }
    }

    fn import_browsers(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async { bookmarks::scan_browsers() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let report = {
                    let mut store = this.store.borrow_mut();
                    let report = store.merge_detected(&detected, false);
                    if report.is_ok() {
                        let _ = store.save();
                    }
                    report
                };
                match report {
                    Ok(report) => {
                        this.notice = Some(report_message(&report, tr!("导入", "Imported")));
                        this.error = None;
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.emit(BookmarkManagerEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_browsers(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async { bookmarks::scan_browsers() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let report = {
                    let mut store = this.store.borrow_mut();
                    let report = store.merge_detected(&detected, true);
                    if report.is_ok() {
                        let _ = store.save();
                    }
                    report
                };
                match report {
                    Ok(report) => {
                        this.notice = Some(report_message(&report, tr!("同步", "Synced")));
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.emit(BookmarkManagerEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn import_html(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择书签 HTML 文件", "Choose a bookmarks HTML file").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let html = std::fs::read_to_string(path);
            let _ = this.update(cx, |this, cx| {
                match html {
                    Ok(html) => {
                        let count = {
                            let mut store = this.store.borrow_mut();
                            let folder = tr!("导入的书签", "Imported bookmarks").to_string();
                            let count = store.import_html(&html, &folder);
                            if count > 0 {
                                let _ = store.save();
                            }
                            count
                        };
                        if count > 0 {
                            this.notice = Some(tr!(
                                format!("已导入 {count} 条书签"),
                                format!("Imported {count} bookmarks")
                            ));
                            this.error = None;
                            cx.emit(BookmarkManagerEvent::Changed);
                        } else {
                            this.error = Some(
                                tr!(
                                    "该文件中没有可导入的书签",
                                    "No bookmarks were found in that file"
                                )
                                .to_string(),
                            );
                        }
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_html(&mut self, cx: &mut Context<Self>) {
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(crate::config::app_config_dir);
        let path = directory.join(format!("openliterature-bookmarks-{}.html", now_secs()));
        let html = self.store.borrow().export_html();
        match std::fs::write(&path, html) {
            Ok(()) => {
                self.notice = Some(tr!(
                    format!("已导出到 {}", path.display()),
                    format!("Exported to {}", path.display())
                ));
                self.error = None;
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .h(px(26.))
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
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(ui::icon(icon, 10., theme::colors().muted))
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().text))
                    .child(label.to_string()),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut tree = div()
            .id("bookmark-folder-tree")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap_1();
        let selected = self.selected_folder.is_none();
        tree = tree.child(
            div()
                .id("bookmark-root-row")
                .h(px(26.))
                .px(px(7.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(4.))
                .cursor_pointer()
                .when(selected, |row| {
                    row.bg(rgb(theme::colors().selection))
                        .hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                })
                .when(!selected, |row| {
                    row.hover(|style| style.bg(rgb(theme::colors().hover)))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_folder = None;
                    this.selected = None;
                    cx.notify();
                }))
                .drag_over::<BookmarkDrag>(|style, _, _, _| {
                    style.bg(rgb(theme::colors().selection))
                })
                .on_drop(cx.listener(|this, drag: &BookmarkDrag, _, cx| {
                    this.move_node(&drag.id, None, usize::MAX, cx);
                }))
                .child(ui::icon("star", 11., theme::colors().muted))
                .child(
                    div()
                        .text_size(theme::ui_text(9.5))
                        .font_weight(theme::medium())
                        .text_color(rgb(theme::colors().text))
                        .child(tr!("书签栏", "Bookmarks bar")),
                ),
        );
        let nodes = self.store.borrow().bar.clone();
        tree = self.folder_rows(&nodes, 0, tree, cx);
        div()
            .w(px(204.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::colors().panel))
            .border_r_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::section_label(tr!("文件夹", "FOLDERS"))),
            )
            .child(tree)
    }

    fn folder_rows(
        &self,
        nodes: &[BookmarkNode],
        depth: usize,
        mut tree: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        for node in nodes {
            if !node.is_folder() {
                continue;
            }
            let id = node.id.clone();
            let click_id = id.clone();
            let drop_id = id.clone();
            let selected = self.selected_folder.as_deref() == Some(node.id.as_str());
            let collapsed = self.collapsed.contains(&id);
            let has_children = node.children.iter().any(|child| child.is_folder());
            let indent = 6.0 + depth as f32 * 12.0;
            let toggle_id = id.clone();
            tree = tree.child(
                div()
                    .id(ElementId::Name(format!("bookmark-folder-{id}").into()))
                    .h(px(25.))
                    .pl(px(indent))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(selected, |row| {
                        row.bg(rgb(theme::colors().selection))
                            .hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!selected, |row| {
                        row.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_folder = Some(click_id.clone());
                        this.selected = None;
                        cx.notify();
                    }))
                    .drag_over::<BookmarkDrag>(|style, _, _, _| {
                        style.bg(rgb(theme::colors().selection))
                    })
                    .on_drop(cx.listener(move |this, drag: &BookmarkDrag, _, cx| {
                        this.move_node(&drag.id, Some(&drop_id), usize::MAX, cx);
                    }))
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("bookmark-folder-toggle-{id}").into(),
                            ))
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.collapsed.insert(toggle_id.clone()) {
                                    this.collapsed.remove(&toggle_id);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .when(has_children, |toggle| {
                                toggle.child(ui::icon(
                                    if collapsed {
                                        "chevron-right"
                                    } else {
                                        "chevron-down"
                                    },
                                    8.,
                                    theme::colors().faint,
                                ))
                            }),
                    )
                    .child(ui::icon("folder", 10., theme::colors().muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(if selected {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(node.title.clone()),
                    ),
            );
            if !collapsed {
                tree = self.folder_rows(&node.children, depth + 1, tree, cx);
            }
        }
        tree
    }

    fn render_breadcrumbs(&self, cx: &mut Context<Self>) -> Div {
        let mut crumbs: Vec<(Option<String>, String)> =
            vec![(None, tr!("书签栏", "Bookmarks bar").to_string())];
        if let Some(id) = &self.selected_folder {
            let store = self.store.borrow();
            let mut chain: Vec<(Option<String>, String)> = Vec::new();
            let mut current = Some(id.clone());
            while let Some(id) = current {
                let Some(node) = store.node(&id) else {
                    break;
                };
                chain.push((Some(id.clone()), node.title.clone()));
                current = store.parent_of(&id).flatten();
            }
            chain.reverse();
            crumbs.extend(chain);
        }
        let mut row = div().flex().items_center().gap_1();
        for (index, (id, title)) in crumbs.into_iter().enumerate() {
            if index > 0 {
                row = row.child(ui::icon("chevron-right", 8., theme::colors().faint));
            }
            let last = index == 0 && self.selected_folder.is_none();
            let drop_id = id.clone();
            row = row.child(
                div()
                    .id(ElementId::Name(
                        format!(
                            "bookmark-crumb-{}",
                            id.clone().unwrap_or_else(|| "bar".to_string())
                        )
                        .into(),
                    ))
                    .px(px(3.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_folder = id.clone();
                        this.selected = None;
                        cx.notify();
                    }))
                    .drag_over::<BookmarkDrag>(|style, _, _, _| {
                        style.bg(rgb(theme::colors().selection))
                    })
                    .on_drop(cx.listener(move |this, drag: &BookmarkDrag, _, cx| {
                        this.move_node(&drag.id, drop_id.as_deref(), usize::MAX, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .font_weight(if last {
                                theme::semibold()
                            } else {
                                theme::medium()
                            })
                            .text_color(rgb(if last {
                                theme::colors().text_strong
                            } else {
                                theme::colors().muted
                            }))
                            .child(title),
                    ),
            );
        }
        row
    }

    fn list_row(
        &self,
        node: &BookmarkNode,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let is_folder = node.is_folder();
        let id = node.id.clone();
        let drag_id = node.id.clone();
        let drag_label = node.title.clone();
        let click_id = node.id.clone();
        let click_url = node.url.clone();
        let drop_id = node.id.clone();
        let selected = self.selected.as_deref() == Some(node.id.as_str());
        let mut row = div()
            .id(ElementId::Name(format!("bookmark-row-{id}").into()))
            .h(px(31.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(4.))
            .cursor_pointer()
            .when(selected, |row| {
                row.bg(rgb(theme::colors().selection))
                    .hover(|style| style.bg(rgb(theme::colors().selection_hover)))
            })
            .when(!selected, |row| {
                row.hover(|style| style.bg(rgb(theme::colors().hover)))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.selected = Some(click_id.clone());
                if is_folder {
                    if event.click_count() >= 2 {
                        this.selected_folder = Some(click_id.clone());
                        this.selected = None;
                    }
                } else if event.click_count() >= 2
                    && let Some(url) = &click_url
                {
                    cx.emit(BookmarkManagerEvent::OpenUrl(url.clone()));
                }
                cx.notify();
            }))
            .on_drag(BookmarkDrag { id: drag_id }, move |_, _, _, cx| {
                let label = drag_label.clone();
                cx.new(move |_| BookmarkDragChip { label })
            })
            .drag_over::<BookmarkDrag>(|style, _, _, _| style.bg(rgb(theme::colors().selection)))
            .on_drop(cx.listener(move |this, drag: &BookmarkDrag, _, cx| {
                let target_parent = this.store.borrow().parent_of(&drop_id).flatten();
                if is_folder {
                    this.move_node(&drag.id, Some(&drop_id), usize::MAX, cx);
                } else {
                    this.move_node(&drag.id, target_parent.as_deref(), index, cx);
                }
            }))
            .child(ui::icon(
                if is_folder { "folder" } else { "globe" },
                11.,
                if is_folder {
                    theme::colors().yellow
                } else {
                    theme::colors().muted
                },
            ))
            .child(
                div()
                    .w(px(220.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().text))
                    .child(if node.title.trim().is_empty() {
                        node.url.clone().unwrap_or_default()
                    } else {
                        node.title.clone()
                    }),
            );
        if let Some(url) = &node.url {
            row = row.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(url.clone()),
            );
        } else {
            row = row.child(div().flex_1());
        }
        let edit_id = node.id.clone();
        let delete_row_id = node.id.clone();
        row = row
            .child(
                div()
                    .id(ElementId::Name(format!("bookmark-edit-{id}").into()))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .hover(|style| style.bg(rgb(theme::colors().active)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let node = this.store.borrow().node(&edit_id).cloned();
                        if let Some(node) = node {
                            this.start_edit(&node, cx);
                        }
                    }))
                    .child(ui::icon("pencil", 10., theme::colors().muted)),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("bookmark-delete-{id}").into()))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .hover(|style| style.bg(rgb(theme::colors().active)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.delete_node(&delete_row_id, cx);
                    }))
                    .child(ui::icon("trash", 10., theme::colors().red)),
            );
        row
    }

    fn render_editor(&self, cx: &mut Context<Self>) -> Div {
        let Some(edit) = &self.edit else {
            return div();
        };
        let title_input = edit.title_input.clone();
        let url_input = edit.url_input.clone();
        let mut panel = div()
            .mx(px(10.))
            .my(px(6.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(6.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .child(
                div()
                    .text_size(theme::ui_text(9.5))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(if edit.id.is_some() {
                        tr!("编辑书签", "Edit bookmark")
                    } else {
                        tr!("新建文件夹", "New folder")
                    }),
            )
            .child(
                div()
                    .h(px(26.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(title_input),
            );
        if let Some(url_input) = url_input {
            panel = panel.child(
                div()
                    .h(px(26.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(theme::colors().bg))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(url_input),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1())
                .child(
                    div()
                        .id("bookmark-edit-cancel")
                        .h(px(25.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit = None;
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
                        .id("bookmark-edit-save")
                        .h(px(25.))
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(rgb(theme::colors().accent))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_edit(cx);
                        }))
                        .child(
                            div()
                                .text_size(theme::ui_text(9.5))
                                .font_weight(theme::semibold())
                                .text_color(rgb(theme::colors().bg))
                                .child(tr!("保存", "Save")),
                        ),
                ),
        );
        panel
    }

    fn render_main(&self, cx: &mut Context<Self>) -> Div {
        let nodes = {
            let store = self.store.borrow();
            match self.selected_folder.as_deref() {
                None => store.bar.clone(),
                Some(id) => match store.node(id) {
                    Some(node) if node.is_folder() => node.children.clone(),
                    _ => store.bar.clone(),
                },
            }
        };
        let count = nodes.len();
        let mut list = div()
            .id("bookmark-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap_1();
        if nodes.is_empty() {
            list = list.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(ui::icon("star", 30., theme::colors().faint))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::medium())
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("这个文件夹还是空的", "This folder is empty")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "用浏览器页地址栏右侧的星标添加书签，或从浏览器导入。",
                                "Use the star in a browser tab, or import bookmarks from a browser."
                            )),
                    ),
            );
        } else {
            for (index, node) in nodes.iter().enumerate() {
                list = list.child(self.list_row(node, index, cx));
            }
        }
        let mut header = div()
            .h(px(38.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(self.render_breadcrumbs(cx))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(format!("{count} 项"), format!("{count} items"))),
            );
        if let Some(notice) = &self.notice {
            header = header.child(
                div()
                    .max_w(px(300.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().green))
                    .child(notice.clone()),
            );
        }
        if let Some(error) = &self.error {
            header = header.child(
                div()
                    .max_w(px(320.))
                    .overflow_hidden()
                    .text_size(theme::ui_text(8.5))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(self.render_editor(cx))
            .child(list)
    }
}

impl Render for BookmarkManagerPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = div()
            .h(px(44.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .child(
                div()
                    .text_size(theme::ui_text(13.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(tr!("书签", "Bookmarks")),
            )
            .child(div().flex_1())
            .child(self.toolbar_button(
                "bookmarks-import-browsers",
                "download",
                if self.busy {
                    tr!("处理中…", "Working…")
                } else {
                    tr!("导入浏览器书签", "Import browser bookmarks")
                },
                cx,
                |this, _, cx| this.import_browsers(cx),
            ))
            .child(self.toolbar_button(
                "bookmarks-import-html",
                "file-plus",
                tr!("导入 HTML", "Import HTML"),
                cx,
                |this, _, cx| this.import_html(cx),
            ))
            .child(self.toolbar_button(
                "bookmarks-export-html",
                "save",
                tr!("导出 HTML", "Export HTML"),
                cx,
                |this, _, cx| this.export_html(cx),
            ))
            .child(self.toolbar_button(
                "bookmarks-sync-page",
                "refresh",
                tr!("同步", "Sync"),
                cx,
                |this, _, cx| this.sync_browsers(cx),
            ))
            .child(self.toolbar_button(
                "bookmarks-new-folder",
                "folder-plus",
                tr!("新建文件夹", "New folder"),
                cx,
                |this, _, cx| this.start_new_folder(cx),
            ));
        div()
            .id("bookmark-manager-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().bg))
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(self.render_sidebar(cx))
                    .child(self.render_main(cx)),
            )
            .into_any_element()
    }
}

fn report_message(report: &bookmarks::ImportReport, action: &str) -> String {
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

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
