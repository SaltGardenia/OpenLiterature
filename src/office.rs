//! Read-only preview support for common office documents.
//!
//! Word, Excel and PowerPoint files are ZIP containers of OOXML parts. Rather
//! than shelling out to an office suite, we parse the small subset of the
//! format needed for a faithful reading view: document blocks for `.docx`,
//! sheet grids for `.xlsx`, and positioned shapes for `.pptx`.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

use zip::ZipArchive;

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAX_SHEET_ROWS: usize = 400;
const MAX_SHEET_COLS: usize = 40;

/// A parsed office document ready for rendering.
#[derive(Clone, Debug)]
pub enum OfficeDoc {
    Word(WordDoc),
    Sheet(Workbook),
    Slides(Deck),
}

impl OfficeDoc {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Word(_) => "WORD",
            Self::Sheet(_) => "EXCEL",
            Self::Slides(_) => "SLIDES",
        }
    }
}

/// Load an office document. Legacy binary formats are reported as unsupported
/// so the UI can offer the system application instead.
pub fn load(path: &Path) -> Result<OfficeDoc, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "docx" | "docm" => parse_docx(path),
        "xlsx" | "xlsm" => parse_xlsx(path),
        "pptx" | "pptm" => parse_pptx(path),
        "doc" | "xls" | "ppt" => Err(format!(
            ".{extension} 是旧版二进制格式，暂不支持内嵌预览。请用系统应用打开，或另存为 .{extension}x 后重试。"
        )),
        _ => Err(format!("不支持预览 .{extension} 文件。")),
    }
}

// ---------------------------------------------------------------------------
// Word
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct WordDoc {
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
}

#[derive(Clone, Debug, Default)]
pub struct Paragraph {
    pub kind: ParagraphKind,
    pub runs: Vec<StyledRun>,
    pub align: Align,
    pub list_level: Option<u8>,
    pub list_marker: Option<String>,
    list_id: Option<u32>,
    /// Space after the paragraph, in points.
    pub space_after: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParagraphKind {
    #[default]
    Normal,
    Title,
    Subtitle,
    Heading(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, Default)]
pub struct StyledRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
}

fn parse_docx(path: &Path) -> Result<OfficeDoc, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    let mut archive = open_zip(bytes)?;
    let document_xml = read_part(&mut archive, "word/document.xml")
        .ok_or_else(|| "文件中缺少 word/document.xml".to_string())?;
    let styles = read_part(&mut archive, "word/styles.xml")
        .map(|xml| docx_styles(&xml))
        .unwrap_or_default();
    let numbering = read_part(&mut archive, "word/numbering.xml")
        .map(|xml| docx_numbering(&xml))
        .unwrap_or_default();
    let document = roxmltree::Document::parse(&document_xml)
        .map_err(|error| format!("解析 document.xml 失败：{error}"))?;
    let body = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "body")
        .ok_or_else(|| "document.xml 缺少 body".to_string())?;
    let mut blocks = Vec::new();
    collect_docx_blocks(body, &styles, &mut blocks);
    apply_docx_numbering(&mut blocks, &numbering);
    if blocks.is_empty() {
        return Err("文档内容为空。".to_string());
    }
    Ok(OfficeDoc::Word(WordDoc { blocks }))
}

fn collect_docx_blocks(container: roxmltree::Node, styles: &DocxStyles, blocks: &mut Vec<Block>) {
    for child in container.children().filter(|node| node.is_element()) {
        match child.tag_name().name() {
            "p" => blocks.push(Block::Paragraph(parse_docx_paragraph(child, styles))),
            "tbl" => blocks.push(Block::Table(parse_docx_table(child))),
            "sdt" => {
                if let Some(content) = child
                    .children()
                    .find(|node| node.is_element() && node.tag_name().name() == "sdtContent")
                {
                    collect_docx_blocks(content, styles, blocks);
                }
            }
            _ => {}
        }
    }
}

fn parse_docx_paragraph(paragraph: roxmltree::Node, styles: &DocxStyles) -> Paragraph {
    let mut result = Paragraph {
        space_after: 6.0,
        ..Default::default()
    };
    let mut style_id: Option<&str> = None;
    if let Some(props) = child(paragraph, "pPr") {
        if let Some(style) = child(props, "pStyle").and_then(|node| attr(node, "val")) {
            style_id = Some(style);
            let normalized = style.to_ascii_lowercase();
            if normalized == "title" {
                result.kind = ParagraphKind::Title;
            } else if normalized == "subtitle" {
                result.kind = ParagraphKind::Subtitle;
            } else if let Some(kind) = styles.headings.get(style) {
                result.kind = *kind;
            } else if normalized.starts_with("heading") {
                let level = normalized
                    .trim_start_matches("heading")
                    .parse::<u8>()
                    .unwrap_or(1);
                result.kind = ParagraphKind::Heading(level.clamp(1, 6));
            }
        }
        if result.kind == ParagraphKind::Normal
            && let Some(level) = child(props, "outlineLvl").and_then(|node| attr(node, "val"))
            && let Ok(level) = level.parse::<u8>()
            && level < 6
        {
            result.kind = ParagraphKind::Heading(level + 1);
        }
        if let Some(align) = child(props, "jc").and_then(|node| attr(node, "val")) {
            result.align = match align {
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                "both" | "distribute" => Align::Justify,
                _ => Align::Left,
            };
        }
        if let Some(numbering) = child(props, "numPr") {
            result.list_level = Some(
                child(numbering, "ilvl")
                    .and_then(|node| attr(node, "val"))
                    .and_then(|value| value.parse::<u8>().ok())
                    .unwrap_or(0),
            );
            result.list_id = child(numbering, "numId")
                .and_then(|node| attr(node, "val"))
                .and_then(|value| value.parse::<u32>().ok());
            if result.list_id == Some(0) {
                result.list_id = None;
                result.list_level = None;
            }
        }
        if result.list_id.is_none()
            && let Some(style_id) = style_id
            && let Some((num_id, level)) = styles.numbering.get(style_id)
        {
            result.list_id = Some(*num_id);
            result.list_level = Some(*level);
        }
        if let Some(spacing) = child(props, "spacing") {
            if let Some(after) = attr(spacing, "after") {
                result.space_after = twips_to_points(after);
            }
            if result.space_after == 0.0 {
                result.space_after = 2.0;
            }
        }
    }
    for run in paragraph.descendants().filter(|node| {
        node.is_element()
            && node.tag_name().name() == "r"
            && !node
                .ancestors()
                .any(|ancestor| matches!(ancestor.tag_name().name(), "del" | "moveFrom"))
    }) {
        if let Some(styled) = parse_docx_run(run) {
            push_run(&mut result.runs, styled);
        }
    }
    result
}

