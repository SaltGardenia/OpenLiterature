//! Host-installed agent detection and launch planning.
//!
//! Claude Code and the official Codex CLI are ordinary user-level CLIs: they
//! already own authentication and model selection. Instead of proxying their
//! API, OpenLiterature runs a headless turn and streams its JSON output. When
//! the user keeps the library tool switch on, a per-session MCP configuration
//! points the host agent at `openliterature --mcp-serve`, so our literature
//! tools stay available without editing the user's global agent config.

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde_json::json;

use crate::{
    agent::{config::AgentEngine, mcp_server, permissions::PermissionMode},
    i18n::tr,
};

/// Identifies the CLI binary and a marker that proves it is the agent we mean.
struct HostSpec {
    program: &'static str,
    marker: &'static str,
    install_hint: &'static str,
}

fn spec(engine: AgentEngine) -> Option<HostSpec> {
    match engine {
        AgentEngine::ClaudeCode => Some(HostSpec {
            program: "claude",
            marker: "Claude Code",
            install_hint: "https://claude.com/claude-code",
        }),
        AgentEngine::Codex => Some(HostSpec {
            program: "codex",
            marker: "codex-cli",
            install_hint: "npm i -g @openai/codex",
        }),
        AgentEngine::Builtin => None,
    }
}

#[derive(Clone, Debug)]
pub struct HostAgentInfo {
    pub engine: AgentEngine,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// Human-readable reason the engine cannot run, when [`Self::available`] is
    /// false.
    pub error: Option<String>,
}

impl HostAgentInfo {
    pub fn available(&self) -> bool {
        self.path.is_some() && self.error.is_none()
    }

    pub fn label(&self) -> &'static str {
        self.engine.label()
    }

    fn missing(engine: AgentEngine, error: impl Into<String>) -> Self {
        Self {
            engine,
            path: None,
            version: None,
            error: Some(error.into()),
        }
    }
}

static CACHE: OnceLock<Mutex<HashMap<AgentEngine, HostAgentInfo>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<AgentEngine, HostAgentInfo>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Detect one host engine, reusing the startup cache unless `refresh` is set.
pub fn detect(engine: AgentEngine, refresh: bool) -> HostAgentInfo {
    if !refresh
        && let Ok(cache) = cache().lock()
        && let Some(info) = cache.get(&engine)
    {
        return info.clone();
    }
    let info = detect_uncached(engine);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(engine, info.clone());
    }
    info
}

/// Cache-only lookup for render paths; never starts processes.
pub fn cached(engine: AgentEngine) -> Option<HostAgentInfo> {
    cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&engine).cloned())
}

fn detect_uncached(engine: AgentEngine) -> HostAgentInfo {
    let Some(spec) = spec(engine) else {
        return HostAgentInfo::missing(engine, "内置 Agent 不经过主机检测");
    };
    let mut invalid: Option<String> = None;
    for path in candidate_paths(spec.program) {
        if !path.is_file() {
            continue;
        }
        let Some(output) = capture(&path, &["--version"], Duration::from_secs(5)) else {
            invalid = Some(format!("{} 无法运行 --version", path.display()));
            continue;
        };
        match identify(engine, &spec, &output) {
            Ok(version) => {
                return HostAgentInfo {
                    engine,
                    path: Some(path),
                    version: Some(version),
                    error: None,
                };
            }
            Err(error) => invalid = Some(error),
        }
    }
    let message = invalid.unwrap_or_else(|| {
        tr!(
            format!(
                "未检测到 {}。请先在终端安装并登录（{}）。",
                engine.label(),
                spec.install_hint
            ),
            format!(
                "{} was not found. Install and sign in first ({}).",
                engine.label(),
                spec.install_hint
            )
        )
    });
    HostAgentInfo::missing(engine, message)
}

