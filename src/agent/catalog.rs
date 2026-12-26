//! Host-agent catalog mirroring the platforms supported by the reference
//! project (`poco-ai/agentero`).
//!
//! Every entry speaks the Agent Client Protocol over stdio. Most agents
//! implement ACP natively (`opencode acp`, `qodercli --acp`, ...); the rest are
//! reached through a small adapter package (`claude-agent-acp`, `codex-acp`,
//! `pi-acp`, `zcode-acp-server`). The catalog only carries launch metadata:
//! nothing is bundled, installed or modified unless the user runs the one-click
//! setup in the Agent configuration page.

/// One ACP-capable host agent, as advertised by the reference catalog.
#[derive(Clone, Copy, Debug)]
pub struct AcpTemplate {
    /// Stable id used in the workspace config and in the reference registry.
    pub id: &'static str,
    pub name: &'static str,
    /// Chinese/English description shown on the engine card.
    pub description: (&'static str, &'static str),
    /// ACP entrypoint program.
    pub command: &'static str,
    /// Arguments that put the entrypoint into ACP stdio mode.
    pub args: &'static [&'static str],
    /// Host CLI checked for the "installed" badge; usually the same binary,
    /// but Claude/Codex/Pi use their host CLI while the ACP entrypoint is an
    /// adapter package.
    pub detect: &'static str,
    /// Human-readable install route (commands + docs URL).
    pub install_hint: &'static str,
    /// Optional shell command that installs the missing ACP entrypoint.
    pub install_command: Option<&'static str>,
    /// Optional host CLI login command (OAuth flow).
    pub login_command: Option<&'static str>,
}

impl AcpTemplate {
    pub fn description(&self) -> &'static str {
        crate::i18n::tr!(self.description.0, self.description.1)
    }
}

#[cfg(windows)]
const CLAUDE_ACP_INSTALL: &str = "npm i -g @agentclientprotocol/claude-agent-acp";
#[cfg(not(windows))]
const CLAUDE_ACP_INSTALL: &str =
    "npm i -g @agentclientprotocol/claude-agent-acp --prefix \"$HOME/.local\"";

#[cfg(windows)]
const CODEX_ACP_INSTALL: &str = "npm i -g @agentclientprotocol/codex-acp@latest";
#[cfg(not(windows))]
const CODEX_ACP_INSTALL: &str =
    "npm i -g @agentclientprotocol/codex-acp@latest --prefix \"$HOME/.local\"";

#[cfg(windows)]
const PI_ACP_INSTALL: &str = "npm i -g pi-acp@latest";
#[cfg(not(windows))]
const PI_ACP_INSTALL: &str = "npm i -g pi-acp@latest --prefix \"$HOME/.local\"";

#[cfg(windows)]
const DSH_INSTALL: &str = "npm i -g @deepseek-ai/dsh@latest";
#[cfg(not(windows))]
const DSH_INSTALL: &str = "npm i -g @deepseek-ai/dsh@latest --prefix \"$HOME/.local\"";

#[cfg(windows)]
const ZCODE_ACP_INSTALL: &str = "npm i -g zcode-acp-server@latest --ignore-scripts";
#[cfg(not(windows))]
const ZCODE_ACP_INSTALL: &str = "npm i -g zcode-acp-server@latest --prefix \"$HOME/.local\"";

#[cfg(windows)]
const MINIMAX_CODE_INSTALL: &str = "npm install --global @minimax-ai/code@latest --ignore-scripts=false --include=optional --allow-scripts=@minimax-ai/code,better-sqlite3 --registry https://registry.npmjs.org/ --foreground-scripts";
#[cfg(not(windows))]
const MINIMAX_CODE_INSTALL: &str = "npm install --global @minimax-ai/code@latest --prefix \"$HOME/.local\" --ignore-scripts=false --include=optional --allow-scripts=@minimax-ai/code,better-sqlite3 --registry https://registry.npmjs.org/ --foreground-scripts";

#[cfg(windows)]
const MIMO_CODE_INSTALL: &str = "npm i -g mimocode";
#[cfg(not(windows))]
const MIMO_CODE_INSTALL: &str = "npm i -g mimocode --prefix \"$HOME/.local\"";

