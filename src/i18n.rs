//! Minimal runtime localization for the interface.
//!
//! The application ships with Chinese and English copy. Chinese is the
//! default; [`tr!`] resolves static copy at render time, while the helper
//! functions below cover labels that depend on model values or formatting.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::data::model::{Library, SortMode, ViewFilter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn next(self) -> Self {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 0 {
        Lang::Zh
    } else {
        Lang::En
    }
}

pub fn is_zh() -> bool {
    lang() == Lang::Zh
}

pub fn set_lang(lang: Lang) {
    LANG.store(
        match lang {
            Lang::Zh => 0,
            Lang::En => 1,
        },
        Ordering::Relaxed,
    );
}

/// Resolve a piece of static copy for the active language.
macro_rules! tr {
    ($zh:expr, $en:expr) => {
        if $crate::i18n::is_zh() { $zh } else { $en }
    };
}

pub(crate) use tr;

pub fn search_placeholder() -> &'static str {
    tr!("搜索标题、作者、标签…", "Search titles, authors, tags…")
}

pub fn command_placeholder() -> &'static str {
    tr!("输入命令…", "Type a command…")
}

pub fn quick_open_placeholder() -> &'static str {
    tr!("搜索书库…", "Search the library…")
}

pub fn source_label(demo: bool) -> &'static str {
    match (demo, is_zh()) {
        (true, true) => "示例书库",
        (true, false) => "Sample library",
        (false, true) => "本地书库",
        (false, false) => "Local library",
    }
}

pub fn source_detail(demo: bool) -> &'static str {
    if demo {
        tr!("内置示例数据", "Bundled sample data")
    } else {
        tr!("本地数据库", "Local database")
    }
}

pub fn demo_badge() -> &'static str {
    tr!("示例数据", "SAMPLE DATA")
}

pub fn local_badge() -> &'static str {
    tr!("本地", "LOCAL")
}

pub fn demo_tag() -> &'static str {
    tr!("示例", "DEMO")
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
    match (item_type, is_zh()) {
        ("journalArticle", true) => "期刊论文",
        ("journalArticle", false) => "Journal Article",
        ("conferencePaper", true) => "会议论文",
        ("conferencePaper", false) => "Conference Paper",
        ("book", true) => "图书",
        ("book", false) => "Book",
        ("bookSection", true) => "图书章节",
        ("bookSection", false) => "Book Section",
        ("thesis", true) => "学位论文",
        ("thesis", false) => "Thesis",
        ("report", true) => "报告",
        ("report", false) => "Report",
        ("preprint", true) => "预印本",
        ("preprint", false) => "Preprint",
        ("webpage", true) => "网页",
        ("webpage", false) => "Web Page",
        ("blogPost", true) => "博客文章",
        ("blogPost", false) => "Blog Post",
        ("manuscript", true) => "手稿",
        ("manuscript", false) => "Manuscript",
        ("newspaperArticle", true) => "报纸文章",
        ("newspaperArticle", false) => "Newspaper",
        ("magazineArticle", true) => "杂志文章",
        ("magazineArticle", false) => "Magazine",
        ("dataset", true) => "数据集",
        ("dataset", false) => "Dataset",
        ("presentation", true) => "演示文稿",
        ("presentation", false) => "Presentation",
        ("patent", true) => "专利",
        ("patent", false) => "Patent",
        ("statute", true) => "法规",
        ("statute", false) => "Statute",
        ("note", true) => "笔记",
        ("note", false) => "Note",
        ("attachment", true) => "附件",
        ("attachment", false) => "Attachment",
        ("letter", true) => "信件",
        ("letter", false) => "Letter",
        ("interview", true) => "访谈",
        ("interview", false) => "Interview",
        ("film", true) => "影片",
        ("film", false) => "Film",
        ("artwork", true) => "艺术作品",
        ("artwork", false) => "Artwork",
        ("software", true) => "软件",
        ("software", false) => "Software",
        ("audioRecording", true) => "音频",
        ("audioRecording", false) => "Audio Recording",
        ("videoRecording", true) => "视频",
        ("videoRecording", false) => "Video Recording",
        ("podcast", true) => "播客",
        ("podcast", false) => "Podcast",
        ("radioBroadcast", true) => "广播",
        ("radioBroadcast", false) => "Radio Broadcast",
        ("tvBroadcast", true) => "电视节目",
        ("tvBroadcast", false) => "TV Broadcast",
        ("map", true) => "地图",
        ("map", false) => "Map",
        ("dictionaryEntry", true) => "词典条目",
        ("dictionaryEntry", false) => "Dictionary Entry",
        ("encyclopediaArticle", true) => "百科条目",
        ("encyclopediaArticle", false) => "Encyclopedia Article",
        ("computerProgram", true) => "计算机程序",
        ("computerProgram", false) => "Computer Program",
        ("document", true) => "文档",
        ("document", false) => "Document",
        ("email", true) => "邮件",
        ("email", false) => "Email",
        ("forumPost", true) => "论坛帖子",
        ("forumPost", false) => "Forum Post",
        ("hearing", true) => "听证会",
        ("hearing", false) => "Hearing",
        ("instantMessage", true) => "即时消息",
        ("instantMessage", false) => "Instant Message",
        ("bill", true) => "法案",
        ("bill", false) => "Bill",
        ("case", true) => "案件",
        ("case", false) => "Case",
        (_, true) => "文献",
        (_, false) => "Item",
    }
}

pub fn sort_label(mode: SortMode) -> &'static str {
    match (mode, is_zh()) {
        (SortMode::Added, true) => "添加时间",
        (SortMode::Added, false) => "Added",
        (SortMode::Title, true) => "标题",
        (SortMode::Title, false) => "Title",
        (SortMode::Year, true) => "年份",
        (SortMode::Year, false) => "Year",
        (SortMode::Author, true) => "作者",
        (SortMode::Author, false) => "Author",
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
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if raw.len() >= 10 {
        let year = &raw[0..4];
        let month = raw[5..7].parse::<usize>().ok();
        let day = raw[8..10].parse::<u32>().ok();
        if let (Some(month), Some(day)) = (month, day) {
            if (1..=12).contains(&month) {
                return if is_zh() {
                    format!("{year}年{month}月{day}日")
                } else {
                    format!("{} {}, {}", MONTHS[month - 1], day, year)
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
