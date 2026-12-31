//! The papers workspace: LaTeX projects kept in a dedicated `papers/` folder
//! inside the library root.
//!
//! Each paper is a normal folder with a main `.tex` file. Source editing and
//! the PDF preview live in `ui::paper_workspace`; this module owns the file
//! layout, the TeX toolchain detection, compilation and the SyncTeX lookups so
//! the UI layer stays free of process handling.

use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::i18n::tr;

pub mod annotations;
pub mod history;
pub mod math;
pub mod merge;
pub mod overleaf;
pub mod pdf_theme;
pub mod revision;
pub mod selection;
pub mod tex;
pub mod tidy;

/// Dedicated storage for papers. It sits next to `items/` and `config/` in the
/// single-root workspace, so Git and object sync carry it along with the
/// library.
pub fn papers_root(library_root: &Path) -> PathBuf {
    library_root.join("papers")
}

/// Create the papers folder on first use. A small `.gitignore` keeps the TeX
/// build artifacts of every project out of a synced repository.
pub fn ensure_root(root: &Path) -> Result<()> {
    fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    let ignore = root.join(".gitignore");
    if !ignore.exists() {
        let _ = fs::write(
            &ignore,
            "# OpenLiterature papers: TeX build artifacts\n\
             .trash/\n\
             .preview/\n\
             *.aux\n\
             *.bbl\n\
             *.blg\n\
             *.fdb_latexmk\n\
             *.fls\n\
             *.log\n\
             *.out\n\
             *.synctex.gz\n\
             *.synctex(busy)\n\
             *.toc\n",
        );
    }
    Ok(())
}

/// One visible row of the papers tree.
#[derive(Clone, Debug)]
pub struct PaperRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

/// Files LaTeX engines and latexmk generate next to the sources. They are
/// hidden from the tree so a project shows sources, figures and its PDF.
fn is_build_artifact(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == ".trash" || lower == ".preview" || lower == ".ds_store" {
        return true;
    }
    let Some(extension) = lower.rsplit_once('.').map(|(_, extension)| extension) else {
        return false;
    };
    matches!(
        extension,
        "aux"
            | "log"
            | "out"
            | "toc"
            | "fls"
            | "fdb_latexmk"
            | "synctex"
            | "bbl"
            | "blg"
            | "nav"
            | "snm"
            | "vrb"
            | "xdv"
            | "dvi"
            | "idx"
            | "ilg"
            | "ind"
            | "glo"
            | "gls"
    ) || lower.ends_with(".synctex.gz")
        || lower.ends_with(".synctex(busy)")
        || lower.ends_with(".run.xml")
}

/// Flatten the tree under `root` into rows using the expanded folders.
/// Folders sort before files, both case-insensitively.
pub fn visible_rows(root: &Path, expanded: &HashSet<PathBuf>) -> Vec<PaperRow> {
    let mut rows = Vec::new();
    collect_rows(root, 0, expanded, &mut rows);
    rows
}

fn collect_rows(dir: &Path, depth: usize, expanded: &HashSet<PathBuf>, rows: &mut Vec<PaperRow>) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(PathBuf, String, bool)> = read_dir
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || is_build_artifact(&name) {
                return None;
            }
            let is_dir = path.is_dir();
            Some((path, name, is_dir))
        })
        .collect();
    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    for (path, name, is_dir) in entries {
        let is_expanded = is_dir && expanded.contains(&path);
        rows.push(PaperRow {
            path: path.clone(),
            name,
            depth,
            is_dir,
        });
        if is_expanded {
            collect_rows(&path, depth + 1, expanded, rows);
        }
    }
}

/// Strip characters a folder name cannot hold, keeping Chinese and spaces.
pub fn sanitize_name(raw: &str) -> String {
    let mut name: String = raw
        .trim()
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                ' '
            } else {
                character
            }
        })
        .collect();
    name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.truncate(64);
    name.trim_end_matches('.').trim().to_string()
}

