//! Zed-inspired palette and metrics.
//!
//! The palette is intentionally low-chroma: panels are separated by one-pixel
//! borders and a small amount of elevation, while the accent is reserved for
//! focus, selection and interactive affordances. Both a light and a dark
//! palette are compiled in; [`colors`] resolves the active one at runtime so
//! the whole interface can be re-rendered when the user switches modes.

use std::sync::{
    RwLock,
    atomic::{AtomicU32, AtomicUsize, Ordering},
};

use gpui::{Font, FontFallbacks, FontWeight, Hsla, Pixels, px, rgb};

/// All colors used by the interface. Values are packed `0xRRGGBB` so they can
/// be passed straight to GPUI's `rgb` helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    /// Background of the active workspace tab. Zed themes separate this from
    /// the editor background; the built-in palettes reuse `bg`.
    pub tab_active: u32,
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
    tab_active: 0xf7f7f9,
    panel: 0xfbfbfc,
    panel_alt: 0xeef0f4,
    elevated: 0xffffff,
    hover: 0xe1e4eb,
    active: 0xd2d7e1,
    border: 0xd5d8e0,
    border_soft: 0xe4e6ec,
    selection: 0xdbe8fb,
    selection_hover: 0xbdd3f5,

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
    tab_active: 0x1b1b1d,
    panel: 0x1e1e20,
    panel_alt: 0x232327,
    elevated: 0x2d2d33,
    hover: 0x36363d,
    active: 0x42424b,
    border: 0x3a3a42,
    border_soft: 0x2c2c31,
    selection: 0x1d3550,
    selection_hover: 0x26486e,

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

/// One selectable appearance: the built-in OpenLiterature palettes and the
/// themes Zed ships in `assets/themes` (One, Ayu and Gruvbox).
pub struct ThemeChoice {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub light: bool,
    pub palette: Palette,
}

impl ThemeChoice {
    pub fn name(&self) -> &'static str {
        if crate::i18n::is_zh() {
            self.name_zh
        } else {
            self.name_en
        }
    }
}