fn identify(engine: AgentEngine, spec: &HostSpec, output: &str) -> Result<String, String> {
    let lower = output.to_ascii_lowercase();
    if !lower.contains(&spec.marker.to_ascii_lowercase()) {
        return Err(tr!(
            format!(
                "找到的 {} 不是官方的 {}：{}",
                spec.program,
                engine.label(),
                first_line(output)
            ),
            format!(
                "The {} found is not the official {}: {}",
                spec.program,
                engine.label(),
                first_line(output)
            )
        ));
    }
    let version = match engine {
        AgentEngine::ClaudeCode => output
            .split_whitespace()
            .find(|token| token.chars().next().is_some_and(|ch| ch.is_ascii_digit()))
            .unwrap_or_default()
            .trim()
            .to_string(),
        AgentEngine::Codex => output
            .lines()
            .find_map(|line| line.trim().strip_prefix("codex-cli "))
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        AgentEngine::Builtin => String::new(),
    };
    Ok(version)
}

fn first_line(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(no output)")
        .chars()
        .take(160)
        .collect()
}

/// PATH plus the common install directories a GUI process does not inherit.
pub fn candidate_paths(program: &str) -> Vec<PathBuf> {
    let mut roots = common_bin_dirs();
    if let Some(path) = login_shell_lookup(program)
        && let Some(parent) = path.parent()
    {
        roots.push(parent.to_path_buf());
    }

    let names: Vec<String> = if cfg!(windows) {
        vec![
            format!("{program}.exe"),
            format!("{program}.cmd"),
            format!("{program}.bat"),
            program.to_string(),
        ]
    } else {
        vec![program.to_string()]
    };
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for root in roots {
        for name in &names {
            let candidate = root.join(name);
            if seen.insert(candidate.clone()) {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

fn common_bin_dirs() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        roots.extend(env::split_paths(&path));
    }
    if let Some(home) = dirs::home_dir() {
        for relative in [
            ".local/bin",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
            "Library/pnpm",
        ] {
            roots.push(home.join(relative));
        }
    }
    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/opt/homebrew/bin"));
        roots.push(PathBuf::from("/usr/local/bin"));
    }
    #[cfg(target_os = "linux")]
    {
        roots.push(PathBuf::from("/usr/local/bin"));
        roots.push(PathBuf::from("/usr/bin"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(app_data) = env::var_os("APPDATA") {
            roots.push(PathBuf::from(app_data).join("npm"));
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(&local).join("Programs"));
        }
    }
    roots
}

/// Host CLIs often launch helper processes by bare name (`node`, `npx`). A GUI
/// process starts with launchd's minimal PATH, so hand the child the same
/// enriched search path used for detection.
fn child_path(program: &Path) -> Option<std::ffi::OsString> {
    let mut roots = Vec::new();
    if let Some(parent) = program.parent() {
        roots.push(parent.to_path_buf());
    }
    roots.extend(common_bin_dirs());
    let mut seen = HashSet::new();
    let unique = roots
        .into_iter()
        .filter(|root| seen.insert(root.clone()))
        .collect::<Vec<_>>();
    env::join_paths(unique).ok()
}

/// Ask the user's login shell where the binary lives. GUI launches start with
/// launchd's minimal PATH, which misses Homebrew, npm-global and nvm.
#[cfg(unix)]
fn login_shell_lookup(program: &str) -> Option<PathBuf> {
    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let output = capture(
        Path::new(&shell),
        &["-lc", &format!("command -v {program}")],
        Duration::from_secs(4),
    )?;
    output
        .lines()
        .map(str::trim)
        .rev()
        .find(|line| line.starts_with('/') && Path::new(line).is_file())
        .map(PathBuf::from)
}

#[cfg(not(unix))]
fn login_shell_lookup(_program: &str) -> Option<PathBuf> {
    None
}

/// A GUI process must not open a console window for the host CLI or its
/// `cmd`/`taskkill` helpers on Windows.
fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Run a short command and return stdout+stderr. Used for `--version` probes
/// where a hung process must not freeze the caller.
pub fn capture(program: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut command = if cfg!(windows)
        && program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(program);
        command
    } else {
        Command::new(program)
    };
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut output);
    }
    if let Some(mut stderr) = child.stderr.take() {
        let mut error = String::new();
        let _ = stderr.read_to_string(&mut error);
        if !error.is_empty() {
            output.push('\n');
            output.push_str(&error);
        }
    }
    Some(output)
}