/// First `parent/name` that does not exist yet, adding ` 2`, ` 3`, … like the
/// system save dialog.
pub fn unique_path(parent: &Path, name: &str) -> PathBuf {
    let base = sanitize_name(name);
    let base = if base.is_empty() {
        "Untitled".to_string()
    } else {
        base
    };
    let mut candidate = parent.join(&base);
    let mut counter = 2;
    while candidate.exists() {
        candidate = parent.join(format!("{base} {counter}"));
        counter += 1;
    }
    candidate
}

/// Create a new paper folder with a compilable `main.tex`.
pub fn create_paper(root: &Path, title: &str) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    let folder = unique_path(root, title);
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let tex = folder.join("main.tex");
    let title = sanitize_name(title);
    let title = if title.is_empty() {
        "Untitled Paper".to_string()
    } else {
        title
    };
    fs::write(&tex, paper_template(&title))
        .with_context(|| format!("writing {}", tex.display()))?;
    let _ = fs::write(folder.join("refs.bib"), "");
    Ok((folder, tex))
}

/// Create a folder inside an existing paper project.
pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let folder = unique_path(parent, name);
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    Ok(folder)
}

/// Escape the characters that change meaning inside a LaTeX argument.
pub fn escape_tex(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '\\' => escaped.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                escaped.push('\\');
                escaped.push(character);
            }
            '~' => escaped.push_str("\\textasciitilde{}"),
            '^' => escaped.push_str("\\textasciicircum{}"),
            _ => escaped.push(character),
        }
    }
    escaped
}

/// Starter document for a new paper. It compiles with any of the engines we
/// support and leaves the usual sections ready to fill in.
pub fn paper_template(title: &str) -> String {
    format!(
        r#"\documentclass[11pt]{{article}}
\usepackage[margin=1in]{{geometry}}
\usepackage{{amsmath,amssymb,amsthm}}
\usepackage{{graphicx}}
\usepackage{{hyperref}}

\title{{{title}}}
\author{{}}
\date{{\today}}

\begin{{document}}
\maketitle

\begin{{abstract}}
Write the abstract here.
\end{{abstract}}

\section{{Introduction}}
Write the introduction here.

\section{{Method}}

\section{{Experiments}}

\section{{Conclusion}}

\bibliographystyle{{plain}}
% \bibliography{{refs}}

\end{{document}}
"#,
        title = escape_tex(title)
    )
}

/// LaTeX engine used for one compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// `latexmk -pdf` (pdfLaTeX pipeline with reruns).
    Latexmk,
    /// `latexmk -xelatex` for fontspec/ctex documents.
    LatexmkXe,
    /// A single direct `xelatex` run.
    XeLatex,
    /// A single direct `pdflatex` run.
    PdfLatex,
}

impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Self::Latexmk => "latexmk",
            Self::LatexmkXe => "latexmk · xelatex",
            Self::XeLatex => "xelatex",
            Self::PdfLatex => "pdflatex",
        }
    }

    /// XeLaTeX documents usually load one of these packages.
    pub fn is_xe_document(source: &str) -> bool {
        ["fontspec", "ctex", "xeCJK", "unicode-math"]
            .iter()
            .any(|package| {
                source.contains(&format!("{{{package}}}"))
                    || source.contains(&format!(",{package}"))
                    || source.contains(&format!("{package},"))
            })
    }
}

/// Locations of the TeX programs installed on this machine.
#[derive(Clone, Debug, Default)]
pub struct Toolchain {
    pub latexmk: Option<PathBuf>,
    pub xelatex: Option<PathBuf>,
    pub pdflatex: Option<PathBuf>,
    pub synctex: Option<PathBuf>,
}

fn executable_names(name: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.bat"),
            format!("{name}.cmd"),
            name.to_string(),
        ]
    } else {
        vec![name.to_string()]
    }
}

