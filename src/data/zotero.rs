//! Import an existing Zotero data directory into an OpenLiterature library.
//!
//! The importer reads `Zotero.sqlite` through a read-only snapshot (so a
//! running Zotero instance does not block the migration), copies PDFs out of
//! `storage/`, and rebuilds the collection tree, tags, notes and highlights.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags, params};

use crate::{
    data::{
        library_db::{self, ItemFields, NewItemRecord},
        meta,
        model::{Item, strip_html},
    },
    pdf,
};

const ZOTERO_DB: &str = "Zotero.sqlite";

#[derive(Clone, Debug)]
pub struct Options {
    /// Skip records whose DOI, URL or normalized title already exists.
    pub skip_existing: bool,
    /// Do not write anything; only report what would happen.
    pub dry_run: bool,
    /// Import at most this many items.
    pub limit: Option<usize>,
    /// Copy highlight/underline annotations.
    pub annotations: bool,
    /// When an item already exists, merge its tags, notes, attachments and
    /// annotations instead of skipping it.
    pub merge_existing: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            skip_existing: true,
            dry_run: false,
            limit: None,
            annotations: true,
            merge_existing: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub items: usize,
    pub merged: usize,
    pub skipped_existing: usize,
    pub skipped_invalid: usize,
    pub collections: usize,
    pub notes: usize,
    pub annotations: usize,
    pub pdfs: usize,
    pub attachments: usize,
    pub errors: Vec<String>,
    pub dry_run: bool,
}

pub fn import(root: &Path, zotero_dir: &Path, options: &Options) -> Result<Report> {
    let database = if zotero_dir.is_dir() {
        zotero_dir.join(ZOTERO_DB)
    } else {
        zotero_dir.to_path_buf()
    };
    if !database.is_file() {
        bail!("找不到 Zotero 数据库：{}", database.display());
    }
    let base = database.parent().unwrap_or(zotero_dir);
    library_db::ensure_library(root)?;

    let (_connection, _snapshot) = open_snapshot(&database)?;
    let connection = &_connection;
    let mut report = Report {
        dry_run: options.dry_run,
        ..Report::default()
    };

    let deleted = read_deleted(connection);
    let collections = read_collections(connection);
    let collection_map = if options.dry_run {
        report.collections = collections.len();
        HashMap::new()
    } else {
        import_collections(root, &collections, &mut report)?
    };

    let items = read_items(connection, &deleted, options.limit);
    let existing = if options.skip_existing {
        read_existing_map(root)
    } else {
        HashMap::new()
    };

    for record in items {
        if record.title.trim().is_empty() {
            report.skipped_invalid += 1;
            continue;
        }
        let dedupe_key = dedupe_keys(&record);
        let existing_item = dedupe_key.iter().find_map(|key| existing.get(key).cloned());
        if let Some((existing_id, existing_key)) = existing_item {
            if options.merge_existing {
                if options.dry_run {
                    report.merged += 1;
                } else {
                    match merge_existing(
                        root,
                        base,
                        connection,
                        existing_id,
                        &existing_key,
                        &record,
                        &collection_map,
                        options,
                    ) {
                        Ok(summary) => {
                            report.merged += 1;
                            report.notes += summary.notes;
                            report.annotations += summary.annotations;
                            report.pdfs += summary.pdfs;
                            report.attachments += summary.attachments;
                        }
                        Err(error) => report.errors.push(format!("{}: {error:#}", record.title)),
                    }
                }
            } else {
                report.skipped_existing += 1;
            }
            continue;
        }
        if options.dry_run {
            report.items += 1;
            report.notes += record.note_count;
            report.annotations += record.annotation_count;
            report.pdfs += record.pdf_count;
            continue;
        }

        match import_one(root, base, connection, &record, &collection_map, options) {
            Ok(summary) => {
                report.items += 1;
                report.notes += summary.notes;
                report.annotations += summary.annotations;
                report.pdfs += summary.pdfs;
                report.attachments += summary.attachments;
            }
            Err(error) => report.errors.push(format!("{}: {error:#}", record.title)),
        }
    }
    Ok(report)
}

