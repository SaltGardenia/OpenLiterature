//! The papers.cool workspace page and its import bridge.
//!
//! The page is the real site with a small script injected into every document.
//! The script adds a `[导入]` action to each paper row and posts import
//! requests back to the app. Metadata is fetched from the row's papers.cool
//! page, whose Highwire `citation_*` tags cover both the arXiv and venue
//! branches.

use serde::Deserialize;

pub const URL: &str = "https://papers.cool/";
pub const SCRIPT: &str = include_str!("coolpaper.js");

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Import {
        id: String,
        branch: String,
        #[serde(default)]
        url: String,
        #[serde(default)]
        title: Option<String>,
    },
    OpenExternal {
        url: String,
    },
}

impl Event {
    pub fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

/// Only web links from the page may be handed to the system browser.
pub fn is_web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// JavaScript that settles the row that started an import.
pub fn import_result_script(id: &str, ok: bool, message: &str) -> String {
    let id = serde_json::to_string(id).unwrap_or_else(|_| "\"\"".to_string());
    let message = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_string());
    format!("window.__openlitImportResult && window.__openlitImportResult({id}, {ok}, {message});")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_import_messages() {
        let event = Event::parse(
            r#"{"type":"import","id":"2612.37726","branch":"arxiv","url":"https://arxiv.org/abs/2612.37726","title":"A paper"}"#,
        );
        assert_eq!(
            event,
            Some(Event::Import {
                id: "2612.37726".to_string(),
                branch: "arxiv".to_string(),
                url: "https://arxiv.org/abs/2612.37726".to_string(),
                title: Some("A paper".to_string()),
            })
        );
    }

    #[test]
    fn parses_external_link_messages() {
        assert_eq!(
            Event::parse(r#"{"type":"openExternal","url":"https://arxiv.org/abs/1"}"#),
            Some(Event::OpenExternal {
                url: "https://arxiv.org/abs/1".to_string(),
            })
        );
    }

    #[test]
    fn accepts_only_web_links() {
        assert!(is_web_url("https://arxiv.org/abs/1"));
        assert!(is_web_url("http://example.org/"));
        assert!(!is_web_url("file:///etc/passwd"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url(""));
    }

    #[test]
    fn rejects_unknown_messages() {
        assert_eq!(Event::parse("not json"), None);
        assert_eq!(Event::parse(r#"{"type":"unknown"}"#), None);
    }

    #[test]
    fn escapes_import_results() {
        assert_eq!(
            import_result_script("1@AAAI", false, "bad \"quote\"\nline"),
            "window.__openlitImportResult && window.__openlitImportResult(\"1@AAAI\", false, \"bad \\\"quote\\\"\\nline\");"
        );
    }

    #[test]
    fn script_installs_the_import_bridge() {
        for marker in [
            ".openlit-import",
            "data-paper-id",
            "MutationObserver",
            "openExternal",
            "__openlitImportResult",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }
}
