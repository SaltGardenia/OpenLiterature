//! Online library pages that share one import bridge.
//!
//! Google Scholar, Scopus and CVF Open Access all expose enough metadata in
//! their result markup to start an import from the list. The injected script
//! decorates matching rows with `[导入OpenLiterature]` and posts the row's
//! metadata to the app. The app still tries DOI/Crossref and the paper page
//! first, using the list metadata when the upstream site needs a login or a
//! CAPTCHA.

pub const SCHOLAR_URL: &str = "https://scholar.google.com/";
pub const SCOPUS_URL: &str = "https://www.scopus.com/pages/home";
pub const CVF_URL: &str = "https://openaccess.thecvf.com/";
pub const SCRIPT: &str = include_str!("online_import.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_decorates_all_three_sites() {
        for marker in [
            ".openlit-web-import",
            "scholar.google",
            "scopus.com",
            "openaccess.thecvf.com",
            "MutationObserver",
            "__openlitImportResult",
            "pdfUrl",
            "authors",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }
}