fn open_snapshot(database: &Path) -> Result<(Connection, Option<tempfile::TempDir>)> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if let Ok(connection) = Connection::open_with_flags(database, flags) {
        connection.busy_timeout(Duration::from_millis(1500))?;
        return Ok((connection, None));
    }
    let temp = tempfile::tempdir().context("creating a temporary Zotero snapshot")?;
    let file_name = database
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(ZOTERO_DB);
    for suffix in ["", "-wal", "-shm"] {
        let source = PathBuf::from(format!("{}{suffix}", database.display()));
        if source.is_file() {
            fs::copy(&source, temp.path().join(format!("{file_name}{suffix}")))?;
        }
    }
    let copy = temp.path().join(file_name);
    let connection = Connection::open_with_flags(copy, flags)
        .with_context(|| format!("opening {}", database.display()))?;
    Ok((connection, Some(temp)))
}

fn table_exists(connection: &Connection, name: &str) -> bool {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![name],
            |_| Ok(()),
        )
        .is_ok()
}

fn read_deleted(connection: &Connection) -> HashSet<i64> {
    let mut deleted = HashSet::new();
    if !table_exists(connection, "deletedItems") {
        return deleted;
    }
    let Ok(mut statement) = connection.prepare("SELECT itemID FROM deletedItems") else {
        return deleted;
    };
    if let Ok(rows) = statement.query_map([], |row| row.get::<_, i64>(0)) {
        for row in rows.flatten() {
            deleted.insert(row);
        }
    }
    deleted
}

#[derive(Clone, Debug)]
struct ZoteroCollection {
    id: i64,
    name: String,
    parent: Option<i64>,
    key: String,
}

fn read_collections(connection: &Connection) -> Vec<ZoteroCollection> {
    let mut collections = Vec::new();
    let Ok(mut statement) = connection.prepare(
        "SELECT collectionID, collectionName, CAST(NULLIF(parentCollectionID, '') AS INTEGER), key FROM collections",
    ) else {
        return collections;
    };
    if let Ok(rows) = statement.query_map([], |row| {
        Ok(ZoteroCollection {
            id: row.get(0)?,
            name: row.get(1)?,
            parent: row.get(2)?,
            key: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        })
    }) {
        for row in rows.flatten() {
            collections.push(row);
        }
    }
    collections
}

fn import_collections(
    root: &Path,
    collections: &[ZoteroCollection],
    report: &mut Report,
) -> Result<HashMap<i64, i64>> {
    let mut mapping: HashMap<i64, i64> = HashMap::new();
    let mut remaining: Vec<&ZoteroCollection> = collections.iter().collect();
    let connection = Connection::open(root.join("library.sqlite"))?;
    let mut used_keys: HashSet<String> = {
        let mut set = HashSet::new();
        if let Ok(mut statement) = connection.prepare("SELECT key FROM collections") {
            if let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) {
                for row in rows.flatten() {
                    set.insert(row);
                }
            }
        }
        set
    };
    let mut guard = 0;
    while !remaining.is_empty() && guard < collections.len() + 8 {
        guard += 1;
        let mut next = Vec::new();
        for collection in remaining {
            let ready = collection
                .parent
                .map(|parent| mapping.contains_key(&parent))
                .unwrap_or(true);
            if !ready {
                next.push(collection);
                continue;
            }
            let parent = collection
                .parent
                .and_then(|parent| mapping.get(&parent).copied());
            let base = if collection.key.trim().is_empty() {
                library_db::slug_key(&collection.name)
            } else {
                collection.key.trim().to_ascii_lowercase()
            };
            let mut key = base.clone();
            let mut counter = 2;
            while used_keys.contains(&key) {
                key = format!("{base}-{counter}");
                counter += 1;
            }
            used_keys.insert(key.clone());
            connection.execute(
                "INSERT INTO collections (collectionName, parentCollectionID, key) VALUES (?1, ?2, ?3)",
                params![collection.name, parent, key],
            )?;
            let id = connection.last_insert_rowid();
            mapping.insert(collection.id, id);
            report.collections += 1;
        }
        remaining = next;
    }
    Ok(mapping)
}

fn read_existing_map(root: &Path) -> HashMap<String, (i64, String)> {
    let mut map = HashMap::new();
    let Ok(library) = library_db::load(&root.join("library.sqlite")) else {
        return map;
    };
    for item in library.items {
        for key in item_dedupe_keys(&item) {
            map.entry(key).or_insert((item.id, item.key.clone()));
        }
    }
    map
}