fn find_program(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    for extra in [
        "/Library/TeX/texbin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
    ] {
        dirs.push(PathBuf::from(extra));
    }
    for dir in dirs {
        for file in executable_names(name) {
            let candidate = dir.join(file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

impl Toolchain {
    pub fn detect() -> Self {
        Self {
            latexmk: find_program("latexmk"),
            xelatex: find_program("xelatex"),
            pdflatex: find_program("pdflatex"),
            synctex: find_program("synctex"),
        }
    }

    /// The first engine this machine can run.
    pub fn default_engine(&self) -> Option<Engine> {
        if self.latexmk.is_some() {
            Some(Engine::Latexmk)
        } else if self.xelatex.is_some() {
            Some(Engine::XeLatex)
        } else if self.pdflatex.is_some() {
            Some(Engine::PdfLatex)
        } else {
            None
        }
    }

    pub fn supports(&self, engine: Engine) -> bool {
        match engine {
            Engine::Latexmk | Engine::LatexmkXe => self.latexmk.is_some(),
            Engine::XeLatex => self.xelatex.is_some(),
            Engine::PdfLatex => self.pdflatex.is_some(),
        }
    }

    pub fn install_hint(&self) -> Option<String> {
        self.default_engine().is_none().then(|| {
            tr!(
                "未检测到 TeX 发行版，请安装 MacTeX / TeX Live 后重试",
                "No TeX distribution found. Install MacTeX or TeX Live and try again"
            )
            .to_string()
        })
    }
}

/// Result of one compilation.
#[derive(Clone, Debug)]
pub struct CompileResult {
    pub success: bool,
    pub log: String,
    pub pdf: Option<PathBuf>,
    pub elapsed_ms: u128,
}

impl CompileResult {
    /// The most useful line of a failed compile, for the status strip.
    pub fn error_summary(&self) -> Option<String> {
        summarize_log(&self.log)
    }
}

/// Pull the first TeX error out of a compile log. `! LaTeX Error: …` and the
/// `file:line: message` shape printed with `-file-line-error` are the two
/// formats users actually see.
pub fn summarize_log(log: &str) -> Option<String> {
    let mut fallback = None;
    for line in log.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('!') {
            return Some(trimmed.to_string());
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("warning")
            || lower.contains("overfull")
            || lower.contains("underfull")
            || lower.contains("font info")
        {
            continue;
        }
        if fallback.is_none() {
            let file_line = trimmed
                .split_once(".tex:")
                .and_then(|(_, rest)| rest.split_once(':'))
                .is_some_and(|(line, _)| line.trim().parse::<usize>().is_ok());
            if lower.contains(": error") || lower.starts_with("error:") || file_line {
                fallback = Some(trimmed.to_string());
            }
        }
    }
    fallback
}

/// Build the command for one engine, rooted at the paper folder.
fn compile_command(engine: Engine, toolchain: &Toolchain, file_name: &str) -> Result<Command> {
    let (program, args): (PathBuf, Vec<&str>) = match engine {
        Engine::Latexmk => (
            toolchain
                .latexmk
                .clone()
                .ok_or_else(|| anyhow::anyhow!("latexmk not found"))?,
            vec![
                "-pdf",
                "-interaction=nonstopmode",
                "-synctex=1",
                "-file-line-error",
                file_name,
            ],
        ),
        Engine::LatexmkXe => (
            toolchain
                .latexmk
                .clone()
                .ok_or_else(|| anyhow::anyhow!("latexmk not found"))?,
            vec![
                "-xelatex",
                "-interaction=nonstopmode",
                "-synctex=1",
                "-file-line-error",
                file_name,
            ],
        ),
        Engine::XeLatex => (
            toolchain
                .xelatex
                .clone()
                .ok_or_else(|| anyhow::anyhow!("xelatex not found"))?,
            vec![
                "-interaction=nonstopmode",
                "-synctex=1",
                "-file-line-error",
                file_name,
            ],
        ),
        Engine::PdfLatex => (
            toolchain
                .pdflatex
                .clone()
                .ok_or_else(|| anyhow::anyhow!("pdflatex not found"))?,
            vec![
                "-interaction=nonstopmode",
                "-synctex=1",
                "-file-line-error",
                file_name,
            ],
        ),
    };
    let mut command = Command::new(&program);
    command.args(args);
    // latexmk shells out to the engine, so the TeX bin directory must be on
    // PATH even when the app was launched from Finder.
    if let Some(bin) = program.parent() {
        let mut dirs = vec![bin.to_path_buf()];
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        if let Ok(joined) = std::env::join_paths(dirs) {
            command.env("PATH", joined);
        }
    }
    Ok(command)
}

/// Compile a paper in its own folder.
pub fn compile(
    dir: &Path,
    main_tex: &Path,
    engine: Engine,
    toolchain: &Toolchain,
) -> CompileResult {
    let started = Instant::now();
    let file_name = main_tex
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "main.tex".to_string());
    let stem = main_tex
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "main".to_string());
    let pdf = dir.join(format!("{stem}.pdf"));

    let run = || -> std::io::Result<std::process::Output> {
        let mut command = compile_command(engine, toolchain, &file_name)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        command.current_dir(dir);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.output()
    };
    let output = match run() {
        Ok(output) => output,
        Err(error) => {
            return CompileResult {
                success: false,
                log: format!("{error}\n"),
                pdf: None,
                elapsed_ms: started.elapsed().as_millis(),
            };
        }
    };
    let aux = dir.join(format!("{stem}.aux"));
    let first_log = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    let retry = !output.status.success()
        && aux.is_file()
        && (first_log.contains(".aux")
            || first_log.contains("Emergency stop")
            || first_log.contains("corrupt"));
    let (output, retried) = if retry {
        let _ = fs::remove_file(&aux);
        match run() {
            Ok(output) => (output, true),
            Err(error) => {
                return CompileResult {
                    success: false,
                    log: format!("{error}\n"),
                    pdf: None,
                    elapsed_ms: started.elapsed().as_millis(),
                };
            }
        }
    } else {
        (output, false)
    };
    let elapsed_ms = started.elapsed().as_millis();
    match Ok::<_, std::io::Error>(output) {
        Ok(output) => {
            let mut log = String::new();
            log.push_str(&format!("$ {}\n", engine.label()));
            if retried {
                log.push_str(tr!(
                    "（辅助文件损坏，已重建并重试）\n",
                    "(auxiliary files rebuilt, retried)\n"
                ));
            }
            log.push_str(&String::from_utf8_lossy(&output.stdout));
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.trim().is_empty() {
                log.push_str(&stderr);
            }
            let success = output.status.success() && pdf.is_file();
            if !success {
                // latexmk hides the `!` lines from stdout; the engine log next
                // to the sources has the exact `file:line:` error.
                let engine_log = dir.join(format!("{stem}.log"));
                if let Ok(contents) = fs::read_to_string(&engine_log)
                    && contents.len() < 1_048_576
                    && !contents.trim().is_empty()
                {
                    log.push_str(&format!("\n--- {} ---\n", engine_log.display()));
                    log.push_str(&contents);
                }
            }
            CompileResult {
                success,
                log,
                pdf: pdf.is_file().then_some(pdf),
                elapsed_ms,
            }
        }
        Err(error) => CompileResult {
            success: false,
            log: format!("{}\n", error),
            pdf: None,
            elapsed_ms,
        },
    }
}

/// A forward-search hit: page (1-based) and position in PDF points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncPoint {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

/// An inverse-search hit: source file and 1-based line.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncSource {
    pub file: PathBuf,
    pub line: usize,
}

fn parse_synctex_value<'a>(output: &'a str, key: &str) -> Option<&'a str> {
    output
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}:")))
        .map(str::trim)
}

