//! LaTeX document structure for the rich-text view.
//!
//! The parser stays deliberately shallow: it splits a `.tex` document into the
//! blocks a reader wants to see (sections, paragraphs, display math, figures,
//! tables, lists, preamble) while keeping byte ranges that map back to the
//! source. Inline text is converted to styled runs with math, citations and
//! cross-references kept as separate runs so the UI can render them richly.
//!
//! Everything here is independent of GPUI so it can be unit tested.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub small_caps: bool,
    pub underline: bool,
}

impl InlineStyle {
    fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    fn italic(self) -> Self {
        Self {
            italic: true,
            ..self
        }
    }

    fn mono(self) -> Self {
        Self { mono: true, ..self }
    }

    fn small_caps(self) -> Self {
        Self {
            small_caps: true,
            ..self
        }
    }

    fn underline(self) -> Self {
        Self {
            underline: true,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text { text: String, style: InlineStyle },
    Math { latex: String },
    Cite { keys: String },
    Ref { target: String },
    Footnote(Vec<Inline>),
    LineBreak,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Preamble,
    Section {
        level: u8,
        title: Vec<Inline>,
    },
    Paragraph {
        runs: Vec<Inline>,
    },
    DisplayMath {
        env: String,
        latex: String,
    },
    Figure {
        images: Vec<PathBuf>,
        caption: Option<Vec<Inline>>,
        label: Option<String>,
    },
    Table {
        caption: Option<Vec<Inline>>,
        label: Option<String>,
    },
    List {
        ordered: bool,
        items: Vec<Vec<Inline>>,
    },
    Environment {
        name: String,
    },
    Command {
        name: String,
    },
    Comment,
}

#[derive(Clone, Debug)]
pub struct TexBlock {
    pub span: Span,
    pub kind: BlockKind,
}

impl TexBlock {
    pub fn source<'a>(&self, document: &'a str) -> &'a str {
        document
            .get(self.span.start..self.span.end)
            .unwrap_or_default()
    }
}

const DISPLAY_ENVS: &[&str] = &[
    "equation",
    "equation*",
    "align",
    "align*",
    "alignat",
    "alignat*",
    "gather",
    "gather*",
    "multline",
    "multline*",
    "flalign",
    "flalign*",
    "eqnarray",
    "eqnarray*",
    "displaymath",
    "math",
    "split",
    "cases",
];

const LIST_ENVS: &[&str] = &["itemize", "enumerate", "description"];

const FIGURE_ENVS: &[&str] = &["figure", "figure*", "wrapfigure", "subfigure"];

const TABLE_ENVS: &[&str] = &["table", "table*", "longtable", "tabular", "tabular*"];

const TOP_COMMANDS: &[&str] = &[
    "maketitle",
    "tableofcontents",
    "listoffigures",
    "listoftables",
    "appendix",
    "bibliography",
    "bibliographystyle",
    "input",
    "include",
    "clearpage",
    "newpage",
    "vspace",
    "bigskip",
    "medskip",
    "smallskip",
];

/// Split a document into renderable blocks. The returned ranges cover the
/// source except whitespace between blocks, so an editor can map a block back
/// to its exact bytes.
pub fn parse_blocks(source: &str) -> Vec<TexBlock> {
    let mut blocks = Vec::new();
    let mut body_start = 0;
    if let Some(open) = source.find("\\begin{document}") {
        let end = open + "\\begin{document}".len();
        blocks.push(TexBlock {
            span: Span {
                start: 0,
                end: trimmed_end(source, end),
            },
            kind: BlockKind::Preamble,
        });
        body_start = end;
    }
    parse_body(source, body_start, &mut blocks);
    blocks
}

