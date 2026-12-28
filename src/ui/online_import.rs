//! Google Scholar, Scopus, CVF Open Access and arXiv expose enough metadata
//! in their result markup for a dedicated row parser. Every other catalog
//! library uses the same script's generic adapter: article pages read their
//! Highwire/Dublin Core tags, listing pages decorate paper-shaped links. All
//! of them post `[导入OpenLiterature]` rows to the app, and arXiv rows post
//! their identifier so the import uses the arXiv API.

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
            "cnki.net",
            "wanfangdata.com.cn",
            "cqvip.com",
            "sinomed.ac.cn",
            "cnkiArticle",
            "wanfangArticle",
            "labeledValue",
            "head-time",
            "arxivIdFrom",
            "MutationObserver",
            "__openlitImportResult",
            "pdfUrl",
            "authors",
            "source: source,",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }

    #[test]
    fn script_knows_every_catalog_source() {
        // Keep the host mapping in sync with the catalog: a source whose host
        // is missing would open the page without an import adapter.
        for source in crate::online_sources::SOURCES.iter() {
            assert!(
                SCRIPT.contains(&format!("\"{}\"", source.id)),
                "script does not map {}",
                source.id
            );
        }
        for marker in [
            "articleMeta",
            "paperLikeLink",
            "addFloating",
            "citation_pdf_url",
            "openlit-web-floating",
        ] {
            assert!(SCRIPT.contains(marker), "missing {marker}");
        }
    }
}
