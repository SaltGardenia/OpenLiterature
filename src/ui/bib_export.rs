//! Better BibTeX-style export page.
//!
//! The page adapts Better BibTeX to this workspace: the current library view or
//! the whole library is exported, citation keys come from a configurable
//! formula, keys can be pinned on items (stored as `citationKey` metadata) and
//! an export target can be regenerated whenever the library changes.

use gpui::{
    AnyElement, ClipboardItem, Context, Div, EventEmitter, Render, StatefulInteractiveElement,
    TextAlign, Window, div, prelude::*, px, rgb, rgba,
};

use crate::{
    config::{self, BibtexConfig},
    data::{
        bibtex::{self, BibRow, ExportPlan, KeySource},
        model::{Item, Library, LibrarySource, SortMode, ViewFilter},
    },
    i18n::tr,
    theme,
    ui::{self, text_input::TextInput},
};

#[derive(Clone, Debug)]
pub enum BibExportEvent {
    /// Store these keys on the items. Used by the pin buttons and by
    /// “pin all”.
    PinKeys(Vec<(i64, String)>),
    /// Remove the app-managed `citationKey` metadata field.
    UnpinKey(i64),
}

pub struct BibExportPage {
    library: Library,
    /// View filter active in the main window when the page was opened.
    current_filter: ViewFilter,
    /// Export scope; starts as the current view (or the whole library).
    scope: ViewFilter,
    query: String,
    filter_input: gpui::Entity<TextInput>,
    formula_input: gpui::Entity<TextInput>,
    filename_input: gpui::Entity<TextInput>,
    config: BibtexConfig,
    plan: ExportPlan,
    notice: Option<(bool, String)>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl BibExportPage {
    pub fn new(library: Library, current_filter: ViewFilter, cx: &mut Context<Self>) -> Self {
        let stored = config::load().bibtex;
        let scope = if matches!(current_filter, ViewFilter::All) {
            ViewFilter::All
        } else {
            current_filter.clone()
        };
        let formula = if stored.formula.trim().is_empty() {
            bibtex::DEFAULT_FORMULA.to_string()
        } else {
            stored.formula.clone()
        };
        let filename = if stored.filename.trim().is_empty() {
            bibtex::DEFAULT_FILENAME.to_string()
        } else {
            stored.filename.clone()
        };
        let filter_input = cx.new(|cx| {
            TextInput::new(
                tr!("筛选标题、作者、引用键…", "Filter title, author, key…"),
                cx,
            )
        });
        let formula_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "引用键公式，例如 auth.lower + year",
                    "Key formula, e.g. auth.lower + year"
                ),
                cx,
            )
        });
        formula_input.update(cx, |input, cx| input.replace_content(&formula, cx));
        let filename_input = cx.new(|cx| TextInput::new("library.bib", cx));
        filename_input.update(cx, |input, cx| input.replace_content(&filename, cx));

        let mut page = Self {
            library,
            current_filter,
            scope,
            query: String::new(),
            filter_input: filter_input.clone(),
            formula_input: formula_input.clone(),
            filename_input: filename_input.clone(),
            config: BibtexConfig {
                formula: formula.clone(),
                filename: filename.clone(),
                ..stored
            },
            plan: ExportPlan {
                rows: Vec::new(),
                text: String::new(),
                warnings: Vec::new(),
                formula_error: None,
            },
            notice: None,
            _subscriptions: Vec::new(),
        };

        let filter_subscription = cx.observe(&filter_input, |this: &mut Self, input, cx| {
            let query = input.read(cx).content().to_string();
            if this.query != query {
                this.query = query;
                this.refresh();
                cx.notify();
            }
        });
        let formula_subscription = cx.observe(&formula_input, |this: &mut Self, input, cx| {
            let formula = input.read(cx).content().to_string();
            if this.config.formula != formula {
                this.config.formula = formula;
                this.refresh();
                cx.notify();
            }
        });
        let filename_subscription = cx.observe(&filename_input, |this: &mut Self, input, cx| {
            let filename = input.read(cx).content().to_string();
            if this.config.filename != filename {
                this.config.filename = filename;
                cx.notify();
            }
        });
        page._subscriptions = vec![
            filter_subscription,
            formula_subscription,
            filename_subscription,
        ];
        page.refresh();
        page
    }

    /// Refresh after a library change. When the main window's view changed and
    /// the page was still following it, keep following it.
    pub fn set_context(
        &mut self,
        library: Library,
        current_filter: ViewFilter,
        cx: &mut Context<Self>,
    ) {
        let following_view =
            self.scope == self.current_filter && !matches!(self.scope, ViewFilter::All);
        self.library = library;
        if following_view {
            self.scope = current_filter.clone();
        }
        self.current_filter = current_filter;
        self.refresh();
        cx.notify();
    }

    fn refresh(&mut self) {
        let items = self.filtered_items();
        self.plan = bibtex::build_export(&items, &self.library, &self.config);
    }

    fn filtered_items(&self) -> Vec<&Item> {
        let terms: Vec<String> = self
            .query
            .split_whitespace()
            .map(|term| term.to_lowercase())
            .collect();
        self.library
            .filtered_indices(&self.scope, "", SortMode::Added)
            .into_iter()
            .map(|index| &self.library.items[index])
            .filter(|item| {
                if terms.is_empty() {
                    return true;
                }
                let mut haystack = item.search_blob.clone();
                haystack.push(' ');
                haystack.push_str(&item.key.to_lowercase());
                terms.iter().all(|term| haystack.contains(term))
            })
            .collect()
    }

    fn scope_count(&self, filter: &ViewFilter) -> usize {
        self.library
            .filtered_indices(filter, "", SortMode::Added)
            .len()
    }

    fn pinned_count(&self) -> usize {
        self.plan
            .rows
            .iter()
            .filter(|row| matches!(row.source, KeySource::Pinned | KeySource::Collision))
            .count()
    }

    fn set_scope(&mut self, scope: ViewFilter, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        if self.config.auto_update {
            self.config.auto_scope = bibtex::scope_token(&self.scope);
            self.persist();
            self.write_auto_export();
        }
        self.refresh();
        cx.notify();
    }

    fn set_formula(&mut self, formula: &str, cx: &mut Context<Self>) {
        if self.config.formula == formula {
            return;
        }
        self.config.formula = formula.to_string();
        self.formula_input
            .update(cx, |input, cx| input.replace_content(formula, cx));
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_biblatex(&mut self, cx: &mut Context<Self>) {
        self.config.biblatex = !self.config.biblatex;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_lowercase(&mut self, cx: &mut Context<Self>) {
        self.config.lowercase_keys = !self.config.lowercase_keys;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_escape(&mut self, cx: &mut Context<Self>) {
        self.config.escape_latex = !self.config.escape_latex;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_abstract(&mut self, cx: &mut Context<Self>) {
        self.config.include_abstract = !self.config.include_abstract;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_notes(&mut self, cx: &mut Context<Self>) {
        self.config.include_notes = !self.config.include_notes;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_files(&mut self, cx: &mut Context<Self>) {
        self.config.include_files = !self.config.include_files;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_tags(&mut self, cx: &mut Context<Self>) {
        self.config.include_tags = !self.config.include_tags;
        self.persist();
        self.refresh();
        cx.notify();
    }

    fn toggle_auto_update(&mut self, cx: &mut Context<Self>) {
        self.config.auto_update = !self.config.auto_update;
        self.config.auto_scope = bibtex::scope_token(&self.scope);
        self.persist();
        if self.config.auto_update {
            self.write_auto_export();
        } else {
            self.notice = Some((
                true,
                tr!("已关闭自动更新。", "Auto-update disabled.").to_string(),
            ));
        }
        cx.notify();
    }

    fn write_auto_export(&mut self) {
        let Some(root) = self.library_root() else {
            self.notice = Some((
                false,
                tr!(
                    "书库不是本地工作区，无法写入。",
                    "This library is not local."
                )
                .to_string(),
            ));
            return;
        };
        match bibtex::auto_export(&root, &self.library, &self.config) {
            Some(Ok(path)) => {
                self.notice = Some((
                    true,
                    tr!(
                        format!("自动导出已更新：{}", path.display()),
                        format!("Auto-export updated: {}", path.display())
                    ),
                ));
            }
            Some(Err(error)) => {
                self.notice = Some((
                    false,
                    tr!(
                        format!("自动导出失败：{error}"),
                        format!("Auto-export failed: {error}")
                    ),
                ));
            }
            None => {}
        }
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.library_root() else {
            self.notice = Some((
                false,
                tr!(
                    "书库不是本地工作区，无法写入。",
                    "This library is not local."
                )
                .to_string(),
            ));
            cx.notify();
            return;
        };
        match bibtex::write_bib(&root, &self.config.filename, &self.plan.text) {
            Ok(path) => {
                self.notice = Some((
                    true,
                    tr!(
                        format!("已导出 {} 条到 {}", self.plan.rows.len(), path.display()),
                        format!(
                            "Exported {} entries to {}",
                            self.plan.rows.len(),
                            path.display()
                        )
                    ),
                ));
                self.persist();
            }
            Err(error) => {
                self.notice = Some((
                    false,
                    tr!(
                        format!("导出失败：{error}"),
                        format!("Export failed: {error}")
                    ),
                ));
            }
        }
        cx.notify();
    }

    fn copy_all(&mut self, cx: &mut Context<Self>) {
        if self.plan.text.is_empty() {
            self.notice = Some((
                false,
                tr!("没有可复制的条目。", "Nothing to copy.").to_string(),
            ));
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(self.plan.text.clone()));
            self.notice = Some((
                true,
                tr!(
                    format!("已复制 {} 条 BibTeX 到剪贴板。", self.plan.rows.len()),
                    format!(
                        "Copied {} BibTeX entries to the clipboard.",
                        self.plan.rows.len()
                    )
                ),
            ));
        }
        cx.notify();
    }

    fn copy_key(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(key.to_string()));
        self.notice = Some((
            true,
            tr!(
                format!("已复制引用键 {key}"),
                format!("Copied citation key {key}")
            ),
        ));
        cx.notify();
    }

    fn toggle_pin(&mut self, row: &BibRow, cx: &mut Context<Self>) {
        match row.source {
            KeySource::Pinned if row.pinned_from_extra => {
                self.notice = Some((
                    false,
                    tr!(
                        "该引用键来自条目的 Extra 字段，请在那里修改。",
                        "This key comes from the item's Extra field; edit it there."
                    )
                    .to_string(),
                ));
                cx.notify();
            }
            KeySource::Pinned => {
                cx.emit(BibExportEvent::UnpinKey(row.item_id));
                self.notice = Some((
                    true,
                    tr!(
                        format!("已取消固定 {}", row.key),
                        format!("Unpinned {}", row.key)
                    ),
                ));
                cx.notify();
            }
            KeySource::Generated | KeySource::Collision => {
                cx.emit(BibExportEvent::PinKeys(vec![(
                    row.item_id,
                    row.key.clone(),
                )]));
                self.notice = Some((
                    true,
                    tr!(
                        format!("已固定 {} 到条目", row.key),
                        format!("Pinned {} to the item", row.key)
                    ),
                ));
                cx.notify();
            }
        }
    }

    fn pin_all(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<(i64, String)> = self
            .plan
            .rows
            .iter()
            .filter(|row| matches!(row.source, KeySource::Generated | KeySource::Collision))
            .map(|row| (row.item_id, row.key.clone()))
            .collect();
        if keys.is_empty() {
            self.notice = Some((
                true,
                tr!(
                    "所有引用键都已固定。",
                    "All citation keys are already pinned."
                )
                .to_string(),
            ));
        } else {
            cx.emit(BibExportEvent::PinKeys(keys.clone()));
            self.notice = Some((
                true,
                tr!(
                    format!("已固定 {} 个引用键。", keys.len()),
                    format!("Pinned {} citation keys.", keys.len())
                ),
            ));
        }
        cx.notify();
    }

    fn persist(&self) {
        let _ = config::save_bibtex(&self.config);
    }

    fn library_root(&self) -> Option<std::path::PathBuf> {
        match &self.library.source {
            LibrarySource::Local { data_dir, .. } => Some(data_dir.clone()),
        }
    }

    fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(16.))
            .rounded(px(10.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
    }

    fn card_title(
        &self,
        icon: &'static str,
        title: &'static str,
        detail: &'static str,
        right: Option<AnyElement>,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap_2()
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
                    .min_w(px(0.))
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            )
            .child(div().flex_1())
            .when_some(right, |style, right| style.child(right))
    }
}

impl Drop for BibExportPage {
    fn drop(&mut self) {
        let _ = config::save_bibtex(&self.config);
    }
}

impl EventEmitter<BibExportEvent> for BibExportPage {}

impl Render for BibExportPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .id("bib-export-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .w_full()
                    .max_w(px(1200.))
                    .flex_shrink_0()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.header(cx))
                    .child(self.status_strip())
                    .child(self.settings_card(cx))
                    .child(self.rows_card(cx))
                    .child(self.preview_card(cx)),
            )
    }
}

