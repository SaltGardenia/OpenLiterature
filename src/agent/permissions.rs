//! Per-session Agent permission modes.
//!
//! OpenLiterature has no process sandbox, so the mode is enforced at the tool
//! boundary instead. Every dedicated tool is classified once below:
//!
//! - [`ToolAccess::Read`] only observes local state or the network.
//! - [`ToolAccess::Workspace`] writes inside the library or `agent.allowed_roots`.
//! - [`ToolAccess::System`] can affect the machine outside any workspace
//!   boundary (shells, MCP tools) or acts on an external page.
//!
//! `read-only` allows reads, `workspace-write` adds workspace edits, and
//! `danger-full-access` (shown as "完全权限") allows everything. The names and
//! semantics follow the DeepSeek harness permission presets.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    FullAccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolAccess {
    /// No persistent local mutation.
    Read,
    /// Mutation confined to the library or an explicitly allowed root.
    Workspace,
    /// Unconfined process / external-page effect.
    System,
}

/// Every registered tool and the narrowest access it needs. Keeping this as a
/// table lets the test below fail when a new tool is added without a decision.
const TOOL_ACCESS: &[(&str, ToolAccess)] = &[
    // Read-only library and research tools.
    ("load_tools", ToolAccess::Read),
    ("search_papers", ToolAccess::Read),
    ("fetch_url", ToolAccess::Read),
    ("library_list", ToolAccess::Read),
    ("library_get", ToolAccess::Read),
    ("library_stats", ToolAccess::Read),
    ("library_duplicates", ToolAccess::Read),
    ("note_read", ToolAccess::Read),
    ("todo_write", ToolAccess::Read),
    ("search_arxiv", ToolAccess::Read),
    ("search_crossref", ToolAccess::Read),
    ("search_semantic_scholar", ToolAccess::Read),
    ("paper_lookup", ToolAccess::Read),
    ("paper_references", ToolAccess::Read),
    ("paper_citations", ToolAccess::Read),
    ("paper_related", ToolAccess::Read),
    ("paper_versions", ToolAccess::Read),
    ("paper_status", ToolAccess::Read),
    ("author_search", ToolAccess::Read),
    ("venue_search", ToolAccess::Read),
    ("pdf_info", ToolAccess::Read),
    ("pdf_read", ToolAccess::Read),
    ("pdf_search", ToolAccess::Read),
    ("pdf_outline", ToolAccess::Read),
    ("pdf_annotations", ToolAccess::Read),
    ("pdf_compare", ToolAccess::Read),
    ("pdf_ocr", ToolAccess::Read),
    ("workspace_page_read", ToolAccess::Read),
    ("file_list", ToolAccess::Read),
    ("file_read", ToolAccess::Read),
    ("file_search", ToolAccess::Read),
    ("read", ToolAccess::Read),
    ("glob", ToolAccess::Read),
    ("grep", ToolAccess::Read),
    ("job_list", ToolAccess::Read),
    ("job_output", ToolAccess::Read),
    ("job_kill", ToolAccess::Read),
    ("web_search", ToolAccess::Read),
    ("web_fetch", ToolAccess::Read),
    ("skill", ToolAccess::Read),
    ("skill_list", ToolAccess::Read),
    ("skill_read", ToolAccess::Read),
    ("CronList", ToolAccess::Read),
    ("mcp_list", ToolAccess::Read),
    ("list_mcp_resources", ToolAccess::Read),
    ("list_mcp_resource_templates", ToolAccess::Read),
    ("read_mcp_resource", ToolAccess::Read),
    ("citation_format", ToolAccess::Read),
    ("bibtex_check", ToolAccess::Read),
    ("latex_check", ToolAccess::Read),
    ("present", ToolAccess::Read),
    ("reading_status_list", ToolAccess::Read),
    ("collection_list", ToolAccess::Read),
    ("project_list", ToolAccess::Read),
    ("tag_list", ToolAccess::Read),
    // Library / workspace mutations.
    ("library_update", ToolAccess::Workspace),
    ("library_import", ToolAccess::Workspace),
    ("library_add_pdf", ToolAccess::Workspace),
    ("library_merge", ToolAccess::Workspace),
    ("library_trash", ToolAccess::Workspace),
    ("library_export", ToolAccess::Workspace),
    ("collection_create", ToolAccess::Workspace),
    ("collection_update", ToolAccess::Workspace),
    ("collection_delete", ToolAccess::Workspace),
    ("collection_items", ToolAccess::Workspace),
    ("tag_rename", ToolAccess::Workspace),
    ("tag_delete", ToolAccess::Workspace),
    ("reading_status_set", ToolAccess::Workspace),
    ("relation_add", ToolAccess::Workspace),
    ("relation_remove", ToolAccess::Workspace),
    ("project_create", ToolAccess::Workspace),
    ("project_update", ToolAccess::Workspace),
    ("project_delete", ToolAccess::Workspace),
    ("project_items", ToolAccess::Workspace),
    ("attachment_add", ToolAccess::Workspace),
    ("attachment_remove", ToolAccess::Workspace),
    ("pdf_rename", ToolAccess::Workspace),
    ("pdf_to_markdown", ToolAccess::Workspace),
    ("pdf_render_pages", ToolAccess::Workspace),
    ("note_write", ToolAccess::Workspace),
    ("file_write", ToolAccess::Workspace),
    ("file_move", ToolAccess::Workspace),
    ("write", ToolAccess::Workspace),
    ("edit", ToolAccess::Workspace),
    ("apply_patch", ToolAccess::Workspace),
    ("library_import_pdf", ToolAccess::Workspace),
    ("library_import_file", ToolAccess::Workspace),
    ("library_scan_dir", ToolAccess::Workspace),
    ("zotero_import", ToolAccess::Workspace),
    ("export_xlsx", ToolAccess::Workspace),
    ("export_pptx", ToolAccess::Workspace),
    ("bibtex_transform", ToolAccess::Workspace),
    ("CronCreate", ToolAccess::Workspace),
    ("CronUpdate", ToolAccess::Workspace),
    ("CronDelete", ToolAccess::Workspace),
    // Pausing the automation that triggered this run must remain available even
    // when the task's own mode is read-only; it is the documented stop path.
    ("CronPauseSelf", ToolAccess::Read),
    ("workspace_page_act", ToolAccess::Workspace),
    // Unconfined process effects.
    ("bash", ToolAccess::System),
    ("pwsh", ToolAccess::System),
];

