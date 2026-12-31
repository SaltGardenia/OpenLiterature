//! Overleaf projects through Overleaf's Git integration.
//!
//! Importing clones the project into `papers/`, binding connects an existing
//! local folder to the same remote, and syncing commits local edits, merges
//! remote edits and pushes the result back. The Git metadata lives in the
//! machine-local config directory rather than inside the paper folder, so the
//! library can still be synced by the app's own workspace sync without nested
//! repositories leaking into it.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::fmt;
use url::Url;

use crate::config::OverleafBinding;
use crate::i18n::tr;
use crate::papers::tex::{Inline, parse_inline};

/// A parsed Overleaf project page or Git URL.
#[derive(Clone, Debug)]
pub struct ProjectLink {
    pub project_id: String,
    pub project_url: String,
    pub git_url: String,
    pub host: String,
}

/// Result shared by importing and binding.
#[derive(Clone, Debug)]
pub struct ProjectCheckout {
    pub folder: PathBuf,
    pub main_tex: Option<PathBuf>,
    pub branch: String,
}

/// A sync or bind operation stopped because overwriting either side would
/// lose someone's work. The UI shows these as a blocking conflict alert.
#[derive(Clone, Debug)]
pub struct SyncConflict {
    pub message: String,
    pub files: Vec<String>,
}

impl fmt::Display for SyncConflict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.message)?;
        if !self.files.is_empty() {
            write!(formatter, "（{}）", self.files.join("、"))?;
        }
        Ok(())
    }
}

impl std::error::Error for SyncConflict {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pulled: bool,
    pub pushed: bool,
    pub committed: bool,
}

impl SyncReport {
    pub fn message(self) -> String {
        match (self.pulled, self.committed) {
            (true, true) => tr!(
                "已合并 Overleaf 更新并推送本地修改",
                "Merged Overleaf changes and pushed local edits"
            )
            .to_string(),
            (true, false) => tr!("已拉取 Overleaf 更新", "Pulled Overleaf changes").to_string(),
            (false, true) => tr!("已推送本地修改", "Pushed local edits").to_string(),
            (false, false) => tr!("已是最新", "Already up to date").to_string(),
        }
    }
}

/// Parse the project page URL copied from Overleaf, or the Git URL shown in
/// the project's Git dialog. Only HTTPS is accepted so a token can never be
/// sent over a plain-text connection.
pub fn parse_project_link(raw: &str) -> Result<ProjectLink> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() {
        bail!("请输入 Overleaf 项目链接");
    }
    if raw.starts_with("http://") {
        bail!("请使用 HTTPS 的 Overleaf 链接");
    }
    if raw.starts_with("git@") {
        bail!("请粘贴 HTTPS Git 地址，不要使用 SSH 地址");
    }

    // A bare project id is convenient when copying from the project page.
    if !raw.contains('.') && !raw.contains('/') && is_project_id(raw) {
        return Ok(ProjectLink {
            project_id: raw.to_string(),
            project_url: format!("https://www.overleaf.com/project/{raw}"),
            git_url: format!("https://git.overleaf.com/{raw}"),
            host: "git.overleaf.com".to_string(),
        });
    }

    let normalized = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let url = Url::parse(&normalized).map_err(|_| anyhow!("Overleaf 链接格式不正确"))?;
    if url.scheme() != "https" {
        bail!("请使用 HTTPS 的 Overleaf 链接");
    }
    if url.password().is_some() {
        bail!("链接中不能包含密码，请把访问令牌填在单独输入框");
    }
    if !matches!(url.username(), "" | "git") {
        bail!("请使用 Overleaf 项目页或 Git 地址，不要把用户名写进链接");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("Overleaf 链接缺少主机名"))?
        .to_ascii_lowercase();
    let authority = if let Some(port) = url.port() {
        format!("{host}:{port}")
    } else {
        host.clone()
    };

    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default();
    let id_from = |prefix: &str| {
        segments
            .iter()
            .position(|segment| *segment == prefix)
            .and_then(|index| segments.get(index + 1))
            .copied()
    };

    // The cloud deployments use a shared Git host. cn.overleaf.com mirrors the
    // same project ids, so its Git remote is still git.overleaf.com.
    if host == "overleaf.com" || host.ends_with(".overleaf.com") {
        let id = if host.starts_with("git.") {
            segments.first().copied()
        } else {
            id_from("project").or_else(|| id_from("git"))
        }
        .filter(|id| is_project_id(id))
        .ok_or_else(|| anyhow!("链接中没有找到 Overleaf 项目 ID"))?;
        return Ok(ProjectLink {
            project_id: id.to_string(),
            project_url: format!("https://www.overleaf.com/project/{id}"),
            git_url: format!("https://git.overleaf.com/{id}"),
            host: "git.overleaf.com".to_string(),
        });
    }

    // Overleaf Server Pro exposes `<host>/project/<id>` and clones from
    // `<host>/git/<id>`.
    let id = id_from("project")
        .or_else(|| id_from("git"))
        .filter(|id| is_project_id(id))
        .ok_or_else(|| anyhow!("链接中没有找到 Overleaf 项目 ID"))?;
    let origin = format!("https://{authority}");
    Ok(ProjectLink {
        project_id: id.to_string(),
        project_url: format!("{origin}/project/{id}"),
        git_url: format!("{origin}/git/{id}"),
        host: authority,
    })
}

fn is_project_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

/// Overleaf issues one token per account and project host.
pub fn token_identity(host: &str) -> String {
    format!("overleaf:{}", host.trim().to_ascii_lowercase())
}

