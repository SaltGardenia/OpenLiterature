//! The configurable online-library catalog.
//!
//! The "在线文献库" menu used to be a fixed list compiled into the app. The
//! catalog below covers the main library in each research field; the edit page
//! lets the user pick which ones appear in the menu. Selection is app-level
//! data (like bookmarks) and lives in `online_sources.json` next to the other
//! machine settings, so a shared workspace does not drag another user's menu
//! choices along.
//!
//! Import behavior lives in the embedded page script and
//! `src/data/import.rs`; this module only carries stable ids, names, URLs and
//! the resolver hint used by tests.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

/// Research field shown as a section on the edit page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OnlineField {
    ComputerScience,
    Engineering,
    Biomedicine,
    PhysicsMath,
    Chemistry,
    SocialScience,
    Multidisciplinary,
    Chinese,
}

impl OnlineField {
    pub const ALL: [Self; 8] = [
        Self::ComputerScience,
        Self::Engineering,
        Self::Biomedicine,
        Self::PhysicsMath,
        Self::Chemistry,
        Self::SocialScience,
        Self::Multidisciplinary,
        Self::Chinese,
    ];

    pub fn label(self) -> &'static str {
        crate::i18n::tr!(
            match self {
                Self::ComputerScience => "计算机与人工智能",
                Self::Engineering => "工程与出版商",
                Self::Biomedicine => "生物医学",
                Self::PhysicsMath => "物理、数学与天文",
                Self::Chemistry => "化学",
                Self::SocialScience => "社会科学与经济",
                Self::Multidisciplinary => "综合与开放获取",
                Self::Chinese => "中文文献",
            },
            match self {
                Self::ComputerScience => "Computer science & AI",
                Self::Engineering => "Engineering & publishers",
                Self::Biomedicine => "Biomedicine",
                Self::PhysicsMath => "Physics, math & astronomy",
                Self::Chemistry => "Chemistry",
                Self::SocialScience => "Social science & economics",
                Self::Multidisciplinary => "Multidisciplinary & open access",
                Self::Chinese => "Chinese databases",
            }
        )
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::ComputerScience => "code",
            Self::Engineering => "globe",
            Self::Biomedicine => "eye",
            Self::PhysicsMath => "sun",
            Self::Chemistry => "database",
            Self::SocialScience => "library",
            Self::Multidisciplinary => "book-open",
            Self::Chinese => "database",
        }
    }
}

/// How the import adapter resolves a page from this source. The page script
/// still does the DOM work; the resolver decides which metadata API the Rust
/// side should consult when a row only carries a URL or an identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnlineResolver {
    /// Page metadata (Highwire/Dublin Core), then DOI/OpenAlex fallbacks.
    Generic,
    /// arXiv identifier API plus the native arXiv path.
    Arxiv,
    /// PubMed / Europe PMC REST (PMID or PMCID).
    EuropePmc,
    OpenReview,
    Dblp,
    SemanticScholar,
    OpenAlex,
    Inspire,
    /// The page URL embeds a DOI (publishers and DOI-native repositories).
    Doi,
    /// The embedded page already carries the metadata; do not refetch the URL
    /// or search Crossref (Chinese databases often gate server-side requests).
    Page,
}

#[derive(Clone, Copy, Debug)]
pub struct OnlineSource {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub field: OnlineField,
    pub description: (&'static str, &'static str),
    pub icon: &'static str,
    pub resolver: OnlineResolver,
    /// Enabled in a fresh install. The original seven menu entries stay on so
    /// an upgrade does not silently change the menu.
    pub default_enabled: bool,
}

impl OnlineSource {
    pub fn description(&self) -> &'static str {
        crate::i18n::tr!(self.description.0, self.description.1)
    }
}

