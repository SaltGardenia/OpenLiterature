#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod agent;
mod app;
mod assets;
mod bookmarks;
mod coco_translate;
mod config;
mod data;
mod i18n;
mod net;
mod office;
mod online_sources;
mod papers;
mod pdf;
mod pdf_full_translate;
mod pdf_ocr;
mod pdf_translate;
mod single_instance;
mod sync;
mod theme;
mod ui;
mod update;

/// Version injected by `build.rs` from `version.txt` so release builds and
/// the updater agree on the running version.
pub fn version() -> &'static str {
    update::current_version()
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    app::run();
}
