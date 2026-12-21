//! Zed-inspired palette and metrics.
//!
//! The colors are intentionally low-chroma: panels are separated by one-pixel
//! borders and a small amount of elevation, while the blue accent is reserved
//! for focus, selection and interactive affordances.

use gpui::{FontWeight, Hsla, Pixels, px, rgb};

pub const BG: u32 = 0x1b1b1d;
pub const PANEL: u32 = 0x1e1e20;
pub const PANEL_ALT: u32 = 0x212124;
pub const ELEVATED: u32 = 0x27272b;
pub const HOVER: u32 = 0x28282d;
pub const ACTIVE: u32 = 0x33333a;
pub const BORDER: u32 = 0x2f2f35;
pub const BORDER_SOFT: u32 = 0x252529;
pub const SELECTION: u32 = 0x1d3550;
pub const SELECTION_HOVER: u32 = 0x23405f;

pub const TEXT: u32 = 0xd6d6da;
pub const TEXT_STRONG: u32 = 0xf1f1f3;
pub const MUTED: u32 = 0x8c8c95;
pub const FAINT: u32 = 0x5d5d66;

pub const ACCENT: u32 = 0x6ea8fe;
pub const GREEN: u32 = 0x8fd18a;
pub const YELLOW: u32 = 0xd6b45e;
pub const RED: u32 = 0xe06c75;
pub const PURPLE: u32 = 0xc792ea;
pub const CYAN: u32 = 0x56b6c2;
pub const ORANGE: u32 = 0xd19a66;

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
    rgb(ACCENT).into()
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
    match item_type {
        "journalArticle" => ACCENT,
        "conferencePaper" => PURPLE,
        "book" | "bookSection" => ORANGE,
        "thesis" => GREEN,
        "report" => YELLOW,
        "preprint" => CYAN,
        "webpage" | "blogPost" => RED,
        "note" => MUTED,
        _ => FAINT,
    }
}