fn parse_docx_run(run: roxmltree::Node) -> Option<StyledRun> {
    let mut styled = StyledRun::default();
    if let Some(props) = child(run, "rPr") {
        styled.bold = on_off(child(props, "b"));
        styled.italic = on_off(child(props, "i"));
        styled.strike = on_off(child(props, "strike")) || on_off(child(props, "dstrike"));
        styled.underline = child(props, "u")
            .and_then(|node| attr(node, "val"))
            .map(|value| value != "none")
            .unwrap_or_else(|| child(props, "u").is_some());
        styled.color = child(props, "color")
            .and_then(|node| attr(node, "val"))
            .and_then(parse_hex_color);
    }
    let mut text = String::new();
    for child in run.children().filter(|node| node.is_element()) {
        match child.tag_name().name() {
            "t" => text.push_str(
                child
                    .text()
                    .or_else(|| child.first_child().and_then(|node| node.text()))
                    .unwrap_or_default(),
            ),
            "tab" => text.push('\t'),
            "br" | "cr" => text.push('\n'),
            _ => {}
        }
    }
    if text.is_empty() {
        return None;
    }
    styled.text = text;
    Some(styled)
}

fn parse_docx_table(table: roxmltree::Node) -> Table {
    let mut rows = Vec::new();
    for row in table
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "tr")
    {
        let mut cells = Vec::new();
        for cell in row
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "tc")
        {
            let mut lines = Vec::new();
            for paragraph in cell
                .children()
                .filter(|node| node.is_element() && node.tag_name().name() == "p")
            {
                let parsed = parse_docx_paragraph(paragraph, &DocxStyles::default());
                let text = styled_runs_text(&parsed.runs);
                if !text.trim().is_empty() {
                    lines.push(text);
                }
            }
            cells.push(lines.join("\n"));
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    Table { rows }
}

#[derive(Clone, Debug, Default)]
struct DocxStyles {
    headings: HashMap<String, ParagraphKind>,
    /// Style-level numbering, e.g. the built-in "List Bullet" / "List Number"
    /// styles which do not repeat `w:numPr` on every paragraph.
    numbering: HashMap<String, (u32, u8)>,
}

fn docx_styles(xml: &str) -> DocxStyles {
    let mut styles = DocxStyles::default();
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return styles;
    };
    for style in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "style")
    {
        let Some(id) = attr(style, "styleId") else {
            continue;
        };
        if let Some(numbering) = child(style, "pPr").and_then(|props| child(props, "numPr")) {
            let level = child(numbering, "ilvl")
                .and_then(|node| attr(node, "val"))
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(0);
            if let Some(num_id) = child(numbering, "numId")
                .and_then(|node| attr(node, "val"))
                .and_then(|value| value.parse::<u32>().ok())
                && num_id != 0
            {
                styles.numbering.insert(id.to_string(), (num_id, level));
            }
        }
        let Some(name) = child(style, "name")
            .and_then(|node| attr(node, "val"))
            .map(|value| value.to_ascii_lowercase())
        else {
            continue;
        };
        let id_lower = id.to_ascii_lowercase();
        if name == "title" || id_lower == "title" {
            styles.headings.insert(id.to_string(), ParagraphKind::Title);
        } else if name == "subtitle" || id_lower == "subtitle" {
            styles
                .headings
                .insert(id.to_string(), ParagraphKind::Subtitle);
        } else if let Some(level) = heading_number(&name) {
            styles
                .headings
                .insert(id.to_string(), ParagraphKind::Heading(level));
        }
    }
    styles
}

fn heading_number(name: &str) -> Option<u8> {
    let rest = name
        .strip_prefix("heading")
        .or_else(|| name.strip_prefix("标题"))
        .map(str::trim)?;
    let level = rest.parse::<u8>().ok()?;
    Some(level.clamp(1, 6))
}

#[derive(Clone, Debug, Default)]
struct DocxNumbering {
    abstract_nums: HashMap<u32, HashMap<u8, NumberingLevel>>,
    num_to_abstract: HashMap<u32, u32>,
}

#[derive(Clone, Debug, Default)]
struct NumberingLevel {
    format: String,
    text: String,
    start: u32,
}

impl DocxNumbering {
    fn level(&self, num_id: u32, level: u8) -> Option<&NumberingLevel> {
        let abstract_id = self.num_to_abstract.get(&num_id)?;
        self.abstract_nums.get(abstract_id)?.get(&level)
    }

    fn level_format(&self, num_id: u32, level: u8) -> &str {
        self.level(num_id, level)
            .map(|level| level.format.as_str())
            .unwrap_or("decimal")
    }

    fn level_start(&self, num_id: u32, level: u8) -> u32 {
        self.level(num_id, level)
            .map(|level| level.start.max(1))
            .unwrap_or(1)
    }
}