fn item_dedupe_keys(item: &Item) -> Vec<String> {
    let mut keys = Vec::new();
    if !item.doi.trim().is_empty() {
        keys.push(format!("doi:{}", item.doi.trim().to_ascii_lowercase()));
    }
    if !item.url.trim().is_empty() {
        keys.push(format!("url:{}", item.url.trim().to_ascii_lowercase()));
    }
    let title = normalize_title(&item.title);
    if !title.is_empty() {
        keys.push(format!("title:{title}"));
    }
    keys
}

fn dedupe_keys(record: &ZoteroItem) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(doi) = record
        .fields
        .get("DOI")
        .filter(|value| !value.trim().is_empty())
    {
        keys.push(format!("doi:{}", doi.trim().to_ascii_lowercase()));
    }
    if let Some(url) = record
        .fields
        .get("url")
        .filter(|value| !value.trim().is_empty())
    {
        keys.push(format!("url:{}", url.trim().to_ascii_lowercase()));
    }
    if let Some(title) = record.fields.get("title") {
        let title = normalize_title(title);
        if !title.is_empty() {
            keys.push(format!("title:{title}"));
        }
    }
    keys
}

fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Clone, Debug, Default)]
struct ZoteroItem {
    id: i64,
    item_type: String,
    fields: HashMap<String, String>,
    creators: Vec<(String, String, String, i64)>,
    tags: Vec<String>,
    collection_ids: Vec<i64>,
    title: String,
    note_count: usize,
    annotation_count: usize,
    pdf_count: usize,
}

fn read_items(
    connection: &Connection,
    deleted: &HashSet<i64>,
    limit: Option<usize>,
) -> Vec<ZoteroItem> {
    let mut items: HashMap<i64, ZoteroItem> = HashMap::new();
    let sql = "SELECT i.itemID, it.typeName, i.key FROM items i
               JOIN itemTypes it ON it.itemTypeID = i.itemTypeID
               WHERE it.typeName NOT IN ('attachment', 'note', 'annotation')
               ORDER BY i.dateAdded";
    let Ok(mut statement) = connection.prepare(sql) else {
        return Vec::new();
    };
    if let Ok(rows) = statement.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    }) {
        for row in rows.flatten() {
            let (id, item_type, _key) = row;
            if deleted.contains(&id) {
                continue;
            }
            items.insert(
                id,
                ZoteroItem {
                    id,
                    item_type,
                    ..ZoteroItem::default()
                },
            );
        }
    }
    if items.is_empty() {
        return Vec::new();
    }

    if let Ok(mut statement) = connection.prepare(
        "SELECT d.itemID, f.fieldName, v.value FROM itemData d
         JOIN fields f ON f.fieldID = d.fieldID
         JOIN itemDataValues v ON v.valueID = d.valueID",
    ) {
        if let Ok(rows) = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        }) {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.0) {
                    item.fields.insert(row.1, row.2);
                }
            }
        }
    }

    if let Ok(mut statement) = connection.prepare(
        "SELECT ic.itemID, c.firstName, c.lastName, c.fieldMode, ct.creatorType
         FROM itemCreators ic
         JOIN creators c ON c.creatorID = ic.creatorID
         JOIN creatorTypes ct ON ct.creatorTypeID = ic.creatorTypeID
         ORDER BY ic.orderIndex",
    ) {
        if let Ok(rows) = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        }) {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.0) {
                    item.creators.push((row.1, row.2, row.4, row.3));
                }
            }
        }
    }

    if let Ok(mut statement) = connection
        .prepare("SELECT it.itemID, t.name FROM itemTags it JOIN tags t ON t.tagID = it.tagID")
    {
        if let Ok(rows) = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.0) {
                    item.tags.push(row.1);
                }
            }
        }
    }

    if let Ok(mut statement) =
        connection.prepare("SELECT collectionID, itemID FROM collectionItems")
    {
        if let Ok(rows) =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.1) {
                    item.collection_ids.push(row.0);
                }
            }
        }
    }

    if let Ok(mut statement) =
        connection.prepare("SELECT parentItemID, COUNT(*) FROM itemNotes WHERE parentItemID IS NOT NULL GROUP BY parentItemID")
    {
        if let Ok(rows) = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        }) {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.0) {
                    item.note_count = row.1 as usize;
                }
            }
        }
    }

    if table_exists(connection, "itemAnnotations") {
        if let Ok(mut statement) = connection.prepare(
            "SELECT parentItemID, COUNT(*) FROM itemAnnotations WHERE parentItemID IS NOT NULL GROUP BY parentItemID",
        ) {
            if let Ok(rows) = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            }) {
                for row in rows.flatten() {
                    if let Some(item) = items.get_mut(&row.0) {
                        item.annotation_count = row.1 as usize;
                    }
                }
            }
        }
    }

    if let Ok(mut statement) = connection.prepare(
        "SELECT parentItemID, COUNT(*) FROM itemAttachments
         WHERE parentItemID IS NOT NULL AND lower(coalesce(contentType,'')) LIKE '%pdf%'
         GROUP BY parentItemID",
    ) {
        if let Ok(rows) =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        {
            for row in rows.flatten() {
                if let Some(item) = items.get_mut(&row.0) {
                    item.pdf_count = row.1 as usize;
                }
            }
        }
    }

    let mut list: Vec<ZoteroItem> = items.into_values().collect();
    list.sort_by_key(|item| item.id);
    if let Some(limit) = limit {
        list.truncate(limit);
    }
    for item in &mut list {
        item.title = item
            .fields
            .get("title")
            .cloned()
            .unwrap_or_else(|| "未命名文献".to_string());
    }
    list
}

