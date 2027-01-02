use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=version.txt");
    let package_version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let version = fs::read_to_string("version.txt")
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty() && text != "0.0.0")
        .unwrap_or(package_version);
    println!("cargo:rustc-env=OPENLITERATURE_VERSION={version}");
    check_icon_names();
    embed_windows_icon(&version);
}

/// `ui::icon("name")` fails silently at runtime: a missing `assets/icons/name.svg`
/// (or a file that exists but was never mounted in the `Assets` match) renders an
/// invisible, zero-size element — which is how the paper workspace's zoom-out
/// button ended up looking like a blank gap. Collect every literal icon name used
/// by the source and fail the build when one has no asset behind it.
fn check_icon_names() {
    let assets = fs::read_to_string("src/assets.rs").unwrap_or_default();
    let mut missing = Vec::new();
    for (path, source) in rust_sources("src") {
        println!("cargo:rerun-if-changed={}", path.to_string_lossy());
        for name in icon_literals(&source) {
            let mounted = assets.contains(&format!("\"icons/{name}.svg\""));
            let svg = format!("assets/icons/{name}.svg");
            if !mounted || !fs::metadata(&svg).is_ok_and(|meta| meta.is_file()) {
                missing.push(format!("{name} (in {})", path.to_string_lossy()));
            }
        }
    }
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        panic!(
            "unknown icon name(s): {}; add assets/icons/<name>.svg and mount it in src/assets.rs",
            missing.join(", ")
        );
    }
}

fn rust_sources(dir: &str) -> Vec<(std::path::PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rust_sources(&path.to_string_lossy()));
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && let Ok(source) = fs::read_to_string(&path)
        {
            out.push((path, source));
        }
    }
    out
}

/// Literal names passed to `icon("..")` / `ui::icon("..")`. Names built at
/// runtime (the online-source catalog, for instance) cannot be checked here and
/// stay the caller's responsibility.
fn icon_literals(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    for (at, _) in source.match_indices("icon(\"") {
        // `icon(` on its own, or reached through a path (`ui::icon(`, which also
        // covers `crate::ui::icon(`). Lookalikes such as `tool_icon(` are skipped
        // because the character before the path separator is not a boundary.
        let head = &source[..at];
        let path_start = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
            .map_or(0, |index| index + 1);
        let receiver = &head[path_start..];
        if !(receiver.is_empty() || receiver.ends_with("ui::")) {
            continue;
        }
        let rest = &source[at + "icon(\"".len()..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let name = &rest[..end];
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            names.push(name.to_string());
        }
    }
    names
}

/// Windows takes the taskbar, Explorer and shortcut icon from the executable
/// resource. Without this the app ships with Electron/blank-looking defaults.
#[cfg(windows)]
fn embed_windows_icon(version: &str) {
    println!("cargo:rerun-if-changed=assets/branding/icon.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/branding/icon.ico")
        .set("ProductName", "OpenLiterature")
        .set("FileDescription", "OpenLiterature")
        .set("OriginalFilename", "openliterature.exe")
        .set("FileVersion", version)
        .set("ProductVersion", version)
        .set("LegalCopyright", "Copyright (c) SaltGardenia");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=failed to embed the Windows application icon: {error}");
    }
}

#[cfg(not(windows))]
fn embed_windows_icon(_version: &str) {}
