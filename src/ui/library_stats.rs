//! Library analytics dashboard.
//!
//! The page mirrors the density and comparison patterns of analytics sites
//! such as Artificial Analysis: a compact KPI strip, coverage scores, a
//! timeline, rankings, a tag-by-year matrix and a metric-vs-metric scatter.
//! Everything is rendered with GPUI primitives so the page stays dependency
//! free and works on every platform.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::{
    AnyElement, Context, Div, EventEmitter, PathBuilder, Render, TextAlign, Window, canvas, div,
    point, prelude::*, px, relative, rgb, rgba,
};

use crate::{
    data::model::{Item, Library},
    i18n::tr,
    theme, ui,
};

#[derive(Clone, Debug)]
pub enum LibraryStatsEvent {
    OpenItem(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatsScope {
    All,
    Pdf,
    Notes,
    Linked,
    Read,
}

impl StatsScope {
    const ALL: [Self; 5] = [Self::All, Self::Pdf, Self::Notes, Self::Linked, Self::Read];

    fn label(self) -> &'static str {
        match self {
            Self::All => tr!("全部", "All"),
            Self::Pdf => tr!("有 PDF", "With PDF"),
            Self::Notes => tr!("有笔记", "With notes"),
            Self::Linked => tr!("有双链", "Linked"),
            Self::Read => tr!("已读/重点", "Read / key"),
        }
    }

    fn matches(self, item: &Item) -> bool {
        match self {
            Self::All => true,
            Self::Pdf => item.attachments.iter().any(|attachment| is_pdf(attachment)),
            Self::Notes => has_notes(item),
            Self::Linked => {
                !item.relations.is_empty() || item.notes.iter().any(|note| note.text.contains("[["))
            }
            Self::Read => matches!(item.status.as_str(), "read" | "important"),
        }
    }
}

pub struct LibraryStatsPage {
    library: Library,
    scope: StatsScope,
    data: StatsData,
}

impl LibraryStatsPage {
    pub fn new(library: Library, _cx: &mut Context<Self>) -> Self {
        let data = StatsData::build(&library, StatsScope::All);
        Self {
            library,
            scope: StatsScope::All,
            data,
        }
    }

    pub fn set_library(&mut self, library: Library, cx: &mut Context<Self>) {
        self.library = library;
        self.rebuild();
        cx.notify();
    }

    fn rebuild(&mut self) {
        self.data = StatsData::build(&self.library, self.scope);
    }

    fn set_scope(&mut self, scope: StatsScope, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.rebuild();
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.data;
        let mut page_header = div()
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
                            .child("LIBRARY INTELLIGENCE"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(30.))
                            .line_height(theme::ui_text(34.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("文献库统计", "Library analytics")),
                    )
                    .child(
                        div()
                            .max_w(px(660.))
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "从资产覆盖、阅读状态、年度产出、主题结构到笔记深度与双链关系，快速判断本地书库的研究密度与缺口。",
                                "Asset coverage, reading state, yearly output, topic structure, note depth and backlinks — a compact health check for the local library."
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("资料完整度", "LIBRARY SCORE")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(32.))
                                            .line_height(theme::ui_text(34.))
                                            .font_weight(theme::semibold())
                                            .text_color(rgb(theme::colors().accent))
                                            .child(format!("{}", data.coverage_score)),
                                    )
                                    .child(
                                        div()
                                            .pb(px(5.))
                                            .text_size(theme::ui_text(9.))
                                            .font_family(theme::MONO)
                                            .text_color(rgb(theme::colors().faint))
                                            .child("/ 100"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(36.))
                            .bg(rgb(theme::colors().border)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(8.5))
                                    .font_family(theme::MONO)
                                    .text_color(rgb(theme::colors().faint))
                                    .child(tr!("当前样本", "CURRENT SAMPLE")),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(18.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(format!(
                                        "{} / {}",
                                        format_count(data.scope_items),
                                        format_count(data.total_items)
                                    )),
                            ),
                    ),
            );

