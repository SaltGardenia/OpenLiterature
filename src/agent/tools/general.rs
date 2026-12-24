//! General-purpose tools from the DeepSeek Harness standard-mode preset:
//! shell execution, text-file editing, filesystem discovery, background jobs,
//! generic web access and deliverable declaration.
//!
//! These tools operate on the library root and the roots explicitly listed in
//! `agent.allowed_roots`. Shell commands inherit the app's process permissions,
//! so the system prompt tells the model to prefer the dedicated file tools.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail};
use globset::GlobBuilder;
use regex::Regex;
use serde_json::{Value, json};

use super::{ToolOutcome, resolve_allowed_path, truncate};

const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;
const MAX_OUTPUT_CHARS: usize = 30_000;
const MAX_READ_BYTES: u64 = 5 * 1024 * 1024;
const MAX_GREP_BYTES: u64 = 2 * 1024 * 1024;
const MAX_GLOB_RESULTS: usize = 100;
const MAX_GREP_MATCHES: usize = 250;
const MAX_WALK_VISITED: usize = 20_000;
const MAX_JOBS: usize = 50;

pub fn specs() -> Vec<Value> {
    let mut specs = Vec::new();
    if cfg!(windows) {
        specs.push(pwsh_spec());
    } else {
        specs.push(bash_spec());
    }
    specs.extend([
        json!({
            "type": "function",
            "function": {
                "name": "read",
                "description": "Read a UTF-8 text file and return line-numbered content. Use offset and limit to read a line range or continue a large file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {"type": "string", "description": "Path resolved against the library root; absolute paths must be inside an allowed root."},
                        "offset": {"type": "integer", "minimum": 1, "default": 1, "description": "1-based first line to return."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 5000, "default": 2000}
                    },
                    "required": ["file_path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write",
                "description": "Create or completely replace a UTF-8 text file. Read an existing file before overwriting it.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {"type": "string"},
                        "content": {"type": "string", "description": "Full UTF-8 text content to write."}
                    },
                    "required": ["file_path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "edit",
                "description": "Edit an existing UTF-8 text file by replacing a literal string. By default old_string must appear exactly once.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {"type": "string"},
                        "old_string": {"type": "string", "description": "Literal text to replace."},
                        "new_string": {"type": "string", "description": "Literal replacement text; empty deletes the match."},
                        "replace_all": {"type": "boolean", "default": false}
                    },
                    "required": ["file_path", "old_string", "new_string"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "apply_patch",
                "description": "Add, update, delete or move UTF-8 text files with a patch. Prefer it over separate edit calls when changes span files or separated regions. The whole patch is validated before any file is written.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "input": {"type": "string", "description": "Patch text starting with *** Begin Patch and ending with *** End Patch. Use *** Add File: path with + lines; *** Update File: path, optional *** Move to: path, then @@/context hunks with space context, + added and - removed lines; *** Delete File: path to delete."}
                    },
                    "required": ["input"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "glob",
                "description": "Find files whose path matches a glob pattern. A pattern without '/' matches the basename at any depth; include '/' to anchor it. Returns up to 100 paths, newest first.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "Glob pattern, e.g. '**/*.md', 'src/**/*.rs' or '*.tex'."},
                        "path": {"type": "string", "description": "Directory to search; defaults to the library root."}
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "grep",
                "description": "Search text files with a regular expression and return matching lines with file and line number. Skips binary and very large files.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "Regular expression to search for."},
                        "path": {"type": "string", "description": "File or directory to search; defaults to the library root."},
                        "include": {"type": "string", "description": "Optional single glob filter, e.g. '*.md' or '*.{tex,bib}'."}
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "job_list",
                "description": "List background shell jobs with their ids, status, exit code and log path.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "job_output",
                "description": "Read a background shell job's output. With wait=true, block until it finishes or the timeout expires.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": {"type": "string"},
                        "wait": {"type": "boolean", "default": false},
                        "timeout_ms": {"type": "integer", "minimum": 1000, "maximum": 300000, "default": 30000}
                    },
                    "required": ["job_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "job_kill",
                "description": "Stop a running background shell job.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": {"type": "string"},
                        "reason": {"type": "string"}
                    },
                    "required": ["job_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Search the web for current information. Returns a merged list of source URLs with titles and snippets. Requires a DeepSeek API key in the active model provider.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "queries": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": 10,
                            "items": {"type": "string"}
                        }
                    },
                    "required": ["queries"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "web_fetch",
                "description": "Fetch an HTTP(S) URL and return readable text. PDFs must be imported with the library tools instead.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {"type": "string"}
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "present",
                "description": "Declare existing files as final deliverables for the user. Usually pass the 1-2 most important files; at most 4 per call.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "files": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": 4,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "path": {"type": "string"},
                                    "description": {"type": "string"}
                                },
                                "required": ["path"]
                            }
                        }
                    },
                    "required": ["files"]
                }
            }
        }),
    ]);
    specs
}

