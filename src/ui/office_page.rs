//! Read-only previews for Word, Excel and PowerPoint files.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, ElementId, Font, FontStyle, FontWeight, Hsla, IntoElement, Render,
    StrikethroughStyle, StyledText, TextAlign, TextRun, UnderlineStyle, Window, div, prelude::*,
    px, rgb,
};

use crate::{
    i18n::tr,
    office::{self, Align, Block, OfficeDoc, Paragraph, ParagraphKind, Slide, WordDoc},
    theme, ui,
};

const WORD_ROWS_PER_SHEET: usize = 200;
const WORD_COLS_PER_SHEET: usize = 30;
const SLIDE_WIDTH: f32 = 960.0;

pub struct OfficePage {
    path: PathBuf,
    doc: Result<OfficeDoc, String>,
    active_sheet: usize,
}

impl OfficePage {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let doc = office::load(&path);
        let _ = cx;
        Self {
            path,
            doc,
            active_sheet: 0,
        }
    }
}

impl Render for OfficePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let body: AnyElement = match &self.doc {
            Ok(OfficeDoc::Word(document)) => render_word(document),
            Ok(OfficeDoc::Sheet(workbook)) => {
                let active = self.active_sheet.min(workbook.sheets.len() - 1);
                render_workbook(workbook, active, cx)
            }
            Ok(OfficeDoc::Slides(deck)) => render_deck(deck),
            Err(error) => self.render_error(error, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .bg(rgb(theme::colors().panel))
            .child(header)
            .child(body)
    }
}

impl OfficePage {
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let extension = self
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let (icon, color, label) = office_icon(&extension);
        let name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("document")
            .to_string();
        let path = self.path.clone();
        div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px(px(12.))
            .border_b_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .child(ui::icon(icon, 13., color))
            .child(
                div()
                    .max_w(px(360.))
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
                    .child(label),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::ui_text(8.5))
                    .font_family(theme::MONO)
                    .text_color(rgb(theme::colors().faint))
                    .max_w(px(420.))
                    .truncate()
                    .child(self.path.display().to_string()),
            )
            .child(
                div()
                    .id("office-open-system")
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(9.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .bg(rgb(theme::colors().elevated))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.open_with_system(&path);
                    }))
                    .child(ui::icon("external-link", 11., theme::colors().muted))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("用系统应用打开", "Open externally")),
                    ),
            )
            .into_any_element()
    }

    fn render_error(&self, error: &str, cx: &mut Context<Self>) -> AnyElement {
        let path = self.path.clone();
        div()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(theme::colors().panel_alt))
            .child(
                div()
                    .w(px(520.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p(px(24.))
                    .bg(rgb(theme::colors().elevated))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .rounded(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::icon("info", 16., theme::colors().orange))
                            .child(
                                div()
                                    .text_size(theme::ui_text(13.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(tr!("无法预览这个文件", "Cannot preview this file")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().text))
                            .child(error.to_string()),
                    )
                    .child(
                        div()
                            .id("office-error-open-system")
                            .h(px(30.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .rounded_sm()
                            .bg(rgb(theme::colors().accent))
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.open_with_system(&path);
                            }))
                            .child(ui::icon("external-link", 12., 0xffffff))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.5))
                                    .text_color(rgb(0xffffff))
                                    .child(tr!("用系统默认应用打开", "Open with the system app")),
                            ),
                    ),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Word
// ---------------------------------------------------------------------------

