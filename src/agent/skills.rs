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

pub fn roots(library_root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![library_root.join("skills")];
    if let Some(config) = crate::config::config_path().parent() {
        roots.push(config.join("skills"));
    }
    roots
}

pub fn discover(library_root: &Path) -> Vec<Skill> {
    let mut skills = Vec::new();
    for root in roots(library_root) {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let skill = path.join("SKILL.md");
                if skill.is_file() {
                    if let Some(skill) = parse(&skill) {
                        skills.push(skill);
                    }
                }
            } else if path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
            {
                if let Some(skill) = parse(&path) {
                    skills.push(skill);
                }
            }
        }
    }
    skills.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    skills.dedup_by(|a, b| a.name == b.name);
    skills
}

pub fn read(library_root: &Path, name: &str) -> Option<(Skill, String)> {
    let skill = discover(library_root)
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
    let skills = discover(library_root);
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