/// Parse the block `synctex view` prints.
pub fn parse_sync_view(output: &str) -> Option<SyncPoint> {
    let page = parse_synctex_value(output, "Page")?.parse::<usize>().ok()?;
    let x = parse_synctex_value(output, "x")?.parse::<f32>().ok()?;
    let y = parse_synctex_value(output, "y")?.parse::<f32>().ok()?;
    Some(SyncPoint { page, x, y })
}

/// Parse the block `synctex edit` prints.
pub fn parse_sync_edit(output: &str) -> Option<SyncSource> {
    let file = parse_synctex_value(output, "Input")?;
    let line = parse_synctex_value(output, "Line")?.parse::<usize>().ok()?;
    Some(SyncSource {
        file: PathBuf::from(file),
        line,
    })
}

/// Source → PDF lookup (SyncTeX forward search). `source` may be any `.tex`
/// included by the project's `pdf`.
pub fn forward_search(
    toolchain: &Toolchain,
    dir: &Path,
    pdf: &Path,
    source: &Path,
    line: usize,
    column: usize,
) -> Option<SyncPoint> {
    let tex = source.file_name()?.to_str()?.to_string();
    let args = vec![
        "view".to_string(),
        "-i".to_string(),
        format!("{line}:{column}:{tex}"),
        "-o".to_string(),
        pdf.file_name()?.to_str()?.to_string(),
    ];
    let output = run_synctex_in(toolchain, dir, &args)?;
    parse_sync_view(&output)
}

