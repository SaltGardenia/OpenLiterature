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
    embed_windows_icon(&version);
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