#[derive(Default)]
struct ImportedOne {
    notes: usize,
    annotations: usize,
    pdfs: usize,
    attachments: usize,
}

fn merge_existing(
    root: &Path,
    zotero_base: &Path,
    connection: &Connection,
    item_id: i64,
    item_key: &str,
    record: &ZoteroItem,
    collection_map: &HashMap<i64, i64>,
    options: &Options,
) -> Result<ImportedOne> {
    let library = library_db::load(&root.join("library.sqlite"))?;
    let item = library
        .items
        .iter()
        .find(|item| item.id == item_id)
        .ok_or_else(|| anyhow!("找不到已有条目 {item_key}"))?
        .clone();
    let folder = root.join("items").join(item_key);
    fs::create_dir_all(folder.join("images"))?;
    let mut summary = ImportedOne::default();

    let existing_files: HashSet<String> = item
        .attachments
        .iter()
        .filter_map(|attachment| attachment.path.as_ref())
        .filter_map(|path| path.file_name())
        .filter_map(|name| name.to_str())
        .map(|name| name.to_string())
        .collect();
    let mut has_pdf = item.has_pdf();
    for attachment in read_attachments(connection, record.id)? {
        let Some(source) = resolve_attachment_path(zotero_base, &attachment) else {
            continue;
        };
        if !source.is_file() {
            continue;
        }
        let is_pdf = attachment.content_type.to_ascii_lowercase().contains("pdf")
            || source
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
        let mut file_name = if is_pdf && !has_pdf {
            "paper.pdf".to_string()
        } else {
            source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("attachment")
                .to_string()
        };
        if existing_files.contains(&file_name) {
            continue;
        }
        let mut destination = folder.join(&file_name);
        let mut counter = 2;
        while destination.exists() {
            let (stem, extension) = split_extension(&file_name);
            destination = folder.join(format!("{stem}-{counter}{extension}"));
            counter += 1;
        }
        file_name = destination
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&file_name)
            .to_string();
        fs::copy(&source, &destination)?;
        let relative = format!("items/{item_key}/{file_name}");
        let _ = library_db::add_attachment_record(
            root,
            item_id,
            item_key,
            &relative,
            &attachment.content_type,
            &file_name,
        );
        if is_pdf && !has_pdf {
            has_pdf = true;
            summary.pdfs += 1;
        } else {
            summary.attachments += 1;
        }
    }

    let notes = read_notes(connection, record.id)?;
    if !notes.is_empty() {
        let note_path = folder.join("notes.md");
        let mut existing = fs::read_to_string(&note_path).unwrap_or_default();
        let mut appended = 0;
        for note in notes {
            let note = note.trim();
            if note.is_empty() || existing.contains(note) {
                continue;
            }
            if existing.trim().is_empty() {
                existing = format!("# {}\n", record.title);
            }
            existing.push_str("\n## 合并自 Zotero\n\n");
            existing.push_str(note);
            existing.push('\n');
            appended += 1;
        }
        if appended > 0 {
            fs::write(&note_path, existing)?;
            summary.notes = appended;
        }
    }

    if options.annotations {
        let incoming = read_annotations(connection, record.id)?;
        if !incoming.is_empty() {
            let page_sizes = item
                .attachments
                .iter()
                .filter_map(|attachment| attachment.path.as_ref())
                .find(|path| {
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
                })
                .and_then(|path| pdf::page_sizes(path).ok())
                .unwrap_or_default();
            let mut existing = pdf::load_annotations(&folder);
            let mut next_id = existing
                .iter()
                .map(|annotation| annotation.id)
                .max()
                .unwrap_or(0)
                + 1;
            let mut added = 0;
            for annotation in incoming {
                let value = annotation.to_pdf_annotation(&page_sizes);
                let duplicate = existing.iter().any(|current| {
                    current.page == value.page
                        && current.text == value.text
                        && current.comment == value.comment
                });
                if duplicate {
                    continue;
                }
                let mut value = value;
                value.id = next_id;
                next_id += 1;
                existing.push(value);
                added += 1;
            }
            if added > 0 {
                pdf::save_annotations(&folder, &existing)?;
                summary.annotations = added;
            }
        }
    }

    let mut fields = ItemFields::from_item(&item);
    let mut tags_changed = false;
    for tag in &record.tags {
        if !fields.tags.iter().any(|existing| existing == tag) {
            fields.tags.push(tag.clone());
            tags_changed = true;
        }
    }
    if tags_changed {
        library_db::update_item(root, item_id, item_key, &fields)?;
    }
    for collection_id in &record.collection_ids {
        if let Some(mapped) = collection_map.get(collection_id) {
            let _ = library_db::set_collection_items(root, *mapped, &[item_id], true);
        }
    }
    Ok(summary)
}