fn parse_body(source: &str, mut i: usize, blocks: &mut Vec<TexBlock>) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    while i < len {
        // Skip block separators (whitespace and blank lines).
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        if source[i..].starts_with("\\end{document}") {
            break;
        }
        if bytes[i] == b'%' {
            let end = line_end(source, i);
            blocks.push(TexBlock {
                span: Span {
                    start: i,
                    end: trimmed_end(source, end),
                },
                kind: BlockKind::Comment,
            });
            i = end;
            continue;
        }
        if let Some(block) = section_block(source, i) {
            i = block.span.end;
            blocks.push(block);
            continue;
        }
        if source[i..].starts_with("\\[") {
            if let Some(end) = find(source, i + 2, "\\]") {
                let inner = &source[i + 2..end];
                blocks.push(TexBlock {
                    span: Span {
                        start: i,
                        end: trimmed_end(source, end + 2),
                    },
                    kind: BlockKind::DisplayMath {
                        env: "\\[\\]".to_string(),
                        latex: inner.trim().to_string(),
                    },
                });
                i = end + 2;
                continue;
            }
        }
        if source[i..].starts_with("$$") {
            if let Some(end) = find(source, i + 2, "$$") {
                let inner = &source[i + 2..end];
                blocks.push(TexBlock {
                    span: Span {
                        start: i,
                        end: trimmed_end(source, end + 2),
                    },
                    kind: BlockKind::DisplayMath {
                        env: "$$".to_string(),
                        latex: inner.trim().to_string(),
                    },
                });
                i = end + 2;
                continue;
            }
        }
        if source[i..].starts_with("\\begin{") {
            if let Some((name, after_begin)) = read_group_name(source, i + "\\begin".len()) {
                let Some(env_end) = find_env_end(source, after_begin, &name) else {
                    // Unbalanced environment: treat the rest as one block.
                    blocks.push(environment_block(source, i, len, &name));
                    break;
                };
                let end = trimmed_end(source, env_end);
                blocks.push(environment_block(source, i, end, &name));
                i = env_end;
                continue;
            }
        }
        if let Some((name, command_end)) = command_at(source, i) {
            if TOP_COMMANDS.contains(&name.as_str()) {
                let end = command_span_end(source, command_end);
                blocks.push(TexBlock {
                    span: Span {
                        start: i,
                        end: trimmed_end(source, end),
                    },
                    kind: BlockKind::Command { name },
                });
                i = end;
                continue;
            }
        }

        // A paragraph runs until a blank line or the next block construct.
        let boundary = paragraph_boundary(source, i);
        let end = trimmed_end(source, boundary);
        if end > i {
            blocks.push(TexBlock {
                span: Span { start: i, end },
                kind: BlockKind::Paragraph {
                    runs: parse_inline(&source[i..end]),
                },
            });
        }
        if boundary <= i {
            // Never get stuck on a construct we do not understand.
            i = next_char_boundary(source, i);
        } else {
            i = boundary;
        }
    }
}

fn environment_block(source: &str, start: usize, end: usize, name: &str) -> TexBlock {
    let span = Span { start, end };
    let inner_start = (start + "\\begin{".len() + name.len() + 1).min(end);
    let inner_end = find(source, inner_start, &format!("\\end{{{name}}}"))
        .unwrap_or(end)
        .min(end);
    let inner = &source[inner_start.min(inner_end)..inner_end];
    let kind = if DISPLAY_ENVS.contains(&name) {
        BlockKind::DisplayMath {
            env: name.to_string(),
            latex: inner.trim().to_string(),
        }
    } else if LIST_ENVS.contains(&name) {
        let ordered = name == "enumerate";
        let items = split_items(inner)
            .into_iter()
            .map(|item| parse_inline(item.trim()))
            .collect();
        BlockKind::List { ordered, items }
    } else if FIGURE_ENVS.contains(&name) {
        BlockKind::Figure {
            images: find_images(inner),
            caption: find_caption(inner),
            label: find_label(inner),
        }
    } else if TABLE_ENVS.contains(&name) {
        BlockKind::Table {
            caption: find_caption(inner),
            label: find_label(inner),
        }
    } else {
        BlockKind::Environment {
            name: name.to_string(),
        }
    };
    TexBlock { span, kind }
}

fn section_block(source: &str, start: usize) -> Option<TexBlock> {
    let (name, after_name) = command_at(source, start)?;
    let level = match name.trim_end_matches('*') {
        "section" => 1,
        "subsection" => 2,
        "subsubsection" => 3,
        "paragraph" => 4,
        "subparagraph" => 5,
        _ => return None,
    };
    let mut cursor = after_name;
    cursor = skip_optional_bracket(source, cursor);
    let (title, end) = read_braced_group(source, cursor)?;
    Some(TexBlock {
        span: Span {
            start,
            end: trimmed_end(source, end),
        },
        kind: BlockKind::Section {
            level,
            title: parse_inline(title),
        },
    })
}