/// Identity for a stored binding, which keeps the Git URL rather than the
/// project page. File-server URLs fall back to the URL itself.
pub fn token_identity_for_git_url(git_url: &str) -> String {
    let host = Url::parse(git_url)
        .ok()
        .and_then(|url| {
            let mut host = url.host_str()?.to_ascii_lowercase();
            if let Some(port) = url.port() {
                host.push_str(&format!(":{port}"));
            }
            Some(host)
        })
        .unwrap_or_else(|| git_url.trim().to_string());
    token_identity(&host)
}

/// The folder path below `papers/` used as the binding key in workspace
/// config. A binding always names one project folder, never the papers root.
pub fn binding_key(papers_root: &Path, folder: &Path) -> Option<String> {
    let relative = folder.strip_prefix(papers_root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether a folder looks like a LaTeX project. Used to decide whether the
/// papers context menu offers Overleaf binding.
pub fn contains_tex(folder: &Path) -> bool {
    fn walk(dir: &Path, depth: usize) -> bool {
        if depth > 6 {
            return false;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                if walk(&path, depth + 1) {
                    return true;
                }
            } else if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("tex"))
            {
                return true;
            }
        }
        false
    }
    walk(folder, 0)
}

fn root_tex_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("tex"))
        })
        .collect();
    files.sort_by(|left, right| {
        let left_main = left
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("main.tex"));
        let right_main = right
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("main.tex"));
        right_main.cmp(&left_main).then_with(|| {
            left.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .cmp(
                    &right
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                )
        })
    });
    files
}

pub fn main_tex(folder: &Path) -> Option<PathBuf> {
    root_tex_files(folder).into_iter().next()
}

fn project_folder_name(folder: &Path, project_id: &str) -> String {
    for tex in root_tex_files(folder) {
        let Ok(source) = fs::read_to_string(&tex) else {
            continue;
        };
        let Some(title) = crate::papers::document_title(&source) else {
            continue;
        };
        let plain = inline_text(parse_inline(&title));
        let name = crate::papers::sanitize_name(&plain);
        if !name.is_empty() {
            return name;
        }
    }
    let fallback = format!("Overleaf {project_id}");
    let name = crate::papers::sanitize_name(&fallback);
    if name.is_empty() {
        project_id.to_string()
    } else {
        name
    }
}

fn inline_text(runs: Vec<Inline>) -> String {
    let mut text = String::new();
    for run in runs {
        match run {
            Inline::Text { text: part, .. } => text.push_str(&part),
            Inline::Math { latex } => text.push_str(&latex),
            Inline::LineBreak => text.push(' '),
            Inline::Footnote(nested) => {
                text.push(' ');
                text.push_str(&inline_text(nested));
            }
            Inline::Cite { keys } | Inline::Ref { target: keys } => text.push_str(&keys),
        }
    }
    text
}

fn folder_is_empty(folder: &Path) -> bool {
    fs::read_dir(folder)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(true)
}

/// Machine-local Git metadata for one Overleaf remote. The paper folder only
/// contains the working tree, keeping the synced library free of nested repos.
pub fn repo_dir(repos_root: &Path, git_url: &str) -> PathBuf {
    let digest = Sha256::digest(git_url.trim().as_bytes());
    let hex: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    repos_root.join(format!("{hex}.git"))
}

/// Remove the machine-local Git metadata for a project. Paper sources are not
/// touched; this is called when the project folder leaves the library.
pub fn remove_repo(repos_root: &Path, git_url: &str) -> Result<()> {
    let repo = repo_dir(repos_root, git_url);
    if repo.exists() {
        fs::remove_dir_all(&repo)
            .with_context(|| format!("removing Overleaf cache {}", repo.display()))?;
    }
    Ok(())
}

/// Point the machine-local Git metadata at a renamed or moved project folder.
pub fn update_worktree(repos_root: &Path, git_url: &str, folder: &Path) -> Result<()> {
    let repo = repo_dir(repos_root, git_url);
    if !repo.is_dir() {
        return Ok(());
    }
    set_worktree(&repo, folder, "")
}

pub fn import_project(
    repos_root: &Path,
    papers_root: &Path,
    link: &ProjectLink,
    token: &str,
) -> Result<ProjectCheckout> {
    if token.trim().is_empty() {
        bail!("请输入 Overleaf Git 访问令牌");
    }
    crate::papers::ensure_root(papers_root)?;
    let repo = repo_dir(repos_root, &link.git_url);
    if repo.exists() {
        bail!("该 Overleaf 项目已有本机同步缓存；请直接绑定已有论文文件夹");
    }
    let temp = crate::papers::unique_path(
        papers_root,
        &format!(".overleaf-import-{}", &link.project_id),
    );
    let mut worktree = temp.clone();
    let outcome = (|| -> Result<ProjectCheckout> {
        clone_separate(&repo, &link.git_url, token, papers_root, &temp)?;
        detach_git_file(&temp)?;
        let actual = current_branch(&repo, &temp, token).unwrap_or_else(|| "main".to_string());
        let branch = if head_exists(&repo, &temp, token)? {
            actual
        } else {
            let _ = repo_git(
                &repo,
                &temp,
                token,
                &["symbolic-ref", "HEAD", "refs/heads/main"],
            );
            "main".to_string()
        };
        let title = project_folder_name(&temp, &link.project_id);
        let folder = crate::papers::unique_path(papers_root, &title);
        if folder != temp {
            fs::rename(&temp, &folder)
                .with_context(|| format!("moving imported project to {}", folder.display()))?;
            worktree = folder.clone();
            set_worktree(&repo, &folder, token)?;
        }
        write_excludes(&repo, &folder)?;
        Ok(ProjectCheckout {
            main_tex: main_tex(&folder),
            folder,
            branch,
        })
    })();
    if outcome.is_err() {
        let _ = fs::remove_dir_all(&worktree);
        let _ = fs::remove_dir_all(&repo);
    }
    outcome
}

