//! Zed-inspired palette and metrics.
//!
//! The palette is intentionally low-chroma: panels are separated by one-pixel
//! borders and a small amount of elevation, while the accent is reserved for
//! focus, selection and interactive affordances. Both a light and a dark
//! palette are compiled in; [`colors`] resolves the active one at runtime so
//! the whole interface can be re-rendered when the user switches modes.

use std::sync::{
    RwLock,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use gpui::{Font, FontFallbacks, FontWeight, Hsla, Pixels, px, rgb};

/// All colors used by the interface. Values are packed `0xRRGGBB` so they can
/// be passed straight to GPUI's `rgb` helper.
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub panel_alt: u32,
    pub elevated: u32,
    pub hover: u32,
    pub active: u32,
    pub border: u32,
    pub border_soft: u32,
    pub selection: u32,
    pub selection_hover: u32,

    pub text: u32,
    pub text_strong: u32,
    pub muted: u32,
    pub faint: u32,

    pub accent: u32,
    pub green: u32,
    pub yellow: u32,
    pub red: u32,
    pub purple: u32,
    pub cyan: u32,
    pub orange: u32,

    /// Native title bar background and caption color (Windows DWM).
    pub titlebar_bg: u32,
    pub titlebar_text: u32,

    /// Status bar and the muted amber surfaces used for notices.
    pub statusbar_bg: u32,
    pub warning_bg: u32,
    pub warning_border: u32,
}

pub const LIGHT: Palette = Palette {
    bg: 0xf7f7f9,
    panel: 0xfbfbfc,
    panel_alt: 0xf1f1f4,
    elevated: 0xffffff,
    hover: 0xeeeef2,
    active: 0xe5e5ea,
    border: 0xdcdce2,
    border_soft: 0xebebf0,
    selection: 0xdbe8fb,
    selection_hover: 0xcbdaf6,

    text: 0x3a3a41,
    text_strong: 0x141418,
    muted: 0x6e6e78,
    faint: 0x9b9ba5,

    accent: 0x2f6fdd,
    green: 0x35894a,
    yellow: 0x9a7417,
    red: 0xc44545,
    purple: 0x7c4dbb,
    cyan: 0x1f7f8c,
    orange: 0xa85c1f,

    titlebar_bg: 0xefeff2,
    titlebar_text: 0x141418,

    statusbar_bg: 0xf0f0f3,
    warning_bg: 0xfff7e2,
    warning_border: 0xf0dfb6,
};

pub const DARK: Palette = Palette {
    bg: 0x1b1b1d,
    panel: 0x1e1e20,
    panel_alt: 0x212124,
    elevated: 0x27272b,
    hover: 0x28282d,
    active: 0x33333a,
    border: 0x2f2f35,
    border_soft: 0x252529,
    selection: 0x1d3550,
    selection_hover: 0x23405f,

    text: 0xd6d6da,
    text_strong: 0xf1f1f3,
    muted: 0x8c8c95,
    faint: 0x5d5d66,

    accent: 0x6ea8fe,
    green: 0x8fd18a,
    yellow: 0xd6b45e,
    red: 0xe06c75,
    purple: 0xc792ea,
    cyan: 0x56b6c2,
    orange: 0xd19a66,

    titlebar_bg: 0x1b1b1d,
    titlebar_text: 0xf1f1f3,

    statusbar_bg: 0x151517,
    warning_bg: 0x2d2a1e,
    warning_border: 0x3b3524,
};

/// Light mode is the default for new installations.
static LIGHT_MODE: AtomicBool = AtomicBool::new(true);

pub fn colors() -> &'static Palette {
    if is_light_mode() { &LIGHT } else { &DARK }
}

pub fn is_light_mode() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn set_light_mode(light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
}

pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "Lilex";

/// Font schemes offered in Settings. The third column is a short description.
pub const FONT_SCHEMES: &[(&str, &str, &str)] = &[
    (SANS, "IBM Plex Sans", "内置 · 西文"),
    ("Segoe UI", "Segoe UI", "Windows 系统"),
    ("Microsoft YaHei UI", "微软雅黑", "中文阅读"),
    ("Noto Sans CJK SC", "思源黑体", "开源中文"),
    ("Source Han Sans SC", "思源黑体 SC", "开源中文"),
    ("LXGW WenKai", "霞鹜文楷", "书写感"),
    ("SimSun", "宋体", "传统中文"),
    ("Georgia", "Georgia", "衬线英文"),
    ("Inter", "Inter", "现代无衬线"),
    ("Lilex", "Lilex", "等宽"),
    ("JetBrains Mono", "JetBrains Mono", "等宽"),
];

