//! Runtime localization for the interface.
//!
//! Chinese and English copy lives directly in [`tr!`] call sites. Other
//! languages use the English source string as a lookup key into a JSON catalog
//! under `locales/`; missing entries fall back to English so a partially
//! translated build stays usable.

use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

use crate::data::model::{Library, SortMode, ViewFilter};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Lang {
    Zh,
    ZhTw,
    En,
    Ja,
    Ko,
    Fr,
    De,
    Es,
    Pt,
    Ru,
}

/// One entry in the language picker.
#[derive(Clone, Copy)]
pub struct LanguageOption {
    pub lang: Lang,
    pub code: &'static str,
    pub native: &'static str,
    pub english: &'static str,
}

pub const LANGUAGES: &[LanguageOption] = &[
    LanguageOption {
        lang: Lang::Zh,
        code: "zh-CN",
        native: "简体中文",
        english: "Chinese (Simplified)",
    },
    LanguageOption {
        lang: Lang::ZhTw,
        code: "zh-TW",
        native: "繁體中文",
        english: "Chinese (Traditional)",
    },
    LanguageOption {
        lang: Lang::En,
        code: "en",
        native: "English",
        english: "English",
    },
    LanguageOption {
        lang: Lang::Ja,
        code: "ja",
        native: "日本語",
        english: "Japanese",
    },
    LanguageOption {
        lang: Lang::Ko,
        code: "ko",
        native: "한국어",
        english: "Korean",
    },
    LanguageOption {
        lang: Lang::Fr,
        code: "fr",
        native: "Français",
        english: "French",
    },
    LanguageOption {
        lang: Lang::De,
        code: "de",
        native: "Deutsch",
        english: "German",
    },
    LanguageOption {
        lang: Lang::Es,
        code: "es",
        native: "Español",
        english: "Spanish",
    },
    LanguageOption {
        lang: Lang::Pt,
        code: "pt",
        native: "Português",
        english: "Portuguese",
    },
    LanguageOption {
        lang: Lang::Ru,
        code: "ru",
        native: "Русский",
        english: "Russian",
    },
];

impl Lang {
    fn index(self) -> usize {
        LANGUAGES
            .iter()
            .position(|option| option.lang == self)
            .unwrap_or(0)
    }

    pub fn code(self) -> &'static str {
        LANGUAGES[self.index()].code
    }

    pub fn native(self) -> &'static str {
        LANGUAGES[self.index()].native
    }

    pub fn english_name(self) -> &'static str {
        LANGUAGES[self.index()].english
    }

    pub fn from_code(code: &str) -> Self {
        let code = code.trim();
        match code {
            "zh" | "zh-CN" | "zh-Hans" | "zh-SG" => Lang::Zh,
            "zh-TW" | "zh-HK" | "zh-MO" | "zh-Hant" => Lang::ZhTw,
            "en" | "en-US" | "en-GB" => Lang::En,
            "ja" | "ja-JP" => Lang::Ja,
            "ko" | "ko-KR" => Lang::Ko,
            "fr" | "fr-FR" => Lang::Fr,
            "de" | "de-DE" => Lang::De,
            "es" | "es-ES" => Lang::Es,
            "pt" | "pt-BR" | "pt-PT" => Lang::Pt,
            "ru" | "ru-RU" => Lang::Ru,
            _ => Lang::Zh,
        }
    }

    pub fn next(self) -> Self {
        let index = (self.index() + 1) % LANGUAGES.len();
        LANGUAGES[index].lang
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    LANGUAGES
        .get(LANG.load(Ordering::Relaxed) as usize)
        .map(|option| option.lang)
        .unwrap_or(Lang::Zh)
}

pub fn is_zh() -> bool {
    lang() == Lang::Zh
}

pub fn set_lang(lang: Lang) {
    LANG.store(lang.index() as u8, Ordering::Relaxed);
}

/// Resolve one of the compile-time copy pairs. The English string doubles as
/// the catalog key for the additional locales.
pub fn translate(zh: &'static str, en: &'static str) -> &'static str {
    match lang() {
        Lang::Zh => zh,
        Lang::En => en,
        current => catalogs()
            .get(&current)
            .and_then(|catalog| catalog.get(en))
            .map(String::as_str)
            .unwrap_or(en),
    }
}

