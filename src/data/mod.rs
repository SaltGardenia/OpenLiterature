pub mod demo;
pub mod import;
pub mod library_db;
pub mod meta;
pub mod model;

use std::path::Path;

use model::Library;

pub struct LoadedLibrary {
    pub library: Library,
    pub notice: Option<Notice>,
}

/// A bilingual one-line explanation shown under the toolbar when the requested
/// library could not be opened and the bundled sample is used instead.
#[derive(Clone, Debug)]
pub struct Notice {
    zh: String,
    en: String,
}

impl Notice {
    pub fn new(zh: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            zh: zh.into(),
            en: en.into(),
        }
    }

    pub fn text(&self) -> &str {
        if crate::i18n::is_zh() {
            &self.zh
        } else {
            &self.en
        }
    }
}

/// Load a library folder when one is configured; otherwise fall back to the
/// bundled sample library with a human-readable explanation.
pub fn load(root: Option<&Path>, force_demo: bool) -> LoadedLibrary {
    if force_demo {
        return LoadedLibrary {
            library: demo::load(),
            notice: Some(Notice::new(
                "正在使用内置示例书库（--demo）。",
                "Running with the bundled sample library (--demo).",
            )),
        };
    }

    if let Some(root) = root {
        return match library_db::ensure_library(root) {
            Ok(library) if library.items.is_empty() => LoadedLibrary {
                library,
                notice: Some(Notice::new(
                    "书库还是空的。点击右上角“添加文献”，用 arXiv ID 或 DOI 导入第一篇论文。",
                    "This library is empty. Use “Add paper” in the toolbar to import a paper by arXiv ID or DOI.",
                )),
            },
            Ok(library) => LoadedLibrary {
                library,
                notice: None,
            },
            Err(error) => {
                let path = root.display();
                LoadedLibrary {
                    library: demo::load(),
                    notice: Some(Notice::new(
                        format!("无法打开书库文件夹 {path}，已显示内置示例数据。{error}"),
                        format!(
                            "Could not open the library folder {path}. Showing the bundled sample library instead. {error}"
                        ),
                    )),
                }
            }
        };
    }

    LoadedLibrary {
        library: demo::load(),
        notice: Some(Notice::new(
            "未选择书库文件夹，当前显示示例数据。",
            "No library folder selected. Showing sample data.",
        )),
    }
}

/// Placeholder shown behind the first-run folder prompt.
pub fn empty_library(root: &Path) -> Library {
    use model::LibrarySource;

    Library {
        items: Vec::new(),
        collections: Vec::new(),
        tags: Vec::new(),
        source: LibrarySource::Local {
            data_dir: root.to_path_buf(),
            database: crate::config::database_path(root),
        },
        stats: Default::default(),
    }
}
