pub mod demo;
pub mod model;
pub mod zotero;

use std::path::Path;

use model::Library;

pub struct LoadedLibrary {
    pub library: Library,
    pub notice: Option<String>,
}

/// Load a real Zotero library when one is available; otherwise fall back to
/// the bundled sample library with a human-readable explanation.
pub fn load(explicit: Option<&Path>, force_demo: bool) -> LoadedLibrary {
    if force_demo {
        return LoadedLibrary {
            library: demo::load("Sample library (--demo).".to_string()),
            notice: Some("Running with the bundled sample library (--demo).".to_string()),
        };
    }

    if let Some(data_dir) = zotero::locate(explicit) {
        return match zotero::load(&data_dir) {
            Ok(library) if library.items.is_empty() => {
                let reason = format!(
                    concat!(
                        "The Zotero library at {} is empty. Showing the bundled sample library; ",
                        "items added in Zotero will appear here after a reload."
                    ),
                    data_dir.display()
                );
                LoadedLibrary {
                    library: demo::load(reason.clone()),
                    notice: Some(reason),
                }
            }
            Ok(library) => LoadedLibrary {
                library,
                notice: None,
            },
            Err(error) => {
                let reason = format!("Could not read {}.", data_dir.display());
                LoadedLibrary {
                    library: demo::load(format!("{reason} {error}")),
                    notice: Some(format!(
                        "{reason} Showing the bundled sample library instead. {error}"
                    )),
                }
            }
        };
    }

    let reason = if let Some(path) = explicit {
        format!(
            "No zotero.sqlite was found at {}. Showing the bundled sample library.",
            path.display()
        )
    } else {
        "No local Zotero library found. Showing sample data — set ZOTERO_DATA_DIR \
         or pass --zotero-data <dir>."
            .to_string()
    };
    LoadedLibrary {
        library: demo::load(reason.clone()),
        notice: Some(reason),
    }
}