fn catalogs() -> &'static HashMap<Lang, HashMap<String, String>> {
    static CATALOGS: OnceLock<HashMap<Lang, HashMap<String, String>>> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        let mut loaded = HashMap::new();
        for (lang, source) in [
            (Lang::ZhTw, include_str!("../locales/zh-TW.json")),
            (Lang::Ja, include_str!("../locales/ja.json")),
            (Lang::Ko, include_str!("../locales/ko.json")),
            (Lang::Fr, include_str!("../locales/fr.json")),
            (Lang::De, include_str!("../locales/de.json")),
            (Lang::Es, include_str!("../locales/es.json")),
            (Lang::Pt, include_str!("../locales/pt.json")),
            (Lang::Ru, include_str!("../locales/ru.json")),
        ] {
            match serde_json::from_str::<HashMap<String, String>>(source) {
                Ok(catalog) => {
                    loaded.insert(lang, catalog);
                }
                Err(error) => {
                    eprintln!("could not load the {} locale: {error}", lang.code());
                }
            }
        }
        loaded
    })
}

/// Resolve a piece of static copy for the active language. Literal pairs go
/// through the catalog lookup; formatted pairs keep the existing Chinese or
/// English evaluation.
macro_rules! tr {
    ($zh:literal, $en:literal) => {
        $crate::i18n::translate($zh, $en)
    };
    ($zh:expr, $en:expr) => {
        if $crate::i18n::is_zh() { $zh } else { $en }
    };
}

pub(crate) use tr;

pub fn search_placeholder() -> &'static str {
    tr!("搜索条目、PDF、笔记…", "Search entries, PDFs, notes…")
}

pub fn command_placeholder() -> &'static str {
    tr!("输入命令…", "Type a command…")
}

pub fn quick_open_placeholder() -> &'static str {
    tr!("搜索书库…", "Search the library…")
}

pub fn source_label() -> &'static str {
    tr!("本地书库", "Local library")
}

pub fn local_badge() -> &'static str {
    tr!("本地", "LOCAL")
}

pub fn unknown_author() -> &'static str {
    tr!("未知作者", "Unknown author")
}

pub fn et_al() -> &'static str {
    tr!("等", "et al.")
}

pub fn note_title(index: usize) -> String {
    if is_zh() {
        format!("笔记 {}", index + 1)
    } else {
        format!("Note {}", index + 1)
    }
}

pub fn item_type_label(item_type: &str) -> &'static str {
    match item_type {
        "journalArticle" => tr!("期刊论文", "Journal Article"),
        "conferencePaper" => tr!("会议论文", "Conference Paper"),
        "book" => tr!("图书", "Book"),
        "bookSection" => tr!("图书章节", "Book Section"),
        "thesis" => tr!("学位论文", "Thesis"),
        "report" => tr!("报告", "Report"),
        "preprint" => tr!("预印本", "Preprint"),
        "webpage" => tr!("网页", "Web Page"),
        "blogPost" => tr!("博客文章", "Blog Post"),
        "manuscript" => tr!("手稿", "Manuscript"),
        "newspaperArticle" => tr!("报纸文章", "Newspaper"),
        "magazineArticle" => tr!("杂志文章", "Magazine"),
        "dataset" => tr!("数据集", "Dataset"),
        "presentation" => tr!("演示文稿", "Presentation"),
        "patent" => tr!("专利", "Patent"),
        "statute" => tr!("法规", "Statute"),
        "note" => tr!("笔记", "Note"),
        "attachment" => tr!("附件", "Attachment"),
        "letter" => tr!("信件", "Letter"),
        "interview" => tr!("访谈", "Interview"),
        "film" => tr!("影片", "Film"),
        "artwork" => tr!("艺术作品", "Artwork"),
        "software" => tr!("软件", "Software"),
        "audioRecording" => tr!("音频", "Audio Recording"),
        "videoRecording" => tr!("视频", "Video Recording"),
        "podcast" => tr!("播客", "Podcast"),
        "radioBroadcast" => tr!("广播", "Radio Broadcast"),
        "tvBroadcast" => tr!("电视节目", "TV Broadcast"),
        "map" => tr!("地图", "Map"),
        "dictionaryEntry" => tr!("词典条目", "Dictionary Entry"),
        "encyclopediaArticle" => tr!("百科条目", "Encyclopedia Article"),
        "computerProgram" => tr!("计算机程序", "Computer Program"),
        "document" => tr!("文档", "Document"),
        "email" => tr!("邮件", "Email"),
        "forumPost" => tr!("论坛帖子", "Forum Post"),
        "hearing" => tr!("听证会", "Hearing"),
        "instantMessage" => tr!("即时消息", "Instant Message"),
        "bill" => tr!("法案", "Bill"),
        "case" => tr!("案件", "Case"),
        _ => tr!("文献", "Item"),
    }
}