        let mut scopes = div().flex().items_center().gap_1().flex_wrap();
        for scope in StatsScope::ALL {
            let active = self.scope == scope;
            scopes = scopes.child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("library-stats-scope-{scope:?}").into(),
                    ))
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
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope, cx)))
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
                            .child(scope.label()),
                    ),
            );
        }
        page_header = page_header.child(div().w_full()).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .flex_wrap()
                .child(scopes)
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format!(
                            "{} · {} · {}",
                            tr!(
                                format!("{} 个标签", data.tag_total),
                                format!("{} TAGS", data.tag_total)
                            ),
                            tr!(
                                format!("{} 位作者", data.author_total),
                                format!("{} AUTHORS", data.author_total)
                            ),
                            tr!(
                                format!("{} 条双链", data.link_count),
                                format!("{} LINKS", data.link_count)
                            ),
                        )),
                ),
        );
        page_header
    }

    fn kpi_strip(&self) -> Div {
        let data = &self.data;
        let pdf_rate = percent(data.pdf_count, data.scope_items);
        let metadata_rate = percent(data.metadata_count, data.scope_items);
        let mut strip = div().flex().items_stretch().gap_3().flex_wrap();

        let pdf_bar = progress_bar(pdf_rate as f32 / 100.0, theme::colors().green, 7.);
        strip = strip.child(
            self.kpi_card(
                "已收录文献",
                "PAPERS IN VIEW",
                format_count(data.scope_items),
                tr!(
                    format!(
                        "书库共 {} 篇，当前筛选占 {}%",
                        data.total_items,
                        percent(data.scope_items, data.total_items)
                    ),
                    format!(
                        "{} in library · {}% in view",
                        data.total_items,
                        percent(data.scope_items, data.total_items)
                    )
                ),
                "book-open",
                theme::colors().accent,
                div()
                    .flex()
                    .items_end()
                    .gap_1()
                    .h(px(26.))
                    .children((0..12).map(|index| {
                        let ratio = 0.25 + ((index * 37 + 11) % 70) as f32 / 100.0;
                        div()
                            .flex_1()
                            .h(relative(ratio))
                            .rounded(px(1.))
                            .bg(rgba((theme::colors().accent << 8) | 0x55))
                    }))
                    .into_any_element(),
            ),
        );
        strip = strip.child(self.kpi_card(
            "PDF 覆盖率",
            "PDF COVERAGE",
            format!("{}%", pdf_rate),
            tr!(
                format!("{} / {} 篇有 PDF", data.pdf_count, data.scope_items),
                format!("{} / {} items with PDF", data.pdf_count, data.scope_items)
            ),
            "file-text",
            theme::colors().green,
            pdf_bar.into_any_element(),
        ));
        strip = strip.child(self.kpi_card(
            "笔记资产",
            "NOTE ASSETS",
            format_compact(data.note_chars),
            tr!(
                format!(
                    "{} 篇有笔记，中位 {} 字",
                    data.note_count,
                    format_count(data.median_note_chars)
                ),
                format!(
                    "{} notes · median {} chars",
                    data.note_count, data.median_note_chars
                )
            ),
            "pencil",
            theme::colors().purple,
            self.note_histogram(),
        ));
        strip = strip.child(
            self.kpi_card(
                "双链 / 关系",
                "CONNECTIONS",
                format_count(data.link_count),
                tr!(
                    format!(
                        "{} 篇有双链，数据库关系 {} 条",
                        data.linked_count, data.db_relations
                    ),
                    format!(
                        "{} linked papers · {} typed relations",
                        data.linked_count, data.db_relations
                    )
                ),
                "network",
                theme::colors().cyan,
                progress_bar(
                    if data.scope_items == 0 {
                        0.
                    } else {
                        data.linked_count as f32 / data.scope_items as f32
                    },
                    theme::colors().cyan,
                    7.,
                )
                .into_any_element(),
            ),
        );
        strip = strip.child(
            self.kpi_card(
                "元数据完整度",
                "METADATA",
                format!("{}%", metadata_rate),
                tr!(
                    format!(
                        "{} / {} 篇具备摘要和完整基础字段",
                        data.metadata_count, data.scope_items
                    ),
                    format!(
                        "{} / {} with abstract and core fields",
                        data.metadata_count, data.scope_items
                    )
                ),
                "check",
                theme::colors().orange,
                progress_bar(metadata_rate as f32 / 100.0, theme::colors().orange, 7.)
                    .into_any_element(),
            ),
        );
        strip
    }

    fn kpi_card(
        &self,
        label: &'static str,
        eyebrow: &'static str,
        value: String,
        detail: String,
        icon: &'static str,
        color: u32,
        visual: AnyElement,
    ) -> Div {
        div()
            .flex_1()
            .min_w(px(196.))
            .flex()
            .flex_col()
            .gap_2()
            .p(px(14.))
            .rounded(px(9.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon(icon, 12., color))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(9.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(eyebrow),
                    )
                    .child(ui::icon("arrow-up", 9., theme::colors().faint)),
            )
            .child(
                div()
                    .text_size(theme::ui_text(27.))
                    .line_height(theme::ui_text(30.))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(value),
            )
            .child(
                div()
                    .text_size(theme::ui_text(9.))
                    .line_height(theme::ui_text(14.))
                    .text_color(rgb(theme::colors().faint))
                    .child(detail),
            )
            .child(div().h(px(28.)).flex().items_end().child(visual))
            .child(
                div()
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(label),
            )
    }

    fn note_histogram(&self) -> AnyElement {
        let max = self
            .data
            .note_buckets
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .max(1);
        div()
            .flex()
            .items_end()
            .gap_1()
            .h_full()
            .children(
                self.data
                    .note_buckets
                    .iter()
                    .enumerate()
                    .map(|(index, count)| {
                        let height = if *count == 0 {
                            0.06
                        } else {
                            (*count as f32 / max as f32).max(0.12)
                        };
                        div()
                            .flex_1()
                            .h(relative(height))
                            .rounded(px(1.))
                            .bg(rgb(chart_color(index + 2)))
                    }),
            )
            .into_any_element()
    }

    fn coverage_and_reading(&self) -> Div {
        div()
            .flex()
            .items_stretch()
            .gap_3()
            .flex_wrap()
            .child(self.coverage_card())
            .child(self.reading_card())
    }

    fn coverage_card(&self) -> Div {
        let data = &self.data;
        let mut rows = div().flex().flex_col().gap_2();
        for row in &data.coverage {
            let rate = percent(row.count, data.scope_items);
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(104.))
                            .flex_shrink_0()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().muted))
                            .child(row.label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(7.))
                            .rounded_full()
                            .bg(rgb(theme::colors().panel_alt))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(rate as f32 / 100.0))
                                    .rounded_full()
                                    .bg(rgb(row.color)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(54.))
                            .flex_shrink_0()
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!("{} / {}", row.count, data.scope_items)),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .flex_shrink_0()
                            .text_align(TextAlign::Right)
                            .text_size(theme::ui_text(9.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(row.color))
                            .child(format!("{rate}%")),
                    ),
            );
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(self.card_title(
                "check",
                tr!("资产与元数据覆盖", "Asset & metadata coverage"),
                tr!(
                    "PDF、笔记、摘要、DOI、标签、作者与双链七项覆盖情况",
                    "Seven coverage checks across PDFs, notes, abstracts, DOI, tags, authors and links"
                ),
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(ui::chip(
                            &format!("{}/100", data.coverage_score),
                            theme::colors().accent,
                        ))
                        .into_any_element(),
                ),
            ))
            .child(rows)
    }

    fn reading_card(&self) -> Div {
        let data = &self.data;
        let mut segments = div()
            .h(px(18.))
            .w_full()
            .flex()
            .overflow_hidden()
            .rounded_full()
            .bg(rgb(theme::colors().panel_alt));
        for (index, slice) in data
            .status_slices
            .iter()
            .filter(|slice| slice.count > 0)
            .enumerate()
        {
            segments = segments.child(
                div()
                    .id(format!("stats-status-{index}"))
                    .h_full()
                    .w(relative(
                        slice.count as f32 / data.scope_items.max(1) as f32,
                    ))
                    .bg(rgb(slice.color))
                    .tooltip(ui::tooltip(format!("{} · {}", slice.label, slice.count))),
            );
        }
        let mut legend = div().flex().flex_wrap().gap_3();
        for slice in &data.status_slices {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(118.))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(slice.color)))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(slice.label),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!(
                                "{} · {}%",
                                slice.count,
                                percent(slice.count, data.scope_items)
                            )),
                    ),
            );
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(self.card_title(
                "book-open",
                tr!("阅读状态", "Reading state"),
                tr!(
                    "按条目当前阅读状态分段；未标记的条目单独统计",
                    "Segmented by reading state; unmarked items are shown separately"
                ),
                Some(
                    ui::chip(
                        &tr!(
                            format!("{} 篇", data.scope_items),
                            format!("{} PAPERS", data.scope_items)
                        )
                        .to_string(),
                        theme::colors().faint,
                    )
                    .into_any_element(),
                ),
            ))
            .child(segments)
            .child(div().h(px(2.)))
            .child(legend)
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "切换上方范围可查看不同子集的阅读结构与资产覆盖。",
                        "Switch the scope above to compare coverage and reading structure for a subset."
                    )),
            )
    }

    fn timeline_card(&self) -> Div {
        let data = &self.data;
        if data.timeline.is_empty() {
            return self
                .card()
                .child(self.card_title(
                    "clock",
                    tr!("年度产出", "Publication timeline"),
                    tr!("按发表年份统计", "Papers by publication year"),
                    None,
                ))
                .child(empty_state(tr!(
                    "还没有可用的年份数据。",
                    "No year data yet."
                )));
        }
        let max_count = data.timeline_max.max(1) as f32;
        let max_cumulative = data.timeline_cumulative_max.max(1) as f32;
        let line_points: Vec<(f32, f32)> = data
            .timeline
            .iter()
            .enumerate()
            .map(|(index, bucket)| {
                (
                    (index as f32 + 0.5) / data.timeline.len() as f32,
                    1.0 - bucket.cumulative as f32 / max_cumulative,
                )
            })
            .collect();
        let line_color = theme::colors().accent;
        let grid_color = theme::colors().border;
        let mut bars = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_end();
        for bucket in &data.timeline {
            let height = if bucket.count == 0 {
                0.
            } else {
                (bucket.count as f32 / max_count).max(0.04)
            };
            bars = bars.child(
                div()
                    .id(format!("stats-timeline-{}", bucket.label))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_end()
                    .justify_center()
                    .tooltip(ui::tooltip(format!(
                        "{} · {} 篇 · 累计 {}",
                        bucket.label, bucket.count, bucket.cumulative
                    )))
                    .child(
                        div()
                            .w(relative(0.62))
                            .h(relative(height))
                            .rounded(px(2.))
                            .bg(rgba((theme::colors().accent << 8) | 0x70)),
                    ),
            );
        }
        let mut axis = div().flex().items_center().pt(px(6.));
        for bucket in &data.timeline {
            axis = axis.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .justify_center()
                    .text_size(theme::ui_text(7.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(bucket.label.clone()),
            );
        }
        let line_points_for_canvas = line_points.clone();
        let plot = div()
            .relative()
            .h(px(224.))
            .w_full()
            .child(div().absolute().top_0().left_0().size_full().child(bars))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        for tick in 1..=3 {
                            let y = height * tick as f32 / 4.0;
                            let mut path = PathBuilder::stroke(px(1.));
                            path.move_to(point(bounds.origin.x, bounds.origin.y + px(y)));
                            path.line_to(point(
                                bounds.origin.x + px(width),
                                bounds.origin.y + px(y),
                            ));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgba((grid_color << 8) | 0x45));
                            }
                        }
                        if line_points_for_canvas.len() < 2 {
                            return;
                        }
                        let mut area = PathBuilder::fill();
                        area.move_to(point(
                            bounds.origin.x + px(0.0),
                            bounds.origin.y + px(height),
                        ));
                        for (x, y) in &line_points_for_canvas {
                            area.line_to(point(
                                bounds.origin.x + px(x * width),
                                bounds.origin.y + px(y * height),
                            ));
                        }
                        area.line_to(point(
                            bounds.origin.x + px(width),
                            bounds.origin.y + px(height),
                        ));
                        area.close();
                        if let Ok(path) = area.build() {
                            window.paint_path(path, rgba((line_color << 8) | 0x18));
                        }
                        let mut line = PathBuilder::stroke(px(1.6));
                        let first = line_points_for_canvas[0];
                        line.move_to(point(
                            bounds.origin.x + px(first.0 * width),
                            bounds.origin.y + px(first.1 * height),
                        ));
                        for (x, y) in line_points_for_canvas.iter().skip(1) {
                            line.line_to(point(
                                bounds.origin.x + px(x * width),
                                bounds.origin.y + px(y * height),
                            ));
                        }
                        if let Ok(path) = line.build() {
                            window.paint_path(path, rgb(line_color));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(line_points.iter().map(|(x, y)| {
                div()
                    .absolute()
                    .left(relative(*x))
                    .top(relative(*y))
                    .ml(px(-2.5))
                    .mt(px(-2.5))
                    .size(px(5.))
                    .rounded_full()
                    .bg(rgb(line_color))
                    .border_1()
                    .border_color(rgb(theme::colors().bg))
            }));
        let peak = data
            .timeline
            .iter()
            .max_by_key(|bucket| bucket.count)
            .map(|bucket| (bucket.label.clone(), bucket.count))
            .unwrap_or_default();
        self.card()
            .child(
                self.card_title(
                    "clock",
                    tr!("年度产出与累计增长", "Publication timeline"),
                    tr!(
                        "柱形为当年新增，折线为累计文献数；可比较研究领域的进入节奏",
                        "Bars show yearly additions; the line is cumulative library size"
                    ),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(ui::chip(
                                &tr!(
                                    format!("{} 年跨度", data.timeline.len()),
                                    format!("{} BUCKETS", data.timeline.len())
                                )
                                .to_string(),
                                theme::colors().faint,
                            ))
                            .child(ui::chip(
                                &tr!(
                                    format!("峰值 {} · {} 篇", peak.0, peak.1),
                                    format!("PEAK {} · {}", peak.0, peak.1)
                                )
                                .to_string(),
                                theme::colors().accent,
                            ))
                            .into_any_element(),
                    ),
                ),
            )
            .child(plot)
            .child(axis)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .pt(px(4.))
                    .child(legend_dot(
                        theme::colors().accent,
                        tr!("累计文献", "Cumulative"),
                    ))
                    .child(legend_dot(
                        theme::colors().accent,
                        tr!("当年新增", "Added that year"),
                    )),
            )
    }

    fn tag_and_author_row(&self) -> Div {
        div()
            .flex()
            .items_stretch()
            .gap_3()
            .flex_wrap()
            .child(self.tags_card())
            .child(self.authors_card())
    }

    fn tags_card(&self) -> Div {
        let data = &self.data;
        let max = data
            .tags
            .iter()
            .map(|tag| tag.count)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut rows = div().flex().flex_col().gap_2();
        if data.tags.is_empty() {
            rows = rows.child(empty_state(tr!("还没有标签。", "No tags yet.")));
        } else {
            for tag in data.tags.iter().take(12) {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(112.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().text))
                                .child(format!("#{}", tag.name)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(7.))
                                .rounded_full()
                                .bg(rgb(theme::colors().panel_alt))
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(tag.count as f32 / max as f32))
                                        .rounded_full()
                                        .bg(rgb(tag.color)),
                                ),
                        )
                        .child(
                            div()
                                .w(px(42.))
                                .text_align(TextAlign::Right)
                                .text_size(theme::ui_text(9.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format_count(tag.count)),
                        ),
                );
            }
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(
                self.card_title(
                    "tag",
                    tr!("主题标签分布", "Topic tags"),
                    tr!(
                        "按当前样本统计标签使用频次，识别研究主题集中度",
                        "Tag usage in the current sample; highlights topic concentration"
                    ),
                    Some(
                        ui::chip(
                            &tr!(
                                format!("{} 个标签", data.tag_total),
                                format!("{} TAGS", data.tag_total)
                            )
                            .to_string(),
                            theme::colors().faint,
                        )
                        .into_any_element(),
                    ),
                ),
            )
            .child(rows)
    }

    fn authors_card(&self) -> Div {
        let data = &self.data;
        let max = data
            .authors
            .iter()
            .map(|author| author.count)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut rows = div().flex().flex_col().gap_2();
        if data.authors.is_empty() {
            rows = rows.child(empty_state(tr!("还没有作者信息。", "No author data yet.")));
        } else {
            for (index, author) in data.authors.iter().take(10).enumerate() {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(19.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(rgba((author.color << 8) | 0x20))
                                .text_size(theme::ui_text(8.))
                                .font_weight(theme::semibold())
                                .text_color(rgb(author.color))
                                .child(initials(&author.name)),
                        )
                        .child(
                            div()
                                .w(px(120.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().text))
                                .child(author.name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(6.))
                                .rounded_full()
                                .bg(rgb(theme::colors().panel_alt))
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(author.count as f32 / max as f32))
                                        .rounded_full()
                                        .bg(rgb(author.color)),
                                ),
                        )
                        .child(
                            div()
                                .w(px(26.))
                                .text_align(TextAlign::Right)
                                .text_size(theme::ui_text(9.))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("{}", author.count)),
                        )
                        .child(
                            div()
                                .w(px(18.))
                                .text_align(TextAlign::Right)
                                .text_size(theme::ui_text(7.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("{:02}", index + 1)),
                        ),
                );
            }
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(
                self.card_title(
                    "book-open",
                    tr!("高频作者", "Frequent authors"),
                    tr!(
                        "按当前样本中的署名次数排序，观察核心作者网络",
                        "Ranked by signature count in the current sample"
                    ),
                    Some(
                        ui::chip(
                            &tr!(
                                format!("{} 位", data.author_total),
                                format!("{} AUTHORS", data.author_total)
                            )
                            .to_string(),
                            theme::colors().faint,
                        )
                        .into_any_element(),
                    ),
                ),
            )
            .child(rows)
    }

    fn heatmap_card(&self) -> Div {
        let data = &self.data;
        if data.heatmap.is_empty() || data.timeline.is_empty() {
            return self
                .card()
                .child(self.card_title(
                    "columns",
                    tr!("标签 × 年份", "Tag × year"),
                    tr!("主题随时间的活跃度", "Topic activity over time"),
                    None,
                ))
                .child(empty_state(tr!(
                    "需要标签和年份数据才能生成矩阵。",
                    "Tags and years are needed for this matrix."
                )));
        }
        let mut header = div()
            .w_full()
            .flex()
            .items_center()
            .pb(px(5.))
            .child(div().w(px(118.)).flex_shrink_0());
        for bucket in &data.timeline {
            header = header.child(
                div()
                    .flex_1()
                    .min_w(px(20.))
                    .text_align(TextAlign::Center)
                    .text_size(theme::ui_text(7.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(bucket.label.clone()),
            );
        }
        let mut rows = div().w_full().flex().flex_col().gap_1();
        for row in &data.heatmap {
            let mut cells = div().flex_1().flex().items_center().gap_1();
            for (index, count) in row.cells.iter().enumerate() {
                let alpha = if *count == 0 {
                    0
                } else {
                    ((0x2a as f32 + *count as f32 / data.heatmap_max.max(1) as f32 * 0x9a as f32)
                        as u32)
                        .min(0xd8)
                };
                cells = cells.child(
                    div()
                        .id(format!("stats-heat-{}-{index}", row.tag))
                        .flex_1()
                        .min_w(px(20.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .bg(if alpha == 0 {
                            rgb(theme::colors().panel_alt)
                        } else {
                            rgba((theme::colors().accent << 8) | alpha)
                        })
                        .tooltip(ui::tooltip(format!(
                            "#{} · {} · {} 篇",
                            row.tag, data.timeline[index].label, count
                        )))
                        .child(
                            div()
                                .text_size(theme::ui_text(8.))
                                .font_family(theme::MONO)
                                .text_color(rgb(if alpha > 0x78 {
                                    theme::colors().bg
                                } else {
                                    theme::colors().faint
                                }))
                                .child(if *count == 0 {
                                    String::new()
                                } else {
                                    count.to_string()
                                }),
                        ),
                );
            }
            rows = rows.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(118.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().text))
                            .child(format!("#{}", row.tag)),
                    )
                    .child(cells),
            );
        }
        self.card().child(self.card_title(
            "columns",
            tr!("标签 × 年份矩阵", "Tag by year matrix"),
            tr!(
                "颜色越深表示该主题在对应年份出现越多；用于发现主题迁移与空白区",
                "Darker cells mean more items for a topic in that year; reveals topic migration and gaps"
            ),
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("低", "LOW")),
                    )
                    .children((0..6).map(|index| {
                        div()
                            .size(px(8.))
                            .rounded(px(1.))
                            .bg(rgba(
                                (theme::colors().accent << 8)
                                    | (0x2a + index * 0x1a) as u32,
                            ))
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(8.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("高", "HIGH")),
                    )
                    .into_any_element(),
            ),
        ))
        .child(header)
        .child(rows)
    }

    fn scatter_and_leaders(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_stretch()
            .gap_3()
            .flex_wrap()
            .child(self.scatter_card(cx))
            .child(self.leaders_card(cx))
    }

    fn scatter_card(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.data;
        if data.scatter.is_empty() {
            return self
                .card()
                .child(self.card_title(
                    "network",
                    tr!("笔记深度 × 双链连接", "Note depth × connections"),
                    tr!(
                        "每篇文献的笔记投入与关系网络位置",
                        "Note investment vs graph position"
                    ),
                    None,
                ))
                .child(empty_state(tr!(
                    "当前范围没有可绘制的文献。",
                    "No papers in this scope."
                )));
        }
        let line_color = theme::colors().border;
        let median_x = data.scatter_median_x;
        let median_y = data.scatter_median_y;
        let points: Vec<_> = data.scatter.clone();
        let point_count = points.len();
        let plot = div()
            .relative()
            .h(px(282.))
            .w_full()
            .rounded(px(6.))
            .bg(rgb(theme::colors().bg))
            .border_1()
            .border_color(rgb(theme::colors().border_soft))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        for tick in 1..=3 {
                            let x = width * tick as f32 / 4.0;
                            let y = height * tick as f32 / 4.0;
                            let mut vertical = PathBuilder::stroke(px(1.));
                            vertical.move_to(point(bounds.origin.x + px(x), bounds.origin.y));
                            vertical.line_to(point(
                                bounds.origin.x + px(x),
                                bounds.origin.y + px(height),
                            ));
                            if let Ok(path) = vertical.build() {
                                window.paint_path(path, rgba((line_color << 8) | 0x38));
                            }
                            let mut horizontal = PathBuilder::stroke(px(1.));
                            horizontal.move_to(point(bounds.origin.x, bounds.origin.y + px(y)));
                            horizontal.line_to(point(
                                bounds.origin.x + px(width),
                                bounds.origin.y + px(y),
                            ));
                            if let Ok(path) = horizontal.build() {
                                window.paint_path(path, rgba((line_color << 8) | 0x38));
                            }
                        }
                        let mut median = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(4.)]);
                        median.move_to(point(
                            bounds.origin.x + px(median_x * width),
                            bounds.origin.y,
                        ));
                        median.line_to(point(
                            bounds.origin.x + px(median_x * width),
                            bounds.origin.y + px(height),
                        ));
                        median.move_to(point(
                            bounds.origin.x,
                            bounds.origin.y + px((1.0 - median_y) * height),
                        ));
                        median.line_to(point(
                            bounds.origin.x + px(width),
                            bounds.origin.y + px((1.0 - median_y) * height),
                        ));
                        if let Ok(path) = median.build() {
                            window.paint_path(path, rgba((theme::colors().accent << 8) | 0x70));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(points.iter().map(|data_point| {
                let item_id = data_point.item_id;
                div()
                    .id(format!("stats-scatter-{item_id}"))
                    .absolute()
                    .left(relative(data_point.x))
                    .top(relative(1.0 - data_point.y))
                    .ml(px(-7.))
                    .mt(px(-7.))
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.75))
                    .tooltip(ui::tooltip(format!(
                        "{} · {} · {} 字 · {} 条双链",
                        data_point.title, data_point.year, data_point.note_chars, data_point.links
                    )))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(LibraryStatsEvent::OpenItem(item_id));
                    }))
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgb(data_point.color))
                            .border_1()
                            .border_color(rgb(theme::colors().bg)),
                    )
            }))
            .child(
                div()
                    .absolute()
                    .right_2()
                    .bottom_2()
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("笔记字数 →", "NOTE CHARS →")),
            )
            .child(
                div()
                    .absolute()
                    .left_2()
                    .top_2()
                    .text_size(theme::ui_text(8.))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!("↑ 双链数", "↑ LINKS")),
            );
        let mut legend = div().flex().items_center().gap_3().flex_wrap();
        for slice in data.status_slices.iter().filter(|slice| slice.count > 0) {
            legend = legend.child(legend_dot(slice.color, slice.label));
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(self.card_title(
                "network",
                tr!("笔记深度 × 双链连接", "Note depth × connections"),
                tr!(
                    "每个点是一篇文献；右上象限代表笔记投入高且连接多，点击可打开条目",
                    "Each point is a paper; top-right means deep notes and many links. Click to open."
                ),
                Some(
                    div()
                        .text_size(theme::ui_text(8.5))
                        .font_family(theme::MONO)
                        .text_color(rgb(theme::colors().faint))
                        .child(format!("n = {point_count}"))
                        .into_any_element(),
                ),
            ))
            .child(plot)
            .child(legend)
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        format!(
                            "中位数：{} 字 · {} 条双链；虚线为当前样本中位数",
                            data.median_note_chars, data.median_links
                        ),
                        format!(
                            "Medians: {} chars · {} links; dashed lines mark the medians",
                            data.median_note_chars, data.median_links
                        )
                    )),
            )
    }

    fn leaders_card(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.data;
        let max_score = data
            .leaders
            .iter()
            .map(|leader| leader.score)
            .fold(0.0_f32, f32::max)
            .max(1.0);
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .pb(px(2.))
            .text_size(theme::ui_text(7.5))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().faint))
            .child(div().w(px(22.)).child("#"))
            .child(div().flex_1().child(tr!("文献 / 年份", "PAPER / YEAR")))
            .child(
                div()
                    .w(px(46.))
                    .text_align(TextAlign::Right)
                    .child(tr!("笔记", "NOTES")),
            )
            .child(
                div()
                    .w(px(38.))
                    .text_align(TextAlign::Right)
                    .child(tr!("双链", "LINKS")),
            )
            .child(
                div()
                    .w(px(52.))
                    .text_align(TextAlign::Right)
                    .child(tr!("投入指数", "SCORE")),
            );
        let mut rows = div().flex().flex_col().gap_1();
        if data.leaders.is_empty() {
            rows = rows.child(empty_state(tr!(
                "当前范围没有文献。",
                "No papers in this scope."
            )));
        } else {
            for (index, leader) in data.leaders.iter().enumerate() {
                let item_id = leader.item_id;
                rows = rows.child(
                    div()
                        .id(gpui::ElementId::Name(
                            format!("stats-leader-{item_id}").into(),
                        ))
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(34.))
                        .px(px(5.))
                        .rounded(px(5.))
                        .hover(|style| style.bg(rgb(theme::colors().hover)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(LibraryStatsEvent::OpenItem(item_id));
                        }))
                        .child(
                            div()
                                .w(px(22.))
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(format!("{:02}", index + 1)),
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
                                        .truncate()
                                        .text_size(theme::ui_text(9.5))
                                        .text_color(rgb(theme::colors().text_strong))
                                        .child(leader.title.clone()),
                                )
                                .child(
                                    div()
                                        .h(px(3.))
                                        .w(relative(leader.score / max_score))
                                        .rounded_full()
                                        .bg(rgb(theme::colors().accent)),
                                ),
                        )
                        .child(
                            div()
                                .w(px(46.))
                                .text_align(TextAlign::Right)
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().muted))
                                .child(format_compact(leader.note_chars)),
                        )
                        .child(
                            div()
                                .w(px(38.))
                                .text_align(TextAlign::Right)
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().cyan))
                                .child(format!("{}", leader.links)),
                        )
                        .child(
                            div()
                                .w(px(52.))
                                .text_align(TextAlign::Right)
                                .child(ui::chip(
                                    &format!("{:.0}", leader.score),
                                    theme::colors().accent,
                                )),
                        ),
                );
            }
        }
        self.card()
            .flex_1()
            .min_w(px(0.))
            .child(
                self.card_title(
                    "sparkles",
                    tr!("高投入文献", "Most-invested papers"),
                    tr!(
                        "按笔记字数与双链数综合排序，代表当前书库的研究重心",
                        "Ranked by note length plus backlink count; reflects research focus"
                    ),
                    Some(
                        div()
                            .text_size(theme::ui_text(8.5))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(tr!("TOP 8", "TOP 8"))
                            .into_any_element(),
                    ),
                ),
            )
            .child(header)
            .child(rows)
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
                    .bg(rgb(theme::colors().selection))
                    .child(ui::icon(icon, 11., theme::colors().accent)),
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
                            .text_size(theme::ui_text(11.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(13.))
                            .text_color(rgb(theme::colors().faint))
                            .child(detail),
                    ),
            )
            .when_some(right, |header, right| header.child(right))
    }

    fn footer(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .pt(px(2.))
            .child(ui::icon("info", 10., theme::colors().faint))
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .line_height(theme::ui_text(13.))
                    .text_color(rgb(theme::colors().faint))
                    .child(tr!(
                        "统计基于当前内存中的书库数据实时计算；双链数量按笔记中的 wikilink 去重后统计，点击散点或排行可打开条目。",
                        "Computed live from the in-memory library. Backlinks are deduplicated wikilinks; click a point or row to open the paper."
                    )),
            )
    }
}

