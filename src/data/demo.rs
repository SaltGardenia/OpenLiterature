use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use crate::data::model::{
    Attachment, Collection, Creator, DemoLibraryFile, Item, Library, LibrarySource, Note,
};

const DEMO_JSON: &str = include_str!("../../assets/demo/library.json");

/// Build the in-memory library used when no local database is available.
///
/// The data goes through the exact same `Library` model as a real library. A
/// handful of small PDFs are generated in the temp directory so attachment
/// rows are not dead ends in the preview.
pub fn load() -> Library {
    let file: DemoLibraryFile = serde_json::from_str(DEMO_JSON).unwrap_or_else(|error| {
        eprintln!("failed to parse bundled demo library: {error}");
        DemoLibraryFile::default()
    });

    let mut collections: Vec<Collection> = Vec::new();
    let mut paths: HashMap<String, i64> = HashMap::new();
    let mut next_collection_id: i64 = 1;

    for path in &file.collections {
        ensure_collection_path(path, &mut collections, &mut paths, &mut next_collection_id);
    }

    let storage = demo_storage_dir();
    let _ = fs::create_dir_all(&storage);

    let mut items: Vec<Item> = Vec::with_capacity(file.items.len());
    for (index, demo) in file.items.into_iter().enumerate() {
        let id = (index as i64) + 1;
        let mut collection_ids = Vec::new();
        for path in &demo.collections {
            if let Some(collection_id) =
                ensure_collection_path(path, &mut collections, &mut paths, &mut next_collection_id)
            {
                if !collection_ids.contains(&collection_id) {
                    collection_ids.push(collection_id);
                }
            }
        }

        let folder = storage.join("items").join(&demo.key);
        let _ = fs::create_dir_all(folder.join("images"));
        let note_path = folder.join("notes.md");
        if !demo.notes.is_empty() {
            let mut markdown = format!(
                "# {}

",
                demo.title
            );
            for (note_index, text) in demo.notes.iter().enumerate() {
                markdown.push_str(&format!(
                    "## {}

{}

",
                    crate::i18n::note_title(note_index),
                    text
                ));
            }
            let _ = fs::write(&note_path, markdown);
        }

        let mut attachments = Vec::new();
        for (attachment_index, file_name) in demo.attachments.iter().enumerate() {
            let path = folder.join(sanitize_file_name(file_name));
            if !path.exists() {
                let _ = write_demo_pdf(&path, &demo.title);
            }
            attachments.push(Attachment {
                id: id * 1000 + attachment_index as i64,
                title: file_name.clone(),
                path: Some(path),
                content_type: "application/pdf".to_string(),
                link_mode: 0,
            });
        }

        let notes = if note_path.exists() {
            vec![Note {
                id: id * 1000 + 500,
                title: crate::i18n::note_title(0),
                text: fs::read_to_string(&note_path).unwrap_or_default(),
                html: String::new(),
                path: Some(note_path.clone()),
            }]
        } else {
            Vec::new()
        };

        let item = Item {
            id,
            key: demo.key,
            item_type: demo.item_type,
            title: demo.title,
            creators: demo
                .creators
                .into_iter()
                .map(|creator| Creator {
                    first_name: creator.first,
                    last_name: creator.last,
                    creator_type: "author".to_string(),
                    field_mode: 0,
                })
                .collect(),
            date: demo.date,
            publication: demo.publication,
            volume: demo.volume,
            issue: demo.issue,
            pages: demo.pages,
            doi: demo.doi,
            url: demo.url,
            isbn: demo.isbn,
            issn: demo.issn,
            publisher: demo.publisher,
            language: demo.language,
            extra: demo.extra,
            abstract_note: demo.abstract_note,
            tags: demo.tags,
            collection_ids: {
                let mut ids = collection_ids;
                ids.sort_unstable();
                ids.dedup();
                ids
            },
            attachments,
            notes,
            date_added: demo.added,
            date_modified: demo.modified,
            folder: folder.clone(),
            note_path: note_path.exists().then_some(note_path),
            ..Item::default()
        };
        items.push(item.finish());
    }

    if items.is_empty() {
        items.push(placeholder_item());
    }

    Library {
        items,
        collections,
        tags: Vec::new(),
        source: LibrarySource::Demo,
        stats: Default::default(),
    }
    .finish()
}

fn ensure_collection_path(
    path: &str,
    collections: &mut Vec<Collection>,
    paths: &mut HashMap<String, i64>,
    next_id: &mut i64,
) -> Option<i64> {
    let path = path.trim().trim_matches('/');
    if path.is_empty() {
        return None;
    }
    if let Some(id) = paths.get(path) {
        return Some(*id);
    }

    let mut parent: Option<i64> = None;
    let mut prefix = String::new();
    let mut last_id = None;
    for segment in path
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        if let Some(id) = paths.get(&prefix) {
            parent = Some(*id);
            last_id = Some(*id);
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        collections.push(Collection {
            id,
            name: segment.to_string(),
            parent,
            key: format!("demo-collection-{id}"),
        });
        paths.insert(prefix.clone(), id);
        parent = Some(id);
        last_id = Some(id);
    }
    last_id
}

fn demo_storage_dir() -> PathBuf {
    std::env::temp_dir().join("openliterature-demo")
}

fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "attachment.pdf".to_string()
    } else {
        cleaned
    }
}

fn write_demo_pdf(path: &Path, title: &str) -> std::io::Result<()> {
    let ascii_title: String = title
        .chars()
        .map(|ch| {
            if ch.is_ascii() && ch != '(' && ch != ')' && ch != '\\' {
                ch
            } else {
                '?'
            }
        })
        .take(90)
        .collect();
    let title = if ascii_title.is_empty() {
        "OpenLiterature sample attachment".to_string()
    } else {
        ascii_title
    };
    let content = format!(
        "BT\n/F1 18 Tf\n56 744 Td\n({title}) Tj\n0 -30 Td\n/F1 10 Tf\n(OpenLiterature sample attachment - generated for the preview library) Tj\nET\n"
    );
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
    ];

    let mut pdf: Vec<u8> = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, object).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    fs::write(path, pdf)
}

fn placeholder_item() -> Item {
    Item {
        id: 1,
        key: "demo-placeholder".to_string(),
        item_type: "journalArticle".to_string(),
        title: "添加本地书库以开始使用".to_string(),
        creators: vec![Creator {
            first_name: "Open".to_string(),
            last_name: "Literature".to_string(),
            creator_type: "author".to_string(),
            field_mode: 0,
        }],
        date: "2026".to_string(),
        publication: "OpenLiterature".to_string(),
        abstract_note:
            "使用 --library <路径> 指定本地书库数据库，或把 library.sqlite 放入应用数据目录。"
                .to_string(),
        tags: vec!["本地书库".to_string()],
        date_added: "2026-01-01 00:00:00".to_string(),
        date_modified: "2026-01-01 00:00:00".to_string(),
        ..Item::default()
    }
    .finish()
}