pub const THEMES: &[ThemeChoice] = &[
    ThemeChoice {
        id: "light",
        name_zh: "默认亮色",
        name_en: "Default Light",
        light: true,
        palette: LIGHT,
    },
    ThemeChoice {
        id: "dark",
        name_zh: "默认暗色",
        name_en: "Default Dark",
        light: false,
        palette: DARK,
    },
    ThemeChoice {
        id: "one-dark",
        name_zh: "One Dark",
        name_en: "One Dark",
        light: false,
        palette: Palette {
            bg: 0x3b414d,
            tab_active: 0x282c33,
            panel: 0x2f343e,
            panel_alt: 0x2f343e,
            elevated: 0x2f343e,
            hover: 0x363c46,
            active: 0x454a56,
            border: 0x464b57,
            border_soft: 0x363c46,
            selection: 0x293b5b,
            selection_hover: 0x454a56,
            text: 0xdce0e5,
            text_strong: 0xdce0e5,
            muted: 0xa9afbc,
            faint: 0x878a98,
            accent: 0x74ade8,
            green: 0xa1c181,
            yellow: 0xdec184,
            red: 0xd07277,
            purple: 0xb477cf,
            cyan: 0x6eb4bf,
            orange: 0xbf956a,
            titlebar_bg: 0x3b414d,
            titlebar_text: 0xdce0e5,
            statusbar_bg: 0x3b414d,
            warning_bg: 0x414245,
            warning_border: 0x5d4c2f,
        },
    },
    ThemeChoice {
        id: "one-light",
        name_zh: "One Light",
        name_en: "One Light",
        light: true,
        palette: Palette {
            bg: 0xdcdcdd,
            tab_active: 0xfafafa,
            panel: 0xebebec,
            panel_alt: 0xebebec,
            elevated: 0xebebec,
            hover: 0xdfdfe0,
            active: 0xcacaca,
            border: 0xc9c9ca,
            border_soft: 0xdfdfe0,
            selection: 0xcbcdf6,
            selection_hover: 0xb9bcea,
            text: 0x242529,
            text_strong: 0x242529,
            muted: 0x58585a,
            faint: 0x7e8086,
            accent: 0x5c78e2,
            green: 0x669f59,
            yellow: 0xa48819,
            red: 0xd36151,
            purple: 0xa349ab,
            cyan: 0x3a82b7,
            orange: 0xad6e26,
            titlebar_bg: 0xdcdcdd,
            titlebar_text: 0x242529,
            statusbar_bg: 0xdcdcdd,
            warning_bg: 0xfaf2e6,
            warning_border: 0xf4e7d1,
        },
    },
    ThemeChoice {
        id: "ayu-dark",
        name_zh: "Ayu Dark",
        name_en: "Ayu Dark",
        light: false,
        palette: Palette {
            bg: 0x313337,
            tab_active: 0x0d1016,
            panel: 0x1f2127,
            panel_alt: 0x1f2127,
            elevated: 0x1f2127,
            hover: 0x2d2f34,
            active: 0x3e4043,
            border: 0x3f4043,
            border_soft: 0x2d2f34,
            selection: 0x1b4a6e,
            selection_hover: 0x3e4043,
            text: 0xbfbdb6,
            text_strong: 0xbfbdb6,
            muted: 0x8a8986,
            faint: 0x696a6a,
            accent: 0x5ac1fe,
            green: 0xaad84c,
            yellow: 0xfeb454,
            red: 0xef7177,
            purple: 0xd2a6fe,
            cyan: 0x95e5cb,
            orange: 0xfe8f40,
            titlebar_bg: 0x313337,
            titlebar_text: 0xbfbdb6,
            statusbar_bg: 0x313337,
            warning_bg: 0x572815,
            warning_border: 0x754221,
        },
    },
    ThemeChoice {
        id: "ayu-light",
        name_zh: "Ayu Light",
        name_en: "Ayu Light",
        light: true,
        palette: Palette {
            bg: 0xdcddde,
            tab_active: 0xfcfcfc,
            panel: 0xececed,
            panel_alt: 0xececed,
            elevated: 0xececed,
            hover: 0xdfe0e1,
            active: 0xcfd0d2,
            border: 0xcfd1d2,
            border_soft: 0xdfe0e1,
            selection: 0xc4daf6,
            selection_hover: 0xa9c8ed,
            text: 0x5c6166,
            text_strong: 0x5c6166,
            muted: 0x8b8e92,
            faint: 0xa9acae,
            accent: 0x3b9ee5,
            green: 0x85b304,
            yellow: 0xf1ad49,
            red: 0xef7271,
            purple: 0xa37acc,
            cyan: 0x4dbf99,
            orange: 0xf98d3f,
            titlebar_bg: 0xdcddde,
            titlebar_text: 0x5c6166,
            statusbar_bg: 0xdcddde,
            warning_bg: 0xffeeda,
            warning_border: 0xffe1be,
        },
    },
    ThemeChoice {
        id: "ayu-mirage",
        name_zh: "Ayu Mirage",
        name_en: "Ayu Mirage",
        light: false,
        palette: Palette {
            bg: 0x464a52,
            tab_active: 0x242835,
            panel: 0x353944,
            panel_alt: 0x353944,
            elevated: 0x353944,
            hover: 0x43464f,
            active: 0x53565d,
            border: 0x53565d,
            border_soft: 0x43464f,
            selection: 0x24556f,
            selection_hover: 0x2f6785,
            text: 0xcccac2,
            text_strong: 0xcccac2,
            muted: 0x9a9a98,
            faint: 0x7b7d7f,
            accent: 0x72cffe,
            green: 0xd5fe80,
            yellow: 0xfecf72,
            red: 0xf18779,
            purple: 0xdebffe,
            cyan: 0x95e5cb,
            orange: 0xfead66,
            titlebar_bg: 0x464a52,
            titlebar_text: 0xcccac2,
            statusbar_bg: 0x464a52,
            warning_bg: 0x574018,
            warning_border: 0x765a29,
        },
    },
    ThemeChoice {
        id: "gruvbox-dark",
        name_zh: "Gruvbox Dark",
        name_en: "Gruvbox Dark",
        light: false,
        palette: Palette {
            bg: 0x4c4642,
            tab_active: 0x282828,
            panel: 0x3a3735,
            panel_alt: 0x3a3735,
            elevated: 0x3a3735,
            hover: 0x494340,
            active: 0x5b524c,
            border: 0x5b534d,
            border_soft: 0x494340,
            selection: 0x303a36,
            selection_hover: 0x5b524c,
            text: 0xfbf1c7,
            text_strong: 0xfbf1c7,
            muted: 0xc5b597,
            faint: 0x998b78,
            accent: 0x83a598,
            green: 0xb7bb26,
            yellow: 0xf9bd2f,
            red: 0xfb4a35,
            purple: 0xd3869b,
            cyan: 0x8ec07c,
            orange: 0xfd801b,
            titlebar_bg: 0x4c4642,
            titlebar_text: 0xfbf1c7,
            statusbar_bg: 0x4c4642,
            warning_bg: 0x572e10,
            warning_border: 0x754916,
        },
    },
    ThemeChoice {
        id: "gruvbox-light",
        name_zh: "Gruvbox Light",
        name_en: "Gruvbox Light",
        light: true,
        palette: Palette {
            bg: 0xd9c8a4,
            tab_active: 0xfbf1c7,
            panel: 0xecddb4,
            panel_alt: 0xecddb4,
            elevated: 0xecddb4,
            hover: 0xddcca7,
            active: 0xc8b899,
            border: 0xc8b899,
            border_soft: 0xddcca7,
            selection: 0xadc5cc,
            selection_hover: 0x94b3bc,
            text: 0x282828,
            text_strong: 0x282828,
            muted: 0x5f5650,
            faint: 0x897b6e,
            accent: 0x0b6678,
            green: 0x797410,
            yellow: 0xb57615,
            red: 0x9d0308,
            purple: 0x8f3f70,
            cyan: 0x437b59,
            orange: 0xaf3a04,
            titlebar_bg: 0xd9c8a4,
            titlebar_text: 0x282828,
            statusbar_bg: 0xd9c8a4,
            warning_bg: 0xf5e2d0,
            warning_border: 0xebccab,
        },
    },
];