impl Render for LibraryStatsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .id("library-stats-page")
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
                    .max_w(px(1480.))
                    .flex_shrink_0()
                    .p(px(26.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.header(cx))
                    .child(self.kpi_strip())
                    .child(self.coverage_and_reading())
                    .child(self.timeline_card())
                    .child(self.tag_and_author_row())
                    .child(self.heatmap_card())
                    .child(self.scatter_and_leaders(cx))
                    .child(self.footer()),
            )
    }
}

impl EventEmitter<LibraryStatsEvent> for LibraryStatsPage {}

#[derive(Clone, Debug, Default)]
struct StatsData {
    total_items: usize,
    scope_items: usize,
    pdf_count: usize,
    note_count: usize,
    note_chars: usize,
    linked_count: usize,
    link_count: usize,
    db_relations: usize,
    tag_total: usize,
    author_total: usize,
    metadata_count: usize,
    coverage_score: usize,
    coverage: Vec<CoverageRow>,
    status_slices: Vec<StatusSlice>,
    timeline: Vec<TimelineBucket>,
    timeline_max: usize,
    timeline_cumulative_max: usize,
    tags: Vec<RankItem>,
    authors: Vec<RankItem>,
    heatmap: Vec<HeatRow>,
    heatmap_max: usize,
    scatter: Vec<ScatterPoint>,
    scatter_median_x: f32,
    scatter_median_y: f32,
    median_note_chars: usize,
    median_links: usize,
    note_buckets: [usize; 5],
    leaders: Vec<Leader>,
}