#[derive(Clone, Debug)]
pub struct LaunchPlan {
    pub engine: AgentEngine,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub stdin: String,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    /// Session id used for this turn, so the next turn can resume it.
    pub session_id: Option<String>,
}

pub struct TurnSpec<'a> {
    pub info: &'a HostAgentInfo,
    pub library_root: &'a Path,
    pub config_dir: &'a Path,
    pub prompt: &'a str,
    pub system_prompt: &'a str,
    pub session_id: Option<&'a str>,
    pub permission: PermissionMode,
    pub include_library_tools: bool,
}

/// Build the argv and stdin for one host-agent turn.
pub fn plan_turn(spec: &TurnSpec<'_>) -> Result<LaunchPlan, String> {
    let engine = spec.info.engine;
    let program = spec.info.path.clone().ok_or_else(|| {
        spec.info
            .error
            .clone()
            .unwrap_or_else(|| "Agent 不可用".into())
    })?;
    let mcp = if spec.include_library_tools {
        Some(mcp_command(spec)?)
    } else {
        None
    };
    match engine {
        AgentEngine::ClaudeCode => plan_claude(spec, program, mcp),
        AgentEngine::Codex => plan_codex(spec, program, mcp),
        AgentEngine::Builtin => Err("内置 Agent 不需要启动计划".to_string()),
    }
}

struct McpCommand {
    executable: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
}

fn mcp_command(spec: &TurnSpec<'_>) -> Result<McpCommand, String> {
    let executable = env::current_exe().map_err(|error| format!("无法定位当前应用：{error}"))?;
    let args = vec![
        "--mcp-serve".to_string(),
        "--library".to_string(),
        spec.library_root.display().to_string(),
        "--permission".to_string(),
        spec.permission.key().to_string(),
    ];
    Ok(McpCommand {
        executable,
        args,
        env: vec![(
            "OPENLITERATURE_CONFIG_DIR".to_string(),
            spec.config_dir.display().to_string(),
        )],
    })
}

fn plan_claude(
    spec: &TurnSpec<'_>,
    program: PathBuf,
    mcp: Option<McpCommand>,
) -> Result<LaunchPlan, String> {
    let mut args = vec![
        "-p".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
    ];
    match spec.permission {
        PermissionMode::ReadOnly | PermissionMode::WorkspaceWrite => {
            args.push("--permission-mode".to_string());
            args.push("default".to_string());
            // Claude's built-in file tools are not confined to the library.
            // Deny them so writes can only go through our root-confined MCP
            // tools, which `--allowedTools` below pre-approves.
            args.push("--disallowedTools".to_string());
            args.push(["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash"].join(","));
        }
        PermissionMode::FullAccess => {
            args.push("--dangerously-skip-permissions".to_string());
        }
    }
    let mut session_id = spec.session_id.map(ToOwned::to_owned);
    if let Some(id) = spec.session_id {
        args.push("--resume".to_string());
        args.push(id.to_string());
    } else {
        let id = uuid::Uuid::new_v4().to_string();
        args.push("--session-id".to_string());
        args.push(id.clone());
        session_id = Some(id);
    }
    if !spec.system_prompt.trim().is_empty() {
        args.push("--append-system-prompt".to_string());
        args.push(spec.system_prompt.trim().to_string());
    }
    if let Some(mcp) = &mcp {
        let path = claude_mcp_config_path(spec.config_dir);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建 MCP 配置目录失败：{error}"))?;
        }
        let value = json!({
            "mcpServers": {
                "openliterature": {
                    "type": "stdio",
                    "command": mcp.executable.display().to_string(),
                    "args": mcp.args,
                    "env": mcp.env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
                }
            }
        });
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| format!("生成 MCP 配置失败：{error}"))?;
        fs::write(&path, text).map_err(|error| format!("写入 MCP 配置失败：{error}"))?;
        args.push("--mcp-config".to_string());
        args.push(path.display().to_string());
    }
    // `--allowedTools` is variadic, so keep it last: the prompt arrives on
    // stdin and nothing after it can be mistaken for another tool name.
    if spec.include_library_tools {
        let allowed = claude_allowed_tools(spec.permission);
        if !allowed.is_empty() {
            args.push("--allowedTools".to_string());
            args.push(allowed.join(","));
        }
    }
    Ok(LaunchPlan {
        engine: AgentEngine::ClaudeCode,
        program,
        args,
        stdin: spec.prompt.to_string(),
        env: Vec::new(),
        cwd: spec.library_root.to_path_buf(),
        session_id,
    })
}