fn docx_numbering(xml: &str) -> DocxNumbering {
    let mut numbering = DocxNumbering::default();
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return numbering;
    };
    for abstract_num in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "abstractNum")
    {
        let Some(id) = attr(abstract_num, "abstractNumId").and_then(|value| value.parse().ok())
        else {
            continue;
        };
        let mut levels = HashMap::new();
        for level in abstract_num
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "lvl")
        {
            let Some(index) = attr(level, "ilvl").and_then(|value| value.parse().ok()) else {
                continue;
            };
            levels.insert(
                index,
                NumberingLevel {
                    format: child(level, "numFmt")
                        .and_then(|node| attr(node, "val"))
                        .unwrap_or("decimal")
                        .to_string(),
                    text: child(level, "lvlText")
                        .and_then(|node| attr(node, "val"))
                        .unwrap_or_default()
                        .to_string(),
                    start: child(level, "start")
                        .and_then(|node| attr(node, "val"))
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(1),
                },
            );
        }
        numbering.abstract_nums.insert(id, levels);
    }
    for num in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "num")
    {
        let (Some(num_id), Some(abstract_id)) = (
            attr(num, "numId").and_then(|value| value.parse::<u32>().ok()),
            child(num, "abstractNumId")
                .and_then(|node| attr(node, "val"))
                .and_then(|value| value.parse::<u32>().ok()),
        ) else {
            continue;
        };
        numbering.num_to_abstract.insert(num_id, abstract_id);
    }
    numbering
}

fn apply_docx_numbering(blocks: &mut [Block], numbering: &DocxNumbering) {
    let mut counters: HashMap<u32, HashMap<u8, u32>> = HashMap::new();
    for block in blocks.iter_mut() {
        let Block::Paragraph(paragraph) = block else {
            continue;
        };
        let (Some(num_id), Some(level)) = (paragraph.list_id, paragraph.list_level) else {
            continue;
        };
        if num_id == 0 {
            continue;
        }
        let Some(definition) = numbering.level(num_id, level) else {
            paragraph.list_marker = Some("•".to_string());
            continue;
        };
        let counter = counters.entry(num_id).or_default();
        let value = counter
            .get(&level)
            .copied()
            .unwrap_or_else(|| definition.start.max(1));
        counter.insert(level, value + 1);
        let deeper: Vec<u8> = counter.keys().copied().filter(|key| *key > level).collect();
        for key in deeper {
            counter.remove(&key);
        }
        if definition.format == "bullet" || definition.format == "none" {
            paragraph.list_marker = Some(if definition.format == "none" {
                String::new()
            } else {
                "•".to_string()
            });
            continue;
        }
        let mut marker = definition.text.clone();
        for index in 0..9u8 {
            let placeholder = format!("%{}", index + 1);
            if !marker.contains(&placeholder) {
                continue;
            }
            let number = if index == level {
                value
            } else if index < level {
                counter
                    .get(&index)
                    .copied()
                    .map(|count| count.saturating_sub(1))
                    .unwrap_or_else(|| numbering.level_start(num_id, index))
            } else {
                numbering.level_start(num_id, index)
            };
            marker = marker.replace(
                &placeholder,
                &format_numbering(number, numbering.level_format(num_id, index)),
            );
        }
        paragraph.list_marker = Some(marker);
    }
}

fn format_numbering(value: u32, format: &str) -> String {
    match format {
        "lowerLetter" => alphabetic_number(value, false),
        "upperLetter" => alphabetic_number(value, true),
        "lowerRoman" => roman_number(value, false),
        "upperRoman" => roman_number(value, true),
        "decimalZero" => format!("{value:02}"),
        _ => value.to_string(),
    }
}

fn alphabetic_number(value: u32, upper: bool) -> String {
    let mut value = value.max(1);
    let mut text = String::new();
    while value > 0 {
        let remainder = ((value - 1) % 26) as u8;
        let ch = (b'a' + remainder) as char;
        text.insert(0, if upper { ch.to_ascii_uppercase() } else { ch });
        value = (value - 1) / 26;
    }
    text
}

fn roman_number(mut value: u32, upper: bool) -> String {
    const NUMERALS: &[(u32, &str)] = &[
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    for (amount, numeral) in NUMERALS {
        while value >= *amount {
            text.push_str(numeral);
            value -= amount;
        }
    }
    if upper { text.to_uppercase() } else { text }
}

// ---------------------------------------------------------------------------
// Excel
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Row>,
    pub col_widths: Vec<f32>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub height: f32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub text: String,
    pub bold: bool,
    pub align: Align,
    pub colspan: usize,
    pub covered: bool,
}

