//! Google Scholar, Scopus, CVF Open Access and arXiv all expose enough
//! metadata in their result markup to start an import from the list. The
//! injected script decorates matching rows with `[导入OpenLiterature]` and posts
//! the row's metadata to the app. arXiv rows post their identifier instead so
//! the import uses the arXiv API.

pub const SCHOLAR_URL: &str = "https://scholar.google.com/";
pub const SCOPUS_URL: &str = "https://www.scopus.com/pages/home";
pub const CVF_URL: &str = "https://openaccess.thecvf.com/";
pub const ARXIV_URL: &str = "https://arxiv.org/";
pub const SCRIPT: &str = include_str!("online_import.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_decorates_all_sites() {
        for marker in [
            ".openlit-web-import",
            "scholar.google",
            "scopus.com",
            "openaccess.thecvf.com",
            "arxiv.org",
            "arxivIdFrom",
            "MutationObserver",
            "__openlitImportResult",
            "pdfUrl",
            "authors",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }
}