fn bash_spec() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "bash",
            "description": "Execute a bash command with bash -c and return stdout/stderr. Each call gets a new shell; pass workdir instead of using cd. Prefer read, glob and grep over cat, find and shell grep. Use run_in_background for long commands and collect with job_output.",
            "parameters": {
                "type": "object",
                "properties": {
                    "description": {"type": "string", "description": "Clear, concise description of what the command does in 5-10 words, shown in the UI."},
                    "command": {"type": "string", "description": "The bash command to execute."},
                    "timeoutMs": {"type": "integer", "minimum": 1000, "maximum": MAX_TIMEOUT_MS, "description": "Timeout in milliseconds. On expiry the command keeps running as a background job."},
                    "workdir": {"type": "string", "description": "Working directory, resolved against the library root. Must be inside an allowed root."},
                    "run_in_background": {"type": "boolean", "default": false, "description": "Run in the background and return a job id immediately."}
                },
                "required": ["description", "command"]
            }
        }
    })
}

fn pwsh_spec() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "pwsh",
            "description": "Execute a PowerShell command and return stdout/stderr. Each call gets a new shell; pass workdir instead of changing directory. Prefer read, glob and grep over Get-Content, Get-ChildItem and Select-String. Use run_in_background for long commands and collect with job_output.",
            "parameters": {
                "type": "object",
                "properties": {
                    "description": {"type": "string", "description": "Clear, concise description of what the command does in 5-10 words, shown in the UI."},
                    "command": {"type": "string", "description": "The PowerShell command to execute."},
                    "timeoutMs": {"type": "integer", "minimum": 1000, "maximum": MAX_TIMEOUT_MS},
                    "workdir": {"type": "string", "description": "Working directory, resolved against the library root. Must be inside an allowed root."},
                    "run_in_background": {"type": "boolean", "default": false}
                },
                "required": ["description", "command"]
            }
        }
    })
}

pub fn execute(
    root: &Path,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "bash" if !cfg!(windows) => run_shell(root, args, cancel),
        "pwsh" if cfg!(windows) => run_shell(root, args, cancel),
        "read" => read_file(root, args),
        "write" => write_file(root, args),
        "edit" => edit_file(root, args),
        "apply_patch" => apply_patch(root, args),
        "glob" => glob_files(root, args),
        "grep" => grep_files(root, args),
        "job_list" => job_list(),
        "job_output" => job_output(args),
        "job_kill" => job_kill(args),
        "web_search" => web_search(args, cancel),
        "web_fetch" => web_fetch(args, cancel),
        "present" => present(root, args),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Shell and background jobs

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobStatus {
    Running,
    Completed,
    Failed,
    Killed,
}

impl JobStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Killed => "killed",
        }
    }
}

struct Job {
    id: String,
    description: String,
    command: String,
    cwd: PathBuf,
    log_path: PathBuf,
    child: Option<Child>,
    status: JobStatus,
    exit_code: Option<i32>,
    started: Instant,
    started_at: String,
}

static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
static JOB_SEQ: AtomicU64 = AtomicU64::new(1);

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn run_shell(root: &Path, args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    let description = args
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow!("description 不能为空"))?;
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow!("command 不能为空"))?;
    let cwd = match args.get("workdir").and_then(Value::as_str) {
        Some(raw) if !raw.trim().is_empty() => resolve_allowed_path(root, raw, false)?,
        _ => root.to_path_buf(),
    };
    if !cwd.is_dir() {
        bail!("workdir 不是目录：{}", cwd.display());
    }
    let background = args
        .get("run_in_background")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let timeout = args
        .get("timeoutMs")
        .or_else(|| args.get("timeout_ms"))
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(1000, MAX_TIMEOUT_MS);
    let mut job = start_job(description, command, &cwd)?;
    if background {
        let value = job_json(&job, None, false);
        register_job(job);
        return Ok(ToolOutcome::ok(value, "后台任务已启动"));
    }

    let deadline = Instant::now() + Duration::from_millis(timeout);
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = job.child.as_mut().map(|child| child.kill());
            return Ok(ToolOutcome::error(super::super::llm::CANCELLED));
        }
        refresh_job(&mut job);
        if job.status != JobStatus::Running {
            break;
        }
        if Instant::now() >= deadline {
            let id = job.id.clone();
            let value = job_json(&job, Some("timeout"), false);
            register_job(job);
            return Ok(ToolOutcome::ok(value, format!("命令仍在运行，job {id}")));
        }
        thread::sleep(Duration::from_millis(80));
    }
    let (output, truncated) = read_log(&job.log_path);
    let value = job_json(&job, None, truncated);
    let summary = match job.exit_code {
        Some(0) => "命令执行完成".to_string(),
        Some(code) => format!("命令退出码 {code}"),
        None => "命令已结束".to_string(),
    };
    register_job(job);
    Ok(ToolOutcome::ok(value, summary))
}