static UI_FONT: RwLock<Option<String>> = RwLock::new(None);
static READING_FONT_MILLI: AtomicU32 = AtomicU32::new(15_000);
static READING_LINE_MILLI: AtomicU32 = AtomicU32::new(1_700);
static UI_FONT_SIZE_MILLI: AtomicU32 = AtomicU32::new(14_000);

/// ZCode's interface font is 14px and its setting accepts 12–20px. The rest
/// of its hierarchy derives from that base: 13px captions, 12px secondary
/// text and 10px metadata. The same range keeps our denser chrome legible.
pub const UI_FONT_DEFAULT: f32 = 14.0;
pub const UI_FONT_MIN: f32 = 12.0;
pub const UI_FONT_MAX: f32 = 20.0;

pub fn set_ui_font_size(size: f32) {
    let size = size.clamp(UI_FONT_MIN, UI_FONT_MAX).round();
    UI_FONT_SIZE_MILLI.store((size * 1000.0).round() as u32, Ordering::Relaxed);
}

pub fn ui_font_size() -> f32 {
    UI_FONT_SIZE_MILLI.load(Ordering::Relaxed) as f32 / 1000.0
}

/// Interface sizes were originally drawn on a much smaller 8–11px scale.
/// This maps those design values onto ZCode's 14/13/12/10px hierarchy while
/// preserving their relative order. Display headings grow more gently so they
/// do not overwhelm the denser application chrome.
fn ui_design_scale(size: f32) -> f32 {
    if size <= 13.0 {
        1.3
    } else if size <= 20.0 {
        1.2
    } else {
        1.1
    }
}

/// Converts a legacy interface design size into the current UI font size.
/// Kept pure so the mapping can be tested without mutating global state.
pub(crate) fn ui_font_px(size: f32, setting: f32) -> f32 {
    let scale = setting.clamp(UI_FONT_MIN, UI_FONT_MAX).round() / UI_FONT_DEFAULT;
    ((size * ui_design_scale(size) * scale) * 10.0).round() / 10.0
}

/// Interface text size. Every UI label, row and line height goes through this
/// helper so Settings → General → 界面字号 can resize the whole application;
/// the reading typography below stays independent.
pub fn ui_text(size: f32) -> Pixels {
    px(ui_font_px(size, ui_font_size()))
}

/// Fixed interface dimensions (card heights, control boxes) follow the
/// interface size setting without the extra 1.2–1.3 design uplift applied to
/// text, so a 48px card stays 48px at the default size and grows only when the
/// user asks for a larger UI.
pub fn ui_metric(size: f32) -> Pixels {
    px(size * ui_font_size() / UI_FONT_DEFAULT)
}

pub fn set_ui_font(family: &str) {
    if let Ok(mut font) = UI_FONT.write() {
        *font = Some(family.to_string());
    }
}

pub fn set_reading_typography(font_size: f32, line_height: f32) {
    READING_FONT_MILLI.store((font_size * 1000.0).round() as u32, Ordering::Relaxed);
    READING_LINE_MILLI.store((line_height * 1000.0).round() as u32, Ordering::Relaxed);
}

pub fn apply_ui_config(ui: &crate::config::UiConfig) {
    set_ui_font(&ui.font_family);
    set_ui_font_size(ui.ui_font_size);
    set_reading_typography(ui.font_size, ui.line_height);
}

pub fn reading_font_size() -> Pixels {
    px(READING_FONT_MILLI.load(Ordering::Relaxed) as f32 / 1000.0)
}

pub fn reading_line_height() -> Pixels {
    let size = READING_FONT_MILLI.load(Ordering::Relaxed) as f32 / 1000.0;
    let multiplier = READING_LINE_MILLI.load(Ordering::Relaxed) as f32 / 1000.0;
    px(size * multiplier)
}