#[derive(Clone, Debug)]
struct CoverageRow {
    label: &'static str,
    count: usize,
    color: u32,
}

#[derive(Clone, Debug)]
struct StatusSlice {
    label: &'static str,
    count: usize,
    color: u32,
}

#[derive(Clone, Debug)]
struct TimelineBucket {
    label: String,
    count: usize,
    cumulative: usize,
    width: i32,
}

#[derive(Clone, Debug)]
struct RankItem {
    name: String,
    count: usize,
    color: u32,
}

#[derive(Clone, Debug)]
struct HeatRow {
    tag: String,
    cells: Vec<usize>,
}

#[derive(Clone, Debug)]
struct ScatterPoint {
    item_id: i64,
    title: String,
    year: String,
    note_chars: usize,
    links: usize,
    x: f32,
    y: f32,
    color: u32,
}

#[derive(Clone, Debug)]
struct Leader {
    item_id: i64,
    title: String,
    note_chars: usize,
    links: usize,
    score: f32,
}

impl StatsData {
    fn build(library: &Library, scope: StatsScope) -> Self {
        let total_items = library.items.len();
        let filtered: Vec<&Item> = library
            .items
            .iter()
            .filter(|item| scope.matches(item))
            .collect();
        let filtered_ids: HashSet<i64> = filtered.iter().map(|item| item.id).collect();
        let key_to_id: HashMap<String, i64> = library
            .items
            .iter()
            .map(|item| (item.key.to_lowercase(), item.id))
            .collect();
        let (all_pairs, adjacency) = collect_links(&library.items, &key_to_id);
        let link_count = all_pairs
            .iter()
            .filter(|(left, right)| filtered_ids.contains(left) && filtered_ids.contains(right))
            .count();

        let mut pdf_count = 0;
        let mut note_count = 0;
        let mut note_chars_total = 0;
        let mut abstract_count = 0;
        let mut doi_count = 0;
        let mut tag_count = 0;
        let mut author_count = 0;
        let mut linked_count = 0;
        let mut metadata_count = 0;
        let mut db_relations = 0;
        let mut year_counts: BTreeMap<i32, usize> = BTreeMap::new();
        let mut tag_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut author_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut status_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut scatter = Vec::new();
        let mut note_lengths = Vec::new();
        let mut link_counts = Vec::new();
        let mut leaders = Vec::new();

        for item in &filtered {
            let chars = note_chars(item);
            let links = adjacency
                .get(&item.id)
                .map(|targets| {
                    targets
                        .iter()
                        .filter(|target| filtered_ids.contains(target))
                        .count()
                })
                .unwrap_or(0);
            let has_pdf = item.attachments.iter().any(|attachment| is_pdf(attachment));
            let has_note = has_notes(item);
            let has_abstract = !item.abstract_note.trim().is_empty();
            let has_doi = !item.doi.trim().is_empty();
            let has_author = !item.creators.is_empty();
            let has_tags = !item.tags.is_empty();
            let has_links = links > 0 || !item.relations.is_empty();
            if has_pdf {
                pdf_count += 1;
            }
            if has_note {
                note_count += 1;
            }
            note_chars_total += chars;
            note_lengths.push(chars);
            link_counts.push(links);
            if has_abstract {
                abstract_count += 1;
            }
            if has_doi {
                doi_count += 1;
            }
            if has_tags {
                tag_count += 1;
            }
            if has_author {
                author_count += 1;
            }
            if has_links {
                linked_count += 1;
            }
            if has_abstract && has_author && has_tags {
                metadata_count += 1;
            }
            db_relations += item.relations.len();
            if let Some(year) = item.year {
                *year_counts.entry(year).or_default() += 1;
            }
            for tag in &item.tags {
                *tag_counts.entry(tag.clone()).or_default() += 1;
            }
            for author in item.authors() {
                *author_counts.entry(author.display_name()).or_default() += 1;
            }
            *status_counts.entry(status_key(&item.status)).or_default() += 1;
            if chars > 0 || links > 0 {
                scatter.push((item, chars, links));
            }
            let score = chars as f32 + links as f32 * 900.0 + item.relations.len() as f32 * 450.0;
            leaders.push(Leader {
                item_id: item.id,
                title: item.title.clone(),
                note_chars: chars,
                links,
                score,
            });
        }

        note_lengths.sort_unstable();
        link_counts.sort_unstable();
        let median_note_chars = median(&note_lengths);
        let median_links = median(&link_counts);
        let coverage = vec![
            CoverageRow {
                label: tr!("PDF 附件", "PDF attachment"),
                count: pdf_count,
                color: theme::colors().green,
            },
            CoverageRow {
                label: tr!("Markdown 笔记", "Markdown note"),
                count: note_count,
                color: theme::colors().purple,
            },
            CoverageRow {
                label: tr!("摘要", "Abstract"),
                count: abstract_count,
                color: theme::colors().accent,
            },
            CoverageRow {
                label: "DOI",
                count: doi_count,
                color: theme::colors().cyan,
            },
            CoverageRow {
                label: tr!("标签", "Tags"),
                count: tag_count,
                color: theme::colors().orange,
            },
            CoverageRow {
                label: tr!("作者", "Authors"),
                count: author_count,
                color: theme::colors().yellow,
            },
            CoverageRow {
                label: tr!("双链 / 关系", "Links / relations"),
                count: linked_count,
                color: theme::colors().red,
            },
        ];
        let coverage_score = if filtered.is_empty() {
            0
        } else {
            (coverage
                .iter()
                .map(|row| row.count as f32 / filtered.len() as f32)
                .sum::<f32>()
                / coverage.len() as f32
                * 100.0)
                .round() as usize
        };

        let mut status_slices = Vec::new();
        for key in ["to_read", "reading", "read", "important", "archived", ""] {
            status_slices.push(StatusSlice {
                label: status_label(key),
                count: status_counts.get(key).copied().unwrap_or(0),
                color: status_color(key),
            });
        }

        let (timeline, timeline_max, timeline_cumulative_max) = build_timeline(&year_counts);
        let tag_total = tag_counts.len();
        let author_total = author_counts.len();
        let mut tags = rank_items(tag_counts, 12);
        let mut authors = rank_items(author_counts, 10);
        assign_colors(&mut tags, 0);
        assign_colors(&mut authors, 3);
        let heatmap = build_heatmap(&tags, &filtered, &timeline);
        let heatmap_max = heatmap
            .iter()
            .flat_map(|row| row.cells.iter().copied())
            .max()
            .unwrap_or(0);

        let max_notes = note_lengths.last().copied().unwrap_or(0).max(1) as f32;
        let max_links = link_counts.last().copied().unwrap_or(0).max(1) as f32;
        let mut scatter_points = Vec::new();
        for (index, (item, chars, links)) in scatter.into_iter().enumerate() {
            let jitter_x = ((index % 5) as f32 - 2.0) * 0.006;
            let jitter_y = ((item.id % 7) as f32 - 3.0) * 0.004;
            let x = ((chars as f32 / max_notes).sqrt() + jitter_x).clamp(0.02, 0.98);
            let y = (links as f32 / max_links + jitter_y).clamp(0.02, 0.98);
            scatter_points.push(ScatterPoint {
                item_id: item.id,
                title: item.title.clone(),
                year: item.year_label(),
                note_chars: chars,
                links,
                x,
                y,
                color: status_color(status_key(&item.status)),
            });
        }
        let scatter_median_x = if max_notes <= 1.0 {
            0.5
        } else {
            (median_note_chars as f32 / max_notes).sqrt()
        };
        let scatter_median_y = if max_links <= 1.0 {
            0.0
        } else {
            median_links as f32 / max_links
        };

        leaders.sort_by(|left, right| right.score.total_cmp(&left.score));
        leaders.truncate(8);

        let note_buckets = note_histogram(&note_lengths);

        Self {
            total_items,
            scope_items: filtered.len(),
            pdf_count,
            note_count,
            note_chars: note_chars_total,
            linked_count,
            link_count,
            db_relations,
            tag_total,
            author_total,
            metadata_count,
            coverage_score,
            coverage,
            status_slices,
            timeline,
            timeline_max,
            timeline_cumulative_max,
            tags,
            authors,
            heatmap,
            heatmap_max,
            scatter: scatter_points,
            scatter_median_x,
            scatter_median_y,
            median_note_chars,
            median_links,
            note_buckets,
            leaders,
        }
    }
}