/// Create the local Git metadata for a project folder, or clone the remote
/// when the folder is empty.
pub fn bind_folder(
    repos_root: &Path,
    papers_root: &Path,
    folder: &Path,
    link: &ProjectLink,
    token: &str,
) -> Result<ProjectCheckout> {
    if token.trim().is_empty() {
        bail!("请输入 Overleaf Git 访问令牌");
    }
    if !folder.is_dir() {
        bail!("论文文件夹不存在：{}", folder.display());
    }
    if folder.join(".git").exists() {
        bail!("该文件夹已经是 Git 仓库；请先移除其中的 .git 再绑定 Overleaf");
    }
    let repo = repo_dir(repos_root, &link.git_url);
    if repo.exists() {
        // A previous attempt may have fetched or merged before a network
        // failure. Reuse it when it still points at the same local folder.
        if repo_worktree(&repo, token).as_deref() == Some(folder) {
            ensure_remote(&repo, folder, token, &link.git_url)?;
            let branch = detect_remote_branch(&link.git_url, token)?
                .or_else(|| current_branch(&repo, folder, token))
                .unwrap_or_else(|| "main".to_string());
            let binding = OverleafBinding {
                project_id: link.project_id.clone(),
                project_url: link.project_url.clone(),
                git_url: link.git_url.clone(),
                branch: branch.clone(),
                last_sync: None,
            };
            sync_project(repos_root, folder, &binding, token)?;
            return Ok(ProjectCheckout {
                folder: folder.to_path_buf(),
                main_tex: main_tex(folder),
                branch,
            });
        }
        bail!("该 Overleaf 项目已绑定到另一个论文文件夹");
    }

    let remote_branch = detect_remote_branch(&link.git_url, token)?;
    let branch = remote_branch.clone().unwrap_or_else(|| "main".to_string());
    let outcome = if folder_is_empty(folder) {
        (|| -> Result<ProjectCheckout> {
            clone_separate(&repo, &link.git_url, token, papers_root, folder)?;
            detach_git_file(folder)?;
            let actual = current_branch(&repo, folder, token).unwrap_or_else(|| branch.clone());
            let branch = if head_exists(&repo, folder, token)? {
                actual.clone()
            } else {
                branch
            };
            if actual != branch {
                let _ = repo_git(
                    &repo,
                    folder,
                    token,
                    &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
                );
            }
            write_excludes(&repo, folder)?;
            Ok(ProjectCheckout {
                folder: folder.to_path_buf(),
                main_tex: main_tex(folder),
                branch,
            })
        })()
    } else {
        (|| -> Result<ProjectCheckout> {
            init_repo(&repo, folder, link, &branch, token)?;
            write_excludes(&repo, folder)?;
            commit_local(&repo, folder, token)?;
            if remote_branch.is_some() {
                fetch_branch(&repo, folder, token, &branch)?;
                if !head_exists(&repo, folder, token)? {
                    // Nothing tracked locally: the remote snapshot is the
                    // initial content. Untracked build output is left alone.
                    repo_git(
                        &repo,
                        folder,
                        token,
                        &["checkout", "-B", &branch, &format!("origin/{branch}")],
                    )?;
                } else if is_ancestor(&repo, folder, token, &format!("origin/{branch}"), "HEAD")? {
                    // Local already contains the remote tip; pushing adds the
                    // local commits without rewriting anyone else's work.
                } else if is_ancestor(&repo, folder, token, "HEAD", &format!("origin/{branch}"))? {
                    repo_git_ok(
                        &repo,
                        folder,
                        token,
                        &["merge", "--ff-only", &format!("origin/{branch}")],
                    )?;
                } else {
                    // Unrelated or diverged histories. Never merge with a
                    // conflict strategy: identical snapshots can safely adopt
                    // the remote history, anything else stops before touching
                    // either side.
                    let diff = repo_git(
                        &repo,
                        folder,
                        token,
                        &["diff", "--name-status", "HEAD", &format!("origin/{branch}")],
                    )?;
                    if !diff.status.success() {
                        return Err(friendly_git_error(diff));
                    }
                    let differences = diff_paths(&diff.stdout);
                    if differences.is_empty() {
                        repo_git_ok(
                            &repo,
                            folder,
                            token,
                            &["reset", "--soft", &format!("origin/{branch}")],
                        )?;
                    } else {
                        return Err(anyhow!(SyncConflict {
                            message: tr!(
                                "本地论文文件夹与 Overleaf 项目内容不一致，已停止绑定；没有上传或覆盖任何文件。请先手动对齐两边内容，或从 Overleaf 导入到新的论文文件夹。",
                                "The local paper folder and the Overleaf project differ, so binding stopped without uploading or overwriting anything. Reconcile the two copies first, or import the project into a new folder."
                            )
                            .to_string(),
                            files: differences,
                        }));
                    }
                }
            }
            if head_exists(&repo, folder, token)? {
                push(&repo, folder, token, &branch)?;
            }
            Ok(ProjectCheckout {
                folder: folder.to_path_buf(),
                main_tex: main_tex(folder),
                branch,
            })
        })()
    };
    if outcome.is_err() {
        // Binding never owns the local files. Drop the metadata created by the
        // failed attempt so a retry starts from a clean comparison; the paper
        // folder itself is left exactly as it was.
        let _ = fs::remove_dir_all(&repo);
    }
    outcome
}

