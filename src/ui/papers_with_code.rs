//! The Papers with Code workspace page and its import bridge.
//!
//! The site now redirects to Hugging Face's paper listings, so the Hugging
//! Face card script is injected into the final document. Paper cards are arXiv
//! papers and imports reuse the same metadata and PDF path.

pub const URL: &str = "https://paperswithcode.com/";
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