fn collect_links(
    items: &[Item],
    key_to_id: &HashMap<String, i64>,
) -> (HashSet<(i64, i64)>, HashMap<i64, HashSet<i64>>) {
    let mut pairs = HashSet::new();
    let mut adjacency: HashMap<i64, HashSet<i64>> = HashMap::new();
    for item in items {
        for note in &item.notes {
            for target in wikilinks(&note.text) {
                let Some(target_id) = resolve_target(&target, key_to_id) else {
                    continue;
                };
                if target_id == item.id {
                    continue;
                }
                pairs.insert((item.id.min(target_id), item.id.max(target_id)));
                adjacency.entry(item.id).or_default().insert(target_id);
            }
        }
    }
    (pairs, adjacency)
}

fn resolve_target(target: &str, key_to_id: &HashMap<String, i64>) -> Option<i64> {
    let normalized = target
        .trim()
        .trim_start_matches("./")
        .trim_end_matches(".md")
        .replace('\\', "/")
        .to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if let Some(rest) = normalized.strip_prefix("items/") {
        let key = rest.split('/').next().unwrap_or(rest);
        return key_to_id.get(key).copied();
    }
    key_to_id.get(&normalized).copied()
}

fn wikilinks(content: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else {
            break;
        };
        let inner = &rest[..end];
        rest = &rest[end + 2..];
        if inner.starts_with('[') || inner.contains("://") {
            continue;
        }
        let target = inner
            .split(['|', '#'])
            .next()
            .unwrap_or(inner)
            .trim()
            .to_string();
        if !target.is_empty() {
            links.push(target);
        }
    }
    links
}