fn import_one(
    root: &Path,
    zotero_base: &Path,
    connection: &Connection,
    record: &ZoteroItem,
    collection_map: &HashMap<i64, i64>,
    options: &Options,
) -> Result<ImportedOne> {
    let key = unique_item_key(root, &record.title);
    let folder = root.join("items").join(&key);
    fs::create_dir_all(folder.join("images"))?;

    let (creators, editor_note) = zotero_creators(&record.creators);
    let fields = &record.fields;
    let get = |name: &str| fields.get(name).cloned().unwrap_or_default();
    let mut metadata: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in fields {
        if value.trim().is_empty() || is_standard_field(name) {
            continue;
        }
        metadata.insert(name.clone(), value.clone());
    }
    if let Some(editors) = editor_note {
        metadata.insert("editor".into(), editors);
    }

    let date = get("date");
    let date = date.split_whitespace().next().unwrap_or("").to_string();
    let publication = first_non_empty(&[
        get("publicationTitle"),
        get("bookTitle"),
        get("proceedingsTitle"),
        get("conferenceName"),
        get("websiteTitle"),
    ]);
    let item_type = normalize_item_type(&record.item_type);

    let mut summary = ImportedOne {
        notes: 0,
        annotations: 0,
        pdfs: 0,
        attachments: 0,
    };
    let mut pdf_relative = None;
    let mut extra_attachments: Vec<(String, String, String)> = Vec::new();

    let attachments = read_attachments(connection, record.id)?;
    for attachment in attachments {
        let Some(source) = resolve_attachment_path(zotero_base, &attachment) else {
            continue;
        };
        if !source.is_file() {
            continue;
        }
        let is_pdf = attachment.content_type.to_ascii_lowercase().contains("pdf")
            || source
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
        let file_name = if is_pdf && pdf_relative.is_none() {
            "paper.pdf".to_string()
        } else {
            source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("attachment")
                .to_string()
        };
        let destination = folder.join(&file_name);
        if !destination.exists() {
            fs::copy(&source, &destination)?;
        }
        let relative = format!("items/{key}/{file_name}");
        if is_pdf && pdf_relative.is_none() {
            pdf_relative = Some(relative);
            summary.pdfs += 1;
        } else {
            extra_attachments.push((relative, attachment.content_type.clone(), file_name));
            summary.attachments += 1;
        }
    }

    let notes = read_notes(connection, record.id)?;
    summary.notes = notes.len();
    let annotations = if options.annotations {
        read_annotations(connection, record.id)?
    } else {
        Vec::new()
    };
    summary.annotations = annotations.len();

    let mut note_text = format!("# {}\n\n## 摘要\n\n{}\n", record.title, get("abstractNote"));
    if !notes.is_empty() {
        note_text.push_str("\n## 笔记\n\n");
        for note in &notes {
            note_text.push_str(&format!("{}\n\n", note.trim()));
        }
    }
    if !annotations.is_empty() {
        note_text.push_str("\n## 批注\n\n");
        for annotation in &annotations {
            let page = annotation
                .page_label
                .as_deref()
                .map(|label| format!("p.{label}"))
                .unwrap_or_else(|| format!("p.{}", annotation.page + 1));
            note_text.push_str(&format!(
                "- [{}] {}{}\n",
                page,
                annotation.text.trim(),
                if annotation.comment.trim().is_empty() {
                    String::new()
                } else {
                    format!(" — {}", annotation.comment.trim())
                }
            ));
        }
    }
    fs::write(folder.join("notes.md"), note_text)?;

    if !annotations.is_empty() {
        let page_sizes = pdf_relative
            .as_ref()
            .and_then(|relative| pdf::page_sizes(&root.join(relative)).ok())
            .unwrap_or_default();
        let items: Vec<pdf::Annotation> = annotations
            .iter()
            .enumerate()
            .map(|(index, annotation)| {
                let mut value = annotation.to_pdf_annotation(&page_sizes);
                value.id = index as u64 + 1;
                value
            })
            .collect();
        let _ = pdf::save_annotations(&folder, &items);
    }

    let metadata_json = serde_json::json!({
        "key": key,
        "type": item_type,
        "title": record.title,
        "creators": creators.iter().map(|(first, last)| serde_json::json!({"first": first, "last": last})).collect::<Vec<_>>(),
        "date": date,
        "publication": publication,
        "volume": get("volume"),
        "issue": get("issue"),
        "pages": get("pages"),
        "doi": get("DOI"),
        "url": get("url"),
        "isbn": get("ISBN"),
        "issn": get("ISSN"),
        "publisher": get("publisher"),
        "language": get("language"),
        "abstract_note": get("abstractNote"),
        "tags": record.tags,
        "fields": metadata,
        "pdf": pdf_relative.as_ref().map(|_| "paper.pdf"),
        "notes": "notes.md",
        "zoteroID": record.id,
    });
    fs::write(
        folder.join("metadata.json"),
        serde_json::to_string_pretty(&metadata_json)?,
    )?;

    let new_item = NewItemRecord {
        key: key.clone(),
        item_type,
        title: record.title.clone(),
        creators,
        date,
        publication,
        volume: get("volume"),
        issue: get("issue"),
        pages: get("pages"),
        doi: get("DOI"),
        url: get("url"),
        isbn: get("ISBN"),
        issn: get("ISSN"),
        publisher: get("publisher"),
        language: get("language"),
        abstract_note: get("abstractNote"),
        tags: record.tags.clone(),
        metadata,
        pdf_relative_path: pdf_relative,
    };
    let item_id = library_db::add_item(root, &new_item)?;

    for (relative, content_type, title) in extra_attachments {
        let _ = library_db::add_attachment_record(
            root,
            item_id,
            &key,
            &relative,
            &content_type,
            &title,
        );
    }
    for collection_id in &record.collection_ids {
        if let Some(mapped) = collection_map.get(collection_id) {
            let _ = library_db::set_collection_items(root, *mapped, &[item_id], true);
        }
    }
    Ok(summary)
}