impl Cell {
    fn blank() -> Self {
        Self {
            colspan: 1,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct CellStyle {
    num_format: u32,
    font: usize,
    align: Align,
}

fn parse_xlsx(path: &Path) -> Result<OfficeDoc, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    let mut archive = open_zip(bytes)?;
    let workbook_xml = read_part(&mut archive, "xl/workbook.xml")
        .ok_or_else(|| "文件中缺少 xl/workbook.xml".to_string())?;
    let rels_xml = read_part(&mut archive, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let relationships = parse_relationships(&rels_xml);
    let shared_strings = read_part(&mut archive, "xl/sharedStrings.xml")
        .map(|xml| parse_shared_strings(&xml))
        .unwrap_or_default();
    let styles = read_part(&mut archive, "xl/styles.xml")
        .map(|xml| parse_xlsx_styles(&xml))
        .unwrap_or_default();
    let document = roxmltree::Document::parse(&workbook_xml)
        .map_err(|error| format!("解析 workbook.xml 失败：{error}"))?;
    let date1904 = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "workbookPr")
        .and_then(|node| attr(node, "date1904"))
        .is_some_and(|value| matches!(value, "1" | "true"));

    let mut sheets = Vec::new();
    for sheet in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sheet")
    {
        let name = attr(sheet, "name").unwrap_or("Sheet").to_string();
        let Some(relation_id) = relationship_id(sheet) else {
            continue;
        };
        let Some(target) = relationships.get(relation_id) else {
            continue;
        };
        let part = workbook_part(target);
        let Some(xml) = read_part(&mut archive, &part) else {
            continue;
        };
        let parsed = parse_worksheet(&xml, &shared_strings, &styles, date1904);
        sheets.push(Sheet {
            name,
            rows: parsed.rows,
            col_widths: parsed.col_widths,
            truncated: parsed.truncated,
        });
    }
    if sheets.is_empty() {
        return Err("工作簿中没有可显示的工作表。".to_string());
    }
    Ok(OfficeDoc::Sheet(Workbook { sheets }))
}

struct ParsedSheet {
    rows: Vec<Row>,
    col_widths: Vec<f32>,
    truncated: bool,
}

fn parse_worksheet(
    xml: &str,
    shared_strings: &[String],
    styles: &XlsxStyles,
    date1904: bool,
) -> ParsedSheet {
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return ParsedSheet {
            rows: Vec::new(),
            col_widths: Vec::new(),
            truncated: false,
        };
    };
    let mut widths: HashMap<usize, f32> = HashMap::new();
    if let Some(cols) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cols")
    {
        for col in cols
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "col")
        {
            let Some(width) = attr(col, "width").and_then(|value| value.parse::<f32>().ok()) else {
                continue;
            };
            let min = attr(col, "min")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1);
            let max = attr(col, "max")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(min);
            for index in min..=max.min(min + MAX_SHEET_COLS) {
                widths.insert(index - 1, width);
            }
        }
    }

    let Some(sheet_data) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "sheetData")
    else {
        return ParsedSheet {
            rows: Vec::new(),
            col_widths: Vec::new(),
            truncated: false,
        };
    };

    let mut sparse: HashMap<usize, (f32, HashMap<usize, Cell>)> = HashMap::new();
    let mut max_row = 0;
    let mut max_col = 0;
    let mut truncated = false;
    for row in sheet_data
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "row")
    {
        let row_index = attr(row, "r")
            .and_then(|value| value.parse::<usize>().ok())
            .map(|value| value.saturating_sub(1))
            .unwrap_or(max_row);
        if row_index >= MAX_SHEET_ROWS {
            truncated = true;
            continue;
        }
        let height = attr(row, "ht")
            .and_then(|value| value.parse::<f32>().ok())
            .map(|points| (points * 4.0 / 3.0).clamp(18.0, 160.0))
            .unwrap_or(22.0);
        let entry = sparse
            .entry(row_index)
            .or_insert_with(|| (height, HashMap::new()));
        max_row = max_row.max(row_index + 1);
        for cell in row
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "c")
        {
            let Some(reference) = attr(cell, "r") else {
                continue;
            };
            let Some(column) = column_index(reference) else {
                continue;
            };
            if column >= MAX_SHEET_COLS {
                truncated = true;
                continue;
            }
            max_col = max_col.max(column + 1);
            let style_index = attr(cell, "s")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let style = styles
                .cell_styles
                .get(style_index)
                .copied()
                .unwrap_or_default();
            let text = cell_text(cell, shared_strings, styles, style, date1904);
            entry.1.insert(
                column,
                Cell {
                    text,
                    bold: styles.fonts.get(style.font).copied().unwrap_or(false),
                    align: style.align,
                    colspan: 1,
                    covered: false,
                },
            );
        }
    }

    // Merge ranges: keep the value in the top-left cell and let it span the
    // columns; the remaining cells stay blank.
    if let Some(merges) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "mergeCells")
    {
        for merge in merges
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "mergeCell")
        {
            let Some(reference) = attr(merge, "ref") else {
                continue;
            };
            let Some((start, end)) = reference.split_once(':') else {
                continue;
            };
            let (Some((row, col)), Some((row_end, col_end))) =
                (cell_position(start), cell_position(end))
            else {
                continue;
            };
            if row >= MAX_SHEET_ROWS || col >= MAX_SHEET_COLS {
                continue;
            }
            let span_cols = col_end.min(MAX_SHEET_COLS - 1).saturating_sub(col) + 1;
            if let Some((_, cells)) = sparse.get_mut(&row)
                && let Some(cell) = cells.get_mut(&col)
            {
                cell.colspan = span_cols;
            }
            for covered_col in (col + 1)..=(col + span_cols - 1) {
                if let Some((_, cells)) = sparse.get_mut(&row)
                    && let Some(cell) = cells.get_mut(&covered_col)
                {
                    cell.covered = true;
                }
            }
            for covered_row in (row + 1)..=row_end.min(MAX_SHEET_ROWS - 1) {
                if let Some((_, cells)) = sparse.get_mut(&covered_row) {
                    for covered_col in col..=(col + span_cols - 1) {
                        if let Some(cell) = cells.get_mut(&covered_col) {
                            cell.covered = true;
                        }
                    }
                }
            }
        }
    }

    let mut rows = Vec::with_capacity(max_row);
    for row_index in 0..max_row {
        let (height, cells) = sparse.remove(&row_index).unwrap_or((22.0, HashMap::new()));
        let mut ordered = Vec::with_capacity(max_col);
        for column in 0..max_col {
            ordered.push(cells.get(&column).cloned().unwrap_or_else(Cell::blank));
        }
        rows.push(Row {
            height,
            cells: ordered,
        });
    }
    let mut col_widths = Vec::with_capacity(max_col);
    for column in 0..max_col {
        let width = widths.get(&column).copied().unwrap_or(9.0);
        col_widths.push((width * 7.0 + 6.0).clamp(42.0, 320.0));
    }
    ParsedSheet {
        rows,
        col_widths,
        truncated,
    }
}

