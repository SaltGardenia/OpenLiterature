use std::borrow::Cow;

use anyhow::Result;
use gpui::{App, AssetSource, SharedString};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "icons/book-open.svg" => include_bytes!("../assets/icons/book-open.svg"),
            "icons/library.svg" => include_bytes!("../assets/icons/library.svg"),
            "icons/table.svg" => include_bytes!("../assets/icons/table.svg"),
            "icons/network.svg" => include_bytes!("../assets/icons/network.svg"),
            "icons/plug.svg" => include_bytes!("../assets/icons/plug.svg"),
            "icons/columns.svg" => include_bytes!("../assets/icons/columns.svg"),
            "icons/clock.svg" => include_bytes!("../assets/icons/clock.svg"),
            "icons/paperclip.svg" => include_bytes!("../assets/icons/paperclip.svg"),
            "icons/link.svg" => include_bytes!("../assets/icons/link.svg"),
            "icons/message-plus.svg" => include_bytes!("../assets/icons/message-plus.svg"),
            "icons/image-plus.svg" => include_bytes!("../assets/icons/image-plus.svg"),
            "icons/folder.svg" => include_bytes!("../assets/icons/folder.svg"),
            "icons/folder-open.svg" => include_bytes!("../assets/icons/folder-open.svg"),
            "icons/tag.svg" => include_bytes!("../assets/icons/tag.svg"),
            "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
            "icons/refresh.svg" => include_bytes!("../assets/icons/refresh.svg"),
            "icons/trash.svg" => include_bytes!("../assets/icons/trash.svg"),
            "icons/download.svg" => include_bytes!("../assets/icons/download.svg"),
            "icons/pencil.svg" => include_bytes!("../assets/icons/pencil.svg"),
            "icons/panel-left.svg" => include_bytes!("../assets/icons/panel-left.svg"),
            "icons/panel-right.svg" => include_bytes!("../assets/icons/panel-right.svg"),
            "icons/chevron-right.svg" => include_bytes!("../assets/icons/chevron-right.svg"),
            "icons/chevron-down.svg" => include_bytes!("../assets/icons/chevron-down.svg"),
            "icons/file-text.svg" => include_bytes!("../assets/icons/file-text.svg"),
            "icons/file.svg" => include_bytes!("../assets/icons/file.svg"),
            "icons/external-link.svg" => include_bytes!("../assets/icons/external-link.svg"),
            "icons/copy.svg" => include_bytes!("../assets/icons/copy.svg"),
            "icons/command.svg" => include_bytes!("../assets/icons/command.svg"),
            "icons/x.svg" => include_bytes!("../assets/icons/x.svg"),
            "icons/arrow-up.svg" => include_bytes!("../assets/icons/arrow-up.svg"),
            "icons/arrow-down.svg" => include_bytes!("../assets/icons/arrow-down.svg"),
            "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
            "icons/database.svg" => include_bytes!("../assets/icons/database.svg"),
            "icons/info.svg" => include_bytes!("../assets/icons/info.svg"),
            "icons/sun.svg" => include_bytes!("../assets/icons/sun.svg"),
            "icons/moon.svg" => include_bytes!("../assets/icons/moon.svg"),
            "icons/arrow-left.svg" => include_bytes!("../assets/icons/arrow-left.svg"),
            "icons/arrow-right.svg" => include_bytes!("../assets/icons/arrow-right.svg"),
            "icons/chevron-left.svg" => include_bytes!("../assets/icons/chevron-left.svg"),
            "icons/plus.svg" => include_bytes!("../assets/icons/plus.svg"),
            "icons/minus.svg" => include_bytes!("../assets/icons/minus.svg"),
            "icons/save.svg" => include_bytes!("../assets/icons/save.svg"),
            "icons/settings.svg" => include_bytes!("../assets/icons/settings.svg"),
            "icons/window-minimize.svg" => include_bytes!("../assets/icons/window-minimize.svg"),
            "icons/window-maximize.svg" => include_bytes!("../assets/icons/window-maximize.svg"),
            "icons/window-restore.svg" => include_bytes!("../assets/icons/window-restore.svg"),
            "icons/folder-plus.svg" => include_bytes!("../assets/icons/folder-plus.svg"),
            "icons/file-plus.svg" => include_bytes!("../assets/icons/file-plus.svg"),
            "icons/sparkles.svg" => include_bytes!("../assets/icons/sparkles.svg"),
            "icons/globe.svg" => include_bytes!("../assets/icons/globe.svg"),
            "icons/star.svg" => include_bytes!("../assets/icons/star.svg"),
            "icons/star-filled.svg" => include_bytes!("../assets/icons/star-filled.svg"),
            "icons/newspaper.svg" => include_bytes!("../assets/icons/newspaper.svg"),
            "icons/smile.svg" => include_bytes!("../assets/icons/smile.svg"),
            "icons/code.svg" => include_bytes!("../assets/icons/code.svg"),
            "icons/cloud.svg" => include_bytes!("../assets/icons/cloud.svg"),
            "icons/cloud-download.svg" => include_bytes!("../assets/icons/cloud-download.svg"),
            "icons/eye.svg" => include_bytes!("../assets/icons/eye.svg"),
            "icons/unlock.svg" => include_bytes!("../assets/icons/unlock.svg"),
            "branding/icon-256.png" => include_bytes!("../assets/branding/icon-256.png"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Lilex-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Lilex-Bold.ttf")),
    ];
    cx.text_system().add_fonts(fonts)?;
    Ok(())
}