pub fn sync_project(
    repos_root: &Path,
    folder: &Path,
    binding: &OverleafBinding,
    token: &str,
) -> Result<SyncReport> {
    if token.trim().is_empty() {
        bail!("本机没有保存该 Overleaf 账户的访问令牌，请重新绑定");
    }
    if !folder.is_dir() {
        bail!("论文文件夹不存在：{}", folder.display());
    }
    let repo = repo_dir(repos_root, &binding.git_url);
    if !repo.is_dir() {
        bail!("本机缺少该项目的 Overleaf 同步缓存，请重新绑定");
    }
    let branch = if binding.branch.trim().is_empty() {
        "main"
    } else {
        binding.branch.trim()
    };
    ensure_remote(&repo, folder, token, &binding.git_url)?;
    write_excludes(&repo, folder)?;
    let committed = commit_local(&repo, folder, token)?;

    let mut pulled = false;
    if remote_branch_exists(&binding.git_url, branch, token)? {
        fetch_branch(&repo, folder, token, branch)?;
        if !head_exists(&repo, folder, token)? {
            repo_git(
                &repo,
                folder,
                token,
                &["checkout", "-B", branch, &format!("origin/{branch}")],
            )?;
            pulled = true;
        } else if is_ancestor(&repo, folder, token, &format!("origin/{branch}"), "HEAD")? {
            // Local already contains the remote tip.
        } else if is_ancestor(&repo, folder, token, "HEAD", &format!("origin/{branch}"))? {
            repo_git(
                &repo,
                folder,
                token,
                &["merge", "--ff-only", &format!("origin/{branch}")],
            )?;
            pulled = true;
        } else {
            // Overleaf keeps one linear history and rejects non-linear pushes,
            // so replay local commits on top of the remote tip instead of
            // creating merge commits during routine syncs.
            let output = repo_git(
                &repo,
                folder,
                token,
                &[
                    "-c",
                    "user.name=OpenLiterature",
                    "-c",
                    "user.email=openliterature@localhost",
                    "-c",
                    "commit.gpgsign=false",
                    "rebase",
                    &format!("origin/{branch}"),
                ],
            )?;
            if output.status.success() {
                pulled = true;
            } else {
                let unresolved = match resolve_conflicts(&repo, folder, token) {
                    Ok(unresolved) => unresolved,
                    Err(error) => {
                        let _ = repo_git(&repo, folder, token, &["rebase", "--abort"]);
                        return Err(error);
                    }
                };
                if unresolved.is_empty() {
                    if let Err(error) = repo_git_ok(
                        &repo,
                        folder,
                        token,
                        &[
                            "-c",
                            "user.name=OpenLiterature",
                            "-c",
                            "user.email=openliterature@localhost",
                            "-c",
                            "commit.gpgsign=false",
                            "rebase",
                            "--continue",
                        ],
                    ) {
                        let _ = repo_git(&repo, folder, token, &["rebase", "--abort"]);
                        return Err(error);
                    }
                    pulled = true;
                } else {
                    let _ = repo_git(&repo, folder, token, &["rebase", "--abort"]);
                    return Err(anyhow!(SyncConflict {
                        message: tr!(
                            "本地与 Overleaf 都有修改，同步已停止，双方内容都没有被覆盖。请先在论文中解决下列文件的冲突，再重新同步。",
                            "Both the local folder and Overleaf changed. Sync stopped without overwriting either side. Resolve the conflicts in these files, then sync again."
                        )
                        .to_string(),
                        files: unresolved,
                    }));
                }
            }
        }
    }

    if head_exists(&repo, folder, token)? {
        push(&repo, folder, token, branch)?;
    }
    Ok(SyncReport {
        pulled,
        pushed: true,
        committed,
    })
}

fn resolve_conflicts(repo: &Path, folder: &Path, token: &str) -> Result<Vec<String>> {
    let output = repo_git(
        repo,
        folder,
        token,
        &["diff", "--name-only", "--diff-filter=U"],
    )?;
    if !output.status.success() {
        return Ok(vec!["未知文件".to_string()]);
    }
    let paths: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    let mut unresolved = Vec::new();
    for path in paths {
        let Some(base) = git_stage(repo, folder, token, 1, &path) else {
            unresolved.push(path);
            continue;
        };
        let Some(ours) = git_stage(repo, folder, token, 2, &path) else {
            unresolved.push(path);
            continue;
        };
        let Some(theirs) = git_stage(repo, folder, token, 3, &path) else {
            unresolved.push(path);
            continue;
        };
        let Some(base_text) = String::from_utf8(base).ok() else {
            unresolved.push(path);
            continue;
        };
        let Some(ours_text) = String::from_utf8(ours).ok() else {
            unresolved.push(path);
            continue;
        };
        let Some(theirs_text) = String::from_utf8(theirs).ok() else {
            unresolved.push(path);
            continue;
        };
        let outcome = crate::papers::merge::merge(&base_text, &ours_text, &theirs_text);
        if !outcome.conflicts.is_empty() {
            unresolved.push(path);
            continue;
        }
        let target = folder.join(&path);
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(&target, outcome.merged).is_err() {
            unresolved.push(path);
            continue;
        }
        let _ = repo_git(repo, folder, token, &["add", "--", &path]);
    }
    Ok(unresolved)
}

