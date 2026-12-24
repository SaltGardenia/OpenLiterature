//! The papers.cool workspace page and its import bridge.
//!
//! The page is the real site with a small script injected into every document.
//! The script adds a `[导入OpenLiterature]` action to each paper row and posts import
//! requests back to the app. Metadata is fetched from the row's papers.cool
//! page, whose Highwire `citation_*` tags cover both the arXiv and venue
//! branches.

pub const URL: &str = "https://papers.cool/";
pub const SCRIPT: &str = include_str!("coolpaper.js");

#[cfg(test)]
mod tests {
    use super::*;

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