fn is_pdf(attachment: &crate::data::model::Attachment) -> bool {
    attachment.content_type.contains("pdf")
        || attachment
            .path
            .as_ref()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

fn has_notes(item: &Item) -> bool {
    item.notes.iter().any(|note| !note.text.trim().is_empty()) || item.note_path.is_some()
}

fn note_chars(item: &Item) -> usize {
    item.notes
        .iter()
        .map(|note| note.text.chars().count())
        .sum()
}

fn status_key(status: &str) -> &'static str {
    match status {
        "to_read" => "to_read",
        "reading" => "reading",
        "read" => "read",
        "important" => "important",
        "archived" => "archived",
        _ => "",
    }
}

fn status_label(key: &str) -> &'static str {
    match key {
        "to_read" => tr!("待读", "To read"),
        "reading" => tr!("在读", "Reading"),
        "read" => tr!("已读", "Read"),
        "important" => tr!("重点", "Key"),
        "archived" => tr!("归档", "Archived"),
        _ => tr!("未标记", "Unmarked"),
    }
}

fn status_color(key: &str) -> u32 {
    match key {
        "to_read" => theme::colors().muted,
        "reading" => theme::colors().orange,
        "read" => theme::colors().green,
        "important" => theme::colors().accent,
        "archived" => theme::colors().faint,
        _ => theme::colors().yellow,
    }
}