fn git_stage(repo: &Path, folder: &Path, token: &str, stage: u8, path: &str) -> Option<Vec<u8>> {
    let spec = format!(":{stage}:{path}");
    let output = repo_git(repo, folder, token, &["show", &spec]).ok()?;
    output.status.success().then_some(output.stdout)
}

fn clone_separate(
    repo: &Path,
    git_url: &str,
    token: &str,
    cwd: &Path,
    target: &Path,
) -> Result<()> {
    if let Some(parent) = repo.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let output = run_git(
        cwd,
        token,
        &[
            "clone",
            "--separate-git-dir",
            &repo.to_string_lossy(),
            git_url,
            &target.to_string_lossy(),
        ],
    )?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    Ok(())
}

fn detach_git_file(folder: &Path) -> Result<()> {
    let pointer = folder.join(".git");
    if pointer.is_file() {
        fs::remove_file(&pointer)
            .with_context(|| format!("removing Git pointer {}", pointer.display()))?;
    } else if pointer.exists() {
        bail!("Overleaf 克隆没有生成独立的 Git 目录");
    }
    Ok(())
}

fn init_repo(
    repo: &Path,
    folder: &Path,
    link: &ProjectLink,
    branch: &str,
    token: &str,
) -> Result<()> {
    if let Some(parent) = repo.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let output = run_git(folder, token, &["init", "--bare", &repo.to_string_lossy()])?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    for (key, value) in [
        ("core.bare", "false"),
        ("core.worktree", &folder.to_string_lossy()),
        ("core.autocrlf", "false"),
    ] {
        repo_git_ok(repo, folder, token, &["config", key, value])?;
    }
    repo_git_ok(
        repo,
        folder,
        token,
        &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
    )?;
    ensure_remote(repo, folder, token, &link.git_url)?;
    Ok(())
}

fn ensure_remote(repo: &Path, folder: &Path, token: &str, git_url: &str) -> Result<()> {
    let remotes = repo_git(repo, folder, token, &["remote"])?;
    let has_origin = remotes.status.success()
        && String::from_utf8_lossy(&remotes.stdout)
            .lines()
            .any(|line| line.trim() == "origin");
    if has_origin {
        let current = repo_git(repo, folder, token, &["remote", "get-url", "origin"])?;
        if current.status.success() && String::from_utf8_lossy(&current.stdout).trim() != git_url {
            repo_git_ok(
                repo,
                folder,
                token,
                &["remote", "set-url", "origin", git_url],
            )?;
        }
    } else {
        repo_git_ok(repo, folder, token, &["remote", "add", "origin", git_url])?;
    }
    Ok(())
}

fn set_worktree(repo: &Path, folder: &Path, token: &str) -> Result<()> {
    let output = run_git(
        folder,
        token,
        &[
            &format!("--git-dir={}", repo.display()),
            "config",
            "core.worktree",
            &folder.to_string_lossy(),
        ],
    )?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    Ok(())
}

fn repo_worktree(repo: &Path, token: &str) -> Option<PathBuf> {
    let output = run_git(
        repo.parent().unwrap_or(Path::new(".")),
        token,
        &[
            &format!("--git-dir={}", repo.display()),
            "config",
            "core.worktree",
        ],
    )
    .ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}

fn current_branch(repo: &Path, folder: &Path, token: &str) -> Option<String> {
    repo_git(repo, folder, token, &["symbolic-ref", "--short", "HEAD"])
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|branch| !branch.is_empty())
}

fn head_exists(repo: &Path, folder: &Path, token: &str) -> Result<bool> {
    let output = repo_git(repo, folder, token, &["rev-parse", "--verify", "HEAD"])?;
    Ok(output.status.success())
}

fn commit_local(repo: &Path, folder: &Path, token: &str) -> Result<bool> {
    repo_git_ok(repo, folder, token, &["add", "-A"])?;
    let diff = repo_git(repo, folder, token, &["diff", "--cached", "--quiet"])?;
    if diff.status.success() {
        return Ok(false);
    }
    if diff.status.code() != Some(1) {
        return Err(friendly_git_error(diff));
    }
    repo_git_ok(
        repo,
        folder,
        token,
        &[
            "-c",
            "user.name=OpenLiterature",
            "-c",
            "user.email=openliterature@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            &format!("OpenLiterature sync {}", unix_timestamp()),
        ],
    )?;
    Ok(true)
}

fn detect_remote_branch(git_url: &str, token: &str) -> Result<Option<String>> {
    let output = run_git(
        Path::new("."),
        token,
        &["ls-remote", "--symref", git_url, "HEAD"],
    )?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("ref: refs/heads/")
            && let Some((branch, _)) = rest.split_once('\t')
            && !branch.is_empty()
        {
            return Ok(Some(branch.to_string()));
        }
    }
    Ok(None)
}

fn remote_branch_exists(git_url: &str, branch: &str, token: &str) -> Result<bool> {
    let output = run_git(
        Path::new("."),
        token,
        &[
            "ls-remote",
            "--heads",
            git_url,
            &format!("refs/heads/{branch}"),
        ],
    )?;
    if !output.status.success() {
        return Err(friendly_git_error(output));
    }
    Ok(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
}

fn fetch_branch(repo: &Path, folder: &Path, token: &str, branch: &str) -> Result<()> {
    repo_git_ok(
        repo,
        folder,
        token,
        &[
            "fetch",
            "--prune",
            "origin",
            &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
        ],
    )?;
    Ok(())
}

fn push(repo: &Path, folder: &Path, token: &str, branch: &str) -> Result<()> {
    let output = repo_git(
        repo,
        folder,
        token,
        &["push", "-u", "origin", &format!("HEAD:refs/heads/{branch}")],
    )?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
        if stderr.contains("non-fast-forward")
            || stderr.contains("fetch first")
            || stderr.contains("rejected")
        {
            return Err(anyhow!(SyncConflict {
                message: tr!(
                    "Overleaf 上已经有了其他人的新修改，上传已停止，远端没有被覆盖。请重新同步，先把远端修改合并到本地。",
                    "Someone else pushed new changes to Overleaf, so the upload stopped without overwriting the remote. Sync again to merge those changes first."
                )
                .to_string(),
                files: Vec::new(),
            }));
        }
        return Err(friendly_git_error(output));
    }
    Ok(())
}

