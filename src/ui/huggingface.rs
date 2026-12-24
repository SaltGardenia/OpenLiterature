//! The Hugging Face daily papers workspace page and its import bridge.
//!
//! The page is the real site with a small script injected into every document.
//! The script adds a `[导入OpenLiterature]` action to each paper card; the
//! cards are arXiv papers, so the app imports them through the native arXiv
//! metadata path.

pub const URL: &str = "https://huggingface.co/papers";
pub const SCRIPT: &str = include_str!("huggingface.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_installs_the_import_bridge() {
        for marker in [
            ".openlit-import",
            "data-paper-id",
            "MutationObserver",
            "__openlitImportResult",
            "paperId",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }
}