pub fn tool_access(name: &str) -> ToolAccess {
    if let Some((_, access)) = TOOL_ACCESS.iter().find(|(tool, _)| *tool == name) {
        return *access;
    }
    // Configured MCP tools execute in an external process we cannot confine,
    // and unknown names fail closed.
    ToolAccess::System
}

impl PermissionMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::WorkspaceWrite => "workspace-write",
            Self::FullAccess => "danger-full-access",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "read-only" | "readonly" | "read" => Self::ReadOnly,
            "danger-full-access" | "full" | "full-access" => Self::FullAccess,
            _ => Self::WorkspaceWrite,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => tr!("只读", "Read Only"),
            Self::WorkspaceWrite => tr!("工作区内修改", "Workspace Write"),
            Self::FullAccess => tr!("完全权限", "Full access"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ReadOnly => tr!(
                "只能检索和读取，写入、命令与页面操作都会被拒绝。",
                "Search and read only; writes, commands and page actions are blocked."
            ),
            Self::WorkspaceWrite => tr!(
                "可修改书库和允许目录；shell 与 MCP 工具需要完全权限。",
                "Edit the library and allowed folders; shell and MCP tools need Full access."
            ),
            Self::FullAccess => tr!(
                "不限制工具，可执行 shell 与 MCP；仅在你信任任务时使用。",
                "No tool restrictions, including shell and MCP. Use only for trusted tasks."
            ),
        }
    }

    /// Icon shown on the composer trigger and in the menu.
    pub fn icon(self) -> &'static str {
        match self {
            Self::ReadOnly => "eye",
            Self::WorkspaceWrite => "pencil",
            Self::FullAccess => "unlock",
        }
    }

    pub fn allows(self, tool: &str) -> bool {
        match self {
            Self::FullAccess => true,
            Self::ReadOnly => tool_access(tool) == ToolAccess::Read,
            Self::WorkspaceWrite => tool_access(tool) != ToolAccess::System,
        }
    }

    /// Explanation handed back to the model when a tool call is blocked.
    pub fn denial(self, tool: &str) -> String {
        match self {
            Self::ReadOnly => format!(
                "当前权限模式为“{}”，只能读取、检索和查询，已拒绝工具 {tool}。不要重试或绕过；请告知用户，并请他从输入框左下角的权限菜单切换到“工作区内修改”或“完全权限”。",
                self.label()
            ),
            Self::WorkspaceWrite => format!(
                "当前权限模式为“{}”，允许修改书库和允许目录，但不能执行 {tool} 这类无法限制在书库内的系统级操作。不要重试或绕过；请告知用户，并请他从输入框左下角的权限菜单切换为“完全权限”。",
                self.label()
            ),
            Self::FullAccess => String::new(),
        }
    }

    /// Short paragraph appended to the system prompt.
    pub fn prompt(self) -> String {
        format!(
            "当前权限模式：{}。{} 工具因权限被拒绝时会返回 permission_denied；遇到拒绝不要重试或绕过，向用户说明原因并请其切换权限模式。",
            self.label(),
            self.description()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn modes_gate_read_write_and_system_tools() {
        assert!(PermissionMode::ReadOnly.allows("read"));
        assert!(PermissionMode::ReadOnly.allows("pdf_search"));
        assert!(!PermissionMode::ReadOnly.allows("write"));
        assert!(!PermissionMode::ReadOnly.allows("bash"));

        assert!(PermissionMode::WorkspaceWrite.allows("write"));
        assert!(PermissionMode::WorkspaceWrite.allows("library_update"));
        assert!(!PermissionMode::WorkspaceWrite.allows("bash"));
        assert!(!PermissionMode::WorkspaceWrite.allows("mcp__demo__run"));

        assert!(PermissionMode::FullAccess.allows("bash"));
        assert!(PermissionMode::FullAccess.allows("mcp__demo__run"));
    }

    #[test]
    fn every_registered_tool_has_an_access_class() {
        for spec in crate::agent::tools::specs() {
            let Some(name) = spec
                .pointer("/function/name")
                .and_then(|name| name.as_str())
            else {
                continue;
            };
            if name.starts_with("mcp__") {
                continue;
            }
            assert!(
                TOOL_ACCESS.iter().any(|(tool, _)| *tool == name),
                "tool {name} is missing from the permission table"
            );
        }
    }

    #[test]
    fn blocked_tool_returns_a_permission_error_before_execution() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let outcome = crate::agent::tools::execute(
            dir.path(),
            None,
            "write",
            &json!({"file_path": "denied.txt", "content": "x"}),
            &cancel,
            PermissionMode::ReadOnly,
        );
        assert!(outcome.is_error);
        assert!(
            outcome.content.contains("permission_denied"),
            "{}",
            outcome.content
        );
        assert!(!dir.path().join("denied.txt").exists());
    }
}