impl BibExportPage {
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let mut scopes = div().flex().items_center().gap_1().flex_wrap();
        let mut filters = vec![ViewFilter::All];
        if self.current_filter != ViewFilter::All {
            filters.push(self.current_filter.clone());
        }
        for filter in filters {
            let active = self.scope == filter;
            let count = self.scope_count(&filter);
            let label = format!(
                "{} · {count}",
                crate::i18n::filter_title(&filter, &self.library)
            );
            let target = filter.clone();
            scopes = scopes.child(
                div()
                    .id(format!("bib-scope-{}", bibtex::scope_token(&filter)))
                    .h(px(27.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(if active {
                        rgb(theme::colors().selection)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().border
                    }))
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_scope(target.clone(), cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .font_weight(if active {
                                theme::semibold()
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }))
                            .child(label),
                    ),
            );
        }

        let auto = if self.config.auto_update {
            ui::chip(
                &tr!(
                    format!("自动更新 · {}", self.config.filename),
                    format!("Auto-update · {}", self.config.filename)
                ),
                theme::colors().green,
            )
        } else {
            ui::chip(tr!("手动导出", "Manual export"), theme::colors().faint)
        };

        div()
            .flex()
            .items_end()
            .gap_4()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("BETTER BIBTEX"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("导出 BibTeX", "Export BibTeX")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "按 Better BibTeX 规则生成稳定的引用键，导出当前视图或整个书库，并可在书库变化时自动更新。",
                                "Generate stable citation keys with Better BibTeX rules, export the current view or the whole library, and keep the file updated automatically."
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("范围", "SCOPE")),
                            )
                            .child(scopes),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(auto),
                    ),
            )
    }

    fn status_strip(&self) -> Div {
        let mut strip = div().flex().flex_col().gap_2();
        if let Some(error) = &self.plan.formula_error {
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 11., theme::colors().orange))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(error.clone()),
                    ),
            );
        }
        for warning in &self.plan.warnings {
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .child(ui::icon("info", 11., theme::colors().orange))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(warning.clone()),
                    ),
            );
        }
        if let Some((ok, message)) = &self.notice {
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme::colors().panel))
                    .border_1()
                    .border_color(rgb(theme::colors().border_soft))
                    .child(ui::icon(
                        if *ok { "check" } else { "info" },
                        11.,
                        if *ok {
                            theme::colors().green
                        } else {
                            theme::colors().orange
                        },
                    ))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().muted))
                            .child(message.clone()),
                    ),
            );
        }
        strip
    }

    fn settings_card(&self, cx: &mut Context<Self>) -> Div {
        let field_label = |text: &'static str| {
            div()
                .text_size(theme::ui_text(8.5))
                .font_family(theme::MONO)
                .text_color(rgb(theme::colors().faint))
                .child(text.to_uppercase())
        };
        let mut presets = div().flex().items_center().gap_1().flex_wrap();
        for (label, formula) in [
            ("auth.lower + year", "auth.lower + year"),
            (
                "auth.lower + shorttitle(3, 3) + year",
                "auth.lower + shorttitle(3, 3) + year",
            ),
            ("authEtAl.lower + year", "authEtAl.lower + year"),
            ("auth + '_' + year", "auth + '_' + year"),
        ] {
            let active = self.config.formula == formula;
            presets = presets.child(
                div()
                    .id(format!("bib-preset-{label}"))
                    .h(px(22.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(if active {
                        theme::colors().selection
                    } else {
                        theme::colors().panel_alt
                    }))
                    .border_1()
                    .border_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_formula(formula, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(label),
                    ),
            );
        }

        let mut toggles = div().flex().items_center().gap_1().flex_wrap();
        for (id, label, active, action) in [
            (
                "bib-toggle-biblatex",
                tr!("BibLaTeX", "BibLaTeX"),
                self.config.biblatex,
                Toggle::Biblatex,
            ),
            (
                "bib-toggle-lower",
                tr!("小写键", "Lowercase keys"),
                self.config.lowercase_keys,
                Toggle::Lowercase,
            ),
            (
                "bib-toggle-escape",
                tr!("LaTeX 转义", "Escape LaTeX"),
                self.config.escape_latex,
                Toggle::Escape,
            ),
            (
                "bib-toggle-abstract",
                tr!("摘要", "Abstract"),
                self.config.include_abstract,
                Toggle::Abstract,
            ),
            (
                "bib-toggle-notes",
                tr!("笔记", "Notes"),
                self.config.include_notes,
                Toggle::Notes,
            ),
            (
                "bib-toggle-files",
                tr!("附件路径", "File paths"),
                self.config.include_files,
                Toggle::Files,
            ),
            (
                "bib-toggle-tags",
                tr!("关键词", "Keywords"),
                self.config.include_tags,
                Toggle::Tags,
            ),
        ] {
            toggles = toggles.child(
                div()
                    .id(id)
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .bg(rgb(if active {
                        theme::colors().selection
                    } else {
                        theme::colors().panel_alt
                    }))
                    .border_1()
                    .border_color(rgb(if active {
                        theme::colors().accent
                    } else {
                        theme::colors().border_soft
                    }))
                    .cursor_pointer()
                    .when(active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(rgb(theme::colors().hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(action, cx)))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .text_color(rgb(if active {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            }))
                            .child(label),
                    ),
            );
        }

        let path_hint = self
            .library_root()
            .map(|root| {
                root.join("exports")
                    .join(bibtex::safe_filename(&self.config.filename))
                    .display()
                    .to_string()
            })
            .unwrap_or_default();

        self.card()
            .child(self.card_title(
                "settings",
                tr!("导出设置", "Export settings"),
                tr!(
                    "引用键公式、字段与目标文件；已固定的键不会随公式变化。",
                    "Key formula, fields and target file; pinned keys ignore formula changes."
                ),
                None,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(field_label(tr!("引用键公式", "KEY FORMULA")))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(28.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .bg(rgb(theme::colors().bg))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .child(self.formula_input.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(field_label(tr!("快捷模板", "PRESETS")))
                            .child(presets),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .line_height(theme::ui_text(12.))
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!(
                                "支持 auth、authEtAl、authors、shorttitle(n, m)、title、year、journal 与 .lower/.upper/.alphanum 等过滤器；用 + 连接，用 || 或 ; 回退。",
                                "Supports auth, authEtAl, authors, shorttitle(n, m), title, year, journal and filters such as .lower/.upper/.alphanum; join with + and fall back with || or ;."
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(field_label(tr!("选项", "OPTIONS")))
                    .child(toggles),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(field_label(tr!("文件", "FILE")))
                    .child(
                        div()
                            .w(px(220.))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(self.filename_input.clone()),
                    )
                    .child(
                        div()
                            .id("bib-export")
                            .h(px(26.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.86))
                            .on_click(cx.listener(|this, _, _, cx| this.export(cx)))
                            .child(ui::icon("download", 10., theme::colors().bg))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().bg))
                                    .child(tr!("导出 .bib", "Export .bib")),
                            ),
                    )
                    .child(
                        div()
                            .id("bib-copy")
                            .h(px(26.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_all(cx)))
                            .child(ui::icon("copy", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("复制全部", "Copy all")),
                            ),
                    )
                    .child(
                        div()
                            .id("bib-auto-update")
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(4.))
                            .bg(rgb(if self.config.auto_update {
                                theme::colors().selection
                            } else {
                                theme::colors().panel_alt
                            }))
                            .border_1()
                            .border_color(rgb(if self.config.auto_update {
                                theme::colors().accent
                            } else {
                                theme::colors().border_soft
                            }))
                            .cursor_pointer()
                            .when(self.config.auto_update, |element| {
                                element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                            })
                            .when(!self.config.auto_update, |element| {
                                element.hover(|style| style.bg(rgb(theme::colors().hover)))
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_auto_update(cx)))
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .text_color(rgb(if self.config.auto_update {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().muted
                                    }))
                                    .child(tr!("随书库自动更新", "Keep updated")),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(path_hint),
            )
    }

    fn rows_card(&self, cx: &mut Context<Self>) -> Div {
        let pinned = self.pinned_count();
        let mut list = div().flex().flex_col().gap_1().py(px(2.));
        if self.plan.rows.is_empty() {
            list = list.child(
                div()
                    .py(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "当前范围没有条目。调整范围或筛选条件后再试。",
                        "No entries in this scope. Adjust the scope or filters."
                    )),
            );
        }
        for (index, row) in self.plan.rows.iter().take(200).enumerate() {
            let pinned_row = matches!(row.source, KeySource::Pinned | KeySource::Collision);
            let key_color = if pinned_row {
                theme::colors().accent
            } else {
                theme::colors().text
            };
            let key_text = row.key.clone();
            let pin_row = row.clone();
            let key_id = format!("bib-key-{}", row.item_id);
            let pin_id = format!("bib-pin-{}", row.item_id);
            let pin_label = match row.source {
                KeySource::Pinned if row.pinned_from_extra => tr!("Extra 键", "Extra key"),
                KeySource::Pinned => tr!("已固定", "Pinned"),
                KeySource::Collision => tr!("冲突", "Conflict"),
                KeySource::Generated => tr!("固定", "Pin"),
            };
            let pin_color = match row.source {
                KeySource::Pinned => theme::colors().accent,
                KeySource::Collision => theme::colors().orange,
                KeySource::Generated => theme::colors().muted,
            };
            list = list.child(
                div()
                    .id(format!("bib-row-{}", row.item_id))
                    .px(px(6.))
                    .py(px(5.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(4.))
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .child(
                        div()
                            .w(px(24.))
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{:02}", index + 1)),
                    )
                    .child(
                        div()
                            .id(pin_id)
                            .w(px(52.))
                            .h(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(if pinned_row {
                                theme::colors().accent
                            } else {
                                theme::colors().border_soft
                            }))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_pin(&pin_row, cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(7.5))
                                    .text_color(rgb(pin_color))
                                    .child(pin_label),
                            ),
                    )
                    .child(
                        div()
                            .id(key_id)
                            .w(px(210.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(key_color))
                            .cursor_pointer()
                            .tooltip(ui::tooltip(tr!("点击复制引用键", "Click to copy the key")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_key(&key_text, cx);
                            }))
                            .child(row.key.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(row.title.clone()),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(theme::ui_text(8.))
                            .text_color(rgb(theme::colors().faint))
                            .child(row.authors.clone()),
                    )
                    .child(
                        div()
                            .w(px(40.))
                            .flex_shrink_0()
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(row.year.clone()),
                    )
                    .child(
                        div()
                            .w(px(76.))
                            .flex_shrink_0()
                            .text_align(TextAlign::Right)
                            .truncate()
                            .text_size(theme::ui_text(7.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("@{}", row.entry_type)),
                    ),
            );
        }
        let truncated = self.plan.rows.len() > 200;

        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .py(px(4.))
            .text_size(theme::ui_text(7.5))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().faint))
            .child(div().w(px(24.)).child("#"))
            .child(div().w(px(52.)).child(tr!("状态", "STATE")))
            .child(div().w(px(210.)).child(tr!("引用键", "CITATION KEY")))
            .child(div().flex_1().child(tr!("标题", "TITLE")))
            .child(div().w(px(110.)).child(tr!("作者", "AUTHORS")))
            .child(
                div()
                    .w(px(40.))
                    .text_align(TextAlign::Right)
                    .child(tr!("年份", "YEAR")),
            )
            .child(
                div()
                    .w(px(76.))
                    .text_align(TextAlign::Right)
                    .child(tr!("类型", "TYPE")),
            );

        self.card()
            .child(self.card_title(
                "tag",
                tr!("条目与引用键", "Entries and citation keys"),
                tr!(
                    "逐条预览并固定引用键；固定后写入条目的 Citation Key 元数据。",
                    "Preview and pin keys; pinned keys are stored in the item's Citation Key metadata."
                ),
                Some(
                    ui::chip(
                        &tr!(
                            format!("{} 条 · {} 已固定", self.plan.rows.len(), pinned),
                            format!("{} entries · {} pinned", self.plan.rows.len(), pinned)
                        ),
                        theme::colors().accent,
                    )
                    .into_any_element(),
                ),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .w(px(240.))
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .bg(rgb(theme::colors().bg))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .child(self.filter_input.clone()),
                    )
                    .child(
                        div()
                            .id("bib-pin-all")
                            .h(px(26.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.pin_all(cx)))
                            .child(ui::icon("check", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("固定全部", "Pin all")),
                            ),
                    )
                    .child(div().flex_1())
                    .when(truncated, |style| {
                        style.child(
                            div()
                                .text_size(theme::ui_text(8.))
                                .text_color(rgb(theme::colors().faint))
                                .child(tr!("仅显示前 200 条", "Showing the first 200 entries")),
                        )
                    }),
            )
            .child(
                div()
                    .id("bib-table-scroll")
                    .w_full()
                    .min_w(px(0.))
                    .overflow_scroll()
                    .child(
                        div()
                            .w_full()
                            .min_w(px(600.))
                            .flex()
                            .flex_col()
                            .child(header)
                            .child(
                                div()
                                    .id("bib-rows-scroll")
                                    .max_h(px(320.))
                                    .overflow_y_scroll()
                                    .child(list),
                            ),
                    ),
            )
    }

    fn preview_card(&self, cx: &mut Context<Self>) -> Div {
        const PREVIEW_LINES: usize = 600;
        let total_lines = self.plan.text.lines().count();
        let lines: Vec<String> = self
            .plan
            .text
            .lines()
            .take(PREVIEW_LINES)
            .map(preview_line)
            .collect();
        let mut preview = div()
            .id("bib-preview-scroll")
            .max_h(px(300.))
            .overflow_y_scroll()
            .p(px(10.))
            .rounded(px(7.))
            .bg(rgb(theme::colors().bg))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .flex()
            .flex_col();
        if lines.is_empty() {
            preview = preview.child(
                div()
                    .text_size(theme::ui_text(9.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("暂无可预览的内容。", "Nothing to preview.")),
            );
        }
        for line in lines {
            preview = preview.child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(12.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().muted))
                    .child(line),
            );
        }
        if total_lines > PREVIEW_LINES {
            preview = preview.child(
                div()
                    .mt(px(4.))
                    .text_size(theme::ui_text(8.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        format!("预览已截断，导出文件包含全部 {total_lines} 行。"),
                        format!("Preview truncated; the export contains all {total_lines} lines.")
                    )),
            );
        }

        let size = self.plan.text.len();
        let size_label = if size >= 1024 {
            format!("{:.1} KB", size as f32 / 1024.0)
        } else {
            format!("{size} B")
        };

        self.card()
            .child(
                self.card_title(
                    "code",
                    tr!("BibTeX 预览", "BibTeX preview"),
                    tr!(
                        "与导出文件内容一致；用作检查字段映射和引用键。",
                        "Matches the exported file; use it to check field mapping and keys."
                    ),
                    Some(
                        ui::chip(
                            &tr!(
                                format!("{} 条 · {}", self.plan.rows.len(), size_label),
                                format!("{} entries · {}", self.plan.rows.len(), size_label)
                            ),
                            theme::colors().green,
                        )
                        .into_any_element(),
                    ),
                ),
            )
            .child(preview)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("bib-copy-bottom")
                            .h(px(26.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_all(cx)))
                            .child(ui::icon("copy", 10., theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(tr!("复制 BibTeX", "Copy BibTeX")),
                            ),
                    ),
            )
    }
}

#[derive(Clone, Copy)]
enum Toggle {
    Biblatex,
    Lowercase,
    Escape,
    Abstract,
    Notes,
    Files,
    Tags,
}

impl BibExportPage {
    fn toggle(&mut self, toggle: Toggle, cx: &mut Context<Self>) {
        match toggle {
            Toggle::Biblatex => self.toggle_biblatex(cx),
            Toggle::Lowercase => self.toggle_lowercase(cx),
            Toggle::Escape => self.toggle_escape(cx),
            Toggle::Abstract => self.toggle_abstract(cx),
            Toggle::Notes => self.toggle_notes(cx),
            Toggle::Files => self.toggle_files(cx),
            Toggle::Tags => self.toggle_tags(cx),
        }
    }
}

fn preview_line(line: &str) -> String {
    let indent = line.len() - line.trim_start().len();
    format!("{}{}", "\u{a0}".repeat(indent.min(40)), line.trim_start())
}
