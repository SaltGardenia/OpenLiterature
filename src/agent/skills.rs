//! Local skill discovery. Skills are Markdown playbooks stored under
//! `<library>/skills` or the application config directory. The agent sees a
//! short catalogue in the system prompt and reads a full skill on demand.

use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

/// Skills found under one user-provided source.
#[derive(Clone, Debug, Default)]
pub struct PathSource {
    pub path: PathBuf,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PathScan {
    pub skills: Vec<Skill>,
    pub sources: Vec<PathSource>,
    pub errors: Vec<String>,
}

/// Deep enough for repository layouts such as
/// `.claude/skills/group/name/SKILL.md` without walking an entire source tree.
const MAX_SCAN_DEPTH: usize = 5;

pub fn roots(library_root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![library_root.join("skills")];
    if let Some(config) = crate::config::config_path().parent() {
        roots.push(config.join("skills"));
    }
    roots
}

/// Built-in roots plus the user-configured sources. The latter are resolved
/// from the workspace config on every scan so a synced workspace or an edited
/// path takes effect without restarting the app.
pub fn all_roots(library_root: &Path) -> Vec<PathBuf> {
    let mut roots = roots(library_root);
    roots.extend(crate::config::load().agent.skill_paths);
    let mut seen = std::collections::HashSet::new();
    roots.retain(|path| seen.insert(path.clone()));
    roots
}

/// Discover skills from the built-in library/config folders. Kept separate
/// from [`discover_all`] so unit tests do not depend on the user's local config.
pub fn discover(library_root: &Path) -> Vec<Skill> {
    discover_roots(&roots(library_root))
}

pub fn discover_all(library_root: &Path) -> Vec<Skill> {
    discover_roots(&all_roots(library_root))
}

/// Scan one explicit source. A source may be a Markdown file, a skill folder
/// containing `SKILL.md`, or a parent directory of skills.
pub fn scan_source(path: &Path) -> Vec<Skill> {
    discover_roots(std::slice::from_ref(&path.to_path_buf()))
}

/// Scan every configured source and keep per-source diagnostics for the
/// settings page. Duplicate skill names resolve to the first source.
pub fn scan_paths(paths: &[PathBuf]) -> PathScan {
    let mut scan = PathScan::default();
    let mut seen = std::collections::HashSet::new();
    for path in paths {
        let mut source = PathSource {
            path: path.clone(),
            names: Vec::new(),
        };
        if !path.exists() {
            scan.errors.push(format!("{}：路径不存在", path.display()));
            scan.sources.push(source);
            continue;
        }
        let found = scan_source(path);
        if found.is_empty() {
            scan.errors.push(format!(
                "{}：未找到 SKILL.md 或 skill Markdown 文件",
                path.display()
            ));
        }
        for skill in found {
            source.names.push(skill.name.clone());
            if seen.insert(skill.name.to_lowercase()) {
                scan.skills.push(skill);
            }
        }
        scan.sources.push(source);
    }
    scan.skills
        .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    scan
}

pub fn discover_roots(roots: &[PathBuf]) -> Vec<Skill> {
    let mut skills = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for root in roots {
        collect_root(root, &mut skills, &mut visited);
    }
    skills.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    skills.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    skills
}

fn collect_root(
    path: &Path,
    skills: &mut Vec<Skill>,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    if path.is_file() {
        if is_markdown(path)
            && let Some(skill) = parse(path)
        {
            skills.push(skill);
        }
        return;
    }
    if !path.is_dir() {
        return;
    }
    // Pointing directly at a skill folder should import that skill, not treat
    // its parent as a catalogue.
    let direct = path.join("SKILL.md");
    if direct.is_file() {
        if let Some(skill) = parse(&direct) {
            skills.push(skill);
        }
        return;
    }
    collect_dir(path, 0, true, skills, visited);
}

fn collect_dir(
    dir: &Path,
    depth: usize,
    is_root: bool,
    skills: &mut Vec<Skill>,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    let identity = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(identity) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if skip_scan_dir(&path) {
                continue;
            }
            let skill = path.join("SKILL.md");
            if skill.is_file() {
                if let Some(skill) = parse(&skill) {
                    skills.push(skill);
                }
                continue;
            }
            if depth + 1 < MAX_SCAN_DEPTH {
                collect_dir(&path, depth + 1, false, skills, visited);
            }
        } else if is_root
            && is_markdown(&path)
            && !is_project_document(&path)
            && let Some(skill) = parse(&path)
        {
            skills.push(skill);
        }
    }
}