fn start_job(description: &str, command: &str, cwd: &Path) -> Result<Job> {
    let id = format!(
        "job-{}-{}",
        now_millis(),
        JOB_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let dir = std::env::temp_dir().join("openliterature-jobs");
    fs::create_dir_all(&dir).context("creating job log directory")?;
    let log_path = dir.join(format!("{id}.log"));
    let log = fs::File::create(&log_path).context("creating job log")?;
    let stderr = log.try_clone().context("cloning job log")?;

    let mut process = shell_command(command);
    process
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr));
    let child = process
        .spawn()
        .with_context(|| format!("starting command in {}", cwd.display()))?;
    Ok(Job {
        id,
        description: description.to_string(),
        command: command.to_string(),
        cwd: cwd.to_path_buf(),
        log_path,
        child: Some(child),
        status: JobStatus::Running,
        exit_code: None,
        started: Instant::now(),
        started_at: now_iso(),
    })
}

fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut process = Command::new("pwsh");
        process.args(["-NoProfile", "-NonInteractive", "-Command", command]);
        if which("pwsh").is_none() {
            let mut fallback = Command::new("powershell");
            fallback.args(["-NoProfile", "-NonInteractive", "-Command", command]);
            return fallback;
        }
        process
    }
    #[cfg(not(windows))]
    {
        let mut process = Command::new("bash");
        process.args(["-c", command]);
        process
    }
}

#[cfg(windows)]
fn which(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(format!("{program}.exe")))
            .find(|path| path.is_file())
    })
}

fn refresh_job(job: &mut Job) {
    if job.status != JobStatus::Running {
        return;
    }
    let Some(child) = job.child.as_mut() else {
        job.status = JobStatus::Failed;
        return;
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            job.exit_code = status.code();
            job.status = if status.success() {
                JobStatus::Completed
            } else {
                JobStatus::Failed
            };
            job.child = None;
        }
        Ok(None) => {}
        Err(_) => {
            job.status = JobStatus::Failed;
            job.child = None;
        }
    }
}

fn register_job(job: Job) {
    let mut all = jobs().lock().unwrap();
    all.insert(job.id.clone(), job);
    if all.len() > MAX_JOBS {
        let mut completed: Vec<(String, Instant)> = all
            .iter()
            .filter(|(_, job)| job.status != JobStatus::Running)
            .map(|(id, job)| (id.clone(), job.started))
            .collect();
        completed.sort_by_key(|(_, started)| *started);
        for (id, _) in completed.into_iter().take(all.len() - MAX_JOBS) {
            all.remove(&id);
        }
    }
}

fn job_json(job: &Job, note: Option<&str>, truncated: bool) -> Value {
    let (output, _) = read_log(&job.log_path);
    let mut value = json!({
        "job_id": job.id,
        "description": job.description,
        "command": job.command,
        "cwd": job.cwd.display().to_string(),
        "status": job.status.label(),
        "exit_code": job.exit_code,
        "started_at": job.started_at,
        "elapsed_ms": job.started.elapsed().as_millis() as u64,
        "log_path": job.log_path.display().to_string(),
        "output": output,
        "truncated": truncated,
    });
    if let Some(note) = note {
        value["note"] = json!(note);
    }
    value
}

fn job_list() -> Result<ToolOutcome> {
    let mut all = jobs().lock().unwrap();
    for job in all.values_mut() {
        refresh_job(job);
    }
    let mut jobs: Vec<Value> = all
        .values()
        .map(|job| {
            json!({
                "job_id": job.id,
                "description": job.description,
                "status": job.status.label(),
                "exit_code": job.exit_code,
                "started_at": job.started_at,
                "log_path": job.log_path.display().to_string(),
                "elapsed_ms": job.started.elapsed().as_millis() as u64,
            })
        })
        .collect();
    jobs.sort_by(|left, right| {
        right["started_at"]
            .as_str()
            .unwrap_or_default()
            .cmp(left["started_at"].as_str().unwrap_or_default())
    });
    Ok(ToolOutcome::ok(
        json!({"jobs": jobs, "count": jobs.len()}),
        format!("{} 个后台任务", jobs.len()),
    ))
}