fn unique_item_key(root: &Path, title: &str) -> String {
    let base = library_db::slug_key(title);
    let items = root.join("items");
    let mut key = base.clone();
    let mut counter = 2;
    while items.join(&key).exists() {
        key = format!("{base}-{counter}");
        counter += 1;
    }
    key
}

fn zotero_creators(
    creators: &[(String, String, String, i64)],
) -> (Vec<(String, String)>, Option<String>) {
    let authors: Vec<(String, String)> = creators
        .iter()
        .filter(|(_, _, creator_type, _)| {
            creator_type.eq_ignore_ascii_case("author")
                || creator_type.eq_ignore_ascii_case("presenter")
        })
        .map(|(first, last, _, _)| (first.clone(), last.clone()))
        .collect();
    let editors: Vec<String> = creators
        .iter()
        .filter(|(_, _, creator_type, _)| creator_type.eq_ignore_ascii_case("editor"))
        .map(|(first, last, _, _)| {
            if first.is_empty() {
                last.clone()
            } else if last.is_empty() {
                first.clone()
            } else {
                format!("{last}, {first}")
            }
        })
        .collect();
    let selected = if authors.is_empty() {
        creators
            .iter()
            .map(|(first, last, _, _)| (first.clone(), last.clone()))
            .collect()
    } else {
        authors
    };
    let editor_note = if editors.is_empty() {
        None
    } else {
        Some(editors.join("; "))
    };
    (selected, editor_note)
}