fn render_word(document: &WordDoc) -> AnyElement {
    let blocks = document
        .blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(paragraph) => word_paragraph(paragraph),
            Block::Table(table) => word_table(table),
        })
        .collect::<Vec<_>>();
    div()
        .id("office-word-scroll")
        .flex_1()
        .min_h(px(0.))
        .overflow_y_scroll()
        .bg(rgb(theme::colors().panel_alt))
        .child(
            div()
                .w_full()
                .flex()
                .justify_center()
                .px(px(24.))
                .py(px(24.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(780.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .px(px(58.))
                        .py(px(52.))
                        .bg(rgb(0xFFFFFF))
                        .border_1()
                        .border_color(rgb(theme::colors().border_soft))
                        .shadow_lg()
                        .children(blocks),
                ),
        )
        .into_any_element()
}

fn word_paragraph(paragraph: &Paragraph) -> AnyElement {
    let (size, line, weight, color, top) = match paragraph.kind {
        ParagraphKind::Title => (26.0, 1.35, FontWeight::BOLD, 0x111827, 0.0),
        ParagraphKind::Subtitle => (15.0, 1.5, FontWeight::MEDIUM, 0x6B7280, 2.0),
        ParagraphKind::Heading(1) => (22.0, 1.4, FontWeight::BOLD, 0x111827, 18.0),
        ParagraphKind::Heading(2) => (17.0, 1.4, FontWeight::BOLD, 0x111827, 14.0),
        ParagraphKind::Heading(3) => (15.0, 1.45, FontWeight::SEMIBOLD, 0x111827, 10.0),
        ParagraphKind::Heading(4) => (13.5, 1.5, FontWeight::SEMIBOLD, 0x1F2937, 8.0),
        ParagraphKind::Heading(_) => (12.0, 1.5, FontWeight::SEMIBOLD, 0x1F2937, 6.0),
        ParagraphKind::Normal => (11.0, 1.72, FontWeight::NORMAL, 0x24292F, 0.0),
    };
    let mut text = String::new();
    let mut runs = Vec::new();
    let base_font = Font {
        weight,
        style: if paragraph.kind == ParagraphKind::Subtitle {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..theme::sans_font()
    };
    let base_color: Hsla = rgb(color).into();
    if let Some(marker) = &paragraph.list_marker {
        if !marker.is_empty() {
            push_styled_run(
                &mut text,
                &mut runs,
                &format!("{marker}  "),
                base_font.clone(),
                base_color,
                false,
                false,
            );
        }
    } else if paragraph.list_level.is_some() {
        push_styled_run(
            &mut text,
            &mut runs,
            "•  ",
            base_font.clone(),
            base_color,
            false,
            false,
        );
    }
    for run in &paragraph.runs {
        let mut font = base_font.clone();
        if paragraph.kind == ParagraphKind::Normal {
            if run.bold {
                font.weight = FontWeight::SEMIBOLD;
            }
            if run.italic {
                font.style = FontStyle::Italic;
            }
        }
        let color = run
            .color
            .and_then(hex_color)
            .map(Hsla::from)
            .unwrap_or(base_color);
        push_styled_run(
            &mut text,
            &mut runs,
            &run.text,
            font,
            color,
            run.underline,
            run.strike,
        );
    }
    if text.trim().is_empty() {
        return div().h(px(10.)).into_any_element();
    }
    let indent = paragraph
        .list_level
        .map(|level| 18.0 * (level as f32 + 0.5))
        .unwrap_or(0.0);
    div()
        .w_full()
        .pl(px(indent))
        .mt(px(top))
        .mb(px((paragraph.space_after * 1.333).max(2.0)))
        .text_size(px(size))
        .line_height(px(size * line))
        .text_align(text_align(paragraph.align))
        .text_color(base_color)
        .child(StyledText::new(text).with_runs(runs))
        .into_any_element()
}

fn word_table(table: &office::Table) -> AnyElement {
    let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let rows = table
        .rows
        .iter()
        .enumerate()
        .map(|(row_index, row)| {
            let cells = (0..columns)
                .map(|column| {
                    let text = row.get(column).cloned().unwrap_or_default();
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(px(7.))
                        .py(px(5.))
                        .border_r_1()
                        .border_color(rgb(0xD6D9DE))
                        .when(row_index == 0, |cell| cell.bg(rgb(0xF3F4F6)))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(16.))
                                .text_color(rgb(0x24292F))
                                .when(row_index == 0, |text| {
                                    text.font_weight(FontWeight::SEMIBOLD)
                                })
                                .child(text),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            div()
                .flex()
                .w_full()
                .border_b_1()
                .border_color(rgb(0xD6D9DE))
                .children(cells)
                .into_any_element()
        })
        .collect::<Vec<_>>();
    div()
        .w_full()
        .my(px(8.))
        .border_1()
        .border_color(rgb(0xD6D9DE))
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Excel
// ---------------------------------------------------------------------------

fn render_workbook(
    workbook: &office::Workbook,
    active: usize,
    cx: &mut Context<OfficePage>,
) -> AnyElement {
    if workbook.sheets.is_empty() {
        return div().into_any_element();
    }
    let sheet = &workbook.sheets[active];
    let mut tabs = div()
        .h(px(30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .px(px(8.))
        .border_b_1()
        .border_color(rgb(theme::colors().border))
        .bg(rgb(theme::colors().panel));
    for (index, candidate) in workbook.sheets.iter().enumerate() {
        let selected = index == active;
        tabs = tabs.child(
            div()
                .id(ElementId::named_usize("office-sheet-tab", index))
                .h(px(22.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded_sm()
                .cursor_pointer()
                .when(selected, |tab| {
                    tab.bg(rgb(theme::colors().selection))
                        .text_color(rgb(theme::colors().accent))
                })
                .when(!selected, |tab| {
                    tab.hover(|style| style.bg(rgb(theme::colors().hover)))
                        .text_color(rgb(theme::colors().muted))
                })
                .text_size(theme::ui_text(10.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_sheet = index;
                    cx.notify();
                }))
                .child(candidate.name.clone()),
        );
    }
    let trunctated = sheet.truncated
        || sheet.rows.len() > WORD_ROWS_PER_SHEET
        || sheet
            .rows
            .iter()
            .any(|row| row.cells.len() > WORD_COLS_PER_SHEET);
    let mut notice = None;
    if trunctated {
        notice = Some(
            div()
                .h(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(10.))
                .border_b_1()
                .border_color(rgb(theme::colors().border_soft))
                .bg(rgb(theme::colors().warning_bg))
                .text_size(theme::ui_text(9.5))
                .text_color(rgb(theme::colors().text))
                .child(tr!(
                    "仅预览前 200 行 × 30 列，完整内容请用系统应用打开。",
                    "Showing the first 200 rows × 30 columns. Open externally for the full sheet."
                )),
        );
    }
    let mut container = div().flex().flex_col().flex_1().min_h(px(0.)).child(tabs);
    if let Some(notice) = notice {
        container = container.child(notice);
    }
    container
        .child(
            div()
                .id("office-sheet-scroll")
                .flex_1()
                .min_h(px(0.))
                .overflow_scroll()
                .bg(rgb(0xFFFFFF))
                .child(sheet_grid(sheet)),
        )
        .into_any_element()
}

fn sheet_grid(sheet: &office::Sheet) -> AnyElement {
    let columns = sheet
        .rows
        .iter()
        .map(|row| row.cells.len())
        .max()
        .unwrap_or(0)
        .min(WORD_COLS_PER_SHEET);
    let rows = sheet.rows.len().min(WORD_ROWS_PER_SHEET);
    if columns == 0 || rows == 0 {
        return div()
            .p(px(20.))
            .text_size(theme::ui_text(11.))
            .text_color(rgb(theme::colors().muted))
            .child(tr!("这个工作表是空的。", "This sheet is empty."))
            .into_any_element();
    }
    let mut widths = Vec::with_capacity(columns);
    for column in 0..columns {
        widths.push(sheet.col_widths.get(column).copied().unwrap_or(88.0));
    }
    let total: f32 = widths.iter().sum::<f32>() + 46.0;
    let mut header = div()
        .flex()
        .flex_shrink_0()
        .h(px(24.))
        .bg(rgb(0xF3F4F6))
        .border_b_1()
        .border_color(rgb(0xD6D9DE))
        .child(
            div()
                .w(px(46.))
                .h_full()
                .flex_shrink_0()
                .border_r_1()
                .border_color(rgb(0xD6D9DE)),
        );
    for (column, width) in widths.iter().enumerate() {
        header = header.child(
            div()
                .w(px(*width))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .border_r_1()
                .border_color(rgb(0xD6D9DE))
                .text_size(px(9.))
                .text_color(rgb(0x6B7280))
                .child(office::column_label(column)),
        );
    }
    let mut body = div().flex().flex_col();
    for (row_index, row) in sheet.rows.iter().take(rows).enumerate() {
        let mut line = div()
            .flex()
            .h(px(row.height))
            .border_b_1()
            .border_color(rgb(0xE5E7EB))
            .when(row_index % 2 == 1, |line| line.bg(rgb(0xFAFBFC)))
            .child(
                div()
                    .w(px(46.))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(6.))
                    .border_r_1()
                    .border_color(rgb(0xD6D9DE))
                    .bg(rgb(0xF3F4F6))
                    .text_size(px(9.))
                    .text_color(rgb(0x9CA3AF))
                    .child((row_index + 1).to_string()),
            );
        let mut column = 0;
        while column < columns {
            let Some(cell) = row.cells.get(column) else {
                let width = widths[column];
                line = line.child(sheet_cell("", width, row.height, false, Align::Left));
                column += 1;
                continue;
            };
            if cell.covered {
                let width = widths[column];
                line = line.child(sheet_cell("", width, row.height, false, Align::Left));
                column += 1;
                continue;
            }
            let span = cell.colspan.clamp(1, columns - column);
            let width: f32 = widths[column..column + span].iter().sum();
            line = line.child(sheet_cell(
                &cell.text, width, row.height, cell.bold, cell.align,
            ));
            column += span;
        }
        body = body.child(line);
    }
    div()
        .w(px(total))
        .flex()
        .flex_col()
        .child(header)
        .child(body)
        .into_any_element()
}

fn sheet_cell(text: &str, width: f32, height: f32, bold: bool, align: Align) -> AnyElement {
    let mut cell = div()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .border_r_1()
        .border_color(rgb(0xE5E7EB))
        .px(px(5.))
        .flex()
        .items_center();
    cell = match align {
        Align::Center => cell.justify_center(),
        Align::Right => cell.justify_end(),
        _ => cell,
    };
    cell.text_size(px(10.5))
        .text_color(rgb(0x1F2937))
        .when(bold, |cell| cell.font_weight(FontWeight::SEMIBOLD))
        .child(
            div()
                .max_w(px((width - 10.).max(8.)))
                .min_h(px(height))
                .flex()
                .items_center()
                .truncate()
                .child(text.to_string()),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// PowerPoint
// ---------------------------------------------------------------------------

fn render_deck(deck: &office::Deck) -> AnyElement {
    let slides = deck
        .slides
        .iter()
        .enumerate()
        .map(|(index, slide)| slide_card(index, slide))
        .collect::<Vec<_>>();
    div()
        .id("office-slide-scroll")
        .flex_1()
        .min_h(px(0.))
        .overflow_scroll()
        .bg(rgb(theme::colors().panel_alt))
        .child(
            div()
                .w_full()
                .min_w(px(SLIDE_WIDTH + 48.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(22.))
                .px(px(24.))
                .py(px(22.))
                .children(slides),
        )
        .into_any_element()
}

fn slide_card(index: usize, slide: &Slide) -> AnyElement {
    let title = if slide.title.trim().is_empty() {
        tr!("幻灯片", "Slide").to_string()
    } else {
        slide.title.clone()
    };
    let shapes = slide.shapes.iter().map(slide_shape).collect::<Vec<_>>();
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .w(px(SLIDE_WIDTH))
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::ui_text(9.5))
                .text_color(rgb(theme::colors().muted))
                .child(format!("{} {}", index + 1, title)),
        )
        .child(
            div()
                .w(px(SLIDE_WIDTH))
                .h(px(SLIDE_WIDTH * 9.0 / 16.0))
                .relative()
                .overflow_hidden()
                .bg(rgb(0xFFFFFF))
                .border_1()
                .border_color(rgb(theme::colors().border_soft))
                .shadow_lg()
                .children(shapes),
        )
        .into_any_element()
}

fn slide_shape(shape: &office::Shape) -> AnyElement {
    let width = SLIDE_WIDTH * shape.w.max(0.001);
    let height = SLIDE_WIDTH * 9.0 / 16.0 * shape.h.max(0.001);
    let left = (SLIDE_WIDTH * shape.x).clamp(-SLIDE_WIDTH, SLIDE_WIDTH);
    let top = ((SLIDE_WIDTH * 9.0 / 16.0) * shape.y)
        .clamp(-SLIDE_WIDTH * 9.0 / 16.0, SLIDE_WIDTH * 9.0 / 16.0);
    let font_scale = SLIDE_WIDTH / 1280.0;
    let paragraphs = shape
        .paragraphs
        .iter()
        .map(|paragraph| {
            let size = paragraph
                .size_pt
                .unwrap_or(if shape.title { 28.0 } else { 16.0 });
            let mut text = String::new();
            let mut runs = Vec::new();
            let base_font = theme::sans_font();
            let base_color: Hsla = rgb(0x1F2937).into();
            if paragraph.bullet {
                push_styled_run(
                    &mut text,
                    &mut runs,
                    "•  ",
                    base_font.clone(),
                    base_color,
                    false,
                    false,
                );
            }
            for run in &paragraph.runs {
                let mut font = base_font.clone();
                if run.bold {
                    font.weight = FontWeight::SEMIBOLD;
                }
                if run.italic {
                    font.style = FontStyle::Italic;
                }
                let color = run
                    .color
                    .and_then(hex_color)
                    .map(Hsla::from)
                    .unwrap_or(base_color);
                push_styled_run(
                    &mut text,
                    &mut runs,
                    &run.text,
                    font,
                    color,
                    run.underline,
                    run.strike,
                );
            }
            if text.trim().is_empty() {
                return div().into_any_element();
            }
            let indent = paragraph.level as f32 * 16.0 + if paragraph.bullet { 4.0 } else { 0.0 };
            div()
                .pl(px(indent))
                .mb(px(3.))
                .text_size(px((size * font_scale).max(6.0)))
                .line_height(px((size * font_scale * 1.35).max(8.0)))
                .text_align(text_align(paragraph.align))
                .text_color(base_color)
                .child(StyledText::new(text).with_runs(runs))
                .into_any_element()
        })
        .collect::<Vec<_>>();
    let mut element = div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .p(px(7.))
        .flex()
        .flex_col()
        .when(shape.center, |element| element.justify_center());
    if let Some(fill) = shape.fill.and_then(hex_color) {
        element = element.bg(fill);
    }
    element.children(paragraphs).into_any_element()
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn office_icon(extension: &str) -> (&'static str, u32, &'static str) {
    match extension {
        "docx" | "docm" => ("file-text", theme::colors().accent, "DOCX"),
        "xlsx" | "xlsm" => ("table", theme::colors().green, "XLSX"),
        "pptx" | "pptm" => ("columns", theme::colors().orange, "PPTX"),
        "doc" => ("file-text", theme::colors().accent, "DOC"),
        "xls" => ("table", theme::colors().green, "XLS"),
        "ppt" => ("columns", theme::colors().orange, "PPT"),
        _ => ("file", theme::colors().muted, "FILE"),
    }
}

#[allow(clippy::too_many_arguments)]
fn push_styled_run(
    text: &mut String,
    runs: &mut Vec<TextRun>,
    content: &str,
    font: Font,
    color: Hsla,
    underline: bool,
    strike: bool,
) {
    if content.is_empty() {
        return;
    }
    text.push_str(content);
    runs.push(TextRun {
        len: content.len(),
        font,
        color,
        background_color: None,
        underline: underline.then_some(UnderlineStyle {
            thickness: px(1.),
            color: None,
            wavy: false,
        }),
        strikethrough: strike.then_some(StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
    });
}

fn text_align(align: Align) -> TextAlign {
    match align {
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
        _ => TextAlign::Left,
    }
}

fn hex_color(value: u32) -> Option<gpui::Rgba> {
    Some(gpui::Rgba {
        r: ((value >> 16) & 0xff) as f32 / 255.0,
        g: ((value >> 8) & 0xff) as f32 / 255.0,
        b: (value & 0xff) as f32 / 255.0,
        a: 1.0,
    })
}