/// The light palette is the default for new installations.
static ACTIVE_THEME: AtomicUsize = AtomicUsize::new(0);

pub fn active_theme() -> &'static ThemeChoice {
    let index = ACTIVE_THEME
        .load(Ordering::Relaxed)
        .min(THEMES.len().saturating_sub(1));
    &THEMES[index]
}

pub fn theme_by_id(id: &str) -> Option<&'static ThemeChoice> {
    THEMES.iter().find(|theme| theme.id == id)
}

pub fn set_theme(id: &str) -> &'static ThemeChoice {
    let index = THEMES.iter().position(|theme| theme.id == id).unwrap_or(0);
    ACTIVE_THEME.store(index, Ordering::Relaxed);
    &THEMES[index]
}

pub fn colors() -> &'static Palette {
    &active_theme().palette
}

pub fn is_light_mode() -> bool {
    active_theme().light
}

// Unified corner radii. Nested surfaces follow `outer = inner + gap`, so a tab
// inset six pixels into the work card reads as one continuous silhouette.
/// The floating work-area card.
pub const RADIUS_CARD: f32 = 16.;
/// Menus, popovers and dialogs.
pub const RADIUS_POPUP: f32 = 12.;
/// Tabs and menu pills.
pub const RADIUS_TAB: f32 = 10.;
/// Inputs, menu buttons and compact controls.
pub const RADIUS_CONTROL: f32 = 8.;
/// Badges and small chips.
pub const RADIUS_CHIP: f32 = 6.;

fn mix_channel(a: u32, b: u32, t: f32) -> u32 {
    (a as f32 + (b as f32 - a as f32) * t).round() as u32
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    (mix_channel((a >> 16) & 0xff, (b >> 16) & 0xff, t) << 16)
        | (mix_channel((a >> 8) & 0xff, (b >> 8) & 0xff, t) << 8)
        | mix_channel(a & 0xff, b & 0xff, t)
}