fn claude_allowed_tools(permission: PermissionMode) -> Vec<String> {
    let mut tools = mcp_server::claude_allowed_names(permission);
    match permission {
        // Claude's own file tools are denied below because they are not
        // confined to the library; the model uses our root-confined MCP ones.
        PermissionMode::ReadOnly | PermissionMode::WorkspaceWrite => {
            tools.extend(
                ["WebFetch", "WebSearch", "TodoWrite"]
                    .iter()
                    .map(|name| (*name).to_string()),
            );
        }
        PermissionMode::FullAccess => {}
    }
    tools
}

fn claude_mcp_config_path(config_dir: &Path) -> PathBuf {
    config_dir.join("host-mcp-claude.json")
}

fn plan_codex(
    spec: &TurnSpec<'_>,
    program: PathBuf,
    mcp: Option<McpCommand>,
) -> Result<LaunchPlan, String> {
    // `-c` is a global override; put it before the `exec` subcommand so every
    // accepted Codex version parses it.
    let mut args = Vec::new();
    if let Some(mcp) = &mcp {
        args.push("-c".to_string());
        args.push(format!(
            "mcp_servers.openliterature.command={}",
            toml_string(&mcp.executable.display().to_string())
        ));
        args.push("-c".to_string());
        args.push(format!(
            "mcp_servers.openliterature.args={}",
            toml_array(&mcp.args)
        ));
        if !mcp.env.is_empty() {
            args.push("-c".to_string());
            args.push(format!(
                "mcp_servers.openliterature.env={}",
                toml_table(&mcp.env)
            ));
        }
    }
    args.push("exec".to_string());
    if spec.session_id.is_some() {
        args.push("resume".to_string());
    }
    args.push("--json".to_string());
    args.push("--skip-git-repo-check".to_string());
    if spec.permission == PermissionMode::FullAccess {
        // Full access already means no confirmation prompts; the sandbox flag
        // alone would still reject MCP approval requests in exec.
        args.push("--dangerously-bypass-approvals-and-sandbox".to_string());
    } else {
        let sandbox = match spec.permission {
            PermissionMode::ReadOnly => "read-only",
            PermissionMode::WorkspaceWrite => "workspace-write",
            PermissionMode::FullAccess => unreachable!(),
        };
        if spec.session_id.is_some() {
            // `codex exec resume` rejects `--sandbox`; the same setting is
            // still available as a config override.
            args.push("-c".to_string());
            args.push(format!("sandbox_mode={}", toml_string(sandbox)));
        } else {
            args.push("--sandbox".to_string());
            args.push(sandbox.to_string());
        }
        // exec cannot ask a human, and approval_policy="never" makes MCP tools
        // fail outright. Auto-review approves safe MCP calls in-sandbox.
        args.push("--approvals-reviewer".to_string());
        args.push("auto-review".to_string());
    }
    // `resume` expects options before the session id; the working directory is
    // inherited from our spawn cwd, and resume rejects `--cd`.
    if let Some(id) = spec.session_id {
        args.push(id.to_string());
    }
    args.push(if spec.system_prompt.trim().is_empty() {
        spec.prompt.to_string()
    } else {
        format!(
            "{}\n\n【用户请求】\n{}",
            spec.system_prompt.trim(),
            spec.prompt
        )
    });
    Ok(LaunchPlan {
        engine: AgentEngine::Codex,
        program,
        args,
        stdin: String::new(),
        env: Vec::new(),
        cwd: spec.library_root.to_path_buf(),
        session_id: spec.session_id.map(ToOwned::to_owned),
    })
}