/// Find where a paragraph stops. Returns the byte offset of the boundary.
fn paragraph_boundary(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = start;
    let mut at_line_start = true;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\n' {
            let next = i + 1;
            // Skip spaces to check for a blank line.
            let mut probe = next;
            while probe < bytes.len() && (bytes[probe] == b' ' || bytes[probe] == b'\t') {
                probe += 1;
            }
            at_line_start = true;
            i = next;
            if probe >= bytes.len() || bytes[probe] == b'\n' {
                return i;
            }
            continue;
        }
        if c == b'%' && at_line_start {
            return i;
        }
        if c == b'\\' {
            if source[i..].starts_with("\\end{document}") {
                return i;
            }
            if source[i..].starts_with("\\[")
                || source[i..].starts_with("$$")
                || source[i..].starts_with("\\begin{")
                || section_block(source, i).is_some()
            {
                if i > start {
                    return i;
                }
            }
        }
        if c == b'$' && source[i..].starts_with("$$") && i > start {
            return i;
        }
        if !c.is_ascii_whitespace() {
            at_line_start = false;
        }
        i += 1;
    }
    i
}

fn split_items(inner: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut cursor = 0;
    let mut last = None;
    while let Some(position) = find(inner, cursor, "\\item") {
        // Ensure this is the command, not e.g. \itemsep.
        let after = position + "\\item".len();
        let next = inner[after..].chars().next();
        if next.is_some_and(|c| c.is_ascii_alphabetic()) {
            cursor = after;
            continue;
        }
        if let Some(start) = last {
            items.push(&inner[start..position]);
        }
        // Skip an optional label like \item[Foo].
        let mut start = after;
        if let Some(rest) = inner[start..].strip_prefix('[')
            && let Some(close) = rest.find(']')
        {
            start += 1 + close + 1;
        }
        last = Some(start);
        cursor = start;
    }
    if let Some(start) = last {
        items.push(&inner[start..]);
    }
    if items.is_empty() {
        items.push(inner);
    }
    items
}

fn find_images(inner: &str) -> Vec<PathBuf> {
    let mut images = Vec::new();
    let mut cursor = 0;
    while let Some(position) = find(inner, cursor, "\\includegraphics") {
        let mut after = position + "\\includegraphics".len();
        after = skip_optional_bracket(inner, after);
        if let Some((path, end)) = read_braced_group(inner, after) {
            images.push(PathBuf::from(path.trim()));
            cursor = end;
        } else {
            cursor = after;
        }
    }
    images
}

fn find_caption(inner: &str) -> Option<Vec<Inline>> {
    let position = find(inner, 0, "\\caption")?;
    let mut after = position + "\\caption".len();
    after = skip_optional_bracket(inner, after);
    let (caption, _) = read_braced_group(inner, after)?;
    Some(parse_inline(caption))
}

fn find_label(inner: &str) -> Option<String> {
    let position = find(inner, 0, "\\label")?;
    let after = position + "\\label".len();
    let (label, _) = read_braced_group(inner, after)?;
    Some(label.trim().to_string())
}

// ---- Inline conversion -----------------------------------------------------

/// Convert a slice of LaTeX prose to styled runs. This is best-effort: the
/// goal is readable prose, not a TeX expansion. Unknown commands without
/// arguments are dropped, commands with one braced argument keep the argument.
pub fn parse_inline(text: &str) -> Vec<Inline> {
    parse_inline_styled(text, InlineStyle::default())
}