fn is_project_document(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "readme"
            | "changelog"
            | "changes"
            | "license"
            | "licence"
            | "contributing"
            | "code_of_conduct"
            | "agents"
            | "claude"
    )
}

fn skip_scan_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    matches!(
        name,
        ".git"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "venv"
            | ".venv"
            | "__pycache__"
            | "site-packages"
    )
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

pub fn read(library_root: &Path, name: &str) -> Option<(Skill, String)> {
    let skill = discover_all(library_root)
        .into_iter()
        .find(|skill| skill.name.eq_ignore_ascii_case(name.trim()))?;
    let body = fs::read_to_string(&skill.path).ok()?;
    Some((skill, body))
}

fn parse(path: &Path) -> Option<Skill> {
    let text = fs::read_to_string(path).ok()?;
    let mut name = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .filter(|name| !name.eq_ignore_ascii_case("skills"))
        .unwrap_or("skill")
        .to_string();
    if path.extension().is_some() {
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            if !stem.eq_ignore_ascii_case("SKILL") {
                name = stem.to_string();
            }
        }
    }
    let mut description = String::new();
    if let Some(rest) = text.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let front = &rest[..end];
            for line in front.lines() {
                if let Some(value) = line.strip_prefix("name:") {
                    let value = value.trim().trim_matches(['"', '\'']);
                    if !value.is_empty() {
                        name = value.to_string();
                    }
                } else if let Some(value) = line.strip_prefix("description:") {
                    description = value.trim().trim_matches(['"', '\'']).to_string();
                }
            }
        }
    }
    if description.is_empty() {
        description = text
            .lines()
            .skip_while(|line| line.trim().is_empty() || line.trim() == "---" || line.contains(':'))
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim()
            .chars()
            .take(160)
            .collect();
    }
    Some(Skill {
        name,
        description,
        path: path.to_path_buf(),
    })
}

/// A compact catalogue appended to the system prompt.
pub fn prompt_section(library_root: &Path) -> String {
    let skills = discover_all(library_root);
    if skills.is_empty() {
        return String::new();
    }
    let mut section = String::from("\n可用 skills（需要详细步骤时用 skill_read 读取完整内容）：\n");
    for skill in skills.iter().take(40) {
        section.push_str(&format!("- {}：{}\n", skill.name, skill.description));
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_explicit_skill_folders_files_and_parent_directories() {
        let dir = tempfile::tempdir().unwrap();
        let direct = dir.path().join("direct");
        fs::create_dir_all(&direct).unwrap();
        fs::write(
            direct.join("SKILL.md"),
            "---\nname: direct-skill\ndescription: Direct\n---\nbody\n",
        )
        .unwrap();
        let loose = dir.path().join("loose.md");
        fs::write(
            &loose,
            "---\nname: loose-skill\ndescription: Loose file\n---\nbody\n",
        )
        .unwrap();
        let parent = dir.path().join("catalogue");
        let nested = parent.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            nested.join("SKILL.md"),
            "---\nname: nested-skill\ndescription: Nested\n---\nbody\n",
        )
        .unwrap();

        let skills = discover_roots(&[direct, loose, parent]);
        let names = skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["direct-skill", "loose-skill", "nested-skill"]);
    }

    #[test]
    fn scans_nested_skill_roots_and_reports_missing_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let deep = root.join(".agents").join("skills").join("papers");
        fs::create_dir_all(&deep).unwrap();
        fs::write(
            deep.join("SKILL.md"),
            "---\nname: deep-skill\ndescription: Deep layout\n---\nbody\n",
        )
        .unwrap();
        let missing = dir.path().join("missing");
        let scan = scan_paths(&[root, missing]);
        assert_eq!(scan.skills.len(), 1);
        assert_eq!(scan.skills[0].name, "deep-skill");
        assert_eq!(scan.sources.len(), 2);
        let names: Vec<&str> = scan.sources[0].names.iter().map(String::as_str).collect();
        assert_eq!(names, ["deep-skill"]);
        assert_eq!(scan.errors.len(), 1);
        assert!(scan.errors[0].contains("missing"));
    }

    #[test]
    fn parses_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("skills").join("paper-reading");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("SKILL.md"),
            "---\nname: deep-reading\ndescription: Read a paper section by section\n---\n\n# Steps\n",
        )
        .unwrap();
        let skills = discover(dir.path());
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "deep-reading");
        assert_eq!(skills[0].description, "Read a paper section by section");
    }
}