/// Built-in catalog. Order matches the reference project so a side-by-side
/// comparison of both catalogs stays readable.
pub static TEMPLATES: [AcpTemplate; 15] = [
    AcpTemplate {
        id: "pi",
        name: "Pi",
        description: (
            "通过社区 pi-acp 适配器调用 Pi 编码 Agent（pi --mode rpc）。",
            "Pi coding agent through the community pi-acp adapter.",
        ),
        command: "pi-acp",
        args: &[],
        detect: "pi",
        install_hint: "npm i -g @earendil-works/pi-coding-agent pi-acp · Node 22+ · https://pi.dev",
        install_command: Some(PI_ACP_INSTALL),
        login_command: None,
    },
    AcpTemplate {
        id: "opencode",
        name: "OpenCode",
        description: (
            "多模型编码 Agent，原生 ACP（opencode acp）。",
            "Multi-provider coding agent with native ACP (opencode acp).",
        ),
        command: "opencode",
        args: &["acp"],
        detect: "opencode",
        install_hint: if cfg!(windows) {
            "npm i -g @opencode/cli · https://opencode.ai/v2"
        } else {
            "brew install anomalyco/tap/opencode-v2 · https://opencode.ai/v2"
        },
        install_command: None,
        login_command: None,
    },
    AcpTemplate {
        id: "claude-acp",
        name: "Claude (ACP)",
        description: (
            "通过官方 claude-agent-acp 适配器调用 Claude Code。",
            "Claude Code through the official claude-agent-acp adapter.",
        ),
        command: "claude-agent-acp",
        args: &[],
        detect: "claude",
        install_hint: "npm i -g @agentclientprotocol/claude-agent-acp · needs Claude Code auth",
        install_command: Some(CLAUDE_ACP_INSTALL),
        login_command: Some("claude auth login"),
    },
    AcpTemplate {
        id: "codex-acp",
        name: "Codex (ACP)",
        description: (
            "通过 codex-acp 适配器调用 OpenAI Codex。",
            "OpenAI Codex through the codex-acp adapter.",
        ),
        command: "codex-acp",
        args: &[],
        detect: "codex",
        install_hint: "npm i -g @agentclientprotocol/codex-acp · needs Codex CLI auth",
        install_command: Some(CODEX_ACP_INSTALL),
        login_command: Some("codex login"),
    },
    AcpTemplate {
        id: "antigravity-acp",
        name: "Antigravity",
        description: (
            "Google Antigravity，原生 ACP（agy acp）。",
            "Google Antigravity with native ACP (agy acp).",
        ),
        command: "agy",
        args: &["acp"],
        detect: "agy",
        install_hint: if cfg!(windows) {
            "irm https://antigravity.google/cli/install.ps1 | iex · then `agy acp --login` · https://antigravity.google/docs/install"
        } else {
            "curl -fsSL https://antigravity.google/cli/install.sh | bash · then `agy acp --login` · https://antigravity.google/docs/install"
        },
        install_command: None,
        login_command: Some("agy acp --login"),
    },
    AcpTemplate {
        id: "qodercli",
        name: "Qoder CLI",
        description: (
            "Qoder CLI，原生 ACP（qodercli --acp）。",
            "Qoder CLI with native ACP (qodercli --acp).",
        ),
        command: "qodercli",
        args: &["--acp"],
        detect: "qodercli",
        install_hint: "https://qoder.com/install · npm i -g @qoder-ai/qodercli · then `qodercli login` · https://docs.qoder.com/cli/installation",
        install_command: None,
        login_command: None,
    },
    AcpTemplate {
        id: "qoder-cn",
        name: "Qoder CN",
        description: (
            "Qoder 国内版 CLI，原生 ACP（qodercn --acp）。",
            "Qoder CN CLI with native ACP (qodercn --acp).",
        ),
        command: "qodercn",
        args: &["--acp"],
        detect: "qodercn",
        install_hint: "https://static.qoder.com.cn/qoder-cli-cn/install.sh · npm i -g @qodercn-ai/qoderclicn · then `qodercn login` · https://docs.qoder.cn/cli/installation",
        install_command: None,
        login_command: Some("qodercn login"),
    },
    AcpTemplate {
        id: "grok-build",
        name: "Grok Build",
        description: (
            "xAI Grok Build，原生 ACP（grok agent stdio）。",
            "xAI Grok Build with native ACP (grok agent stdio).",
        ),
        command: "grok",
        args: &["agent", "stdio"],
        detect: "grok",
        install_hint: "https://x.ai/cli/install.sh · npm i -g @xai-official/grok · https://zed.dev/acp/agent/grok-build",
        install_command: None,
        login_command: None,
    },
    AcpTemplate {
        id: "dsh",
        name: "Dsh",
        description: (
            "DeepSeek Harness，内置 ACP profile（dsh --profile acp）。",
            "DeepSeek Harness with the built-in ACP profile (dsh --profile acp).",
        ),
        command: "dsh",
        args: &["--profile", "acp"],
        detect: "dsh",
        install_hint: "npm i -g @deepseek-ai/dsh@latest · needs Node 22.19+ and DEEPSEEK_API_KEY in ~/.dsh/.env · https://github.com/deepseek-ai/deepseek-harness",
        install_command: Some(DSH_INSTALL),
        login_command: None,
    },
    AcpTemplate {
        id: "kimi-code",
        name: "Kimi Code",
        description: (
            "Moonshot Kimi Code CLI，原生 ACP（kimi acp）。",
            "Moonshot Kimi Code CLI with native ACP (kimi acp).",
        ),
        command: "kimi",
        args: &["acp"],
        detect: "kimi",
        install_hint: "https://moonshotai.github.io/kimi-code/en/ · npm i -g @moonshot-ai/kimi-code · first launch `kimi` → `/login`",
        install_command: None,
        login_command: None,
    },
    AcpTemplate {
        id: "zcode",
        name: "ZCode",
        description: (
            "经 zcode-acp-server 桥接 ZCode 桌面版登录（~/.zcode）。",
            "ZCode through the zcode-acp-server bridge; reuses the desktop app login in ~/.zcode.",
        ),
        command: "zcode-acp-server",
        args: &["server"],
        detect: "zcode-acp-server",
        install_hint: "npm i -g zcode-acp-server · needs Node 22+ and a logged-in ZCode app · https://github.com/william0wang/zcode-acp",
        install_command: Some(ZCODE_ACP_INSTALL),
        login_command: None,
    },
    AcpTemplate {
        id: "minimax-code",
        name: "MiniMax Code",
        description: (
            "MiniMax Code CLI，原生 ACP（mcode acp）。",
            "MiniMax Code CLI with native ACP (mcode acp).",
        ),
        command: "mcode",
        args: &["acp"],
        detect: "mcode",
        install_hint: "https://agent.minimax.io/docs/cli/quick-start · npm install -g @minimax-ai/code · then `mcode login`",
        install_command: Some(MINIMAX_CODE_INSTALL),
        login_command: Some("mcode login"),
    },
    AcpTemplate {
        id: "mimo-code",
        name: "MiMo Code",
        description: (
            "小米 MiMo Code（OpenCode 分支），原生 ACP（mimo acp）。",
            "Xiaomi MiMo Code (an OpenCode fork) with native ACP (mimo acp).",
        ),
        command: "mimo",
        args: &["acp"],
        detect: "mimo",
        install_hint: "https://mimo.xiaomi.com · npm i -g mimocode · Node 22+",
        install_command: Some(MIMO_CODE_INSTALL),
        login_command: None,
    },
    AcpTemplate {
        id: "codebuddy",
        name: "CodeBuddy",
        description: (
            "腾讯 CodeBuddy Code，原生 ACP（codebuddy --acp）。",
            "Tencent CodeBuddy Code with native ACP (codebuddy --acp).",
        ),
        command: "codebuddy",
        args: &["--acp"],
        detect: "codebuddy",
        install_hint: "https://copilot.tencent.com/cli/install.sh · npm i -g @tencent-ai/codebuddy-code · then run `codebuddy` to log in · https://www.codebuddy.ai/docs/cli/acp",
        install_command: None,
        login_command: None,
    },
    AcpTemplate {
        id: "stepcode",
        name: "Step Code",
        description: (
            "阶跃星辰 Step Code，原生 ACP（step --mode acp）。",
            "StepFun Step Code with native ACP (step --mode acp).",
        ),
        command: "step",
        args: &["--mode", "acp"],
        detect: "step",
        install_hint: if cfg!(windows) {
            "irm https://static-openapi.stepfun.com/stepcode/install.ps1 | iex · then `step login` · https://github.com/stepfun-ai/Step-Code"
        } else {
            "curl -fsSL https://static-openapi.stepfun.com/stepcode/install.sh | bash · then `step login` · https://github.com/stepfun-ai/Step-Code"
        },
        install_command: None,
        login_command: Some("step login"),
    },
];

