//! The Overleaf project-page adapter.
//!
//! Overleaf is a collaborative editor, so the page button never downloads or
//! replaces project files. It only tells the native app which project the user
//! is looking at; the import itself uses Overleaf's Git integration, which
//! gives every sync a merge base and therefore lets OpenLiterature stop on a
//! real conflict instead of overwriting someone else's work.

pub const SCRIPT: &str = include_str!("overleaf_page.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_decorates_overleaf_project_pages() {
        for marker in [
            "overleafImport",
            "projectId",
            "projectTitle",
            "[导入OpenLiterature]",
            "[导入中…]",
            "[已在论文库]",
            "[重试导入]",
            "__openlitOverleafResult",
            "MutationObserver",
            "\\/project\\/",
            "overleaf.com",
            "postMessage",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }

    #[test]
    fn script_does_not_download_or_replace_project_files() {
        for forbidden in ["download/zip", "fetch(", "XMLHttpRequest", "upload"] {
            assert!(
                !SCRIPT.contains(forbidden),
                "page adapter must not touch project files: {forbidden}"
            );
        }
    }
}