/// Window backdrop behind the floating work cards.
///
/// The shell is layered: the sidebar and top bar sit on this backdrop while the
/// work area floats above it as rounded cards. Light themes use a flat white
/// shell so the cards, which keep the theme's slightly cooler white, stay
/// distinguishable from it; dark themes take a darker step of the theme hue so
/// the cards read as elevated surfaces.
pub fn canvas() -> u32 {
    if is_light_mode() {
        return 0xffffff;
    }
    let base = colors().bg;
    let channel = |shift: u32| {
        let value = ((base >> shift) & 0xff) as f32 * 0.82;
        (value.round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Ambient field blobs for dark themes: warm apricot, soft green, pink and
/// blue-grey, blended into the backdrop as a diffuse gradient (no visible
/// banding or edges). Light themes use the flat white shell instead.
fn backdrop_blobs() -> [((f32, f32), f32, u32); 5] {
    [
        // Warm apricot, upper left above and beside the card.
        ((0.14, 0.02), 0.42, 0xf08c46),
        // Soft green, middle of the left column.
        ((0.06, 0.58), 0.45, 0x5da853),
        // Pink, lower left corner.
        ((0.18, 0.98), 0.40, 0xf2789b),
        // Blue-grey, lower right corner.
        ((0.94, 0.86), 0.45, 0x8ca8cd),
        // A faint pink wash keeps the top strip from reading as plain white.
        ((0.78, 0.02), 0.34, 0xf2789b),
    ]
}

/// Backdrop color at a normalized point of the window (0..1). Used both for
/// the ambient backdrop image and for the card corner patches, so the two
/// always agree. Light themes are a flat white; dark themes carry the ambient
/// pastel field.
pub fn backdrop_sample(x: f32, y: f32) -> u32 {
    if is_light_mode() {
        return 0xffffff;
    }
    let mut color = canvas();
    for ((bx, by), radius, hue) in backdrop_blobs() {
        let dx = x - bx;
        let dy = y - by;
        let distance = (dx * dx + dy * dy).sqrt();
        // Smooth radial falloff, strongest at the blob centre.
        let falloff = (1.0 - (distance / radius).clamp(0.0, 1.0)).powf(1.7);
        color = mix_rgb(color, hue, falloff * 0.26);
    }
    color
}

/// The opposite appearance, keeping the same theme family where possible.
pub fn toggle_theme_id() -> &'static str {
    match active_theme().id {
        "one-dark" => "one-light",
        "one-light" => "one-dark",
        "ayu-dark" | "ayu-mirage" => "ayu-light",
        "ayu-light" => "ayu-dark",
        "gruvbox-dark" => "gruvbox-light",
        "gruvbox-light" => "gruvbox-dark",
        "dark" => "light",
        _ => "dark",
    }
}

pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "Lilex";

/// A font family offered in Settings. Latin and CJK fallbacks stay in place
/// when the chosen family is missing, so system fonts are optional rather
/// than required.
pub struct FontScheme {
    pub family: &'static str,
    pub label: &'static str,
    pub label_en: &'static str,
    pub detail_zh: &'static str,
    pub detail_en: &'static str,
}

impl FontScheme {
    pub fn label(&self) -> &'static str {
        if crate::i18n::is_zh() {
            self.label
        } else {
            self.label_en
        }
    }

    pub fn detail(&self) -> &'static str {
        crate::i18n::translate(self.detail_zh, self.detail_en)
    }
}