fn parse_inline_styled(text: &str, style: InlineStyle) -> Vec<Inline> {
    let mut runs = Vec::new();
    let mut buffer = String::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('%') {
            let end = text[i..]
                .find('\n')
                .map(|offset| i + offset)
                .unwrap_or(text.len());
            i = end;
            continue;
        }
        if rest.starts_with('$') {
            let marker = if rest.starts_with("$$") { "$$" } else { "$" };
            if let Some(close) = find_unescaped(text, i + marker.len(), marker) {
                let latex = &text[i + marker.len()..close];
                if !latex.trim().is_empty() {
                    flush(&mut runs, &mut buffer, style);
                    runs.push(Inline::Math {
                        latex: latex.trim().to_string(),
                    });
                }
                i = close + marker.len();
                continue;
            }
        }
        if rest.starts_with("\\(") {
            if let Some(close) = find(text, i + 2, "\\)") {
                flush(&mut runs, &mut buffer, style);
                runs.push(Inline::Math {
                    latex: text[i + 2..close].trim().to_string(),
                });
                i = close + 2;
                continue;
            }
        }
        if rest.starts_with('~') {
            buffer.push('\u{a0}');
            i += 1;
            continue;
        }
        if let Some((pattern, replacement)) = [
            ("---", "\u{2014}"),
            ("--", "\u{2013}"),
            ("``", "\u{201c}"),
            ("''", "\u{201d}"),
        ]
        .into_iter()
        .find(|(pattern, _)| rest.starts_with(pattern))
        {
            buffer.push_str(replacement);
            i += pattern.len();
            continue;
        }
        if rest.starts_with('\\') {
            let Some((name, after)) = command_at(text, i) else {
                i += 1;
                continue;
            };
            i = after;
            match name.as_str() {
                "\\" => {
                    flush(&mut runs, &mut buffer, style);
                    runs.push(Inline::LineBreak);
                }
                "(" | ")" => {}
                "textbackslash" => buffer.push('\\'),
                "%" | "&" | "_" | "#" | "$" | "{" | "}" => {
                    buffer.push(name.chars().next().unwrap_or(' '));
                }
                " " | "," | ";" | ":" => buffer.push(' '),
                "LaTeX" => buffer.push_str("LaTeX"),
                "TeX" | "XeTeX" | "XeLaTeX" => buffer.push_str(&name),
                "ldots" | "dots" => buffer.push('\u{2026}'),
                "textendash" => buffer.push('\u{2013}'),
                "textemdash" => buffer.push('\u{2014}'),
                "textquotedblleft" => buffer.push('\u{201c}'),
                "textquotedblright" => buffer.push('\u{201d}'),
                "textit" | "textsl" | "emph" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(inner, style.italic()));
                        i = end;
                    }
                }
                "textbf" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(inner, style.bold()));
                        i = end;
                    }
                }
                "textsc" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(inner, style.small_caps()));
                        i = end;
                    }
                }
                "texttt" | "verb" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.push(Inline::Text {
                            text: inner.to_string(),
                            style: style.mono(),
                        });
                        i = end;
                    }
                }
                "underline" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(inner, style.underline()));
                        i = end;
                    }
                }
                "cite" | "citep" | "citet" | "citealp" | "citeauthor" | "citeyear" => {
                    let mut cursor = skip_optional_bracket(text, i);
                    cursor = skip_optional_bracket(text, cursor);
                    if let Some((keys, end)) = read_braced_group(text, cursor) {
                        flush(&mut runs, &mut buffer, style);
                        runs.push(Inline::Cite {
                            keys: keys.trim().to_string(),
                        });
                        i = end;
                    }
                }
                "ref" | "eqref" | "autoref" | "cref" | "Cref" | "pageref" | "nameref" => {
                    if let Some((target, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.push(Inline::Ref {
                            target: target.trim().to_string(),
                        });
                        i = end;
                    }
                }
                "footnote" => {
                    if let Some((inner, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.push(Inline::Footnote(parse_inline_styled(inner, style)));
                        i = end;
                    }
                }
                "label" | "index" | "vspace" | "hspace" | "setlength" | "addtolength"
                | "renewcommand" | "newcommand" | "def" | "let" | "begin" | "end" => {
                    let mut cursor = skip_optional_bracket(text, i);
                    while let Some((_, end)) = read_braced_group(text, cursor) {
                        cursor = end;
                        let next = skip_optional_bracket(text, cursor);
                        if next == cursor {
                            break;
                        }
                        cursor = next;
                    }
                    i = cursor;
                }
                "url" => {
                    if let Some((url, end)) = read_braced_group(text, i) {
                        flush(&mut runs, &mut buffer, style);
                        runs.push(Inline::Text {
                            text: url.to_string(),
                            style: style.mono(),
                        });
                        i = end;
                    }
                }
                "href" => {
                    let cursor = skip_optional_bracket(text, i);
                    if let Some((_, after_url)) = read_braced_group(text, cursor)
                        && let Some((label, end)) = read_braced_group(text, after_url)
                    {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(label, style));
                        i = end;
                    }
                }
                "caption" | "section" | "subsection" | "subsubsection" | "paragraph"
                | "subparagraph" | "title" | "author" | "date" => {}
                _ => {
                    // Generic markup: keep a braced argument's prose, drop
                    // bare commands such as \noindent or \centering.
                    let mut cursor = skip_optional_bracket(text, i);
                    if let Some((inner, end)) = read_braced_group(text, cursor) {
                        flush(&mut runs, &mut buffer, style);
                        runs.extend(parse_inline_styled(inner, style));
                        cursor = end;
                    }
                    i = cursor;
                }
            }
            continue;
        }
        if rest.starts_with('{') || rest.starts_with('}') {
            i += 1;
            continue;
        }
        let character = rest.chars().next().unwrap_or(' ');
        buffer.push(character);
        i += character.len_utf8();
    }
    flush(&mut runs, &mut buffer, style);
    runs
}