/// Distinct, low-chroma tag colors. Allocation walks this list in order and
/// reuses freed slots, so two visible tags never share a color.
pub const TAG_PALETTE: &[u32] = &[
    0x2f6fdd, 0x35894a, 0xa85c1f, 0x7c4dbb, 0x1f7f8c, 0xc44545, 0x9a7417, 0xb0518a, 0x4c7a34,
    0x3b6e9e, 0x8a5a2b, 0x6a5acd, 0x2f8f6f, 0xad4f4f, 0x7f7f2f, 0x8e5b9e,
];

pub const TOP_BAR_H: Pixels = px(46.0);
pub const TAB_BAR_H: Pixels = px(35.0);
/// Obsidian's workspace tabs keep a 200px base width. Tabs do not grow past
/// that default; when the strip runs out they shrink equally, down to zero.
/// (Obsidian also caps custom themes at 320px, which cannot be reached with
/// the default 200px base.)
pub const TAB_WIDTH: Pixels = px(200.0);
/// Inset between the workspace edge and the first/last tab (Obsidian uses
/// 6px on the tab strip).
pub const TAB_STRIP_PAD_X: Pixels = px(6.0);
pub const CRUMB_H: Pixels = px(28.0);
pub const TABLE_HEADER_H: Pixels = px(28.0);
pub const ROW_H: Pixels = px(48.0);
pub const SIDEBAR_W: Pixels = px(248.0);
pub const DETAIL_W: Pixels = px(404.0);

pub fn accent() -> Hsla {
    rgb(colors().accent).into()
}

/// Sans font stack with CJK fallbacks so Chinese copy renders correctly while
/// Latin text keeps the bundled Zed-like typeface. The family is configurable
/// from Settings; fallbacks always stay in place.
pub fn sans_font() -> Font {
    let family = UI_FONT
        .read()
        .ok()
        .and_then(|family| family.clone())
        .unwrap_or_else(|| SANS.to_string());
    let mut fallbacks = vec![
        "Microsoft YaHei UI".to_string(),
        "Microsoft YaHei".to_string(),
        "Segoe UI".to_string(),
        "Noto Sans CJK SC".to_string(),
        "Noto Sans SC".to_string(),
    ];
    if family == MONO {
        fallbacks.insert(0, "Consolas".to_string());
    }
    Font {
        family: family.into(),
        fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
        ..Default::default()
    }
}

pub fn semibold() -> FontWeight {
    FontWeight::SEMIBOLD
}

pub fn medium() -> FontWeight {
    FontWeight::MEDIUM
}

/// A subtle per-type color used for item type markers. Keeping the marker a
/// small filled square instead of a row of colored icons preserves the calm,
/// editor-like surface.
pub fn item_type_color(item_type: &str) -> u32 {
    let c = colors();
    match item_type {
        "journalArticle" => c.accent,
        "conferencePaper" => c.purple,
        "book" | "bookSection" => c.orange,
        "thesis" => c.green,
        "report" => c.yellow,
        "preprint" => c.cyan,
        "webpage" | "blogPost" => c.red,
        "note" => c.muted,
        _ => c.faint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_font_scale_follows_the_zcode_hierarchy() {
        // Old 10–11.5px body labels now land on ZCode's 13–15px text,
        // while tiny badges stay below the 14px base.
        let close = |actual: f32, expected: f32| {
            assert!(
                (actual - expected).abs() <= 0.051,
                "expected {expected}, got {actual}"
            );
        };
        close(ui_font_px(10.0, UI_FONT_DEFAULT), 13.0);
        close(ui_font_px(9.5, UI_FONT_DEFAULT), 12.35);
        close(ui_font_px(8.5, UI_FONT_DEFAULT), 11.05);
        close(ui_font_px(11.5, UI_FONT_DEFAULT), 14.95);
        close(ui_font_px(30.0, UI_FONT_DEFAULT), 33.0);
    }

    #[test]
    fn ui_font_scale_clamps_to_the_supported_range() {
        assert_eq!(ui_font_px(10.0, 4.0), ui_font_px(10.0, UI_FONT_MIN));
        assert_eq!(ui_font_px(10.0, 99.0), ui_font_px(10.0, UI_FONT_MAX));
        assert!(ui_font_px(10.0, UI_FONT_MAX) > ui_font_px(10.0, UI_FONT_MIN));
    }
}