/// PDF → source lookup (SyncTeX inverse search). `x` and `y` are PDF points
/// measured from the top-left corner of the page.
pub fn inverse_search(
    toolchain: &Toolchain,
    dir: &Path,
    pdf: &Path,
    page: usize,
    x: f32,
    y: f32,
) -> Option<SyncSource> {
    let args = vec![
        "edit".to_string(),
        "-o".to_string(),
        format!("{page}:{x:.3}:{y:.3}:{}", pdf.file_name()?.to_str()?),
    ];
    let output = run_synctex_in(toolchain, dir, &args)?;
    parse_sync_edit(&output)
}

fn run_synctex_in(toolchain: &Toolchain, dir: &Path, args: &[String]) -> Option<String> {
    let program = toolchain.synctex.as_ref()?;
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Read the `\title{…}` from a document for the tab label.
pub fn document_title(source: &str) -> Option<String> {
    let start = source.find("\\title{")? + "\\title{".len();
    let mut depth = 1;
    let mut end = start;
    let bytes = source.as_bytes();
    let mut escaped = false;
    for (index, character) in source[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = start + index;
                    break;
                }
            }
            _ => {}
        }
        end = start + index + character.len_utf8();
    }
    if end <= start || end > bytes.len() {
        return None;
    }
    let title = source[start..end].trim();
    if title.is_empty() {
        return None;
    }
    Some(
        title
            .replace("\\\\", " ")
            .replace('{', "")
            .replace('}', "")
            .trim()
            .to_string(),
    )
}