fn job_output(args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("job_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 job_id"))?;
    let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(false);
    let timeout = args
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .unwrap_or(30_000)
        .clamp(1_000, 300_000);
    if wait {
        let deadline = Instant::now() + Duration::from_millis(timeout);
        loop {
            {
                let mut all = jobs().lock().unwrap();
                let job = all.get_mut(id).ok_or_else(|| anyhow!("找不到 job {id}"))?;
                refresh_job(job);
                if job.status != JobStatus::Running {
                    let (output, truncated) = read_log(&job.log_path);
                    let mut value = job_json(job, None, truncated);
                    value["output"] = json!(output);
                    let status = value["status"].as_str().unwrap_or_default().to_string();
                    return Ok(ToolOutcome::ok(value, format!("任务{status}")));
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let mut all = jobs().lock().unwrap();
    let job = all.get_mut(id).ok_or_else(|| anyhow!("找不到 job {id}"))?;
    refresh_job(job);
    let (output, truncated) = read_log(&job.log_path);
    let mut value = job_json(job, None, truncated);
    value["output"] = json!(output);
    Ok(ToolOutcome::ok(
        value,
        format!("任务{}", job.status.label()),
    ))
}

fn job_kill(args: &Value) -> Result<ToolOutcome> {
    let id = args
        .get("job_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 job_id"))?;
    let mut all = jobs().lock().unwrap();
    let job = all.get_mut(id).ok_or_else(|| anyhow!("找不到 job {id}"))?;
    if job.status == JobStatus::Running {
        if let Some(child) = job.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        job.status = JobStatus::Killed;
        job.child = None;
    }
    let (output, truncated) = read_log(&job.log_path);
    let mut value = job_json(job, None, truncated);
    value["output"] = json!(output);
    Ok(ToolOutcome::ok(value, "已停止后台任务"))
}

fn read_log(path: &Path) -> (String, bool) {
    let bytes = fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).to_string();
    let count = text.chars().count();
    if count > MAX_OUTPUT_CHARS {
        let tail: String = text.chars().skip(count - MAX_OUTPUT_CHARS).collect();
        (format!("…[output truncated]\n{tail}"), true)
    } else {
        (text, false)
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn now_iso() -> String {
    now_millis().to_string()
}

// ---------------------------------------------------------------------------
// Text files

fn read_file(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let path = file_arg(root, args, "file_path")?;
    let text = read_utf8(&path)?;
    let total_lines = text.lines().count();
    let offset = args
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(2000)
        .clamp(1, 5000) as usize;
    let mut numbered = String::new();
    let mut returned = 0usize;
    for (index, line) in text.lines().enumerate().skip(offset - 1).take(limit) {
        numbered.push_str(&format!("{:>6}\t{line}\n", index + 1));
        returned += 1;
    }
    Ok(ToolOutcome::ok(
        json!({
            "file_path": path.display().to_string(),
            "offset": offset,
            "returned_lines": returned,
            "total_lines": total_lines,
            "content": numbered,
        }),
        format!("读取 {returned} 行"),
    ))
}

fn write_file(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let path = write_arg(root, args, "file_path")?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 content"))?;
    fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
    Ok(ToolOutcome::ok(
        json!({"file_path": path.display().to_string(), "bytes": content.len()}),
        "已写入文件",
    ))
}

fn edit_file(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let path = file_arg(root, args, "file_path")?;
    let old_string = args
        .get("old_string")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 old_string"))?;
    if old_string.is_empty() {
        bail!("old_string 不能为空");
    }
    let new_string = args
        .get("new_string")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 new_string"))?;
    let replace_all = args
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = read_utf8(&path)?;
    let count = text.matches(old_string).count();
    if count == 0 {
        bail!("old_string 在文件中不存在");
    }
    if !replace_all && count > 1 {
        bail!("old_string 出现 {count} 次；请提供更长的唯一上下文或设置 replace_all=true");
    }
    let updated = if replace_all {
        text.replace(old_string, new_string)
    } else {
        text.replacen(old_string, new_string, 1)
    };
    fs::write(&path, updated).with_context(|| format!("writing {}", path.display()))?;
    Ok(ToolOutcome::ok(
        json!({"file_path": path.display().to_string(), "replacements": if replace_all { count } else { 1 }}),
        "已编辑文件",
    ))
}

fn file_arg(root: &Path, args: &Value, key: &str) -> Result<PathBuf> {
    let raw = args
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 {key}"))?;
    resolve_allowed_path(root, raw, false)
}

fn write_arg(root: &Path, args: &Value, key: &str) -> Result<PathBuf> {
    let raw = args
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 {key}"))?;
    resolve_allowed_path(root, raw, true)
}

fn read_utf8(path: &Path) -> Result<String> {
    let metadata = fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if !metadata.is_file() {
        bail!("不是文件：{}", path.display());
    }
    if metadata.len() > MAX_READ_BYTES {
        bail!("文件过大（{} bytes），请用 grep 或缩小范围", metadata.len());
    }
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        bail!("文件包含二进制内容：{}", path.display());
    }
    String::from_utf8(bytes).with_context(|| format!("{} 不是 UTF-8 文本", path.display()))
}

// ---------------------------------------------------------------------------
// apply_patch

#[derive(Clone, Copy, PartialEq, Eq)]
enum PatchPrefix {
    Context,
    Add,
    Remove,
}

struct PatchLine {
    prefix: PatchPrefix,
    text: String,
}

struct PatchHunk {
    lines: Vec<PatchLine>,
    eof: bool,
}

enum PatchOp {
    Add {
        path: String,
        lines: Vec<String>,
    },
    Delete {
        path: String,
    },
    Update {
        path: String,
        move_to: Option<String>,
        hunks: Vec<PatchHunk>,
    },
}

fn apply_patch(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let input = args
        .get("input")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("需要 input"))?;
    let ops = parse_patch(input)?;
    if ops.is_empty() {
        bail!("补丁没有文件操作");
    }

    let mut writes: Vec<(PathBuf, String)> = Vec::new();
    let mut deletes: Vec<PathBuf> = Vec::new();
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for op in ops {
        match op {
            PatchOp::Add { path, lines } => {
                let target = write_arg(root, &json!({"file_path": path}), "file_path")?;
                if target.exists() {
                    bail!("Add File 目标已存在：{}", target.display());
                }
                if !seen.insert(target.clone()) {
                    bail!("补丁重复操作：{}", target.display());
                }
                let mut content = lines.join("\n");
                content.push('\n');
                writes.push((target, content));
            }
            PatchOp::Delete { path } => {
                let target = file_arg(root, &json!({"file_path": path}), "file_path")?;
                if !target.is_file() {
                    bail!("Delete File 目标不存在：{}", target.display());
                }
                if !seen.insert(target.clone()) {
                    bail!("补丁重复操作：{}", target.display());
                }
                deletes.push(target);
            }
            PatchOp::Update {
                path,
                move_to,
                hunks,
            } => {
                let source = file_arg(root, &json!({"file_path": path}), "file_path")?;
                if !seen.insert(source.clone()) {
                    bail!("补丁重复操作：{}", source.display());
                }
                let text = read_utf8(&source)?;
                let updated = apply_hunks(&text, &hunks)
                    .with_context(|| format!("patching {}", source.display()))?;
                if let Some(move_to) = move_to {
                    let target = write_arg(root, &json!({"file_path": move_to}), "file_path")?;
                    if target.exists() {
                        bail!("Move 目标已存在：{}", target.display());
                    }
                    moves.push((source, target.clone()));
                    writes.push((target, updated));
                } else {
                    writes.push((source, updated));
                }
            }
        }
    }

    let changed_files = moves.len() + deletes.len() + writes.len();
    for path in &deletes {
        fs::remove_file(path).with_context(|| format!("deleting {}", path.display()))?;
    }
    for (path, content) in &writes {
        fs::write(path, content).with_context(|| format!("writing {}", path.display()))?;
    }
    for (from, _) in &moves {
        fs::remove_file(from).with_context(|| format!("removing {}", from.display()))?;
    }
    Ok(ToolOutcome::ok(
        json!({
            "changed_files": changed_files,
            "moved": moves.iter().map(|(from, to)| json!({"from": from.display().to_string(), "to": to.display().to_string()})).collect::<Vec<_>>(),
        }),
        "补丁已应用",
    ))
}

fn parse_patch(input: &str) -> Result<Vec<PatchOp>> {
    let lines: Vec<&str> = input.lines().collect();
    let mut index = 0usize;
    if lines.get(index).map(|line| line.trim()) != Some("*** Begin Patch") {
        bail!("补丁必须以 *** Begin Patch 开头");
    }
    index += 1;
    let mut ops = Vec::new();
    while index < lines.len() {
        let line = lines[index];
        if line.trim() == "*** End Patch" {
            return Ok(ops);
        }
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            index += 1;
            let mut body = Vec::new();
            while index < lines.len() && !is_patch_header(lines[index]) {
                let raw = lines[index];
                let Some(content) = raw.strip_prefix('+') else {
                    bail!("Add File 的内容行必须以 + 开头：{raw}");
                };
                body.push(content.to_string());
                index += 1;
            }
            ops.push(PatchOp::Add {
                path: path.trim().to_string(),
                lines: body,
            });
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Delete File: ") {
            ops.push(PatchOp::Delete {
                path: path.trim().to_string(),
            });
            index += 1;
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Update File: ") {
            index += 1;
            let mut move_to = None;
            if let Some(next) = lines.get(index) {
                if let Some(target) = next.strip_prefix("*** Move to: ") {
                    move_to = Some(target.trim().to_string());
                    index += 1;
                }
            }
            let mut hunks: Vec<PatchHunk> = Vec::new();
            let mut current: Option<PatchHunk> = None;
            while index < lines.len() && !is_patch_header(lines[index]) {
                let raw = lines[index];
                if let Some(rest) = raw.strip_prefix("@@") {
                    let _ = rest;
                    if let Some(hunk) = current.take() {
                        hunks.push(hunk);
                    }
                    current = Some(PatchHunk {
                        lines: Vec::new(),
                        eof: false,
                    });
                    index += 1;
                    continue;
                }
                if raw.trim() == "*** End of File" {
                    if let Some(hunk) = current.as_mut() {
                        hunk.eof = true;
                    }
                    index += 1;
                    continue;
                }
                let (prefix, text) = match raw.chars().next() {
                    Some(' ') => (PatchPrefix::Context, &raw[1..]),
                    Some('+') => (PatchPrefix::Add, &raw[1..]),
                    Some('-') => (PatchPrefix::Remove, &raw[1..]),
                    None => (PatchPrefix::Context, ""),
                    _ => bail!("无法识别的补丁行：{raw}"),
                };
                let hunk = current.get_or_insert_with(|| PatchHunk {
                    lines: Vec::new(),
                    eof: false,
                });
                hunk.lines.push(PatchLine {
                    prefix,
                    text: text.to_string(),
                });
                index += 1;
            }
            if let Some(hunk) = current.take() {
                hunks.push(hunk);
            }
            if hunks.is_empty() {
                bail!("Update File 没有内容 hunk：{path}");
            }
            ops.push(PatchOp::Update {
                path: path.trim().to_string(),
                move_to,
                hunks,
            });
            continue;
        }
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        bail!("无法识别的补丁头：{line}");
    }
    bail!("补丁缺少 *** End Patch")
}