/// Look up a template by its stable id. Iterating the static array keeps every
/// returned reference `'static`, so [`crate::agent::config::AgentEngine`] can
/// stay `Copy`.
pub fn template(id: &str) -> Option<&'static AcpTemplate> {
    TEMPLATES.iter().find(|template| template.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_matches_the_reference_platforms() {
        // Same ids, same order as `poco-ai/agentero`
        // crates/agentero-agent/src/registry/templates.rs::builtin_templates,
        // minus the free-form `custom` entry.
        let ids: Vec<&str> = TEMPLATES.iter().map(|template| template.id).collect();
        assert_eq!(
            ids,
            vec![
                "pi",
                "opencode",
                "claude-acp",
                "codex-acp",
                "antigravity-acp",
                "qodercli",
                "qoder-cn",
                "grok-build",
                "dsh",
                "kimi-code",
                "zcode",
                "minimax-code",
                "mimo-code",
                "codebuddy",
                "stepcode",
            ]
        );
        let unique: HashSet<&str> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len());
        assert!(template("custom").is_none());
    }

    #[test]
    fn launch_commands_match_the_reference_catalog() {
        let launch = |id: &str| {
            let template = template(id).expect("template");
            (template.command, template.args, template.detect)
        };
        assert_eq!(launch("pi"), ("pi-acp", &[][..], "pi"));
        assert_eq!(launch("opencode"), ("opencode", &["acp"][..], "opencode"));
        assert_eq!(
            launch("claude-acp"),
            ("claude-agent-acp", &[][..], "claude")
        );
        assert_eq!(launch("codex-acp"), ("codex-acp", &[][..], "codex"));
        assert_eq!(launch("antigravity-acp"), ("agy", &["acp"][..], "agy"));
        assert_eq!(launch("qodercli"), ("qodercli", &["--acp"][..], "qodercli"));
        assert_eq!(launch("qoder-cn"), ("qodercn", &["--acp"][..], "qodercn"));
        assert_eq!(
            launch("grok-build"),
            ("grok", &["agent", "stdio"][..], "grok")
        );
        assert_eq!(launch("dsh"), ("dsh", &["--profile", "acp"][..], "dsh"));
        assert_eq!(launch("kimi-code"), ("kimi", &["acp"][..], "kimi"));
        assert_eq!(
            launch("zcode"),
            ("zcode-acp-server", &["server"][..], "zcode-acp-server")
        );
        assert_eq!(launch("minimax-code"), ("mcode", &["acp"][..], "mcode"));
        assert_eq!(launch("mimo-code"), ("mimo", &["acp"][..], "mimo"));
        assert_eq!(
            launch("codebuddy"),
            ("codebuddy", &["--acp"][..], "codebuddy")
        );
        assert_eq!(launch("stepcode"), ("step", &["--mode", "acp"][..], "step"));
    }

    #[test]
    fn login_and_install_metadata_matches_the_reference() {
        let login = |id: &str| template(id).expect("template").login_command;
        assert_eq!(login("antigravity-acp"), Some("agy acp --login"));
        assert_eq!(login("qoder-cn"), Some("qodercn login"));
        assert_eq!(login("claude-acp"), Some("claude auth login"));
        assert_eq!(login("codex-acp"), Some("codex login"));
        assert_eq!(login("minimax-code"), Some("mcode login"));
        assert_eq!(login("stepcode"), Some("step login"));
        assert_eq!(login("qodercli"), None);
        assert_eq!(login("grok-build"), None);

        // Adapter packages the one-click setup can install on the user's behalf.
        assert!(template("claude-acp").unwrap().install_command.is_some());
        assert!(template("codex-acp").unwrap().install_command.is_some());
        assert!(template("pi").unwrap().install_command.is_some());
        assert!(template("zcode").unwrap().install_command.is_some());
        // Native ACP agents are installed through their official installers.
        for id in [
            "opencode",
            "antigravity-acp",
            "qodercli",
            "qoder-cn",
            "grok-build",
            "kimi-code",
            "codebuddy",
            "stepcode",
        ] {
            assert!(
                template(id).unwrap().install_command.is_none(),
                "{id} has no npm ACP adapter to install"
            );
        }
        for template in &TEMPLATES {
            assert!(!template.install_hint.is_empty());
            assert!(!template.description().is_empty());
        }
    }
}