fn cell_text(
    cell: roxmltree::Node,
    shared_strings: &[String],
    styles: &XlsxStyles,
    style: CellStyle,
    date1904: bool,
) -> String {
    let kind = attr(cell, "t").unwrap_or("n");
    match kind {
        "s" => {
            let index = value_text(cell)
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(usize::MAX);
            shared_strings.get(index).cloned().unwrap_or_default()
        }
        "inlineStr" => child(cell, "is")
            .map(|inline| {
                inline
                    .descendants()
                    .filter(|node| node.is_element() && node.tag_name().name() == "t")
                    .filter_map(|node| node.text())
                    .collect::<String>()
            })
            .unwrap_or_default(),
        "b" => match value_text(cell).unwrap_or_default() {
            "1" => "TRUE".to_string(),
            _ => "FALSE".to_string(),
        },
        "str" | "e" => value_text(cell).unwrap_or_default().to_string(),
        _ => {
            let Some(raw) = value_text(cell) else {
                return String::new();
            };
            let Ok(value) = raw.parse::<f64>() else {
                return raw.to_string();
            };
            let format = styles
                .number_formats
                .get(&style.num_format)
                .map(String::as_str)
                .unwrap_or("");
            if is_date_format(style.num_format, format) {
                format_excel_date(value, format, date1904)
            } else if format.contains('%') {
                format!("{}%", trim_number(value * 100.0))
            } else {
                trim_number(value)
            }
        }
    }
}

fn format_excel_date(serial: f64, format: &str, date1904: bool) -> String {
    let days = serial.floor() as i64;
    let base = if date1904 {
        chrono::NaiveDate::from_ymd_opt(1904, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(1899, 12, 30)
    };
    let Some(base) = base else {
        return trim_number(serial);
    };
    let Some(date) = base.checked_add_signed(chrono::TimeDelta::days(days)) else {
        return trim_number(serial);
    };
    let has_clock = format.contains('h') || format.contains('H') || format.contains(':');
    let seconds = ((serial - serial.floor()) * 86_400.0).round() as u32;
    if has_clock {
        let hour = (seconds / 3600).min(23);
        let minute = (seconds % 3600) / 60;
        let second = seconds % 60;
        if second == 0 {
            format!("{} {hour:02}:{minute:02}", date.format("%Y-%m-%d"))
        } else {
            format!(
                "{} {hour:02}:{minute:02}:{second:02}",
                date.format("%Y-%m-%d")
            )
        }
    } else {
        date.format("%Y-%m-%d").to_string()
    }
}

fn is_date_format(id: u32, format: &str) -> bool {
    if matches!(id, 14..=22 | 45..=47) {
        return true;
    }
    let code = format.to_ascii_lowercase();
    if code.is_empty() {
        return false;
    }
    let stripped = code.replace(['"', '\\'], "");
    (stripped.contains("yy") || stripped.contains("dd") || stripped.contains("mmm"))
        && !stripped.contains("0.0")
}

fn trim_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if (value - value.round()).abs() < 1e-9 {
        format!("{}", value.round() as i64)
    } else {
        let mut text = format!("{value:.6}");
        while text.contains('.') && text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "si")
        .map(|item| {
            let mut text = String::new();
            for child in item.children().filter(|node| node.is_element()) {
                match child.tag_name().name() {
                    "t" => text.push_str(child.text().unwrap_or_default()),
                    "r" => {
                        for part in child
                            .children()
                            .filter(|node| node.is_element() && node.tag_name().name() == "t")
                        {
                            text.push_str(part.text().unwrap_or_default());
                        }
                    }
                    _ => {}
                }
            }
            text
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
struct XlsxStyles {
    fonts: Vec<bool>,
    cell_styles: Vec<CellStyle>,
    number_formats: HashMap<u32, String>,
}

fn parse_xlsx_styles(xml: &str) -> XlsxStyles {
    let mut styles = XlsxStyles::default();
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return styles;
    };
    if let Some(num_formats) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "numFmts")
    {
        for format in num_formats
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "numFmt")
        {
            let id = attr(format, "numFmtId")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let code = attr(format, "formatCode").unwrap_or_default();
            styles.number_formats.insert(id, code.to_string());
        }
    }
    if let Some(fonts) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "fonts")
    {
        for font in fonts
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "font")
        {
            styles.fonts.push(on_off(child(font, "b")));
        }
    }
    if let Some(cell_xfs) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cellXfs")
    {
        for xf in cell_xfs
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "xf")
        {
            let num_format = attr(xf, "numFmtId")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let font = attr(xf, "fontId")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let align = child(xf, "alignment")
                .and_then(|node| attr(node, "horizontal"))
                .map(|value| match value {
                    "center" | "centerContinuous" => Align::Center,
                    "right" => Align::Right,
                    "justify" => Align::Justify,
                    _ => Align::Left,
                })
                .unwrap_or_default();
            styles.cell_styles.push(CellStyle {
                num_format,
                font,
                align,
            });
        }
    }
    styles
}

// ---------------------------------------------------------------------------
// PowerPoint
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Deck {
    pub slides: Vec<Slide>,
}

#[derive(Clone, Debug, Default)]
pub struct Slide {
    pub shapes: Vec<Shape>,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub struct Shape {
    /// Position and size as fractions of the slide (0.0–1.0).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub paragraphs: Vec<SlideParagraph>,
    pub fill: Option<u32>,
    pub center: bool,
    pub title: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SlideParagraph {
    pub runs: Vec<StyledRun>,
    pub align: Align,
    pub level: u8,
    pub bullet: bool,
    pub size_pt: Option<f32>,
}

fn parse_pptx(path: &Path) -> Result<OfficeDoc, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    let mut archive = open_zip(bytes)?;
    let presentation_xml = read_part(&mut archive, "ppt/presentation.xml")
        .ok_or_else(|| "文件中缺少 ppt/presentation.xml".to_string())?;
    let rels_xml = read_part(&mut archive, "ppt/_rels/presentation.xml.rels").unwrap_or_default();
    let relationships = parse_relationships(&rels_xml);
    let presentation = roxmltree::Document::parse(&presentation_xml)
        .map_err(|error| format!("解析 presentation.xml 失败：{error}"))?;
    let (slide_width, slide_height) = presentation
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "sldSz")
        .map(|size| {
            (
                attr(size, "cx")
                    .and_then(|value| value.parse::<f32>().ok())
                    .unwrap_or(12_192_000.0),
                attr(size, "cy")
                    .and_then(|value| value.parse::<f32>().ok())
                    .unwrap_or(6_858_000.0),
            )
        })
        .unwrap_or((12_192_000.0, 6_858_000.0));