fn is_patch_header(line: &str) -> bool {
    line.starts_with("*** Add File: ")
        || line.starts_with("*** Delete File: ")
        || line.starts_with("*** Update File: ")
        || line.trim() == "*** End Patch"
}

fn apply_hunks(text: &str, hunks: &[PatchHunk]) -> Result<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut search_from = 0usize;
    for hunk in hunks {
        let old_lines: Vec<&str> = hunk
            .lines
            .iter()
            .filter(|line| line.prefix != PatchPrefix::Add)
            .map(|line| line.text.as_str())
            .collect();
        let new_lines: Vec<String> = hunk
            .lines
            .iter()
            .filter(|line| line.prefix != PatchPrefix::Remove)
            .map(|line| line.text.clone())
            .collect();
        let eof_position = if lines.last().is_some_and(|line| line.is_empty()) {
            lines.len().saturating_sub(1)
        } else {
            lines.len()
        };
        if old_lines.is_empty() {
            let position = if hunk.eof { eof_position } else { 0 };
            lines.splice(position..position, new_lines);
            search_from = position;
            continue;
        }
        let mut matches = Vec::new();
        for start in search_from..=lines.len().saturating_sub(old_lines.len()) {
            let end = start + old_lines.len();
            if hunk.eof && end != eof_position && end != lines.len() {
                continue;
            }
            if lines[start..end]
                .iter()
                .map(String::as_str)
                .eq(old_lines.iter().copied())
            {
                matches.push(start);
            }
        }
        if matches.is_empty() {
            bail!("hunk 上下文不匹配：{}", old_lines.join(" / "));
        }
        if matches.len() > 1 {
            bail!("hunk 上下文有 {} 处匹配，请增加上下文行", matches.len());
        }
        let start = matches[0];
        let removed = old_lines.len();
        lines.splice(start..start + removed, new_lines.clone());
        search_from = start + new_lines.len();
    }
    Ok(lines.join("\n"))
}