fn toml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn toml_array(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| toml_string(value))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn toml_table(values: &[(String, String)]) -> String {
    format!(
        "{{{}}}",
        values
            .iter()
            .map(|(key, value)| format!("{key}={}", toml_string(value)))
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// Spawn a host binary and terminate the whole process group. Windows `.cmd`
/// shims need `cmd /C`, and a plain `kill` would leave their real agent
/// grandchild running.
pub fn spawn(plan: &LaunchPlan) -> Result<std::process::Child, String> {
    let mut command = if cfg!(windows)
        && plan
            .program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(&plan.program);
        command
    } else {
        Command::new(&plan.program)
    };
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        // Codex takes the prompt as an argument and warns when an idle stdin
        // pipe is attached; only pipe stdin when the plan actually writes to it.
        .stdin(if plan.stdin.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = child_path(&plan.program) {
        command.env("PATH", path);
    }
    for (key, value) in &plan.env {
        command.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    hide_console(&mut command);
    command
        .spawn()
        .map_err(|error| format!("启动 {} 失败：{error}", plan.program.display()))
}

/// Kill a spawned host agent and its descendants.
pub fn terminate(child: &mut std::process::Child) {
    let pid = child.id();
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let mut command = Command::new("taskkill");
        command
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        let _ = command.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(engine: AgentEngine) -> HostAgentInfo {
        HostAgentInfo {
            engine,
            path: Some(PathBuf::from("/bin/echo")),
            version: Some("1.2.3".into()),
            error: None,
        }
    }

    #[test]
    fn identifies_official_clis_only() {
        let claude = spec(AgentEngine::ClaudeCode).unwrap();
        assert_eq!(
            identify(AgentEngine::ClaudeCode, &claude, "2.1.128 (Claude Code)").unwrap(),
            "2.1.128"
        );
        assert!(identify(AgentEngine::ClaudeCode, &claude, "some other claude 1.0").is_err());

        let codex = spec(AgentEngine::Codex).unwrap();
        assert_eq!(
            identify(AgentEngine::Codex, &codex, "codex-cli 0.44.0").unwrap(),
            "0.44.0"
        );
        assert!(identify(AgentEngine::Codex, &codex, "0.2.3\ncodex site generator").is_err());
    }

    #[test]
    fn claude_plan_injects_mcp_and_resumes_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let info = info(AgentEngine::ClaudeCode);
        let plan = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "总结这篇论文",
            system_prompt: "你是文献助手",
            session_id: Some("11111111-2222-3333-4444-555555555555"),
            permission: PermissionMode::WorkspaceWrite,
            include_library_tools: true,
        })
        .unwrap();
        assert!(plan.args.contains(&"--resume".to_string()));
        assert!(plan.args.contains(&"--mcp-config".to_string()));
        assert!(
            plan.args
                .iter()
                .any(|arg| arg.contains("mcp__openliterature__library_list"))
        );
        assert!(claude_mcp_config_path(dir.path()).exists());
        assert_eq!(plan.stdin, "总结这篇论文");
    }

    #[test]
    fn claude_and_codex_keep_tools_optional() {
        let dir = tempfile::tempdir().unwrap();
        for engine in [AgentEngine::ClaudeCode, AgentEngine::Codex] {
            let info = info(engine);
            let plan = plan_turn(&TurnSpec {
                info: &info,
                library_root: dir.path(),
                config_dir: dir.path(),
                prompt: "hi",
                system_prompt: "",
                session_id: None,
                permission: PermissionMode::ReadOnly,
                include_library_tools: false,
            })
            .unwrap();
            assert!(!plan.args.iter().any(|arg| arg.contains("mcp_servers")));
        }
    }

    #[test]
    fn codex_plan_uses_config_overrides_and_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let info = info(AgentEngine::Codex);
        let plan = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "hi",
            system_prompt: "",
            session_id: None,
            permission: PermissionMode::ReadOnly,
            include_library_tools: true,
        })
        .unwrap();
        assert_eq!(plan.args.first().map(String::as_str), Some("-c"));
        assert!(plan.args.iter().any(|arg| arg == "exec"));
        assert!(plan.args.contains(&"read-only".to_string()));
        assert!(
            plan.args
                .iter()
                .any(|arg| arg.starts_with("mcp_servers.openliterature.command="))
        );
        assert!(
            plan.args
                .iter()
                .any(|arg| arg.starts_with("mcp_servers.openliterature.args=["))
        );
        assert_eq!(plan.args.last().map(String::as_str), Some("hi"));
        assert!(plan.stdin.is_empty());
    }

    #[test]
    fn codex_resume_uses_config_sandbox_override() {
        let dir = tempfile::tempdir().unwrap();
        let info = info(AgentEngine::Codex);
        let plan = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "again",
            system_prompt: "",
            session_id: Some("01a2b238-c130-7ec0-8477-5074af1dbfc7"),
            permission: PermissionMode::WorkspaceWrite,
            include_library_tools: true,
        })
        .unwrap();
        assert!(plan.args.iter().any(|arg| arg == "resume"));
        assert!(!plan.args.contains(&"--sandbox".to_string()));
        assert!(!plan.args.contains(&"--cd".to_string()));
        assert!(
            plan.args
                .iter()
                .any(|arg| arg == "sandbox_mode=\"workspace-write\"")
        );
        let id = plan
            .args
            .iter()
            .position(|arg| arg == "01a2b238-c130-7ec0-8477-5074af1dbfc7")
            .unwrap();
        assert_eq!(plan.args.last().map(String::as_str), Some("again"));
        assert!(id + 1 < plan.args.len());
    }

    #[test]
    fn permission_maps_to_host_flags() {
        let dir = tempfile::tempdir().unwrap();
        let info = info(AgentEngine::ClaudeCode);
        let read = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "hi",
            system_prompt: "",
            session_id: None,
            permission: PermissionMode::ReadOnly,
            include_library_tools: false,
        })
        .unwrap();
        assert!(read.args.contains(&"default".to_string()));
        assert!(!read.args.contains(&"--mcp-config".to_string()));
        let denied = read
            .args
            .iter()
            .position(|arg| arg == "--disallowedTools")
            .map(|index| read.args[index + 1].as_str())
            .unwrap_or_default();
        assert!(denied.contains("Edit"));
        assert!(denied.contains("Bash"));

        let write = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "hi",
            system_prompt: "",
            session_id: None,
            permission: PermissionMode::WorkspaceWrite,
            include_library_tools: true,
        })
        .unwrap();
        assert!(!write.args.contains(&"acceptEdits".to_string()));
        assert!(write.args.contains(&"--disallowedTools".to_string()));

        let full = plan_turn(&TurnSpec {
            info: &info,
            library_root: dir.path(),
            config_dir: dir.path(),
            prompt: "hi",
            system_prompt: "",
            session_id: None,
            permission: PermissionMode::FullAccess,
            include_library_tools: false,
        })
        .unwrap();
        assert!(
            full.args
                .contains(&"--dangerously-skip-permissions".to_string())
        );
        assert!(!full.args.contains(&"--disallowedTools".to_string()));
    }
}