    let mut slides = Vec::new();
    if let Some(list) = presentation
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "sldIdLst")
    {
        for entry in list
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "sldId")
        {
            let Some(relation_id) = relationship_id(entry) else {
                continue;
            };
            let Some(target) = relationships.get(relation_id) else {
                continue;
            };
            let part = presentation_part(target);
            let Some(xml) = read_part(&mut archive, &part) else {
                continue;
            };
            slides.push(parse_slide(&xml, slide_width, slide_height));
        }
    }
    if slides.is_empty() {
        return Err("演示文稿中没有可显示的幻灯片。".to_string());
    }
    Ok(OfficeDoc::Slides(Deck { slides }))
}

fn parse_slide(xml: &str, slide_width: f32, slide_height: f32) -> Slide {
    let mut slide = Slide::default();
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return slide;
    };
    let Some(tree) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "spTree")
    else {
        return slide;
    };
    for child in tree.children().filter(|node| node.is_element()) {
        match child.tag_name().name() {
            "sp" => {
                let placeholder = child
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "ph")
                    .and_then(|node| attr(node, "type"));
                let (x, y, w, h) = shape_rect(child, slide_width, slide_height, placeholder);
                let paragraphs = parse_slide_text(child);
                let fill = shape_fill(child);
                if paragraphs.is_empty() && fill.is_none() {
                    continue;
                }
                let is_title = matches!(placeholder, Some("title" | "ctrTitle"));
                if is_title && slide.title.is_empty() {
                    slide.title = paragraphs
                        .iter()
                        .map(runs_text)
                        .find(|text| !text.trim().is_empty())
                        .unwrap_or_default();
                }
                let center = child
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "bodyPr")
                    .and_then(|node| attr(node, "anchor"))
                    .is_some_and(|anchor| anchor == "ctr");
                slide.shapes.push(Shape {
                    x,
                    y,
                    w,
                    h,
                    paragraphs,
                    fill,
                    center,
                    title: is_title,
                });
            }
            "pic" => {
                let (x, y, w, h) = shape_rect(child, slide_width, slide_height, None);
                slide.shapes.push(Shape {
                    x,
                    y,
                    w,
                    h,
                    paragraphs: Vec::new(),
                    fill: Some(0xE7E9EE),
                    center: false,
                    title: false,
                });
            }
            "graphicFrame" => {
                let Some(table) = child
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "tbl")
                else {
                    continue;
                };
                let (x, y, w, h) = shape_rect(child, slide_width, slide_height, None);
                let mut paragraphs = Vec::new();
                for row in table
                    .children()
                    .filter(|node| node.is_element() && node.tag_name().name() == "tr")
                {
                    let mut cells = Vec::new();
                    for cell in row
                        .children()
                        .filter(|node| node.is_element() && node.tag_name().name() == "tc")
                    {
                        cells.push(table_cell_text(cell));
                    }
                    if !cells.is_empty() {
                        paragraphs.push(SlideParagraph {
                            runs: vec![StyledRun {
                                text: cells.join("  |  "),
                                ..Default::default()
                            }],
                            align: Align::Left,
                            level: 0,
                            bullet: false,
                            size_pt: None,
                        });
                    }
                }
                slide.shapes.push(Shape {
                    x,
                    y,
                    w,
                    h,
                    paragraphs,
                    fill: Some(0xF6F7F9),
                    center: false,
                    title: false,
                });
            }
            _ => {}
        }
    }
    slide
}

fn shape_rect(
    shape: roxmltree::Node,
    slide_width: f32,
    slide_height: f32,
    placeholder: Option<&str>,
) -> (f32, f32, f32, f32) {
    let transform = shape
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "xfrm");
    let offset = transform
        .and_then(|node| child(node, "off"))
        .and_then(|node| Some((attr(node, "x")?, attr(node, "y")?)));
    let extent = transform
        .and_then(|node| child(node, "ext"))
        .and_then(|node| Some((attr(node, "cx")?, attr(node, "cy")?)));
    if let (Some((x, y)), Some((cx, cy))) = (offset, extent)
        && let (Ok(x), Ok(y), Ok(cx), Ok(cy)) = (
            x.parse::<f32>(),
            y.parse::<f32>(),
            cx.parse::<f32>(),
            cy.parse::<f32>(),
        )
        && slide_width > 0.0
        && slide_height > 0.0
    {
        return (
            x / slide_width,
            y / slide_height,
            cx / slide_width,
            cy / slide_height,
        );
    }
    match placeholder {
        Some("title" | "ctrTitle") => (0.06, 0.05, 0.88, 0.18),
        Some("subTitle") => (0.1, 0.3, 0.8, 0.3),
        Some("body" | "obj") => (0.07, 0.25, 0.86, 0.62),
        _ => (0.06, 0.06, 0.88, 0.86),
    }
}