// ---------------------------------------------------------------------------
// Filesystem discovery

fn glob_files(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .ok_or_else(|| anyhow!("需要 pattern"))?;
    let base = search_base(root, args)?;
    let (matcher, basename_only) = build_glob(pattern)?;
    let mut results: Vec<(PathBuf, SystemTime)> = Vec::new();
    let mut visited = 0usize;
    walk_files(&base, &mut visited, &mut |path| {
        let relative = path.strip_prefix(&base).unwrap_or(path);
        let candidate = if basename_only {
            path.file_name().map(Path::new).unwrap_or(relative)
        } else {
            relative
        };
        if matcher.is_match(candidate) {
            let modified = fs::metadata(path)
                .and_then(|meta| meta.modified())
                .unwrap_or(UNIX_EPOCH);
            results.push((path.to_path_buf(), modified));
        }
        results.len() < MAX_GLOB_RESULTS * 4
    });
    results.sort_by(|left, right| right.1.cmp(&left.1));
    let truncated = results.len() > MAX_GLOB_RESULTS;
    results.truncate(MAX_GLOB_RESULTS);
    let files: Vec<String> = results
        .iter()
        .map(|(path, _)| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
        })
        .collect();
    Ok(ToolOutcome::ok(
        json!({"pattern": pattern, "path": base.display().to_string(), "files": files, "truncated": truncated}),
        format!("{} 个匹配文件", files.len()),
    ))
}

fn grep_files(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .ok_or_else(|| anyhow!("需要 pattern"))?;
    let regex = Regex::new(pattern).context("无效的正则表达式")?;
    let base = search_base(root, args)?;
    let include = match args.get("include").and_then(Value::as_str) {
        Some(pattern) if !pattern.trim().is_empty() => {
            let (matcher, basename_only) = build_glob(pattern)?;
            Some((matcher, basename_only))
        }
        _ => None,
    };
    let mut matches = Vec::new();
    let mut visited = 0usize;
    walk_files(&base, &mut visited, &mut |path| {
        if let Some((matcher, basename_only)) = &include {
            let relative = path.strip_prefix(&base).unwrap_or(path);
            let candidate = if *basename_only {
                path.file_name().map(Path::new).unwrap_or(relative)
            } else {
                relative
            };
            if !matcher.is_match(candidate) {
                return true;
            }
        }
        let Ok(metadata) = fs::metadata(path) else {
            return true;
        };
        if metadata.len() > MAX_GREP_BYTES {
            return true;
        }
        let Ok(bytes) = fs::read(path) else {
            return true;
        };
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            return true;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (index, line) in text.lines().enumerate() {
            if regex.is_match(line) {
                matches.push(json!({
                    "file": path.strip_prefix(root).unwrap_or(path).display().to_string(),
                    "line": index + 1,
                    "text": truncate(line, 500),
                }));
                if matches.len() >= MAX_GREP_MATCHES {
                    return false;
                }
            }
        }
        true
    });
    let truncated = matches.len() >= MAX_GREP_MATCHES;
    Ok(ToolOutcome::ok(
        json!({"pattern": pattern, "matches": matches, "truncated": truncated}),
        format!("{} 处匹配", matches.len()),
    ))
}

