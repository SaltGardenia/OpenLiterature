//! Zed-inspired palette and metrics.
//!
//! The palette is intentionally low-chroma: panels are separated by one-pixel
//! borders and a small amount of elevation, while the accent is reserved for
//! focus, selection and interactive affordances. Both a light and a dark
//! palette are compiled in; [`colors`] resolves the active one at runtime so
//! the whole interface can be re-rendered when the user switches modes.

use std::sync::atomic::{AtomicBool, Ordering};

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

pub const TOP_BAR_H: Pixels = px(46.0);
pub const TAB_BAR_H: Pixels = px(35.0);
pub const CRUMB_H: Pixels = px(28.0);
pub const TABLE_HEADER_H: Pixels = px(28.0);
pub const ROW_H: Pixels = px(48.0);
pub const STATUS_H: Pixels = px(24.0);
pub const SIDEBAR_W: Pixels = px(248.0);
pub const DETAIL_W: Pixels = px(404.0);

pub fn accent() -> Hsla {
    rgb(colors().accent).into()
}

/// Sans font stack with CJK fallbacks so Chinese copy renders correctly while
/// Latin text keeps the bundled Zed-like typeface.
pub fn sans_font() -> Font {
    Font {
        family: SANS.into(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Microsoft YaHei UI".to_string(),
            "Microsoft YaHei".to_string(),
            "Segoe UI".to_string(),
            "Noto Sans CJK SC".to_string(),
        ])),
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