fn build_timeline(year_counts: &BTreeMap<i32, usize>) -> (Vec<TimelineBucket>, usize, usize) {
    let Some((&min_year, _)) = year_counts.first_key_value() else {
        return (Vec::new(), 0, 0);
    };
    let Some((&max_year, _)) = year_counts.last_key_value() else {
        return (Vec::new(), 0, 0);
    };
    let span = max_year - min_year + 1;
    let bucket_width = if span > 20 { 5 } else { 1 };
    let mut buckets: Vec<TimelineBucket> = Vec::new();
    let mut start = min_year;
    while start <= max_year {
        let end = (start + bucket_width - 1).min(max_year);
        let count: usize = (start..=end)
            .map(|year| year_counts.get(&year).copied().unwrap_or(0))
            .sum();
        let label = if bucket_width == 1 {
            start.to_string()
        } else {
            format!("{start}–{:02}", end % 100)
        };
        buckets.push(TimelineBucket {
            label,
            count,
            cumulative: 0,
            width: bucket_width,
        });
        start += bucket_width;
    }
    let mut cumulative = 0;
    let mut max_count = 0;
    for bucket in &mut buckets {
        cumulative += bucket.count;
        bucket.cumulative = cumulative;
        max_count = max_count.max(bucket.count);
    }
    (buckets, max_count, cumulative)
}