/// Find the byte offset where a 1-based line starts.
pub fn line_start_offset(source: &str, line: usize) -> usize {
    let mut offset = 0;
    for (index, current) in source.split('\n').enumerate() {
        if index + 1 == line {
            return offset;
        }
        offset += current.len() + 1;
    }
    source.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_keeps_unicode_and_drops_path_separators() {
        assert_eq!(sanitize_name("  My/Paper: v2  "), "My Paper v2");
        assert_eq!(sanitize_name("论文初稿"), "论文初稿");
        assert_eq!(sanitize_name("   "), "");
    }

    #[test]
    fn unique_path_appends_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("Paper")).unwrap();
        assert_eq!(unique_path(root, "Paper"), root.join("Paper 2"));
        assert_eq!(unique_path(root, "Other"), root.join("Other"));
    }

    #[test]
    fn template_escapes_title_and_compiles_shape() {
        let template = paper_template("A&B 50%");
        assert!(template.contains("\\title{A\\&B 50\\%}"));
        assert!(template.starts_with("\\documentclass"));
        assert!(template.contains("\\end{document}"));
    }

    #[test]
    fn summarize_reports_the_first_error() {
        let log = "This is XeTeX\n! Undefined control sequence.\nl.7 \\foo\n";
        assert_eq!(
            summarize_log(log).as_deref(),
            Some("! Undefined control sequence.")
        );
        let log = "main.tex:12: LaTeX Error: Something bad.\n";
        assert_eq!(
            summarize_log(log).as_deref(),
            Some("main.tex:12: LaTeX Error: Something bad.")
        );
        // The engine log spells errors without a leading `!`.
        let log = "./main.tex:3: Undefined control sequence.\nl.3 \\foo\n";
        assert_eq!(
            summarize_log(log).as_deref(),
            Some("./main.tex:3: Undefined control sequence.")
        );
        assert!(summarize_log("all good").is_none());
        assert!(summarize_log("main.tex:9: LaTeX Warning: Font shape undefined").is_none());
    }

    #[test]
    fn create_paper_makes_a_project_and_avoids_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, tex) = create_paper(dir.path(), "My Paper").unwrap();
        assert_eq!(folder, dir.path().join("My Paper"));
        assert!(tex.is_file());
        assert!(folder.join("refs.bib").is_file());
        let text = fs::read_to_string(&tex).unwrap();
        assert!(text.contains("\\title{My Paper}"));
        let (second, _) = create_paper(dir.path(), "My Paper").unwrap();
        assert_eq!(second, dir.path().join("My Paper 2"));
    }

    #[test]
    fn parses_synctex_blocks() {
        let view = "SyncTeX result begin\nOutput:main.pdf\nPage:4\nx:171.855469\ny:321.230469\nh:171.855469\nv:446.683594\nSyncTeX result end\n";
        assert_eq!(
            parse_sync_view(view),
            Some(SyncPoint {
                page: 4,
                x: 171.855469,
                y: 321.230469
            })
        );
        let edit = "SyncTeX result begin\nOutput:main.pdf\nInput:/tmp/paper/main.tex\nLine:42\nColumn:-1\nSyncTeX result end\n";
        assert_eq!(
            parse_sync_edit(edit),
            Some(SyncSource {
                file: PathBuf::from("/tmp/paper/main.tex"),
                line: 42
            })
        );
    }

    #[test]
    fn document_title_handles_braces() {
        assert_eq!(
            document_title("\\title{Graph {N}eural Networks}\n").as_deref(),
            Some("Graph Neural Networks")
        );
        assert_eq!(document_title("\\documentclass{article}"), None);
    }

    #[test]
    fn line_offsets_point_at_line_starts() {
        let source = "a\nbb\nccc";
        assert_eq!(line_start_offset(source, 1), 0);
        assert_eq!(line_start_offset(source, 2), 2);
        assert_eq!(line_start_offset(source, 3), 5);
        assert_eq!(line_start_offset(source, 9), source.len());
    }

    #[test]
    fn rows_hide_build_artifacts_and_sort_folders_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("figure")).unwrap();
        fs::create_dir(root.join("zeta")).unwrap();
        fs::write(root.join("main.tex"), "").unwrap();
        fs::write(root.join("main.aux"), "").unwrap();
        fs::write(root.join("main.pdf"), "").unwrap();
        fs::write(root.join(".DS_Store"), "").unwrap();
        let expanded = HashSet::new();
        let rows = visible_rows(root, &expanded);
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["figure", "zeta", "main.pdf", "main.tex"]);
    }

    #[test]
    fn detects_xelatex_documents() {
        assert!(Engine::is_xe_document("\\usepackage{fontspec}"));
        assert!(Engine::is_xe_document("\\usepackage{amsmath,ctex}"));
        assert!(!Engine::is_xe_document("\\usepackage{amsmath}"));
    }

    /// Manual end-to-end check against the machine's TeX installation:
    /// `cargo test papers:: -- --ignored`.
    #[test]
    #[ignore = "requires a local TeX distribution"]
    fn compiles_template_and_round_trips_synctex() {
        let tools = Toolchain::detect();
        let Some(engine) = tools.default_engine() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let tex = dir.path().join("main.tex");
        fs::write(&tex, paper_template("SyncTeX check")).unwrap();
        let result = compile(dir.path(), &tex, engine, &tools);
        assert!(result.success, "{}", result.log);
        assert!(result.pdf.is_some());
        if tools.synctex.is_none() {
            return;
        }
        let pdf = tex.with_extension("pdf");
        let hit = forward_search(&tools, dir.path(), &pdf, &tex, 12, 0).expect("forward search");
        assert!(hit.page >= 1);
        let source = inverse_search(&tools, dir.path(), &pdf, hit.page, hit.x, hit.y)
            .expect("inverse search");
        assert!(source.line >= 1);
    }
}
