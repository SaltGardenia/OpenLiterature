//! One interactive window per library.
//!
//! The library is a SQLite file plus a folder tree, and neither takes a lock of
//! its own: two copies of the app on the same workspace can interleave writes,
//! re-scan the folder index underneath each other, and leave the database and
//! the disk disagreeing. A named mutex keyed by the library path is enough to
//! stop that, and the OS releases it when the process ends, so a crash never
//! leaves a stale lock behind.

/// Takes the library's single-instance slot. The claim lives as long as the
/// process does, so the returned token is deliberately leaked.
#[cfg(windows)]
pub fn claim(root: &std::path::Path) -> bool {
    use std::hash::{Hash, Hasher};
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::HSTRING;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    root.to_string_lossy().to_lowercase().hash(&mut hasher);
    let name = HSTRING::from(format!("Local\\OpenLiterature-{:016x}", hasher.finish()));
    // SAFETY: the name is a valid NUL-terminated wide string for the duration of
    // the call; a null security descriptor and no initial owner are allowed.
    let handle = unsafe { CreateMutexW(None, false, &name) };
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // Keep the handle: dropping it would release the mutex immediately. A
    // failure to create one (Ok but null) is treated as "already running" only
    // when Windows says so; otherwise the app keeps working unguarded.
    if let Ok(handle) = handle {
        std::mem::forget(handle);
    }
    !already_running
}

#[cfg(not(windows))]
pub fn claim(_root: &std::path::Path) -> bool {
    true
}

/// Tells the user why nothing happened when they double-clicked the icon again.
#[cfg(windows)]
pub fn show_already_running(root: &std::path::Path) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    use windows::core::HSTRING;

    let text = HSTRING::from(format!(
        "OpenLiterature 已经在这个书库上运行了：\n{}\n\n请切换到已打开的窗口。\n\n\
         OpenLiterature is already running on this library:\n{}\n\nSwitch to the window that is already open.",
        root.display(),
        root.display()
    ));
    let caption = HSTRING::from("OpenLiterature");
    // SAFETY: both strings outlive the call and are NUL-terminated by HSTRING.
    unsafe {
        MessageBoxW(None, &text, &caption, MB_OK | MB_ICONINFORMATION);
    }
}

#[cfg(not(windows))]
pub fn show_already_running(_root: &std::path::Path) {}