fn rank_items(counts: BTreeMap<String, usize>, limit: usize) -> Vec<RankItem> {
    let mut items: Vec<RankItem> = counts
        .into_iter()
        .map(|(name, count)| RankItem {
            name,
            count,
            color: theme::colors().accent,
        })
        .collect();
    items.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    items.truncate(limit);
    items
}

fn assign_colors(items: &mut [RankItem], offset: usize) {
    for (index, item) in items.iter_mut().enumerate() {
        item.color = chart_color(index + offset);
    }
}

fn build_heatmap(tags: &[RankItem], items: &[&Item], timeline: &[TimelineBucket]) -> Vec<HeatRow> {
    if tags.is_empty() || timeline.is_empty() {
        return Vec::new();
    }
    let bucket_width = timeline.first().map(|bucket| bucket.width).unwrap_or(1);
    let start_year = timeline_start(timeline);
    let mut rows = Vec::new();
    for tag in tags.iter().take(8) {
        let mut cells = vec![0; timeline.len()];
        for item in items {
            if !item.tags.iter().any(|name| name == &tag.name) {
                continue;
            }
            let Some(year) = item.year else {
                continue;
            };
            let index = ((year - start_year) / bucket_width).max(0) as usize;
            let last = cells.len().saturating_sub(1);
            if let Some(cell) = cells.get_mut(index.min(last)) {
                *cell += 1;
            }
        }
        rows.push(HeatRow {
            tag: tag.name.clone(),
            cells,
        });
    }
    rows
}

fn timeline_start(timeline: &[TimelineBucket]) -> i32 {
    timeline
        .first()
        .and_then(|bucket| bucket.label.split('–').next())
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(0)
}

fn note_histogram(lengths: &[usize]) -> [usize; 5] {
    let mut buckets = [0; 5];
    for length in lengths {
        let index = match *length {
            0..=500 => 0,
            501..=1500 => 1,
            1501..=3000 => 2,
            3001..=6000 => 3,
            _ => 4,
        };
        buckets[index] += 1;
    }
    buckets
}

fn median(values: &[usize]) -> usize {
    if values.is_empty() {
        return 0;
    }
    values[values.len() / 2]
}

fn chart_color(index: usize) -> u32 {
    const COLORS: [fn() -> u32; 7] = [
        || theme::colors().accent,
        || theme::colors().purple,
        || theme::colors().cyan,
        || theme::colors().orange,
        || theme::colors().green,
        || theme::colors().yellow,
        || theme::colors().red,
    ];
    COLORS[index % COLORS.len()]()
}

fn percent(count: usize, total: usize) -> usize {
    if total == 0 {
        0
    } else {
        (count as f32 / total as f32 * 100.0).round() as usize
    }
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|part| part.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

fn format_count(value: usize) -> String {
    let mut output = String::new();
    let digits = value.to_string();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            output.push(',');
        }
        output.push(character);
    }
    output
}

fn format_compact(value: usize) -> String {
    if value >= 1_000_000 {
        format!("{:.1}M", value as f32 / 1_000_000.0)
    } else if value >= 10_000 {
        format!("{:.1}k", value as f32 / 1_000.0)
    } else {
        format_count(value)
    }
}

fn progress_bar(ratio: f32, color: u32, height: f32) -> Div {
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(rgb(theme::colors().panel_alt))
        .child(
            div()
                .h_full()
                .w(relative(ratio.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(rgb(color)),
        )
}

fn legend_dot(color: u32, label: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
        .child(
            div()
                .text_size(theme::ui_text(8.5))
                .text_color(rgb(theme::colors().faint))
                .child(label),
        )
}

fn empty_state(message: &'static str) -> Div {
    div()
        .h(px(110.))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(rgb(theme::colors().panel_alt))
        .text_size(theme::ui_text(9.5))
        .text_color(rgb(theme::colors().faint))
        .child(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_switches_to_five_year_buckets_for_long_spans() {
        let counts = BTreeMap::from([(2000, 1), (2004, 2), (2024, 3)]);
        let (buckets, max, total) = build_timeline(&counts);
        assert_eq!(buckets.len(), 5);
        assert_eq!(buckets[0].label, "2000–04");
        assert_eq!(buckets[0].count, 3);
        assert_eq!(max, 3);
        assert_eq!(total, 6);
    }

    #[test]
    fn wikilinks_resolve_item_paths_and_aliases() {
        let keys = HashMap::from([("paper-a".to_string(), 1), ("paper-b".to_string(), 2)]);
        assert_eq!(resolve_target("items/paper-a/notes|Alias", &keys), Some(1));
        assert_eq!(resolve_target("paper-b.md", &keys), Some(2));
        assert_eq!(resolve_target("missing", &keys), None);
    }

    #[test]
    fn counts_and_histograms_are_stable() {
        assert_eq!(format_count(1234567), "1,234,567");
        assert_eq!(
            note_histogram(&[0, 400, 900, 2000, 5000, 7000]),
            [2, 1, 1, 1, 1]
        );
        assert_eq!(percent(3, 8), 38);
    }
}