fn flush(runs: &mut Vec<Inline>, buffer: &mut String, style: InlineStyle) {
    if buffer.is_empty() {
        return;
    }
    let text = std::mem::take(buffer);
    if let Some(Inline::Text {
        text: previous,
        style: previous_style,
    }) = runs.last_mut()
        && *previous_style == style
    {
        previous.push_str(&text);
        return;
    }
    runs.push(Inline::Text { text, style });
}

// ---- Scanning helpers -----------------------------------------------------

/// Parse a command at `start` (which points at a backslash). Returns the
/// command name without the backslash and the offset after it.
fn command_at(source: &str, start: usize) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    if bytes.get(start) != Some(&b'\\') {
        return None;
    }
    let mut i = start + 1;
    if i >= bytes.len() {
        return None;
    }
    if !bytes[i].is_ascii_alphabetic() {
        let character = source[i..].chars().next()?;
        return Some((character.to_string(), i + character.len_utf8()));
    }
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'*') {
        i += 1;
    }
    Some((source[start + 1..i].to_string(), i))
}

fn command_span_end(source: &str, after: usize) -> usize {
    let mut cursor = after;
    loop {
        let next = skip_optional_bracket(source, cursor);
        if next != cursor {
            cursor = next;
            continue;
        }
        if let Some((_, end)) = read_braced_group(source, cursor) {
            cursor = end;
            continue;
        }
        break;
    }
    cursor
}

/// Read `{...}` starting at `start` (which must point at `{`). Returns the
/// content without braces and the offset after the closing brace.
fn read_braced_group(source: &str, start: usize) -> Option<(&str, usize)> {
    if source.as_bytes().get(start) != Some(&b'{') {
        return None;
    }
    let end = matching_brace(source, start)?;
    Some((&source[start + 1..end], end + 1))
}