/// Paths reported by `git diff --name-status`, keeping renames readable.
fn diff_paths(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| {
            let path = line.split('\t').next_back()?.trim();
            (!path.is_empty()).then(|| path.to_string())
        })
        .collect()
}

fn is_ancestor(
    repo: &Path,
    folder: &Path,
    token: &str,
    ancestor: &str,
    descendant: &str,
) -> Result<bool> {
    let output = repo_git(
        repo,
        folder,
        token,
        &["merge-base", "--is-ancestor", ancestor, descendant],
    )?;
    Ok(output.status.success())
}

fn write_excludes(repo: &Path, folder: &Path) -> Result<()> {
    let info = repo.join("info");
    fs::create_dir_all(&info).with_context(|| format!("creating {}", info.display()))?;
    let mut text = String::from(
        "# OpenLiterature Overleaf sync: local TeX build output\n\
         .DS_Store\n\
         .preview/\n\
         **/.preview/\n\
         *.aux\n\
         *.bbl\n\
         *.blg\n\
         *.fdb_latexmk\n\
         *.fls\n\
         *.log\n\
         *.out\n\
         *.synctex.gz\n\
         *.synctex(busy)\n\
         *.toc\n\
         *.run.xml\n",
    );
    for tex in root_tex_files(folder) {
        if let Some(stem) = tex.file_stem() {
            text.push_str(&format!("/{}.pdf\n", stem.to_string_lossy()));
        }
    }
    fs::write(info.join("exclude"), text)
        .with_context(|| format!("writing {}", info.join("exclude").display()))?;
    Ok(())
}

fn repo_git(repo: &Path, folder: &Path, token: &str, args: &[&str]) -> Result<Output> {
    let mut full = vec![
        format!("--git-dir={}", repo.display()),
        format!("--work-tree={}", folder.display()),
    ];
    full.extend(args.iter().map(|arg| (*arg).to_string()));
    let refs: Vec<&str> = full.iter().map(String::as_str).collect();
    run_git(folder, token, &refs)
}