fn search_base(root: &Path, args: &Value) -> Result<PathBuf> {
    match args.get("path").and_then(Value::as_str) {
        Some(raw) if !raw.trim().is_empty() => resolve_allowed_path(root, raw, false),
        _ => Ok(root.to_path_buf()),
    }
}

fn build_glob(pattern: &str) -> Result<(globset::GlobMatcher, bool)> {
    let glob = GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .with_context(|| format!("无效的 glob：{pattern}"))?;
    Ok((glob.compile_matcher(), !pattern.contains('/')))
}

fn walk_files(base: &Path, visited: &mut usize, visit: &mut impl FnMut(&Path) -> bool) {
    if base.is_file() {
        let _ = visit(base);
        return;
    }
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if *visited >= MAX_WALK_VISITED {
            return;
        }
        *visited += 1;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if matches!(
                name.as_ref(),
                ".git" | "node_modules" | "target" | "dist" | ".venv" | "__pycache__"
            ) {
                continue;
            }
            walk_files(&path, visited, visit);
        } else if file_type.is_file() && !visit(&path) {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// Web and deliverables

fn web_fetch(args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    let mut forwarded = json!({"url": args.get("url").cloned().unwrap_or(Value::Null)});
    if let Some(max_chars) = args.get("max_chars").cloned() {
        forwarded["max_chars"] = max_chars;
    }
    super::fetch_url(&forwarded, cancel)
}

fn web_search(args: &Value, cancel: &AtomicBool) -> Result<ToolOutcome> {
    let queries: Vec<String> = args
        .get("queries")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|query| !query.is_empty())
                .take(10)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if queries.is_empty() {
        bail!("queries 至少需要一条查询");
    }
    let config = crate::agent::config::load_agent();
    let (provider, _) = config
        .active_route()
        .ok_or_else(|| anyhow!("尚未配置可用的模型供应商"))?;
    let endpoint = deepseek_search_endpoint(&provider.base_url, &provider.name)?;
    if provider.api_key.trim().is_empty() {
        bail!(
            "web_search 需要 DeepSeek API Key。请在设置 → 模型 → DeepSeek 中填写；学术检索仍可用 search_papers。"
        );
    }
    let agent = super::web_agent(60);
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    for (index, query) in queries.iter().enumerate() {
        if index > 0 {
            thread::sleep(Duration::from_millis(250));
        }
        super::check_cancel(cancel)?;
        let response = agent
            .post(&endpoint)
            .header(
                "Authorization",
                format!("Bearer {}", provider.api_key.trim()),
            )
            .header("Content-Type", "application/json")
            .send_json(json!({
                "query": query,
                "count": 10,
                "need_content": false,
            }))
            .with_context(|| format!("搜索 {query}"))?;
        let status = response.status();
        let body = response
            .into_body()
            .read_to_string()
            .context("reading web_search response")?;
        if !status.is_success() {
            bail!(
                "DeepSeek 搜索接口返回 HTTP {}：{}",
                status.as_u16(),
                truncate(&body, 300)
            );
        }
        let value: Value = serde_json::from_str(&body).context("解析 web_search 响应")?;
        for item in value
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let url = item.get("url").and_then(Value::as_str).unwrap_or_default();
            if url.is_empty() || !seen.insert(url.to_string()) {
                continue;
            }
            results.push(json!({
                "title": item.get("title").and_then(Value::as_str).unwrap_or_default(),
                "url": url,
                "snippet": item.get("snippet").and_then(Value::as_str).unwrap_or_default(),
                "summary": item.get("summary").and_then(Value::as_str).unwrap_or_default(),
                "date": item.get("date").cloned().unwrap_or(Value::Null),
            }));
            if results.len() >= 10 {
                break;
            }
        }
        if results.len() >= 10 {
            break;
        }
    }
    Ok(ToolOutcome::ok(
        json!({"queries": queries, "results": results, "returned": results.len()}),
        format!("{} 条网页结果", results.len()),
    ))
}

fn deepseek_search_endpoint(base_url: &str, provider_name: &str) -> Result<String> {
    let base = base_url.trim().trim_end_matches('/');
    if !base.contains("api.deepseek.com") && !provider_name.to_lowercase().contains("deepseek") {
        bail!(
            "当前模型供应商「{provider_name}」不支持通用网页搜索。请配置 DeepSeek 官方 API Key；学术检索请使用 search_papers。"
        );
    }
    if let Some(origin) = base.split("/v1").next() {
        let origin = origin.trim_end_matches('/');
        if !origin.is_empty() {
            return Ok(format!("{origin}/v1/tools/search"));
        }
    }
    Ok(format!("{base}/v1/tools/search"))
}