fn matching_brace(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn skip_optional_bracket(source: &str, start: usize) -> usize {
    let mut i = start;
    while source.as_bytes().get(i) == Some(&b' ') {
        i += 1;
    }
    if source.as_bytes().get(i) != Some(&b'[') {
        return start;
    }
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut j = i;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => {
                j += 2;
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    start
}

fn read_group_name(source: &str, start: usize) -> Option<(String, usize)> {
    let (name, end) = read_braced_group(source, start)?;
    Some((name.trim().to_string(), end))
}

fn find_env_end(source: &str, from: usize, name: &str) -> Option<usize> {
    let begin = format!("\\begin{{{name}}}");
    let end = format!("\\end{{{name}}}");
    let mut cursor = from;
    let mut depth = 1usize;
    while cursor < source.len() {
        let next_begin = find(source, cursor, &begin);
        let next_end = find(source, cursor, &end);
        match (next_begin, next_end) {
            (Some(begin_at), Some(end_at)) if begin_at < end_at => {
                depth += 1;
                cursor = begin_at + begin.len();
            }
            (_, Some(end_at)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(end_at + end.len());
                }
                cursor = end_at + end.len();
            }
            (Some(begin_at), None) => {
                depth += 1;
                cursor = begin_at + begin.len();
            }
            (None, None) => return None,
        }
    }
    None
}

fn find(source: &str, from: usize, needle: &str) -> Option<usize> {
    source.get(from..)?.find(needle).map(|offset| from + offset)
}

fn find_unescaped(source: &str, from: usize, needle: &str) -> Option<usize> {
    let mut cursor = from;
    while let Some(position) = find(source, cursor, needle) {
        if position > 0 && source.as_bytes().get(position - 1) == Some(&b'\\') {
            cursor = position + needle.len();
            continue;
        }
        return Some(position);
    }
    None
}

fn line_end(source: &str, start: usize) -> usize {
    source[start..]
        .find('\n')
        .map(|offset| start + offset)
        .unwrap_or(source.len())
}

fn trimmed_end(source: &str, end: usize) -> usize {
    let mut end = end.min(source.len());
    while end > 0 && source.as_bytes()[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    end
}

fn next_char_boundary(source: &str, i: usize) -> usize {
    source[i..]
        .chars()
        .next()
        .map(|c| i + c.len_utf8())
        .unwrap_or(source.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"\documentclass{article}
\usepackage{amsmath}
\begin{document}
\maketitle
\section{Introduction}
Dense retrieval is the default. We use $x^2 + y^2$ here, see \cite{lee2024} and \ref{fig:main}.
\label{sec:intro}

\begin{equation}
  R = \frac{a}{b}
  \label{eq:recall}
\end{equation}

\subsection*{Method}
Text with \textbf{bold} and \emph{italic}.

\begin{figure}
  \includegraphics[width=0.8\linewidth]{figures/plot.pdf}
  \caption{Recall over corpus size.}
  \label{fig:main}
\end{figure}

\begin{itemize}
  \item First point.
  \item Second point with $n$ items.
\end{itemize}
\end{document}
"#;

    #[test]
    fn parses_sections_paragraphs_and_preamble() {
        let blocks = parse_blocks(DOC);
        let kinds: Vec<String> = blocks
            .iter()
            .map(|block| match &block.kind {
                BlockKind::Preamble => "preamble".to_string(),
                BlockKind::Section { level, .. } => format!("section{level}"),
                BlockKind::Paragraph { .. } => "paragraph".to_string(),
                BlockKind::DisplayMath { env, .. } => format!("math:{env}"),
                BlockKind::Figure { .. } => "figure".to_string(),
                BlockKind::List { .. } => "list".to_string(),
                BlockKind::Command { name } => format!("command:{name}"),
                BlockKind::Table { .. } => "table".to_string(),
                BlockKind::Environment { name } => format!("env:{name}"),
                BlockKind::Comment => "comment".to_string(),
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "preamble",
                "command:maketitle",
                "section1",
                "paragraph",
                "math:equation",
                "section2",
                "paragraph",
                "figure",
                "list"
            ]
        );
    }

    #[test]
    fn inline_runs_keep_math_cites_refs_and_styles() {
        let runs = parse_inline(
            r"Dense $x^2$ retrieval \cite[see][p.~2]{lee2024} and \ref{fig:main}, \textbf{bold} \emph{it}.",
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Math { latex } if latex == "x^2"))
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Cite { keys } if keys == "lee2024"))
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Ref { target } if target == "fig:main"))
        );
        let bold = runs.iter().find_map(|run| match run {
            Inline::Text { text, style } if text.contains("bold") => Some(*style),
            _ => None,
        });
        assert!(bold.is_some_and(|style| style.bold));
        let italic = runs.iter().find_map(|run| match run {
            Inline::Text { text, style } if text.contains("it") && !text.contains("retrieval") => {
                Some(*style)
            }
            _ => None,
        });
        assert!(italic.is_some_and(|style| style.italic));
    }

    #[test]
    fn figure_and_caption_are_extracted() {
        let blocks = parse_blocks(DOC);
        let figure = blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::Figure {
                    images,
                    caption,
                    label,
                } => Some((images.clone(), caption.clone(), label.clone())),
                _ => None,
            })
            .expect("figure block");
        assert_eq!(figure.0, vec![PathBuf::from("figures/plot.pdf")]);
        assert!(figure.1.is_some());
        assert_eq!(figure.2.as_deref(), Some("fig:main"));
    }

    #[test]
    fn list_items_split_on_item_commands() {
        let blocks = parse_blocks(DOC);
        let items = blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::List { ordered, items } => Some((*ordered, items.clone())),
                _ => None,
            })
            .expect("list block");
        assert!(!items.0);
        assert_eq!(items.1.len(), 2);
        assert!(
            items.1[1]
                .iter()
                .any(|run| matches!(run, Inline::Math { latex } if latex == "n"))
        );
    }

    #[test]
    fn display_math_keeps_latex_body() {
        let blocks = parse_blocks(DOC);
        let latex = blocks.iter().find_map(|block| match &block.kind {
            BlockKind::DisplayMath { latex, .. } => Some(latex.clone()),
            _ => None,
        });
        assert!(latex.unwrap().contains("\\frac{a}{b}"));
    }

    #[test]
    fn source_ranges_map_back_into_the_document() {
        let blocks = parse_blocks(DOC);
        for block in &blocks {
            let source = block.source(DOC);
            assert!(!source.is_empty(), "{:?}", block.kind);
            match &block.kind {
                BlockKind::Section { .. } => {
                    assert!(source.starts_with("\\section") || source.starts_with("\\subsection"))
                }
                BlockKind::Paragraph { .. } => assert!(!source.starts_with("\\begin")),
                _ => {}
            }
        }
    }

    #[test]
    fn inline_comment_is_hidden_but_structure_survives() {
        let runs = parse_inline("Text % hidden\nvisible");
        let text: String = runs
            .iter()
            .filter_map(|run| match run {
                Inline::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("Text"));
        assert!(text.contains("visible"));
        assert!(!text.contains("hidden"));
    }
}