fn repo_git_ok(repo: &Path, folder: &Path, token: &str, args: &[&str]) -> Result<String> {
    let output = repo_git(repo, folder, token, args)?;
    if !output.status.success() {
        return Err(anyhow!(
            "git {} 失败：{}",
            args.join(" "),
            friendly_git_error(output)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn run_git(cwd: &Path, token: &str, args: &[&str]) -> Result<Output> {
    let binary = std::env::var("OPENLITERATURE_GIT").unwrap_or_else(|_| "git".to_string());
    let mut command = Command::new(binary);
    command
        .current_dir(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .env("LC_ALL", "C")
        .env("LANG", "C");
    if !token.is_empty() {
        let auth = STANDARD.encode(format!("git:{token}"));
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {auth}"));
    }
    if let Some(proxy) = crate::net::subprocess_proxy_url() {
        command
            .env("HTTP_PROXY", &proxy)
            .env("HTTPS_PROXY", &proxy)
            .env("http_proxy", &proxy)
            .env("https_proxy", &proxy)
            .env("ALL_PROXY", &proxy)
            .env("NO_PROXY", "localhost,127.0.0.1")
            .env("no_proxy", "localhost,127.0.0.1");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            anyhow!("未找到 git 命令，请先安装 Git 并确保它在 PATH 中")
        } else {
            anyhow!("无法运行 git：{error}")
        }
    })
}

fn friendly_git_error(output: Output) -> anyhow::Error {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let text = if stderr.is_empty() { stdout } else { stderr };
    let lower = text.to_lowercase();
    if lower.contains("authentication failed")
        || lower.contains("access denied")
        || lower.contains("invalid credentials")
        || lower.contains("401")
        || lower.contains("403")
        || lower.contains("could not read username")
        || lower.contains("permission denied")
    {
        return anyhow!("Overleaf 认证失败，请检查 Git 访问令牌是否是账户设置中生成的有效令牌");
    }
    if lower.contains("repository not found")
        || lower.contains("project not found")
        || lower.contains("404")
    {
        return anyhow!("Overleaf 项目不存在，或当前令牌没有该项目的访问权限：{text}");
    }
    if lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("rejected")
    {
        return anyhow!("Overleaf 上已有新修改，请稍后重试同步：{text}");
    }
    if text.is_empty() {
        anyhow!("git 操作失败（exit {:?}）", output.status.code())
    } else {
        anyhow!("git 操作失败：{text}")
    }
}

fn unix_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_available() -> bool {
        Command::new("git").arg("--version").output().is_ok()
    }

    fn git_in(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn bare_remote_with_paper(dir: &Path) -> PathBuf {
        bare_remote_with_content(
            dir,
            "\\documentclass{article}\n\\title{Shared Paper}\n\\begin{document}\\maketitle\n\\end{document}\n",
        )
    }

    fn bare_remote_with_content(dir: &Path, content: &str) -> PathBuf {
        let remote = dir.join("remote.git");
        git_in(dir, &["init", "--bare", remote.to_str().unwrap()]);
        let seed = dir.join("seed");
        git_in(
            dir,
            &["clone", remote.to_str().unwrap(), seed.to_str().unwrap()],
        );
        fs::write(seed.join("main.tex"), content).unwrap();
        git_in(&seed, &["add", "-A"]);
        git_in(
            &seed,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "seed",
            ],
        );
        git_in(&seed, &["push", "origin", "HEAD:refs/heads/main"]);
        git_in(&seed, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        remote
    }

    fn link_for(remote: &Path) -> ProjectLink {
        ProjectLink {
            project_id: "abc123".to_string(),
            project_url: "https://www.overleaf.com/project/abc123".to_string(),
            git_url: remote.display().to_string(),
            host: "git.overleaf.com".to_string(),
        }
    }

    #[test]
    fn parses_cloud_and_server_links() {
        let cloud = parse_project_link("https://www.overleaf.com/project/abc123").unwrap();
        assert_eq!(cloud.git_url, "https://git.overleaf.com/abc123");
        assert_eq!(cloud.project_url, "https://www.overleaf.com/project/abc123");

        let cn = parse_project_link("https://cn.overleaf.com/project/abc123").unwrap();
        assert_eq!(cn.git_url, "https://git.overleaf.com/abc123");

        let git = parse_project_link("https://git.overleaf.com/abc123").unwrap();
        assert_eq!(git.project_id, "abc123");

        let server = parse_project_link("https://latex.example.edu/project/xyz_9").unwrap();
        assert_eq!(server.git_url, "https://latex.example.edu/git/xyz_9");

        assert!(parse_project_link("http://www.overleaf.com/project/abc123").is_err());
        assert!(parse_project_link("https://www.overleaf.com/project/").is_err());
        assert!(parse_project_link("https://evil.example/anything").is_err());
    }

    #[test]
    fn binding_keys_are_relative_to_papers() {
        let root = Path::new("/library/papers");
        assert_eq!(
            binding_key(root, &root.join("Group/Paper")),
            Some("Group/Paper".to_string())
        );
        assert_eq!(binding_key(root, root), None);
    }

    #[test]
    fn token_identity_matches_the_stored_host() {
        assert_eq!(
            token_identity_for_git_url("https://git.overleaf.com/abc123"),
            "overleaf:git.overleaf.com"
        );
        assert_eq!(
            token_identity_for_git_url("https://latex.example.edu:8443/git/abc123"),
            "overleaf:latex.example.edu:8443"
        );
    }

    #[test]
    fn imports_and_syncs_local_edits() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_paper(sandbox.path());
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        fs::create_dir_all(&papers).unwrap();
        let link = link_for(&remote);
        let checkout = import_project(&repos, &papers, &link, "test-token").unwrap();
        assert_eq!(
            checkout.folder.file_name().unwrap().to_string_lossy(),
            "Shared Paper"
        );
        assert!(checkout.folder.join("main.tex").is_file());
        assert!(!checkout.folder.join(".git").exists());

        fs::write(
            checkout.folder.join("main.tex"),
            "\\documentclass{article}\n\\title{Shared Paper}\n% local edit\n\\begin{document}\\end{document}\n",
        )
        .unwrap();
        let binding = OverleafBinding {
            project_id: link.project_id.clone(),
            project_url: link.project_url.clone(),
            git_url: link.git_url.clone(),
            branch: checkout.branch.clone(),
            last_sync: None,
        };
        let report = sync_project(&repos, &checkout.folder, &binding, "test-token").unwrap();
        assert!(report.committed);
        assert!(report.pushed);

        let verify = sandbox.path().join("verify");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), verify.to_str().unwrap()],
        );
        let text = fs::read_to_string(verify.join("main.tex")).unwrap();
        assert!(text.contains("% local edit"));
    }

    #[test]
    fn binds_an_identical_folder_and_pulls_remote_changes() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_paper(sandbox.path());
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        let folder = papers.join("Mine");
        fs::create_dir_all(&papers).unwrap();
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), folder.to_str().unwrap()],
        );
        fs::remove_dir_all(folder.join(".git")).unwrap();
        let link = link_for(&remote);
        let checkout = bind_folder(&repos, &papers, &folder, &link, "test-token").unwrap();
        assert_eq!(checkout.branch, "main");
        assert!(folder.join("main.tex").is_file());
        assert!(!folder.join(".git").exists());

        // Change the remote in a second clone, then sync it into the bound
        // folder.
        let other = sandbox.path().join("other");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), other.to_str().unwrap()],
        );
        fs::write(other.join("from-overleaf.txt"), "remote").unwrap();
        git_in(&other, &["add", "-A"]);
        git_in(
            &other,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "remote",
            ],
        );
        git_in(&other, &["push", "origin", "HEAD:refs/heads/main"]);

        let binding = OverleafBinding {
            project_id: link.project_id.clone(),
            project_url: link.project_url.clone(),
            git_url: link.git_url.clone(),
            branch: checkout.branch.clone(),
            last_sync: None,
        };
        let report = sync_project(&repos, &folder, &binding, "test-token").unwrap();
        assert!(report.pulled);
        assert_eq!(
            fs::read_to_string(folder.join("from-overleaf.txt")).unwrap(),
            "remote"
        );
    }

    #[test]
    fn binding_stops_when_local_and_remote_content_differ() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_paper(sandbox.path());
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        let folder = papers.join("Mine");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("main.tex"), "local source\n").unwrap();
        fs::write(folder.join("notes.txt"), "local notes\n").unwrap();
        let link = link_for(&remote);
        let error = bind_folder(&repos, &papers, &folder, &link, "test-token").unwrap_err();
        let conflict = error
            .downcast_ref::<SyncConflict>()
            .expect("binding a different local tree must report a conflict");
        assert!(
            conflict.files.iter().any(|file| file.contains("main.tex")),
            "conflict must list main.tex: {:?}",
            conflict.files
        );
        assert!(!folder.join(".git").exists());
        assert_eq!(
            fs::read_to_string(folder.join("main.tex")).unwrap(),
            "local source\n"
        );
        assert!(folder.join("notes.txt").is_file());

        let verify = sandbox.path().join("verify");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), verify.to_str().unwrap()],
        );
        let remote_text = fs::read_to_string(verify.join("main.tex")).unwrap();
        assert!(remote_text.contains("Shared Paper"));
        assert!(!verify.join("notes.txt").exists());
    }

    #[test]
    fn sync_merges_non_overlapping_local_and_remote_edits() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_content(sandbox.path(), "one\ntwo\nthree\n");
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        fs::create_dir_all(&papers).unwrap();
        let link = link_for(&remote);
        let checkout = import_project(&repos, &papers, &link, "test-token").unwrap();
        fs::write(checkout.folder.join("main.tex"), "local one\ntwo\nthree\n").unwrap();

        let other = sandbox.path().join("other");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), other.to_str().unwrap()],
        );
        fs::write(other.join("main.tex"), "one\ntwo\nremote three\n").unwrap();
        git_in(&other, &["add", "-A"]);
        git_in(
            &other,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "remote conflict",
            ],
        );
        git_in(&other, &["push", "origin", "HEAD:refs/heads/main"]);

        let binding = OverleafBinding {
            project_id: link.project_id.clone(),
            project_url: link.project_url.clone(),
            git_url: link.git_url.clone(),
            branch: checkout.branch.clone(),
            last_sync: None,
        };
        let report = sync_project(&repos, &checkout.folder, &binding, "test-token").unwrap();
        assert!(report.pulled);
        let merged = fs::read_to_string(checkout.folder.join("main.tex")).unwrap();
        assert!(merged.contains("local one"));
        assert!(merged.contains("remote three"));
    }

    #[test]
    fn conflicting_text_aborts_without_touching_the_local_file() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_content(sandbox.path(), "one\ntwo\nthree\n");
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        fs::create_dir_all(&papers).unwrap();
        let link = link_for(&remote);
        let checkout = import_project(&repos, &papers, &link, "test-token").unwrap();
        fs::write(checkout.folder.join("main.tex"), "local one\ntwo\nthree\n").unwrap();

        let other = sandbox.path().join("other");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), other.to_str().unwrap()],
        );
        fs::write(other.join("main.tex"), "remote one\ntwo\nthree\n").unwrap();
        git_in(&other, &["add", "-A"]);
        git_in(
            &other,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "remote conflict",
            ],
        );
        git_in(&other, &["push", "origin", "HEAD:refs/heads/main"]);

        let binding = OverleafBinding {
            project_id: link.project_id.clone(),
            project_url: link.project_url.clone(),
            git_url: link.git_url.clone(),
            branch: checkout.branch.clone(),
            last_sync: None,
        };
        let error = sync_project(&repos, &checkout.folder, &binding, "test-token").unwrap_err();
        let conflict = error
            .downcast_ref::<SyncConflict>()
            .expect("a real conflict must be reported as SyncConflict");
        assert!(
            conflict.files.iter().any(|file| file.contains("main.tex")),
            "conflict must list main.tex: {:?}",
            conflict.files
        );
        assert_eq!(
            fs::read_to_string(checkout.folder.join("main.tex")).unwrap(),
            "local one\ntwo\nthree\n"
        );
        let verify = sandbox.path().join("verify-conflict");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), verify.to_str().unwrap()],
        );
        assert_eq!(
            fs::read_to_string(verify.join("main.tex")).unwrap(),
            "remote one\ntwo\nthree\n"
        );
    }
    #[test]
    fn push_stops_when_remote_advanced_after_fetch() {
        if !git_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = bare_remote_with_paper(sandbox.path());
        let repos = sandbox.path().join("repos");
        let papers = sandbox.path().join("papers");
        fs::create_dir_all(&papers).unwrap();
        let link = link_for(&remote);
        let checkout = import_project(&repos, &papers, &link, "test-token").unwrap();

        let other = sandbox.path().join("other");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), other.to_str().unwrap()],
        );
        fs::write(other.join("main.tex"), "remote new\n").unwrap();
        git_in(&other, &["add", "-A"]);
        git_in(
            &other,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "remote race",
            ],
        );
        git_in(&other, &["push", "origin", "HEAD:refs/heads/main"]);

        let repo = repo_dir(&repos, &link.git_url);
        let error = push(&repo, &checkout.folder, "test-token", &checkout.branch).unwrap_err();
        assert!(
            error.downcast_ref::<SyncConflict>().is_some(),
            "a rejected push must be a conflict, got {error:#}"
        );
        let verify = sandbox.path().join("verify-race");
        git_in(
            sandbox.path(),
            &["clone", remote.to_str().unwrap(), verify.to_str().unwrap()],
        );
        assert_eq!(
            fs::read_to_string(verify.join("main.tex")).unwrap(),
            "remote new\n"
        );
    }
}
