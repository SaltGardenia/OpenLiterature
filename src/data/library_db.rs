use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OpenFlags, params};

use crate::data::{
    meta,
    model::{
        Attachment, Collection, Creator, Item, Library, LibrarySource, Note, humanize_field,
        strip_html, truncate_chars,
    },
};

const LIBRARY_DB: &str = "library.sqlite";

pub fn load(database: &Path) -> Result<Library> {
    if !database.is_file() {
        return Err(anyhow!(
            "library database not found at {}",
            database.display()
        ));
    }
    let data_dir = database.parent().unwrap_or_else(|| Path::new("."));

    match load_once(database, data_dir) {
        Ok(library) => Ok(library),
        Err(first_error) => {
            // The database may be held open in WAL mode by another process. A
            // read-only connection usually works, but if a writer holds an
            // exclusive lock we take a consistent-enough snapshot and query it.
            let temp = tempfile::tempdir().context("creating a temporary database copy")?;
            let file_name = database
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(LIBRARY_DB);
            for suffix in ["", "-wal", "-shm"] {
                let source = PathBuf::from(format!("{}{suffix}", database.display()));
                if source.is_file() {
                    let target = temp.path().join(format!("{file_name}{suffix}"));
                    fs::copy(&source, target)
                        .with_context(|| format!("copying {}", source.display()))?;
                }
            }
            let copied = temp.path().join(file_name);
            load_once(&copied, data_dir)
                .map(|mut library| {
                    if let LibrarySource::Local {
                        database: source_database,
                        ..
                    } = &mut library.source
                    {
                        *source_database = database.to_path_buf();
                    }
                    library
                })
                .map_err(|second_error| {
                    anyhow!(
                        "could not read the library database ({first_error}); the snapshot copy also failed ({second_error})"
                    )
                })
        }
    }
}

fn load_once(database: &Path, data_dir: &Path) -> Result<Library> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(database, flags)
        .with_context(|| format!("opening {} read-only", database.display()))?;
    connection.busy_timeout(Duration::from_millis(900))?;
    let _ = connection.execute_batch("PRAGMA query_only = ON;");

    let has_deleted_items = table_exists(&connection, "deletedItems");
    let deleted_clause = if has_deleted_items {
        "AND i.itemID NOT IN (SELECT itemID FROM deletedItems)"
    } else {
        ""
    };

    let items_sql = format!(
        "SELECT i.itemID, i.key, it.typeName, i.dateAdded, i.dateModified
         FROM items i
         JOIN itemTypes it ON it.itemTypeID = i.itemTypeID
         WHERE it.typeName NOT IN ('attachment', 'note', 'annotation')
         {deleted_clause}
         ORDER BY i.dateAdded DESC"
    );

    let mut items: HashMap<i64, Item> = HashMap::new();
    {
        let mut statement = connection.prepare(&items_sql)?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            ))
        })?;
        for row in rows {
            let (id, key, item_type, date_added, date_modified) = row?;
            items.insert(
                id,
                Item {
                    id,
                    key,
                    item_type,
                    date_added,
                    date_modified,
                    ..Item::default()
                },
            );
        }
    }

    let mut fields: HashMap<i64, HashMap<String, String>> = HashMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT id.itemID, f.fieldName, v.value
             FROM itemData id
             JOIN fields f ON f.fieldID = id.fieldID
             JOIN itemDataValues v ON v.valueID = id.valueID",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (item_id, field_name, value) = row?;
            if items.contains_key(&item_id) {
                fields.entry(item_id).or_default().insert(field_name, value);
            }
        }
    }

    let mut creators: HashMap<i64, Vec<Creator>> = HashMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT ic.itemID, c.firstName, c.lastName, c.fieldMode, ct.creatorType
             FROM itemCreators ic
             JOIN creators c ON c.creatorID = ic.creatorID
             JOIN creatorTypes ct ON ct.creatorTypeID = ic.creatorTypeID
             ORDER BY ic.itemID, ic.orderIndex",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                row.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (item_id, first_name, last_name, field_mode, creator_type) = row?;
            if items.contains_key(&item_id) {
                creators.entry(item_id).or_default().push(Creator {
                    first_name,
                    last_name,
                    creator_type,
                    field_mode,
                });
            }
        }
    }

    let mut item_tags: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT it.itemID, t.name
             FROM itemTags it
             JOIN tags t ON t.tagID = it.tagID
             ORDER BY it.itemID, t.name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (item_id, tag) = row?;
            if items.contains_key(&item_id) {
                item_tags.entry(item_id).or_default().push(tag);
            }
        }
    }

    let mut collections: Vec<Collection> = Vec::new();
    {
        let mut statement = connection.prepare(
            "SELECT collectionID, collectionName, parentCollectionID, key FROM collections",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Collection {
                id: row.get(0)?,
                name: row.get(1)?,
                parent: row.get(2)?,
                key: row.get(3)?,
            })
        })?;
        for row in rows {
            collections.push(row?);
        }
    }

    let mut item_collections: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut statement =
            connection.prepare("SELECT collectionID, itemID FROM collectionItems")?;
        let rows =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        for row in rows {
            let (collection_id, item_id) = row?;
            if items.contains_key(&item_id) {
                item_collections
                    .entry(item_id)
                    .or_default()
                    .push(collection_id);
            }
        }
    }

    let mut attachments: HashMap<i64, Vec<Attachment>> = HashMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT ia.parentItemID, ia.itemID, ia.contentType, ia.path, ia.linkMode, i.key
             FROM itemAttachments ia
             JOIN items i ON i.itemID = ia.itemID
             WHERE ia.parentItemID IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?.unwrap_or(0),
                row.get::<_, String>(5)?,
            ))
        })?;
        for row in rows {
            let (parent_id, id, content_type, raw_path, link_mode, key) = row?;
            if !items.contains_key(&parent_id) {
                continue;
            }
            let path = resolve_attachment_path(data_dir, &key, raw_path.as_deref());
            let title = raw_path
                .as_deref()
                .and_then(|raw| raw.rsplit(['/', '\\']).next())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Attachment {id}"));
            attachments.entry(parent_id).or_default().push(Attachment {
                id,
                title,
                path,
                content_type,
                link_mode,
            });
        }
        for list in attachments.values_mut() {
            list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        }
    }

    let mut notes: HashMap<i64, Vec<Note>> = HashMap::new();
    if table_exists(&connection, "itemNotes") {
        let mut statement = connection.prepare(
            "SELECT itemID, parentItemID, note, title
             FROM itemNotes
             WHERE parentItemID IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        })?;
        for row in rows {
            let (id, parent_id, html, title) = row?;
            if !items.contains_key(&parent_id) {
                continue;
            }
            let text = strip_html(&html);
            let title = if title.trim().is_empty() {
                truncate_chars(text.lines().next().unwrap_or("Note"), 72)
            } else {
                title
            };
            notes.entry(parent_id).or_default().push(Note {
                id,
                title,
                text,
                html,
                path: None,
            });
        }
    }

    let pending_items: Vec<(i64, Item)> = items.drain().collect();
    let mut all_items: Vec<Item> = Vec::with_capacity(pending_items.len());
    for (id, mut item) in pending_items {
        if let Some(mut values) = fields.remove(&id) {
            item.title = values.remove("title").unwrap_or_default();
            item.abstract_note = values.remove("abstractNote").unwrap_or_default();
            item.date = values.remove("date").unwrap_or_default();
            item.volume = values.remove("volume").unwrap_or_default();
            item.issue = values.remove("issue").unwrap_or_default();
            item.pages = values.remove("pages").unwrap_or_default();
            item.doi = values.remove("DOI").unwrap_or_default();
            item.url = values.remove("url").unwrap_or_default();
            item.isbn = values.remove("ISBN").unwrap_or_default();
            item.issn = values.remove("ISSN").unwrap_or_default();
            item.publisher = values.remove("publisher").unwrap_or_default();
            item.language = values.remove("language").unwrap_or_default();
            item.publication = take_first(
                &mut values,
                &[
                    "publicationTitle",
                    "bookTitle",
                    "proceedingsTitle",
                    "websiteTitle",
                    "conferenceName",
                ],
            );
            item.extra = values
                .iter()
                .filter(|(key, value)| {
                    !value.trim().is_empty() && meta::extra_field_label(key).is_none()
                })
                .map(|(key, value)| (humanize_field(key), value.clone()))
                .collect();
            item.extra
                .sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
            item.metadata = values
                .into_iter()
                .filter(|(_, value)| !value.trim().is_empty())
                .collect::<BTreeMap<_, _>>();
        }
        item.creators = creators.remove(&id).unwrap_or_default();
        item.tags = item_tags.remove(&id).unwrap_or_default();
        item.collection_ids = item_collections.remove(&id).unwrap_or_default();
        item.collection_ids.sort_unstable();
        item.collection_ids.dedup();
        item.attachments = attachments.remove(&id).unwrap_or_default();
        item.notes = notes.remove(&id).unwrap_or_default();
        all_items.push(item.finish());
    }
    all_items.sort_by(|a, b| b.date_added.cmp(&a.date_added));

    let mut library = Library {
        items: all_items,
        collections,
        tags: Vec::new(),
        source: LibrarySource::Local {
            data_dir: data_dir.to_path_buf(),
            database: database.to_path_buf(),
        },
        stats: Default::default(),
    }
    .finish();
    attach_item_folders(&mut library);
    Ok(library)
}