fn is_standard_field(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "abstractNote"
            | "date"
            | "publicationTitle"
            | "bookTitle"
            | "proceedingsTitle"
            | "conferenceName"
            | "websiteTitle"
            | "volume"
            | "issue"
            | "pages"
            | "DOI"
            | "url"
            | "ISBN"
            | "ISSN"
            | "publisher"
            | "language"
    )
}

fn first_non_empty<const N: usize>(values: &[String; N]) -> String {
    values
        .iter()
        .find(|value| !value.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

fn normalize_item_type(raw: &str) -> String {
    let raw = raw.trim();
    if meta::ITEM_TYPES.iter().any(|candidate| *candidate == raw) {
        raw.to_string()
    } else {
        match raw {
            "journalArticle" => "journalArticle",
            "conferencePaper" => "conferencePaper",
            "bookSection" => "bookSection",
            "preprint" => "preprint",
            _ => "journalArticle",
        }
        .to_string()
    }
}

#[derive(Clone, Debug)]
struct ZoteroAttachment {
    key: String,
    content_type: String,
    path: Option<String>,
}

fn read_attachments(connection: &Connection, item_id: i64) -> Result<Vec<ZoteroAttachment>> {
    let mut attachments = Vec::new();
    let mut statement = connection.prepare(
        "SELECT i.key, coalesce(ia.contentType,''), ia.path
         FROM itemAttachments ia JOIN items i ON i.itemID = ia.itemID
         WHERE ia.parentItemID = ?1",
    )?;
    let rows = statement.query_map(params![item_id], |row| {
        Ok(ZoteroAttachment {
            key: row.get(0)?,
            content_type: row.get(1)?,
            path: row.get(2)?,
        })
    })?;
    for row in rows.flatten() {
        attachments.push(row);
    }
    Ok(attachments)
}

fn resolve_attachment_path(base: &Path, attachment: &ZoteroAttachment) -> Option<PathBuf> {
    let raw = attachment.path.as_deref()?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(relative) = raw.strip_prefix("storage:") {
        return Some(base.join("storage").join(&attachment.key).join(relative));
    }
    if let Some(relative) = raw.strip_prefix("attachments:") {
        return Some(base.join(relative));
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(base.join(path))
    }
}

fn read_notes(connection: &Connection, item_id: i64) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let Ok(mut statement) =
        connection.prepare("SELECT note FROM itemNotes WHERE parentItemID = ?1")
    else {
        return Ok(notes);
    };
    let rows = statement.query_map(params![item_id], |row| {
        row.get::<_, Option<String>>(0)
            .map(|value| value.unwrap_or_default())
    })?;
    for row in rows.flatten() {
        let text = strip_html(&row);
        if !text.trim().is_empty() {
            notes.push(text);
        }
    }
    Ok(notes)
}

#[derive(Clone, Debug)]
struct ZoteroAnnotation {
    kind: String,
    text: String,
    comment: String,
    color: Option<String>,
    page_label: Option<String>,
    page: usize,
    rects: Vec<(f32, f32, f32, f32)>,
    page_width: f32,
    page_height: f32,
}

impl ZoteroAnnotation {
    fn to_pdf_annotation(&self, page_sizes: &[(f32, f32)]) -> pdf::Annotation {
        let (page_width, page_height) = page_sizes
            .get(self.page)
            .copied()
            .unwrap_or((self.page_width, self.page_height));
        let page_width = page_width.max(1.0);
        let page_height = page_height.max(1.0);
        let rects = self
            .rects
            .iter()
            .map(|(x1, y1, x2, y2)| pdf::AnnotationRect {
                x: (x1 / page_width).clamp(0.0, 1.0),
                y: (y1 / page_height).clamp(0.0, 1.0),
                w: ((x2 - x1) / page_width).clamp(0.0, 1.0),
                h: ((y2 - y1) / page_height).clamp(0.0, 1.0),
            })
            .collect::<Vec<_>>();
        let (x, y, w, h) = if rects.is_empty() {
            (0.05, 0.05, 0.2, 0.02)
        } else {
            let left = rects.iter().map(|rect| rect.x).fold(1.0, f32::min);
            let top = rects.iter().map(|rect| rect.y).fold(1.0, f32::min);
            let right = rects.iter().map(|rect| rect.x + rect.w).fold(0.0, f32::max);
            let bottom = rects.iter().map(|rect| rect.y + rect.h).fold(0.0, f32::max);
            (
                left,
                top,
                (right - left).clamp(0.0, 1.0),
                (bottom - top).clamp(0.0, 1.0),
            )
        };
        pdf::Annotation {
            id: 0,
            page: self.page,
            kind: if self.kind.eq_ignore_ascii_case("underline") {
                pdf::AnnotationKind::Underline
            } else {
                pdf::AnnotationKind::Highlight
            },
            style: pdf::AnnotationStyle::Medium,
            color: parse_color(self.color.as_deref()).unwrap_or(0xffd400),
            x,
            y,
            w,
            h,
            rects,
            text: self.text.clone(),
            comment: self.comment.clone(),
            created: String::new(),
        }
    }
}

fn read_annotations(connection: &Connection, item_id: i64) -> Result<Vec<ZoteroAnnotation>> {
    if !table_exists(connection, "itemAnnotations") {
        return Ok(Vec::new());
    }
    let mut annotations = Vec::new();
    let mut statement = connection.prepare(
        "SELECT a.type, coalesce(a.text,''), coalesce(a.comment,''), a.color,
                a.pageLabel, coalesce(a.position,'')
         FROM itemAnnotations a
         JOIN itemAttachments att ON att.itemID = a.parentItemID
         WHERE att.parentItemID = ?1",
    )?;
    let rows = statement.query_map(params![item_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    for row in rows.flatten() {
        let (kind, text, comment, color, page_label, position) = row;
        let position: serde_json::Value =
            serde_json::from_str(&position).unwrap_or(serde_json::Value::Null);
        let page = position
            .get("pageIndex")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let rects = position
            .get("rects")
            .and_then(serde_json::Value::as_array)
            .map(|rects| {
                rects
                    .iter()
                    .filter_map(|rect| {
                        let values = rect.as_array()?;
                        if values.len() < 4 {
                            return None;
                        }
                        Some((
                            values[0].as_f64()? as f32,
                            values[1].as_f64()? as f32,
                            values[2].as_f64()? as f32,
                            values[3].as_f64()? as f32,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (page_width, page_height) = position
            .get("pageWidth")
            .and_then(serde_json::Value::as_f64)
            .zip(
                position
                    .get("pageHeight")
                    .and_then(serde_json::Value::as_f64),
            )
            .map(|(width, height)| (width as f32, height as f32))
            .unwrap_or((612.0, 792.0));
        annotations.push(ZoteroAnnotation {
            kind,
            text,
            comment,
            color,
            page_label,
            page,
            rects,
            page_width,
            page_height,
        });
    }
    Ok(annotations)
}

fn parse_color(raw: Option<&str>) -> Option<u32> {
    let raw = raw?.trim().trim_start_matches('#');
    u32::from_str_radix(raw, 16).ok()
}

fn split_extension(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name.to_string(), String::new()),
    }
}