fn parse_slide_text(shape: roxmltree::Node) -> Vec<SlideParagraph> {
    let Some(body) = shape
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "txBody")
    else {
        return Vec::new();
    };
    let mut paragraphs = Vec::new();
    for paragraph in body
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "p")
    {
        let mut result = SlideParagraph::default();
        if let Some(props) = child(paragraph, "pPr") {
            result.align = match attr(props, "algn").unwrap_or("l") {
                "ctr" => Align::Center,
                "r" => Align::Right,
                "just" => Align::Justify,
                _ => Align::Left,
            };
            result.level = attr(props, "lvl")
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(0);
            result.bullet = child(props, "buChar").is_some()
                || child(props, "buAutoNum").is_some()
                || (child(props, "buNone").is_none()
                    && child(props, "buChar").is_none()
                    && attr(props, "lvl").is_some_and(|lvl| lvl != "0"));
        }
        for node in paragraph.children().filter(|node| node.is_element()) {
            match node.tag_name().name() {
                "r" | "fld" => {
                    let text = child(node, "t")
                        .and_then(|node| node.text())
                        .unwrap_or_default();
                    if text.is_empty() {
                        continue;
                    }
                    let mut styled = StyledRun {
                        text: text.to_string(),
                        ..Default::default()
                    };
                    let mut size = None;
                    if let Some(props) = child(node, "rPr") {
                        styled.bold = attr_on_off(props, "b");
                        styled.italic = attr_on_off(props, "i");
                        styled.underline = attr(props, "u").is_some_and(|value| value != "none");
                        styled.strike = attr_on_off(props, "strike");
                        styled.color = child(props, "solidFill")
                            .and_then(|node| child(node, "srgbClr"))
                            .and_then(|node| attr(node, "val"))
                            .and_then(parse_hex_color);
                        size = attr(props, "sz")
                            .and_then(|value| value.parse::<f32>().ok())
                            .map(|value| value / 100.0);
                    }
                    if result.size_pt.is_none() {
                        result.size_pt = size;
                    }
                    push_run(&mut result.runs, styled);
                }
                "br" => push_run(
                    &mut result.runs,
                    StyledRun {
                        text: "\n".to_string(),
                        ..Default::default()
                    },
                ),
                _ => {}
            }
        }
        if !result.runs.is_empty() {
            paragraphs.push(result);
        }
    }
    paragraphs
}

fn shape_fill(shape: roxmltree::Node) -> Option<u32> {
    let props = child(shape, "spPr")?;
    let fill = child(props, "solidFill")?;
    let color = child(fill, "srgbClr")?;
    attr(color, "val").and_then(parse_hex_color)
}

fn table_cell_text(cell: roxmltree::Node) -> String {
    cell.descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "t")
        .filter_map(|node| node.text())
        .collect::<Vec<_>>()
        .join("")
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn open_zip(bytes: Vec<u8>) -> Result<ZipArchive<Cursor<Vec<u8>>>, String> {
    ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("无法打开文档：{error}"))
}

fn read_part(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<String> {
    let normalized = name.trim_start_matches('/');
    if let Ok(mut file) = archive.by_name(normalized) {
        let mut text = String::new();
        if file.read_to_string(&mut text).is_ok() {
            return Some(text);
        }
        return None;
    }
    let fallback = archive
        .file_names()
        .find(|candidate| {
            candidate
                .trim_start_matches('/')
                .eq_ignore_ascii_case(normalized)
        })
        .map(ToOwned::to_owned)?;
    let mut file = archive.by_name(&fallback).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

fn parse_relationships(xml: &str) -> HashMap<String, String> {
    let mut relationships = HashMap::new();
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return relationships;
    };
    for relationship in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
    {
        if attr(relationship, "TargetMode") == Some("External") {
            continue;
        }
        let (Some(id), Some(target)) = (attr(relationship, "Id"), attr(relationship, "Target"))
        else {
            continue;
        };
        relationships.insert(id.to_string(), target.to_string());
    }
    relationships
}

fn workbook_part(target: &str) -> String {
    let target = target.trim_start_matches('/');
    if target.starts_with("xl/") {
        target.to_string()
    } else {
        format!("xl/{}", target.trim_start_matches("./"))
    }
}

fn presentation_part(target: &str) -> String {
    let target = target.trim_start_matches('/');
    if target.starts_with("ppt/") {
        target.to_string()
    } else {
        format!("ppt/{}", target.trim_start_matches("./"))
    }
}

fn relationship_id<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == "id" && attribute.namespace() == Some(REL_NS))
        .map(|attribute| attribute.value())
        .or_else(|| node.attribute("r:id"))
}

fn child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children()
        .find(|candidate| candidate.is_element() && candidate.tag_name().name() == name)
}

fn attr<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute(name)
}

fn on_off(node: Option<roxmltree::Node>) -> bool {
    node.and_then(|node| attr(node, "val"))
        .map(|value| !matches!(value, "0" | "false" | "off"))
        .unwrap_or_else(|| node.is_some())
}

fn attr_on_off(node: roxmltree::Node, name: &str) -> bool {
    attr(node, name)
        .map(|value| !matches!(value, "0" | "false" | "off" | "none"))
        .unwrap_or(false)
}

fn value_text<'a>(cell: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    child(cell, "v").and_then(|node| node.text())
}

fn parse_hex_color(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.eq_ignore_ascii_case("auto") {
        return None;
    }
    if value.len() == 8 {
        u32::from_str_radix(&value[2..], 16).ok()
    } else if value.len() == 6 {
        u32::from_str_radix(value, 16).ok()
    } else {
        None
    }
}

fn column_index(reference: &str) -> Option<usize> {
    let mut column = 0usize;
    let mut letters = 0usize;
    for ch in reference.chars().filter(|ch| *ch != '$') {
        if ch.is_ascii_alphabetic() {
            column = column * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
            letters += 1;
        } else {
            break;
        }
    }
    if letters == 0 { None } else { Some(column - 1) }
}

fn cell_position(reference: &str) -> Option<(usize, usize)> {
    let column = column_index(reference)?;
    let row = reference
        .chars()
        .filter(|ch| *ch != '$')
        .skip_while(|ch| ch.is_ascii_alphabetic())
        .collect::<String>()
        .parse::<usize>()
        .ok()?;
    Some((row.saturating_sub(1), column))
}

/// Column label used by the sheet header row (A, B, … Z, AA…).
pub fn column_label(index: usize) -> String {
    let mut label = String::new();
    let mut value = index + 1;
    while value > 0 {
        let remainder = (value - 1) % 26;
        label.insert(0, (b'A' + remainder as u8) as char);
        value = (value - 1) / 26;
    }
    label
}