fn take_first(values: &mut HashMap<String, String>, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = values.remove(*key) {
            if !value.trim().is_empty() {
                return value;
            }
        }
    }
    String::new()
}

fn resolve_attachment_path(data_dir: &Path, key: &str, raw: Option<&str>) -> Option<PathBuf> {
    let raw = raw?;
    if raw.trim().is_empty() {
        return None;
    }
    if let Some(relative) = raw.strip_prefix("storage:") {
        return Some(data_dir.join("storage").join(key).join(relative));
    }
    if let Some(relative) = raw.strip_prefix("attachments:") {
        return Some(data_dir.join(relative));
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(data_dir.join(path))
    }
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

/// Recreate rows for item folders that still have their metadata file. This
/// makes the folder layout recoverable if the index is ever deleted.
fn rebuild_index_from_folders(root: &Path) -> Result<()> {
    let items_dir = root.join("items");
    if !items_dir.is_dir() {
        return Ok(());
    }
    let mut folders: Vec<PathBuf> = fs::read_dir(&items_dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let metadata_path = folder.join("metadata.json");
        let Ok(text) = fs::read_to_string(&metadata_path) else {
            continue;
        };
        let Ok(metadata) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(key) = metadata.get("key").and_then(|value| value.as_str()) else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        if item_key_exists(root, key) {
            continue;
        }
        let creators = metadata
            .get("creators")
            .and_then(|value| value.as_array())
            .map(|creators| {
                creators
                    .iter()
                    .map(|creator| {
                        (
                            creator
                                .get("first")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            creator
                                .get("last")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default()
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tags = metadata
            .get("tags")
            .and_then(|value| value.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let pdf = metadata
            .get("pdf")
            .and_then(|value| value.as_str())
            .map(|name| format!("items/{key}/{name}"))
            .filter(|_| folder.join("paper.pdf").is_file());
        let extra_fields = metadata
            .get("fields")
            .and_then(|value| value.as_object())
            .map(|fields| {
                fields
                    .iter()
                    .filter_map(|(field_key, value)| {
                        value
                            .as_str()
                            .map(|value| (field_key.clone(), value.to_string()))
                    })
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        let record = NewItemRecord {
            key: key.to_string(),
            item_type: metadata
                .get("type")
                .and_then(|value| value.as_str())
                .unwrap_or("journalArticle")
                .to_string(),
            title: metadata
                .get("title")
                .and_then(|value| value.as_str())
                .unwrap_or("Untitled")
                .to_string(),
            creators,
            date: string_or_empty(&metadata, "date"),
            publication: string_or_empty(&metadata, "publication"),
            volume: string_or_empty(&metadata, "volume"),
            issue: string_or_empty(&metadata, "issue"),
            pages: string_or_empty(&metadata, "pages"),
            doi: string_or_empty(&metadata, "doi"),
            url: string_or_empty(&metadata, "url"),
            isbn: String::new(),
            issn: String::new(),
            publisher: string_or_empty(&metadata, "publisher"),
            language: String::new(),
            abstract_note: string_or_empty(&metadata, "abstract_note"),
            tags,
            metadata: extra_fields,
            pdf_relative_path: pdf,
        };
        add_item(root, &record)?;
    }
    Ok(())
}

fn string_or_empty(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string()
}

fn item_key_exists(root: &Path, key: &str) -> bool {
    let database = root.join(LIBRARY_DB);
    let Ok(connection) = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return false;
    };
    connection
        .query_row("SELECT 1 FROM items WHERE key = ?1", params![key], |_| {
            Ok(())
        })
        .is_ok()
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS itemTypes (
    itemTypeID INTEGER PRIMARY KEY,
    typeName TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS items (
    itemID INTEGER PRIMARY KEY,
    itemTypeID INTEGER NOT NULL,
    key TEXT NOT NULL UNIQUE,
    dateAdded TEXT NOT NULL DEFAULT '',
    dateModified TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS fields (
    fieldID INTEGER PRIMARY KEY,
    fieldName TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS itemDataValues (
    valueID INTEGER PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS itemData (
    itemID INTEGER NOT NULL,
    fieldID INTEGER NOT NULL,
    valueID INTEGER NOT NULL,
    PRIMARY KEY (itemID, fieldID)
);
CREATE TABLE IF NOT EXISTS creators (
    creatorID INTEGER PRIMARY KEY,
    firstName TEXT NOT NULL DEFAULT '',
    lastName TEXT NOT NULL DEFAULT '',
    fieldMode INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS creatorTypes (
    creatorTypeID INTEGER PRIMARY KEY,
    creatorType TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS itemCreators (
    itemID INTEGER NOT NULL,
    creatorID INTEGER NOT NULL,
    creatorTypeID INTEGER NOT NULL,
    orderIndex INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS tags (
    tagID INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS itemTags (
    itemID INTEGER NOT NULL,
    tagID INTEGER NOT NULL,
    type INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS collections (
    collectionID INTEGER PRIMARY KEY,
    collectionName TEXT NOT NULL,
    parentCollectionID INTEGER,
    key TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS collectionItems (
    collectionID INTEGER NOT NULL,
    itemID INTEGER NOT NULL,
    orderIndex INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS itemAttachments (
    itemID INTEGER PRIMARY KEY,
    parentItemID INTEGER,
    contentType TEXT,
    path TEXT,
    linkMode INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS itemNotes (
    itemID INTEGER PRIMARY KEY,
    parentItemID INTEGER,
    note TEXT,
    title TEXT
);
CREATE TABLE IF NOT EXISTS deletedItems (itemID INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// Everything needed to add one imported paper to the index.
pub struct NewItemRecord {
    pub key: String,
    pub item_type: String,
    pub title: String,
    pub creators: Vec<(String, String)>,
    pub date: String,
    pub publication: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub doi: String,
    pub url: String,
    pub isbn: String,
    pub issn: String,
    pub publisher: String,
    pub language: String,
    pub abstract_note: String,
    pub tags: Vec<String>,
    /// Additional Zotero fields keyed by field name.
    pub metadata: BTreeMap<String, String>,
    /// Path relative to the library root.
    pub pdf_relative_path: Option<String>,
}

/// Create the folder layout and an empty SQLite index if needed.
pub fn ensure_library(root: &Path) -> Result<Library> {
    fs::create_dir_all(root.join("items"))
        .with_context(|| format!("creating {}", root.join("items").display()))?;
    let database = root.join(LIBRARY_DB);
    let created = !database.is_file();
    if created {
        let connection = Connection::open(&database)
            .with_context(|| format!("creating {}", database.display()))?;
        connection.execute_batch(SCHEMA)?;
        connection.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('schema', '1')",
            [],
        )?;
        connection.execute(
            "INSERT OR IGNORE INTO creatorTypes (creatorType) VALUES ('author')",
            [],
        )?;
        for (index, name) in meta::ITEM_TYPES.iter().enumerate() {
            connection.execute(
                "INSERT OR IGNORE INTO itemTypes (itemTypeID, typeName) VALUES (?1, ?2)",
                params![index as i64 + 1, name],
            )?;
        }
    }
    if created {
        rebuild_index_from_folders(root)?;
    }
    load(&database)
}

pub fn create_manual_item(root: &Path, title: &str) -> Result<(String, PathBuf)> {
    let title = title.trim();
    if title.is_empty() {
        return Err(anyhow!("a title is required"));
    }
    ensure_library(root)?;

    let items_dir = root.join("items");
    let base = manual_folder_key(title);
    let mut key = base.clone();
    let mut counter = 2;
    while items_dir.join(&key).exists() {
        key = format!("{base}-{counter}");
        counter += 1;
    }

    let folder = items_dir.join(&key);
    fs::create_dir_all(folder.join("images"))
        .with_context(|| format!("creating {}", folder.display()))?;
    let today = current_date_string();
    let notes = format!("# {title}\n\n## 摘要\n\n\n\n## 笔记\n\n- [ ] \n\n## 标签\n\n");
    let note_path = folder.join("notes.md");
    fs::write(&note_path, notes).with_context(|| format!("writing {}", note_path.display()))?;
    let metadata = serde_json::json!({
        "key": key,
        "type": "manuscript",
        "title": title,
        "creators": [],
        "date": today.clone(),
        "publication": "",
        "volume": "",
        "issue": "",
        "pages": "",
        "doi": "",
        "url": "",
        "publisher": "",
        "abstract_note": "",
        "tags": [],
        "notes": "notes.md",
        "pdf": null,
    });
    fs::write(
        folder.join("metadata.json"),
        serde_json::to_string_pretty(&metadata)?,
    )
    .with_context(|| format!("writing metadata for {key}"))?;

    let record = NewItemRecord {
        key: key.clone(),
        item_type: "manuscript".to_string(),
        title: title.to_string(),
        creators: Vec::new(),
        date: today,
        publication: String::new(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: String::new(),
        url: String::new(),
        isbn: String::new(),
        issn: String::new(),
        publisher: String::new(),
        language: String::new(),
        abstract_note: String::new(),
        tags: Vec::new(),
        metadata: std::collections::BTreeMap::new(),
        pdf_relative_path: None,
    };
    add_item(root, &record)?;
    Ok((key, folder))
}

pub(crate) fn current_date_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

fn manual_folder_key(title: &str) -> String {
    let mut key = String::with_capacity(title.len());
    let mut last_dash = true;
    for ch in title.chars() {
        if ch.is_alphanumeric() || ch == '_' || (ch == '-' && !last_dash) {
            key.push(ch);
            last_dash = ch == '-';
        } else if !last_dash {
            key.push('-');
            last_dash = true;
        }
    }
    let key = key.trim_matches('-').trim();
    let mut key: String = key.chars().take(64).collect();
    if key.is_empty() {
        key = "item".to_string();
    }
    let upper = key.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "LPT1"
            | "LPT2"
            | "LPT3"
    ) {
        key = format!("item-{key}");
    }
    key
}

pub fn add_item(root: &Path, record: &NewItemRecord) -> Result<i64> {
    let database = root.join(LIBRARY_DB);
    let mut connection = Connection::open(&database)
        .with_context(|| format!("opening {} for writing", database.display()))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;

    let type_id = field_or_insert(
        &transaction,
        "itemTypes",
        "itemTypeID",
        "typeName",
        &record.item_type,
    )?;
    let date_added = if record.date.is_empty() {
        "1970-01-01 00:00:00".to_string()
    } else {
        format!("{} 00:00:00", record.date)
    };
    transaction.execute(
        "INSERT INTO items (itemTypeID, key, dateAdded, dateModified) VALUES (?1, ?2, ?3, ?3)",
        params![type_id, record.key, date_added],
    )?;
    let item_id = transaction.last_insert_rowid();

    let fields: [(&str, &str); 13] = [
        ("title", &record.title),
        ("abstractNote", &record.abstract_note),
        ("date", &record.date),
        ("publicationTitle", &record.publication),
        ("volume", &record.volume),
        ("issue", &record.issue),
        ("pages", &record.pages),
        ("DOI", &record.doi),
        ("url", &record.url),
        ("ISBN", &record.isbn),
        ("ISSN", &record.issn),
        ("publisher", &record.publisher),
        ("language", &record.language),
    ];
    for (name, value) in fields {
        if value.trim().is_empty() {
            continue;
        }
        let field_id = field_or_insert(&transaction, "fields", "fieldID", "fieldName", name)?;
        transaction.execute(
            "INSERT INTO itemDataValues (value) VALUES (?1)",
            params![value],
        )?;
        let value_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT OR REPLACE INTO itemData (itemID, fieldID, valueID) VALUES (?1, ?2, ?3)",
            params![item_id, field_id, value_id],
        )?;
    }
    for (name, value) in &record.metadata {
        if value.trim().is_empty() {
            continue;
        }
        let field_id = field_or_insert(&transaction, "fields", "fieldID", "fieldName", name)?;
        transaction.execute(
            "INSERT INTO itemDataValues (value) VALUES (?1)",
            params![value],
        )?;
        let value_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT OR REPLACE INTO itemData (itemID, fieldID, valueID) VALUES (?1, ?2, ?3)",
            params![item_id, field_id, value_id],
        )?;
    }

    let author_type: i64 = transaction.query_row(
        "SELECT creatorTypeID FROM creatorTypes WHERE creatorType = 'author'",
        [],
        |row| row.get(0),
    )?;
    for (order, (first, last)) in record.creators.iter().enumerate() {
        transaction.execute(
            "INSERT INTO creators (firstName, lastName, fieldMode) VALUES (?1, ?2, 0)",
            params![first, last],
        )?;
        let creator_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT INTO itemCreators (itemID, creatorID, creatorTypeID, orderIndex) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, creator_id, author_type, order as i64],
        )?;
    }

    for tag in &record.tags {
        if tag.trim().is_empty() {
            continue;
        }
        transaction.execute(
            "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
            params![tag],
        )?;
        let tag_id: i64 = transaction.query_row(
            "SELECT tagID FROM tags WHERE name = ?1",
            params![tag],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO itemTags (itemID, tagID, type) VALUES (?1, ?2, 0)",
            params![item_id, tag_id],
        )?;
    }

    if let Some(relative) = &record.pdf_relative_path {
        let attachment_type = field_or_insert(
            &transaction,
            "itemTypes",
            "itemTypeID",
            "typeName",
            "attachment",
        )?;
        let attachment_key = format!("{}-pdf", record.key);
        transaction.execute(
            "INSERT INTO items (itemTypeID, key, dateAdded, dateModified) VALUES (?1, ?2, ?3, ?3)",
            params![attachment_type, attachment_key, date_added],
        )?;
        let attachment_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT INTO itemAttachments (itemID, parentItemID, contentType, path, linkMode) VALUES (?1, ?2, 'application/pdf', ?3, 0)",
            params![attachment_id, item_id, relative],
        )?;
    }

    transaction.commit()?;
    drop(connection);
    Ok(item_id)
}

fn field_or_insert(
    transaction: &rusqlite::Transaction<'_>,
    table: &str,
    id_column: &str,
    name_column: &str,
    value: &str,
) -> Result<i64> {
    if let Ok(id) = transaction.query_row(
        &format!("SELECT {id_column} FROM {table} WHERE {name_column} = ?1"),
        params![value],
        |row| row.get(0),
    ) {
        return Ok(id);
    }
    transaction.execute(
        &format!("INSERT INTO {table} ({name_column}) VALUES (?1)"),
        params![value],
    )?;
    Ok(transaction.last_insert_rowid())
}

/// Editable metadata for an existing item.
#[derive(Clone, Debug, Default)]
pub struct ItemFields {
    pub item_type: String,
    pub title: String,
    pub creators: Vec<(String, String)>,
    pub date: String,
    pub publication: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub doi: String,
    pub url: String,
    pub isbn: String,
    pub issn: String,
    pub publisher: String,
    pub language: String,
    pub abstract_note: String,
    pub tags: Vec<String>,
    /// Additional Zotero fields keyed by field name.
    pub metadata: BTreeMap<String, String>,
}

impl ItemFields {
    pub fn from_item(item: &Item) -> Self {
        Self {
            item_type: item.item_type.clone(),
            title: item.title.clone(),
            creators: item
                .creators
                .iter()
                .map(|creator| (creator.first_name.clone(), creator.last_name.clone()))
                .collect(),
            date: item.date.clone(),
            publication: item.publication.clone(),
            volume: item.volume.clone(),
            issue: item.issue.clone(),
            pages: item.pages.clone(),
            doi: item.doi.clone(),
            url: item.url.clone(),
            isbn: item.isbn.clone(),
            issn: item.issn.clone(),
            publisher: item.publisher.clone(),
            language: item.language.clone(),
            abstract_note: item.abstract_note.clone(),
            tags: item.tags.clone(),
            metadata: item.metadata.clone(),
        }
    }
}

/// Rewrite an item's metadata both in the SQLite index and in metadata.json.
pub fn update_item(root: &Path, item_id: i64, key: &str, fields: &ItemFields) -> Result<()> {
    let database = root.join(LIBRARY_DB);
    let mut connection = Connection::open(&database)
        .with_context(|| format!("opening {} for writing", database.display()))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;

    let type_id = field_or_insert(
        &transaction,
        "itemTypes",
        "itemTypeID",
        "typeName",
        &fields.item_type,
    )?;
    transaction.execute(
        "UPDATE items SET itemTypeID = ?1, dateModified = datetime('now') WHERE itemID = ?2",
        params![type_id, item_id],
    )?;

    transaction.execute("DELETE FROM itemData WHERE itemID = ?1", params![item_id])?;
    let values: [(&str, &str); 13] = [
        ("title", &fields.title),
        ("abstractNote", &fields.abstract_note),
        ("date", &fields.date),
        ("publicationTitle", &fields.publication),
        ("volume", &fields.volume),
        ("issue", &fields.issue),
        ("pages", &fields.pages),
        ("DOI", &fields.doi),
        ("url", &fields.url),
        ("ISBN", &fields.isbn),
        ("ISSN", &fields.issn),
        ("publisher", &fields.publisher),
        ("language", &fields.language),
    ];
    for (name, value) in values {
        if value.trim().is_empty() {
            continue;
        }
        let field_id = field_or_insert(&transaction, "fields", "fieldID", "fieldName", name)?;
        transaction.execute(
            "INSERT INTO itemDataValues (value) VALUES (?1)",
            params![value],
        )?;
        let value_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT OR REPLACE INTO itemData (itemID, fieldID, valueID) VALUES (?1, ?2, ?3)",
            params![item_id, field_id, value_id],
        )?;
    }
    for (name, value) in &fields.metadata {
        if value.trim().is_empty() {
            continue;
        }
        let field_id = field_or_insert(&transaction, "fields", "fieldID", "fieldName", name)?;
        transaction.execute(
            "INSERT INTO itemDataValues (value) VALUES (?1)",
            params![value],
        )?;
        let value_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT OR REPLACE INTO itemData (itemID, fieldID, valueID) VALUES (?1, ?2, ?3)",
            params![item_id, field_id, value_id],
        )?;
    }

    transaction.execute(
        "DELETE FROM itemCreators WHERE itemID = ?1",
        params![item_id],
    )?;
    let author_type: i64 = transaction.query_row(
        "SELECT creatorTypeID FROM creatorTypes WHERE creatorType = 'author'",
        [],
        |row| row.get(0),
    )?;
    for (order, (first, last)) in fields.creators.iter().enumerate() {
        transaction.execute(
            "INSERT INTO creators (firstName, lastName, fieldMode) VALUES (?1, ?2, 0)",
            params![first, last],
        )?;
        let creator_id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT INTO itemCreators (itemID, creatorID, creatorTypeID, orderIndex) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, creator_id, author_type, order as i64],
        )?;
    }

    transaction.execute("DELETE FROM itemTags WHERE itemID = ?1", params![item_id])?;
    for tag in &fields.tags {
        if tag.trim().is_empty() {
            continue;
        }
        transaction.execute(
            "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
            params![tag],
        )?;
        let tag_id: i64 = transaction.query_row(
            "SELECT tagID FROM tags WHERE name = ?1",
            params![tag],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO itemTags (itemID, tagID, type) VALUES (?1, ?2, 0)",
            params![item_id, tag_id],
        )?;
    }
    transaction.commit()?;
    drop(connection);

    write_item_metadata(root, key, fields)
}

fn write_item_metadata(root: &Path, key: &str, fields: &ItemFields) -> Result<()> {
    let folder = root.join("items").join(key);
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let path = folder.join("metadata.json");
    let mut metadata: serde_json::Value = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !metadata.is_object() {
        metadata = serde_json::json!({});
    }
    if let Some(object) = metadata.as_object_mut() {
        object.insert("key".into(), key.into());
        object.insert("type".into(), fields.item_type.clone().into());
        object.insert("title".into(), fields.title.clone().into());
        object.insert(
            "creators".into(),
            serde_json::json!(
                fields
                    .creators
                    .iter()
                    .map(|(first, last)| serde_json::json!({ "first": first, "last": last }))
                    .collect::<Vec<_>>()
            ),
        );
        object.insert("date".into(), fields.date.clone().into());
        object.insert("publication".into(), fields.publication.clone().into());
        object.insert("volume".into(), fields.volume.clone().into());
        object.insert("issue".into(), fields.issue.clone().into());
        object.insert("pages".into(), fields.pages.clone().into());
        object.insert("doi".into(), fields.doi.clone().into());
        object.insert("url".into(), fields.url.clone().into());
        object.insert("isbn".into(), fields.isbn.clone().into());
        object.insert("issn".into(), fields.issn.clone().into());
        object.insert("publisher".into(), fields.publisher.clone().into());
        object.insert("language".into(), fields.language.clone().into());
        object.insert("abstract_note".into(), fields.abstract_note.clone().into());
        object.insert("tags".into(), serde_json::json!(fields.tags));
        object.insert(
            "fields".into(),
            serde_json::to_value(&fields.metadata).unwrap_or_default(),
        );
        object.entry("notes").or_insert_with(|| "notes.md".into());
        object.entry("pdf").or_insert(serde_json::Value::Null);
    }
    fs::write(&path, serde_json::to_string_pretty(&metadata)?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Delete an item's index rows and its on-disk folder.
pub fn remove_item(root: &Path, item_id: i64, key: &str) -> Result<()> {
    let database = root.join(LIBRARY_DB);
    if database.is_file() {
        let mut connection = Connection::open(&database)
            .with_context(|| format!("opening {} for writing", database.display()))?;
        connection.execute_batch(SCHEMA)?;
        let transaction = connection.transaction()?;
        let mut attachment_ids: Vec<i64> = Vec::new();
        {
            let mut statement = transaction
                .prepare("SELECT itemID FROM itemAttachments WHERE parentItemID = ?1")?;
            let rows = statement.query_map(params![item_id], |row| row.get(0))?;
            for row in rows {
                attachment_ids.push(row?);
            }
        }
        for attachment_id in attachment_ids {
            for table in ["itemData", "itemCreators", "itemTags"] {
                transaction.execute(
                    &format!("DELETE FROM {table} WHERE itemID = ?1"),
                    params![attachment_id],
                )?;
            }
            transaction.execute(
                "DELETE FROM itemAttachments WHERE itemID = ?1",
                params![attachment_id],
            )?;
            transaction.execute(
                "DELETE FROM items WHERE itemID = ?1",
                params![attachment_id],
            )?;
        }
        for table in ["itemData", "itemCreators", "itemTags"] {
            transaction.execute(
                &format!("DELETE FROM {table} WHERE itemID = ?1"),
                params![item_id],
            )?;
        }
        transaction.execute(
            "DELETE FROM itemAttachments WHERE parentItemID = ?1",
            params![item_id],
        )?;
        transaction.execute("DELETE FROM items WHERE itemID = ?1", params![item_id])?;
        transaction.commit()?;
    }
    let folder = root.join("items").join(key);
    if folder.is_dir() {
        fs::remove_dir_all(&folder).with_context(|| format!("removing {}", folder.display()))?;
    }
    Ok(())
}

/// Rename an item key in the index so a renamed folder stays attached.
pub fn rename_item_key(root: &Path, old_key: &str, new_key: &str) -> Result<()> {
    if old_key == new_key {
        return Ok(());
    }
    let database = root.join(LIBRARY_DB);
    if database.is_file() {
        let mut connection = Connection::open(&database)
            .with_context(|| format!("opening {} for writing", database.display()))?;
        connection.execute_batch(SCHEMA)?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "UPDATE items SET key = ?1 WHERE key = ?2",
            params![new_key, old_key],
        )?;
        let old_attachment_key = format!("{old_key}-pdf");
        let new_attachment_key = format!("{new_key}-pdf");
        transaction.execute(
            "UPDATE items SET key = ?1 WHERE key = ?2",
            params![new_attachment_key, old_attachment_key],
        )?;
        let old_prefix = format!("items/{old_key}/");
        let new_prefix = format!("items/{new_key}/");
        transaction.execute(
            "UPDATE itemAttachments SET path = ?1 || substr(path, ?2) WHERE path LIKE ?3",
            params![
                new_prefix,
                old_prefix.len() as i64 + 1,
                format!("{old_prefix}%")
            ],
        )?;
        transaction.commit()?;
    }
    let metadata_path = root.join("items").join(new_key).join("metadata.json");
    if let Ok(text) = fs::read_to_string(&metadata_path) {
        if let Ok(mut metadata) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(object) = metadata.as_object_mut() {
                object.insert("key".into(), new_key.into());
                fs::write(&metadata_path, serde_json::to_string_pretty(&metadata)?)?;
            }
        }
    }
    Ok(())
}

/// Drop the index row for a file removed from an item folder.
pub fn remove_file_record(root: &Path, key: &str, relative: &str) -> Result<()> {
    let database = root.join(LIBRARY_DB);
    if !database.is_file() {
        return Ok(());
    }
    let mut connection = Connection::open(&database)
        .with_context(|| format!("opening {} for writing", database.display()))?;
    connection.execute_batch(SCHEMA)?;
    let stored = format!("items/{key}/{}", relative.replace('\\', "/"));
    connection.execute(
        "DELETE FROM itemAttachments WHERE path = ?1",
        params![stored],
    )?;
    Ok(())
}

/// Attach on-disk notes and arbitrary files from each item's folder.
pub fn attach_item_folders(library: &mut Library) {
    let LibrarySource::Local { data_dir, .. } = &library.source else {
        return;
    };
    let root = data_dir.clone();
    for item in &mut library.items {
        item.folder = root.join("items").join(&item.key);
        if !item.folder.is_dir() {
            continue;
        }
        let note_path = item.folder.join("notes.md");
        if note_path.is_file() {
            if let Ok(text) = fs::read_to_string(&note_path) {
                item.note_path = Some(note_path.clone());
                item.notes = vec![Note {
                    id: -1,
                    title: "notes.md".to_string(),
                    text,
                    html: String::new(),
                    path: Some(note_path),
                }];
            }
        }

        let mut seen: std::collections::HashSet<PathBuf> = item
            .attachments
            .iter()
            .filter_map(|attachment| attachment.path.as_ref())
            .filter_map(|path| fs::canonicalize(path).ok())
            .collect();
        let mut extra = Vec::new();
        collect_files(&item.folder, &item.folder, 0, &mut extra);
        for path in extra {
            if path.file_name().and_then(|name| name.to_str()) == Some("notes.md")
                || path.file_name().and_then(|name| name.to_str()) == Some("metadata.json")
            {
                continue;
            }
            let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(canonical) {
                continue;
            }
            let relative = path
                .strip_prefix(&item.folder)
                .unwrap_or(&path)
                .display()
                .to_string();
            extra_attachment(item, &relative, path);
        }
        item.attachments.sort_by(|a, b| {
            let pdf_a = a.content_type.contains("pdf");
            let pdf_b = b.content_type.contains("pdf");
            pdf_b.cmp(&pdf_a).then_with(|| a.title.cmp(&b.title))
        });
    }
}

fn collect_files(root: &Path, directory: &Path, depth: usize, output: &mut Vec<PathBuf>) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('.'))
            {
                continue;
            }
            collect_files(root, &path, depth + 1, output);
        } else if path.is_file() {
            output.push(path);
        }
    }
}

fn extra_attachment(item: &mut Item, relative: &str, path: PathBuf) {
    let content_type = guess_content_type(&path);
    let id = -((item.attachments.len() as i64) + 1);
    item.attachments.push(Attachment {
        id,
        title: relative.to_string(),
        path: Some(path),
        content_type,
        link_mode: 0,
    });
}

fn guess_content_type(path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match extension.as_str() {
        "pdf" => "application/pdf",
        "md" | "markdown" => "text/markdown",
        "txt" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "tex" => "application/x-tex",
        "bib" => "text/x-bibtex",
        _ => "application/octet-stream",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn loads_a_minimal_library() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join(LIBRARY_DB);
        let connection = Connection::open(&database).unwrap();
        connection
            .execute_batch(
                r#"
                CREATE TABLE itemTypes (itemTypeID INTEGER PRIMARY KEY, typeName TEXT);
                CREATE TABLE items (
                    itemID INTEGER PRIMARY KEY,
                    key TEXT,
                    itemTypeID INTEGER,
                    dateAdded TEXT,
                    dateModified TEXT
                );
                CREATE TABLE deletedItems (itemID INTEGER PRIMARY KEY);
                CREATE TABLE itemData (itemID INTEGER, fieldID INTEGER, valueID INTEGER);
                CREATE TABLE fields (fieldID INTEGER PRIMARY KEY, fieldName TEXT);
                CREATE TABLE itemDataValues (valueID INTEGER PRIMARY KEY, value TEXT);
                CREATE TABLE creators (
                    creatorID INTEGER PRIMARY KEY,
                    firstName TEXT,
                    lastName TEXT,
                    fieldMode INTEGER
                );
                CREATE TABLE creatorTypes (creatorTypeID INTEGER PRIMARY KEY, creatorType TEXT);
                CREATE TABLE itemCreators (
                    itemID INTEGER,
                    creatorID INTEGER,
                    creatorTypeID INTEGER,
                    orderIndex INTEGER
                );
                CREATE TABLE tags (tagID INTEGER PRIMARY KEY, name TEXT);
                CREATE TABLE itemTags (itemID INTEGER, tagID INTEGER);
                CREATE TABLE collections (
                    collectionID INTEGER PRIMARY KEY,
                    collectionName TEXT,
                    parentCollectionID INTEGER,
                    key TEXT
                );
                CREATE TABLE collectionItems (collectionID INTEGER, itemID INTEGER);
                CREATE TABLE itemAttachments (
                    itemID INTEGER PRIMARY KEY,
                    parentItemID INTEGER,
                    contentType TEXT,
                    path TEXT,
                    linkMode INTEGER
                );
                CREATE TABLE itemNotes (
                    itemID INTEGER PRIMARY KEY,
                    parentItemID INTEGER,
                    note TEXT,
                    title TEXT
                );

                INSERT INTO itemTypes VALUES (1, 'journalArticle'), (2, 'attachment'), (3, 'note');
                INSERT INTO items VALUES
                    (1, 'PAPER01', 1, '2026-01-02 03:04:05', '2026-01-02 03:04:05'),
                    (2, 'ATTACH1', 2, '2026-01-02 03:04:05', '2026-01-02 03:04:05'),
                    (3, 'TRASHED', 1, '2025-01-01 00:00:00', '2025-01-01 00:00:00'),
                    (5, 'NOTE001', 3, '2026-01-02 03:04:05', '2026-01-02 03:04:05');
                INSERT INTO deletedItems VALUES (3);
                INSERT INTO fields VALUES
                    (1, 'title'), (2, 'date'), (3, 'publicationTitle'),
                    (4, 'volume'), (5, 'DOI');
                INSERT INTO itemDataValues VALUES
                    (1, 'A Test Paper'), (2, '2021-04-05'), (3, 'Journal of Tests'),
                    (4, '12'), (5, '10.1234/test');
                INSERT INTO itemData VALUES (1, 1, 1), (1, 2, 2), (1, 3, 3), (1, 4, 4), (1, 5, 5);
                INSERT INTO creators VALUES (1, 'Ada', 'Lovelace', 0);
                INSERT INTO creatorTypes VALUES (1, 'author');
                INSERT INTO itemCreators VALUES (1, 1, 1, 0);
                INSERT INTO tags VALUES (1, 'testing');
                INSERT INTO itemTags VALUES (1, 1);
                INSERT INTO collections VALUES (1, 'Reading List', NULL, 'COLL001');
                INSERT INTO collectionItems VALUES (1, 1);
                INSERT INTO itemAttachments VALUES (2, 1, 'application/pdf', 'storage:paper.pdf', 0);
                INSERT INTO itemNotes VALUES (5, 1, '<p>Hello <b>note</b></p>', 'My note');
                "#,
            )
            .unwrap();
        drop(connection);

        let library = load(&database).unwrap();
        assert_eq!(library.items.len(), 1);
        assert_eq!(library.stats.items, 1);
        let item = &library.items[0];
        assert_eq!(item.title, "A Test Paper");
        assert_eq!(item.year, Some(2021));
        assert_eq!(item.creators[0].display_name(), "Ada Lovelace");
        assert_eq!(item.tags, vec!["testing".to_string()]);
        assert_eq!(item.attachments.len(), 1);
        assert_eq!(item.attachments[0].kind_label(), "PDF");
        assert!(
            item.attachments[0]
                .path
                .as_ref()
                .unwrap()
                .ends_with(Path::new("storage").join("ATTACH1").join("paper.pdf"))
        );
        assert_eq!(item.notes.len(), 1);
        assert_eq!(item.notes[0].text, "Hello note");
        assert_eq!(library.collections.len(), 1);
        assert_eq!(library.collection_rows()[0].count, 1);
    }

    #[test]
    fn creates_item_folders_and_reads_markdown_notes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let key = "lovelace-2020-notes";
        let folder = root.join("items").join(key);
        fs::create_dir_all(folder.join("images")).unwrap();
        fs::write(
            folder.join("paper.pdf"),
            b"%PDF-1.4
%%EOF
",
        )
        .unwrap();
        fs::write(
            folder.join("notes.md"),
            "# Note

Hello **world**",
        )
        .unwrap();
        fs::create_dir_all(folder.join(".preview")).unwrap();
        fs::write(folder.join(".preview/page-1.png"), b"png").unwrap();
        fs::write(
            folder.join("metadata.json"),
            serde_json::json!({
                "key": key,
                "type": "journalArticle",
                "title": "Notes in a folder",
                "creators": [{"first": "Ada", "last": "Lovelace"}],
                "date": "2020-01-01",
                "publication": "Testing",
                "pdf": "paper.pdf",
            })
            .to_string(),
        )
        .unwrap();
        let record = NewItemRecord {
            key: key.to_string(),
            item_type: "journalArticle".to_string(),
            title: "Notes in a folder".to_string(),
            creators: vec![("Ada".to_string(), "Lovelace".to_string())],
            date: "2020-01-01".to_string(),
            publication: "Testing".to_string(),
            volume: String::new(),
            issue: String::new(),
            pages: String::new(),
            doi: String::new(),
            url: String::new(),
            isbn: String::new(),
            issn: String::new(),
            publisher: String::new(),
            language: String::new(),
            abstract_note: String::new(),
            tags: vec!["folder".to_string()],
            metadata: [("place".to_string(), "London".to_string())]
                .into_iter()
                .collect(),
            pdf_relative_path: Some(format!("items/{key}/paper.pdf")),
        };
        add_item(&root, &record).unwrap();
        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library.items.iter().find(|item| item.key == key).unwrap();
        assert_eq!(item.folder, folder);
        assert_eq!(
            item.metadata.get("place").map(String::as_str),
            Some("London")
        );
        assert_eq!(
            item.note_path.as_deref(),
            Some(folder.join("notes.md").as_path())
        );
        assert!(item.notes[0].text.contains("Hello"));
        assert!(
            item.attachments
                .iter()
                .any(|attachment| attachment.title == "paper.pdf")
        );
        assert!(
            item.attachments
                .iter()
                .all(|attachment| !attachment.title.contains(".preview"))
        );

        fs::remove_file(root.join(LIBRARY_DB)).unwrap();
        let rebuilt = ensure_library(&root).unwrap();
        assert!(
            rebuilt
                .items
                .iter()
                .any(|item| item.key == key && item.title == "Notes in a folder")
        );
    }
}