fn present(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let files = args
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("需要 files"))?;
    let mut presented = Vec::new();
    for file in files.iter().take(4) {
        let raw = file
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("files[].path 不能为空"))?;
        let path = resolve_allowed_path(root, raw, false)?;
        if !path.is_file() {
            bail!("交付物不是文件：{}", path.display());
        }
        presented.push(json!({
            "path": path.display().to_string(),
            "description": file.get("description").and_then(Value::as_str).unwrap_or_default(),
        }));
    }
    Ok(ToolOutcome::ok(
        json!({"presented": presented}),
        format!("已交付 {} 个文件", presented.len()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn edits_only_a_unique_match() {
        let dir = temp_root();
        let path = dir.path().join("a.md");
        fs::write(&path, "one\ntwo\none\n").unwrap();
        let error = edit_file(
            dir.path(),
            &json!({"file_path": "a.md", "old_string": "one", "new_string": "three"}),
        )
        .unwrap_err();
        assert!(error.to_string().contains("出现 2 次"));
        edit_file(
            dir.path(),
            &json!({"file_path": "a.md", "old_string": "one", "new_string": "three", "replace_all": true}),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "three\ntwo\nthree\n");
    }

    #[test]
    fn applies_multi_file_patches_atomically() {
        let dir = temp_root();
        fs::write(dir.path().join("a.md"), "alpha\nbeta\ngamma\n").unwrap();
        let patch = "*** Begin Patch\n*** Update File: a.md\n@@\n alpha\n-beta\n+BETA\n gamma\n*** Add File: nested/b.md\n+hello\n+world\n*** End Patch\n";
        apply_patch(dir.path(), &json!({"input": patch})).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "alpha\nBETA\ngamma\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("nested/b.md")).unwrap(),
            "hello\nworld\n"
        );
    }

    #[test]
    fn rejects_a_patch_when_any_file_would_fail() {
        let dir = temp_root();
        fs::write(dir.path().join("a.md"), "alpha\n").unwrap();
        let patch = "*** Begin Patch\n*** Update File: a.md\n@@\n-alpha\n+A\n*** Delete File: missing.md\n*** End Patch\n";
        assert!(apply_patch(dir.path(), &json!({"input": patch})).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "alpha\n"
        );
    }

    #[test]
    fn glob_and_grep_find_nested_files() {
        let dir = temp_root();
        fs::create_dir_all(dir.path().join("notes")).unwrap();
        fs::write(dir.path().join("notes/paper.md"), "Transformer attention\n").unwrap();
        fs::write(dir.path().join("root.md"), "nothing\n").unwrap();
        let globbed = glob_files(dir.path(), &json!({"pattern": "*.md"})).unwrap();
        let files = globbed.content;
        assert!(files.contains("notes/paper.md"));
        assert!(files.contains("root.md"));
        let nested = glob_files(dir.path(), &json!({"pattern": "**/*.md"})).unwrap();
        assert!(nested.content.contains("notes/paper.md"));
        let grepped = grep_files(dir.path(), &json!({"pattern": "attention"})).unwrap();
        assert!(grepped.content.contains("notes/paper.md"));
    }

    #[test]
    fn builds_deepseek_search_endpoints() {
        assert_eq!(
            deepseek_search_endpoint("https://api.deepseek.com", "DeepSeek").unwrap(),
            "https://api.deepseek.com/v1/tools/search"
        );
        assert_eq!(
            deepseek_search_endpoint("https://api.deepseek.com/v1", "DeepSeek").unwrap(),
            "https://api.deepseek.com/v1/tools/search"
        );
        assert!(deepseek_search_endpoint("https://example.com/v1", "Other").is_err());
    }

    #[test]
    fn general_tools_are_wired_into_the_registry() {
        let dir = temp_root();
        let cancel = AtomicBool::new(false);
        let outcome = crate::agent::tools::execute(
            dir.path(),
            None,
            "write",
            &json!({"file_path": "general.txt", "content": "hello\n"}),
            &cancel,
            crate::agent::permissions::PermissionMode::FullAccess,
        );
        assert!(!outcome.is_error, "{}", outcome.content);
        let read = crate::agent::tools::execute(
            dir.path(),
            None,
            "read",
            &json!({"file_path": "general.txt"}),
            &cancel,
            crate::agent::permissions::PermissionMode::FullAccess,
        );
        assert!(read.content.contains("hello"));
        let names: Vec<String> = super::specs()
            .iter()
            .filter_map(|spec| spec.pointer("/function/name").and_then(Value::as_str))
            .map(ToOwned::to_owned)
            .collect();
        for expected in [
            "read",
            "write",
            "edit",
            "apply_patch",
            "glob",
            "grep",
            "job_output",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
    }

    #[test]
    fn background_job_returns_output() {
        let dir = temp_root();
        let outcome = run_shell(
            dir.path(),
            &json!({
                "description": "print a line",
                "command": "printf 'job-ok\\n'",
                "run_in_background": true
            }),
            &AtomicBool::new(false),
        )
        .unwrap();
        let value: Value = serde_json::from_str(&outcome.content).unwrap();
        let id = value["job_id"].as_str().unwrap();
        let output = job_output(&json!({"job_id": id, "wait": true, "timeout_ms": 5000})).unwrap();
        assert!(output.content.contains("job-ok"));
    }
}