fn twips_to_points(value: &str) -> f32 {
    value.parse::<f32>().unwrap_or(0.0) / 20.0
}

fn push_run(runs: &mut Vec<StyledRun>, run: StyledRun) {
    if let Some(last) = runs.last_mut()
        && last.bold == run.bold
        && last.italic == run.italic
        && last.underline == run.underline
        && last.strike == run.strike
        && last.color == run.color
    {
        last.text.push_str(&run.text);
        return;
    }
    runs.push(run);
}

fn runs_text(paragraph: &SlideParagraph) -> String {
    styled_runs_text(&paragraph.runs)
}

fn styled_runs_text(runs: &[StyledRun]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn zip_doc(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options = SimpleFileOptions::default();
            for (name, contents) in parts {
                writer.start_file(*name, options).unwrap();
                writer.write_all(contents.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    fn write_temp(extension: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "openliterature-office-{}-{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            extension
        ));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn parses_docx_paragraphs_tables_and_styles() {
        let document = r#"<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Introduction</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t xml:space="preserve"> body</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;
        let styles = r#"<?xml version="1.0"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style></w:styles>"#;
        let bytes = zip_doc(&[("word/document.xml", document), ("word/styles.xml", styles)]);
        let path = write_temp("docx", &bytes);
        let doc = load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let OfficeDoc::Word(word) = doc else {
            panic!("expected word document");
        };
        assert_eq!(word.blocks.len(), 3);
        let Block::Paragraph(heading) = &word.blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(heading.kind, ParagraphKind::Heading(1));
        assert_eq!(heading.runs[0].text, "Introduction");
        let Block::Paragraph(body) = &word.blocks[1] else {
            panic!("expected paragraph");
        };
        assert!(body.runs[0].bold);
        assert_eq!(body.runs[1].text, " body");
        let Block::Table(table) = &word.blocks[2] else {
            panic!("expected table");
        };
        assert_eq!(table.rows[0], vec!["A1", "B1"]);
    }

    #[test]
    fn parses_xlsx_shared_strings_merges_and_dates() {
        let workbook = r#"<?xml version="1.0"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
        let rels = r#"<?xml version="1.0"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let shared = r#"<?xml version="1.0"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Title</t></si><si><t>Name</t></si><si><t>Value</t></si></sst>"#;
        let styles = r#"<?xml version="1.0"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts><numFmt numFmtId="164" formatCode="yyyy-mm-dd"/></numFmts><fonts><font/><font><b/></font></fonts><cellXfs><xf numFmtId="0" fontId="0"/><xf numFmtId="0" fontId="1"/><xf numFmtId="164" fontId="0"/></cellXfs></styleSheet>"#;
        let sheet = r#"<?xml version="1.0"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="3" width="12"/></cols><sheetData>
<row r="1" ht="20"><c r="A1" t="s" s="1"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row>
<row r="2"><c r="A2"><v>42</v></c><c r="B2" s="2"><v>45292</v></c></row>
</sheetData><mergeCells><mergeCell ref="A1:B1"/></mergeCells></worksheet>"#;
        let bytes = zip_doc(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/sharedStrings.xml", shared),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let path = write_temp("xlsx", &bytes);
        let doc = load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let OfficeDoc::Sheet(workbook) = doc else {
            panic!("expected workbook");
        };
        let sheet = &workbook.sheets[0];
        assert_eq!(sheet.name, "Data");
        assert_eq!(sheet.rows[0].cells[0].text, "Title");
        assert!(sheet.rows[0].cells[0].bold);
        assert_eq!(sheet.rows[0].cells[0].colspan, 2);
        assert!(sheet.rows[0].cells[1].covered);
        assert_eq!(sheet.rows[1].cells[0].text, "42");
        assert_eq!(sheet.rows[1].cells[1].text, "2024-01-01");
        assert!(sheet.col_widths[0] > 80.0);
    }

    #[test]
    fn parses_pptx_slide_shapes_and_text() {
        let presentation = r#"<?xml version="1.0"?>
<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="12192000" cy="6858000"/><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst></p:presentation>"#;
        let rels = r#"<?xml version="1.0"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
        let slide = r#"<?xml version="1.0"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="274638"/><a:ext cx="10972800" cy="1143000"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>Deck title</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr><a:solidFill><a:srgbClr val="1F4E79"/></a:solidFill><a:xfrm><a:off x="0" y="0"/><a:ext cx="12192000" cy="685800"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:rPr b="1"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:rPr><a:t>Banner</a:t></a:r></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:sld>"#;
        let bytes = zip_doc(&[
            ("ppt/presentation.xml", presentation),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", slide),
        ]);
        let path = write_temp("pptx", &bytes);
        let doc = load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let OfficeDoc::Slides(deck) = doc else {
            panic!("expected slides");
        };
        assert_eq!(deck.slides.len(), 1);
        let slide = &deck.slides[0];
        assert_eq!(slide.title, "Deck title");
        assert_eq!(slide.shapes.len(), 2);
        assert_eq!(slide.shapes[0].paragraphs[0].runs[0].text, "Deck title");
        assert!((slide.shapes[0].x - 0.05).abs() < 0.001);
        assert_eq!(slide.shapes[1].fill, Some(0x1F4E79));
        assert!(slide.shapes[1].paragraphs[0].runs[0].bold);
    }

    #[test]
    fn legacy_formats_are_reported_as_unsupported() {
        let error = load(Path::new("/tmp/example.doc")).unwrap_err();
        assert!(error.contains("旧版"));
    }

    #[test]
    fn column_labels_continue_after_z() {
        assert_eq!(column_label(0), "A");
        assert_eq!(column_label(25), "Z");
        assert_eq!(column_label(26), "AA");
        assert_eq!(column_label(701), "ZZ");
    }
}
