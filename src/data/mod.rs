pub mod bibtex;
pub mod citations;
pub mod formats;
pub mod import;
pub mod library_db;
pub mod meta;
pub mod model;
pub mod translate;
pub mod trash;
pub mod zotero;

use std::path::Path;

use model::{Library, LibrarySource};

pub struct LoadedLibrary {
    pub library: Library,
    pub notice: Option<Notice>,
}

/// A bilingual one-line explanation shown under the toolbar when the library
/// folder could not be opened.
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

/// Load (or create) the library stored at `root`.
///
/// If the folder cannot be opened the app gets an empty library rooted there
/// plus a notice explaining the failure; it never substitutes fabricated data.
pub fn load(root: &Path) -> LoadedLibrary {
    match library_db::ensure_library(root) {
        Ok(library) => LoadedLibrary {
            library,
            notice: None,
        },
        Err(error) => LoadedLibrary {
            library: empty_library(root),
            notice: Some(Notice::new(
                format!("无法打开书库文件夹 {}：{error}", root.display()),
                format!(
                    "Could not open the library folder {}. {error}",
                    root.display()
                ),
            )),
        },
    }
}

/// Placeholder shown behind the first-run folder prompt.
pub fn empty_library(root: &Path) -> Library {
    Library {
        items: Vec::new(),
        collections: Vec::new(),
        tags: Vec::new(),
        projects: Vec::new(),
        source: LibrarySource::Local {
            data_dir: root.to_path_buf(),
            database: crate::config::database_path(root),
        },
        stats: Default::default(),
    }
}