pub const FONT_SCHEMES: &[FontScheme] = &[
    FontScheme {
        family: SANS,
        label_en: SANS,
        label: "IBM Plex Sans",
        detail_zh: "内置 · Zed UI",
        detail_en: "Bundled · Zed UI",
    },
    FontScheme {
        family: "Inter",
        label_en: "Inter",
        label: "Inter",
        detail_zh: "现代无衬线",
        detail_en: "Modern sans serif",
    },
    FontScheme {
        family: "Segoe UI",
        label_en: "Segoe UI",
        label: "Segoe UI",
        detail_zh: "Windows 系统",
        detail_en: "Windows system",
    },
    FontScheme {
        family: "SF Pro Text",
        label_en: "SF Pro Text",
        label: "SF Pro Text",
        detail_zh: "macOS 系统",
        detail_en: "macOS system",
    },
    FontScheme {
        family: "Helvetica Neue",
        label_en: "Helvetica Neue",
        label: "Helvetica Neue",
        detail_zh: "经典西文",
        detail_en: "Classic Latin",
    },
    FontScheme {
        family: "PingFang SC",
        label_en: "PingFang SC",
        label: "苹方",
        detail_zh: "macOS 中文",
        detail_en: "macOS Chinese",
    },
    FontScheme {
        family: "Microsoft YaHei UI",
        label_en: "Microsoft YaHei UI",
        label: "微软雅黑",
        detail_zh: "Windows 中文",
        detail_en: "Windows Chinese",
    },
    FontScheme {
        family: "Noto Sans CJK SC",
        label_en: "Noto Sans CJK SC",
        label: "思源黑体",
        detail_zh: "开源中文",
        detail_en: "Open-source Chinese",
    },
    FontScheme {
        family: "Noto Sans SC",
        label_en: "Noto Sans SC",
        label: "Noto Sans SC",
        detail_zh: "开源中文",
        detail_en: "Open-source Chinese",
    },
    FontScheme {
        family: "Source Han Sans SC",
        label_en: "Source Han Sans SC",
        label: "思源黑体 SC",
        detail_zh: "开源中文",
        detail_en: "Open-source Chinese",
    },
    FontScheme {
        family: "LXGW WenKai",
        label_en: "LXGW WenKai",
        label: "霞鹜文楷",
        detail_zh: "书写感",
        detail_en: "Handwriting feel",
    },
    FontScheme {
        family: "SimSun",
        label_en: "SimSun",
        label: "宋体",
        detail_zh: "传统中文衬线",
        detail_en: "Traditional Chinese serif",
    },
    FontScheme {
        family: "Georgia",
        label_en: "Georgia",
        label: "Georgia",
        detail_zh: "衬线英文",
        detail_en: "Serif Latin",
    },
    FontScheme {
        family: "Lilex",
        label_en: "Lilex",
        label: "Lilex",
        detail_zh: "内置 · Zed 等宽",
        detail_en: "Bundled · Zed mono",
    },
    FontScheme {
        family: "JetBrains Mono",
        label_en: "JetBrains Mono",
        label: "JetBrains Mono",
        detail_zh: "编程等宽",
        detail_en: "Programming mono",
    },
    FontScheme {
        family: "IBM Plex Mono",
        label_en: "IBM Plex Mono",
        label: "IBM Plex Mono",
        detail_zh: "Zed 等宽家族",
        detail_en: "Zed mono family",
    },
    FontScheme {
        family: "SF Mono",
        label_en: "SF Mono",
        label: "SF Mono",
        detail_zh: "macOS 等宽",
        detail_en: "macOS mono",
    },
    FontScheme {
        family: "Cascadia Code",
        label_en: "Cascadia Code",
        label: "Cascadia Code",
        detail_zh: "Windows 等宽",
        detail_en: "Windows mono",
    },
    FontScheme {
        family: "Fira Code",
        label_en: "Fira Code",
        label: "Fira Code",
        detail_zh: "编程连字",
        detail_en: "Programming ligatures",
    },
    FontScheme {
        family: "Menlo",
        label_en: "Menlo",
        label: "Menlo",
        detail_zh: "macOS 等宽",
        detail_en: "macOS mono",
    },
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
    crate::i18n::set_lang(crate::i18n::Lang::from_code(&ui.language));
    set_theme(&ui.theme);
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

pub const TOP_BAR_H: Pixels = px(42.0);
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
    let mut fallbacks = match crate::i18n::lang() {
        crate::i18n::Lang::Ja => vec![
            "Hiragino Sans".to_string(),
            "Yu Gothic UI".to_string(),
            "Yu Gothic".to_string(),
            "Meiryo".to_string(),
            "Noto Sans JP".to_string(),
            "Microsoft YaHei UI".to_string(),
        ],
        crate::i18n::Lang::Ko => vec![
            "Apple SD Gothic Neo".to_string(),
            "Malgun Gothic".to_string(),
            "Noto Sans KR".to_string(),
            "Microsoft YaHei UI".to_string(),
        ],
        crate::i18n::Lang::ZhTw => vec![
            "PingFang TC".to_string(),
            "Microsoft JhengHei".to_string(),
            "Noto Sans TC".to_string(),
            "Microsoft YaHei UI".to_string(),
        ],
        _ => vec![
            "Microsoft YaHei UI".to_string(),
            "Microsoft YaHei".to_string(),
            "Noto Sans CJK SC".to_string(),
            "Noto Sans SC".to_string(),
        ],
    };
    fallbacks.extend(
        [
            "Segoe UI",
            "Helvetica Neue",
            "Arial",
            "Arial Unicode MS",
            "Noto Sans",
        ]
        .into_iter()
        .map(str::to_string),
    );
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

    #[test]
    fn theme_catalog_ids_are_unique_and_cover_both_appearances() {
        let mut ids = THEMES.iter().map(|theme| theme.id).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), THEMES.len());
        assert!(THEMES.iter().any(|theme| theme.light));
        assert!(THEMES.iter().any(|theme| !theme.light));

        let one_dark = theme_by_id("one-dark").unwrap();
        assert!(!one_dark.light);
        assert_eq!(one_dark.palette.bg, 0x3b414d);
        assert_eq!(one_dark.palette.tab_active, 0x282c33);
        assert!(theme_by_id("gruvbox-light").unwrap().light);
        assert!(theme_by_id("missing").is_none());
    }

    #[test]
    fn switching_themes_updates_the_palette_and_toggle_pair() {
        let original = active_theme().id;
        set_theme("one-dark");
        assert!(!is_light_mode());
        assert_eq!(colors().bg, 0x3b414d);
        assert_eq!(toggle_theme_id(), "one-light");

        set_theme("one-light");
        assert!(is_light_mode());
        assert_eq!(toggle_theme_id(), "one-dark");

        set_theme("ayu-mirage");
        assert_eq!(toggle_theme_id(), "ayu-light");
        set_theme("gruvbox-light");
        assert_eq!(toggle_theme_id(), "gruvbox-dark");

        set_theme("not-a-theme");
        assert_eq!(active_theme().id, "light");
        set_theme(original);
    }

    fn relative_luminance(color: u32) -> f64 {
        fn channel(value: u32) -> f64 {
            let value = value as f64 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel((color >> 16) & 0xff)
            + 0.7152 * channel((color >> 8) & 0xff)
            + 0.0722 * channel(color & 0xff)
    }

    fn contrast_ratio(left: u32, right: u32) -> f64 {
        let left = relative_luminance(left);
        let right = relative_luminance(right);
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }

    #[test]
    fn interaction_states_stay_visibly_distinct_in_every_theme() {
        // Hover and pressed states are painted over panel_alt in tab strips,
        // sidebars and settings navigation. If they collapse into that
        // surface the control gives no feedback at all.
        for theme in THEMES {
            let palette = theme.palette;
            assert!(
                contrast_ratio(palette.panel_alt, palette.hover) >= 1.10,
                "{} hover is too close to panel_alt",
                theme.id
            );
            assert!(
                contrast_ratio(palette.panel_alt, palette.active) >= 1.10,
                "{} active is too close to panel_alt",
                theme.id
            );
            assert!(
                contrast_ratio(palette.elevated, palette.hover) >= 1.10,
                "{} hover is too close to elevated",
                theme.id
            );
            assert!(
                contrast_ratio(palette.elevated, palette.active) >= 1.10,
                "{} active is too close to elevated",
                theme.id
            );
            assert!(
                contrast_ratio(palette.selection, palette.selection_hover) >= 1.10,
                "{} selected hover is too close to selection",
                theme.id
            );
        }
    }

    #[test]
    fn font_schemes_are_unique_and_include_bundled_families() {
        assert!(FONT_SCHEMES.len() >= 18);
        let mut families = FONT_SCHEMES
            .iter()
            .map(|scheme| scheme.family)
            .collect::<Vec<_>>();
        families.sort_unstable();
        families.dedup();
        assert_eq!(families.len(), FONT_SCHEMES.len());
        assert_eq!(FONT_SCHEMES[0].family, SANS);
        assert!(FONT_SCHEMES.iter().any(|scheme| scheme.family == MONO));
        assert!(
            FONT_SCHEMES
                .iter()
                .all(|scheme| !scheme.detail_zh.is_empty() && !scheme.detail_en.is_empty())
        );
    }
}