pub fn sort_label(mode: SortMode) -> &'static str {
    match mode {
        SortMode::Added => tr!("添加时间", "Added"),
        SortMode::Title => tr!("标题", "Title"),
        SortMode::Year => tr!("年份", "Year"),
        SortMode::Author => tr!("作者", "Author"),
    }
}

pub fn filter_title(filter: &ViewFilter, library: &Library) -> String {
    match filter {
        ViewFilter::All => tr!("全部文献", "All Items").to_string(),
        ViewFilter::Recent => tr!("最近添加", "Recently Added").to_string(),
        ViewFilter::WithPdf => tr!("含 PDF", "With PDFs").to_string(),
        ViewFilter::Unfiled => tr!("未分类", "Unfiled").to_string(),
        ViewFilter::Collection(id) => library
            .collection(*id)
            .map(|collection| collection.name.clone())
            .unwrap_or_else(|| tr!("合集", "Collection").to_string()),
        ViewFilter::Tag(tag) => format!("#{tag}"),
    }
}

pub fn format_date(raw: &str) -> String {
    const MONTHS_EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MONTHS_DE: [&str; 12] = [
        "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ];
    const MONTHS_FR: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ];
    const MONTHS_ES: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
    ];
    const MONTHS_PT: [&str; 12] = [
        "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
    ];
    const MONTHS_RU: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    if raw.len() >= 10 {
        let year = &raw[0..4];
        let month = raw[5..7].parse::<usize>().ok();
        let day = raw[8..10].parse::<u32>().ok();
        if let (Some(month), Some(day)) = (month, day) {
            if (1..=12).contains(&month) {
                let month = month - 1;
                return match lang() {
                    Lang::Zh | Lang::ZhTw | Lang::Ja => format!("{year}年{}月{day}日", month + 1),
                    Lang::Ko => format!("{year}년 {}월 {day}일", month + 1),
                    Lang::De => format!("{day}. {} {year}", MONTHS_DE[month]),
                    Lang::Fr => format!("{day} {} {year}", MONTHS_FR[month]),
                    Lang::Es => format!("{day} de {} de {year}", MONTHS_ES[month]),
                    Lang::Pt => format!("{day} de {} de {year}", MONTHS_PT[month]),
                    Lang::Ru => format!("{day} {} {year}", MONTHS_RU[month]),
                    Lang::En => format!("{} {}, {}", MONTHS_EN[month], day, year),
                };
            }
        }
    }
    if raw.is_empty() {
        "—".to_string()
    } else {
        raw.to_string()
    }
}

pub fn attachment_path_label(path: Option<&std::path::Path>) -> String {
    match path {
        Some(path) if path.exists() => tr!("磁盘上", "ON DISK").to_string(),
        Some(_) => tr!("缺失", "MISSING").to_string(),
        None => tr!("远程", "REMOTE").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_round_trip() {
        assert_eq!(LANGUAGES.len(), 10);
        for option in LANGUAGES {
            assert_eq!(Lang::from_code(option.code), option.lang);
            assert!(!option.native.is_empty());
            assert!(!option.english.is_empty());
        }
        assert_eq!(Lang::from_code("zh-Hans"), Lang::Zh);
        assert_eq!(Lang::from_code("pt-BR"), Lang::Pt);
        assert_eq!(Lang::from_code("unknown"), Lang::Zh);
        assert_eq!(Lang::Zh.next(), Lang::ZhTw);
        assert_eq!(Lang::Ru.next(), Lang::Zh);
    }

    #[test]
    fn locale_catalogs_parse_and_are_complete() {
        let catalogs = catalogs();
        for option in LANGUAGES {
            if matches!(option.lang, Lang::Zh | Lang::En) {
                continue;
            }
            let catalog = catalogs
                .get(&option.lang)
                .unwrap_or_else(|| panic!("missing {} catalog", option.code));
            assert!(
                catalog.len() >= 1300,
                "{} only has {} entries",
                option.code,
                catalog.len()
            );
            assert!(
                catalog.values().all(|value| !value.trim().is_empty()),
                "{} has an empty translation",
                option.code
            );
        }
    }

    #[test]
    fn catalog_translation_falls_back_to_english() {
        let previous = lang();
        set_lang(Lang::Ja);
        assert_ne!(translate("设置", "Settings"), "Settings");
        assert_eq!(
            translate("设置", "A key no catalog contains"),
            "A key no catalog contains"
        );
        assert_eq!(format_date("2024-03-05"), "2024年3月5日");
        set_lang(Lang::Fr);
        assert_eq!(format_date("2024-03-05"), "5 mars 2024");
        set_lang(Lang::Ru);
        assert_eq!(format_date("2024-03-05"), "5 марта 2024");
        set_lang(previous);
    }
}