/// Catalog entries are compared by id so page kinds and menus can use them as
/// keys without depending on the full struct.
impl PartialEq for OnlineSource {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for OnlineSource {}

impl std::hash::Hash for OnlineSource {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

pub static SOURCES: [OnlineSource; 33] = [
    OnlineSource {
        id: "arxiv",
        name: "arXiv",
        url: "https://arxiv.org/",
        field: OnlineField::ComputerScience,
        description: (
            "计算机、物理、数学等领域的预印本平台",
            "Preprints in computer science, physics, math and more",
        ),
        icon: "file-text",
        resolver: OnlineResolver::Arxiv,
        default_enabled: true,
    },
    OnlineSource {
        id: "openreview",
        name: "OpenReview",
        url: "https://openreview.net/",
        field: OnlineField::ComputerScience,
        description: (
            "AI 会议的开放评审与论文",
            "Open peer review and papers for AI conferences",
        ),
        icon: "eye",
        resolver: OnlineResolver::OpenReview,
        default_enabled: false,
    },
    OnlineSource {
        id: "dblp",
        name: "DBLP",
        url: "https://dblp.org/",
        field: OnlineField::ComputerScience,
        description: (
            "计算机科学文献目录与作者索引",
            "Computer science bibliography and author index",
        ),
        icon: "database",
        resolver: OnlineResolver::Dblp,
        default_enabled: false,
    },
    OnlineSource {
        id: "semanticscholar",
        name: "Semantic Scholar",
        url: "https://www.semanticscholar.org/",
        field: OnlineField::ComputerScience,
        description: (
            "跨领域学术搜索、引用与语义推荐",
            "Cross-field academic search, citations and recommendations",
        ),
        icon: "network",
        resolver: OnlineResolver::SemanticScholar,
        default_enabled: false,
    },
    OnlineSource {
        id: "paperswithcode",
        name: "Papers with Code",
        url: "https://paperswithcode.com/",
        field: OnlineField::ComputerScience,
        description: (
            "论文与代码实现、基准结果对照",
            "Papers paired with code implementations and benchmarks",
        ),
        icon: "code",
        resolver: OnlineResolver::Generic,
        default_enabled: true,
    },
    OnlineSource {
        id: "huggingface",
        name: "Hugging Face Daily Papers",
        url: "https://huggingface.co/papers",
        field: OnlineField::ComputerScience,
        description: (
            "每日热门 AI 论文与社区讨论",
            "Daily trending AI papers with community discussion",
        ),
        icon: "smile",
        resolver: OnlineResolver::Arxiv,
        default_enabled: true,
    },
    OnlineSource {
        id: "coolpaper",
        name: "Papers.cool",
        url: "https://papers.cool/",
        field: OnlineField::ComputerScience,
        description: (
            "按会议与主题浏览论文速读",
            "Paper summaries browsable by venue and topic",
        ),
        icon: "newspaper",
        resolver: OnlineResolver::Arxiv,
        default_enabled: true,
    },
    OnlineSource {
        id: "cvf",
        name: "CVF Open Access",
        url: "https://openaccess.thecvf.com/",
        field: OnlineField::ComputerScience,
        description: (
            "CVPR、ICCV、ECCV 开放获取论文",
            "Open-access CVPR, ICCV and ECCV papers",
        ),
        icon: "book-open",
        resolver: OnlineResolver::Generic,
        default_enabled: true,
    },
    OnlineSource {
        id: "scholar",
        name: "Google Scholar",
        url: "https://scholar.google.com/",
        field: OnlineField::Engineering,
        description: (
            "跨出版商学术搜索与引用",
            "Academic search and citations across publishers",
        ),
        icon: "search",
        resolver: OnlineResolver::Generic,
        default_enabled: true,
    },
    OnlineSource {
        id: "scopus",
        name: "Scopus",
        url: "https://www.scopus.com/pages/home",
        field: OnlineField::Engineering,
        description: ("摘要与引文数据库", "Abstract and citation database"),
        icon: "globe",
        resolver: OnlineResolver::Doi,
        default_enabled: true,
    },
    OnlineSource {
        id: "sciencedirect",
        name: "ScienceDirect",
        url: "https://www.sciencedirect.com/",
        field: OnlineField::Engineering,
        description: (
            "Elsevier 期刊与图书章节",
            "Elsevier journal articles and book chapters",
        ),
        icon: "globe",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "acm",
        name: "ACM Digital Library",
        url: "https://dl.acm.org/",
        field: OnlineField::Engineering,
        description: (
            "ACM 计算机与信息系统文献",
            "ACM computing and information systems literature",
        ),
        icon: "code",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "ieee",
        name: "IEEE Xplore",
        url: "https://ieeexplore.ieee.org/",
        field: OnlineField::Engineering,
        description: (
            "IEEE 工程、电子与计算机文献",
            "IEEE engineering, electronics and computing papers",
        ),
        icon: "code",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "springer",
        name: "SpringerLink",
        url: "https://link.springer.com/",
        field: OnlineField::Engineering,
        description: (
            "Springer 期刊、会议与图书章节",
            "Springer journals, conference papers and chapters",
        ),
        icon: "book-open",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "pubmed",
        name: "PubMed",
        url: "https://pubmed.ncbi.nlm.nih.gov/",
        field: OnlineField::Biomedicine,
        description: (
            "生物医学文献数据库（MEDLINE）",
            "Biomedical literature database (MEDLINE)",
        ),
        icon: "eye",
        resolver: OnlineResolver::EuropePmc,
        default_enabled: false,
    },
    OnlineSource {
        id: "europepmc",
        name: "Europe PMC",
        url: "https://europepmc.org/",
        field: OnlineField::Biomedicine,
        description: (
            "生命科学开放获取全文与预印本",
            "Open-access life-science full texts and preprints",
        ),
        icon: "eye",
        resolver: OnlineResolver::EuropePmc,
        default_enabled: false,
    },
    OnlineSource {
        id: "biorxiv",
        name: "bioRxiv",
        url: "https://www.biorxiv.org/",
        field: OnlineField::Biomedicine,
        description: ("生物学预印本", "Biology preprints"),
        icon: "file-text",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "medrxiv",
        name: "medRxiv",
        url: "https://www.medrxiv.org/",
        field: OnlineField::Biomedicine,
        description: (
            "医学与临床研究预印本",
            "Medical and clinical research preprints",
        ),
        icon: "file-text",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "inspirehep",
        name: "INSPIRE-HEP",
        url: "https://inspirehep.net/",
        field: OnlineField::PhysicsMath,
        description: (
            "高能物理文献、作者与数据",
            "High-energy physics literature, authors and data",
        ),
        icon: "sun",
        resolver: OnlineResolver::Inspire,
        default_enabled: false,
    },
    OnlineSource {
        id: "ads",
        name: "NASA ADS",
        url: "https://ui.adsabs.harvard.edu/",
        field: OnlineField::PhysicsMath,
        description: (
            "天文、天体物理与物理学文献",
            "Astronomy, astrophysics and physics literature",
        ),
        icon: "star",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "zbmath",
        name: "zbMATH Open",
        url: "https://zbmath.org/",
        field: OnlineField::PhysicsMath,
        description: (
            "数学文献与评论开放数据库",
            "Open mathematics literature and review database",
        ),
        icon: "book-open",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "chemrxiv",
        name: "ChemRxiv",
        url: "https://chemrxiv.org/",
        field: OnlineField::Chemistry,
        description: ("化学预印本", "Chemistry preprints"),
        icon: "database",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "ssrn",
        name: "SSRN",
        url: "https://papers.ssrn.com/",
        field: OnlineField::SocialScience,
        description: (
            "社会科学研究网络预印本",
            "Social Science Research Network preprints",
        ),
        icon: "globe",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "repec",
        name: "RePEc IDEAS",
        url: "https://ideas.repec.org/",
        field: OnlineField::SocialScience,
        description: ("经济学研究文献库", "Economics research literature"),
        icon: "library",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "nber",
        name: "NBER",
        url: "https://www.nber.org/papers",
        field: OnlineField::SocialScience,
        description: (
            "美国国家经济研究局工作论文",
            "National Bureau of Economic Research working papers",
        ),
        icon: "file-text",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "psyarxiv",
        name: "PsyArXiv",
        url: "https://psyarxiv.com/",
        field: OnlineField::SocialScience,
        description: ("心理学预印本", "Psychology preprints"),
        icon: "eye",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "openalex",
        name: "OpenAlex",
        url: "https://openalex.org/",
        field: OnlineField::Multidisciplinary,
        description: (
            "开放学术图谱、元数据与开放获取链接",
            "Open scholarly graph, metadata and OA links",
        ),
        icon: "network",
        resolver: OnlineResolver::OpenAlex,
        default_enabled: false,
    },
    OnlineSource {
        id: "crossref",
        name: "Crossref",
        url: "https://search.crossref.org/",
        field: OnlineField::Multidisciplinary,
        description: (
            "DOI 注册与元数据检索",
            "DOI registration and metadata search",
        ),
        icon: "network",
        resolver: OnlineResolver::Doi,
        default_enabled: false,
    },
    OnlineSource {
        id: "doaj",
        name: "DOAJ",
        url: "https://doaj.org/",
        field: OnlineField::Multidisciplinary,
        description: ("开放获取期刊目录", "Directory of open access journals"),
        icon: "book-open",
        resolver: OnlineResolver::Generic,
        default_enabled: false,
    },
    OnlineSource {
        id: "cnki",
        name: "CNKI 中国知网",
        url: "https://kns.cnki.net/",
        field: OnlineField::Chinese,
        description: (
            "中文期刊、学位论文、会议与报纸全文库",
            "Chinese journals, theses, conference papers and newspapers",
        ),
        icon: "library",
        resolver: OnlineResolver::Page,
        default_enabled: false,
    },
    OnlineSource {
        id: "wanfang",
        name: "Wanfang 万方数据",
        url: "https://www.wanfangdata.com.cn/",
        field: OnlineField::Chinese,
        description: (
            "中文期刊、学位论文、会议与科技报告",
            "Chinese journals, theses, conference papers and reports",
        ),
        icon: "database",
        resolver: OnlineResolver::Page,
        default_enabled: false,
    },
    OnlineSource {
        id: "vip",
        name: "VIP 维普期刊",
        url: "https://www.cqvip.com/",
        field: OnlineField::Chinese,
        description: (
            "中文科技期刊与引文数据库",
            "Chinese science and technology journals and citations",
        ),
        icon: "file-text",
        resolver: OnlineResolver::Page,
        default_enabled: false,
    },
    OnlineSource {
        id: "sinomed",
        name: "SinoMed 中国生物医学文献",
        url: "https://www.sinomed.ac.cn/",
        field: OnlineField::Chinese,
        description: (
            "中国生物医学文献服务系统（CBM）",
            "Chinese Biomedical Literature Service System (CBM)",
        ),
        icon: "eye",
        resolver: OnlineResolver::Page,
        default_enabled: false,
    },
];

pub fn source(id: &str) -> Option<&'static OnlineSource> {
    SOURCES.iter().find(|source| source.id == id)
}

/// Menu order keeps the alphabetical rule the Online menu had before the
/// catalog became configurable.
pub fn menu_order(a: &'static OnlineSource, b: &'static OnlineSource) -> std::cmp::Ordering {
    sort_key(a.name)
        .cmp(&sort_key(b.name))
        .then_with(|| a.name.cmp(b.name))
}

/// Alphabetical menu order ignores spaces and punctuation so "Papers.cool"
/// stays before "Papers with Code", matching the menu users already know.
fn sort_key(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn default_enabled() -> Vec<String> {
    SOURCES
        .iter()
        .filter(|source| source.default_enabled)
        .map(|source| source.id.to_string())
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct OnlineSourceStore {
    pub version: u32,
    pub enabled: Vec<String>,
}

impl Default for OnlineSourceStore {
    fn default() -> Self {
        Self {
            version: VERSION,
            enabled: default_enabled(),
        }
    }
}

impl OnlineSourceStore {
    pub fn load() -> Self {
        Self::load_from(&config_path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut store: Self =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        store.sanitize();
        Ok(store)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self)?;
        fs::write(path, text).with_context(|| format!("writing {}", path.display()))
    }

    fn sanitize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.enabled
            .retain(|id| source(id).is_some() && seen.insert(id.clone()));
        if self.version == 0 {
            self.version = VERSION;
        }
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.enabled.iter().any(|enabled| enabled == id)
    }

    pub fn toggle(&mut self, id: &str) -> bool {
        if self.is_enabled(id) {
            self.enabled.retain(|enabled| enabled != id);
            false
        } else if source(id).is_some() {
            self.enabled.push(id.to_string());
            true
        } else {
            false
        }
    }

    /// Enabled sources in menu order (alphabetical, matching the old fixed
    /// menu).
    pub fn menu_sources(&self) -> Vec<&'static OnlineSource> {
        let mut sources: Vec<&'static OnlineSource> = SOURCES
            .iter()
            .filter(|source| self.is_enabled(source.id))
            .collect();
        sources.sort_by(|a, b| menu_order(a, b));
        sources
    }
}

fn config_path() -> PathBuf {
    crate::config::app_config_dir().join("online_sources.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_covers_every_field_and_has_unique_ids() {
        let ids: std::collections::HashSet<&str> = SOURCES.iter().map(|source| source.id).collect();
        assert_eq!(ids.len(), SOURCES.len());
        for field in OnlineField::ALL {
            assert!(
                SOURCES.iter().any(|source| source.field == field),
                "{field:?} has no source"
            );
        }
        for source in &SOURCES {
            assert!(source.url.starts_with("https://"));
            assert!(!source.description().is_empty());
        }
        // Known mainstream libraries from each field are present.
        for id in [
            "arxiv",
            "openreview",
            "pubmed",
            "biorxiv",
            "inspirehep",
            "ads",
            "chemrxiv",
            "ssrn",
            "nber",
            "openalex",
            "cnki",
            "wanfang",
            "vip",
            "sinomed",
        ] {
            assert!(source(id).is_some(), "missing {id}");
        }
        for id in ["cnki", "wanfang", "vip", "sinomed"] {
            let entry = source(id).unwrap();
            assert_eq!(entry.resolver, OnlineResolver::Page);
            assert!(!entry.default_enabled, "{id} should be opt-in");
        }
        assert!(
            SOURCES
                .iter()
                .any(|source| source.field == OnlineField::Chinese),
            "Chinese databases section is empty"
        );
    }

    #[test]
    fn fresh_install_keeps_the_old_seven_menu_entries() {
        let store = OnlineSourceStore::default();
        let names: Vec<&str> = store
            .menu_sources()
            .iter()
            .map(|source| source.name)
            .collect();
        assert_eq!(
            names,
            vec![
                "arXiv",
                "CVF Open Access",
                "Google Scholar",
                "Hugging Face Daily Papers",
                "Papers.cool",
                "Papers with Code",
                "Scopus",
            ]
        );
    }

    #[test]
    fn toggle_adds_and_removes_sources_and_orders_alphabetically() {
        let mut store = OnlineSourceStore::default();
        assert!(!store.is_enabled("pubmed"));
        assert!(store.toggle("pubmed"));
        assert!(store.is_enabled("pubmed"));
        let names: Vec<&str> = store.menu_sources().iter().map(|s| s.name).collect();
        let keys: Vec<String> = names.iter().map(|name| sort_key(name)).collect();
        assert!(keys.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(names.contains(&"PubMed"));
        assert!(!store.toggle("pubmed"));
        assert!(!store.is_enabled("pubmed"));
        assert!(!store.toggle("not-a-source"));
    }

    #[test]
    fn store_round_trips_and_drops_unknown_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("online_sources.json");
        let mut store = OnlineSourceStore::default();
        store.toggle("openalex");
        store.enabled.push("gone".to_string());
        store.save_to(&path).unwrap();
        let restored = OnlineSourceStore::load_from(&path).unwrap();
        assert!(restored.is_enabled("openalex"));
        assert!(!restored.enabled.iter().any(|id| id == "gone"));
        assert!(restored.is_enabled("arxiv"));
    }
}
