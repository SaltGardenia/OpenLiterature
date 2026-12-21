pub mod demo;
pub mod library_db;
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

/// Load the local library database when one is available; otherwise fall back
/// to the bundled sample library with a human-readable explanation.
pub fn load(explicit: Option<&Path>, force_demo: bool) -> LoadedLibrary {
    if force_demo {
        return LoadedLibrary {
            library: demo::load(),
            notice: Some(Notice::new(
                "正在使用内置示例书库（--demo）。",
                "Running with the bundled sample library (--demo).",
            )),
        };
    }

    if let Some(database) = library_db::locate(explicit) {
        return match library_db::load(&database) {
            Ok(library) if library.items.is_empty() => {
                let path = database.display();
                LoadedLibrary {
                    library: demo::load(),
                    notice: Some(Notice::new(
                        format!("本地书库 {path} 为空，已显示内置示例数据。"),
                        format!(
                            "The library at {path} is empty. Showing the bundled sample library."
                        ),
                    )),
                }
            }
            Ok(library) => LoadedLibrary {
                library,
                notice: None,
            },
            Err(error) => {
                let path = database.display();
                LoadedLibrary {
                    library: demo::load(),
                    notice: Some(Notice::new(
                        format!("无法读取 {path}，已显示内置示例数据。{error}"),
                        format!(
                            "Could not read {path}. Showing the bundled sample library instead. {error}"
                        ),
                    )),
                }
            }
        };
    }

    let notice = if let Some(path) = explicit {
        Notice::new(
            format!(
                "在 {} 未找到书库数据库，已显示内置示例数据。",
                path.display()
            ),
            format!(
                "No library database was found at {}. Showing the bundled sample library.",
                path.display()
            ),
        )
    } else {
        Notice::new(
            "未找到本地书库，当前显示示例数据。使用 --library <路径> 指定书库数据库。",
            "No local library found. Showing sample data — pass --library <path> to open a database.",
        )
    };
    LoadedLibrary {
        library: demo::load(),
        notice: Some(notice),
    }
}
