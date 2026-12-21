use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OpenFlags, params};

use crate::data::model::{
    Attachment, Collection, Creator, Item, Library, LibrarySource, Note, humanize_field,
    strip_html, truncate_chars,
};

const ZOTERO_DB: &str = "zotero.sqlite";

/// Find a Zotero data directory. An explicit path wins; then the
/// `ZOTERO_DATA_DIR` environment variable, then the standard locations and the
/// `dataDir` preference in any local Zotero profile.
pub fn locate(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return resolve_data_dir(path);
    }

    if let Ok(value) = std::env::var("ZOTERO_DATA_DIR") {
        if let Some(path) = resolve_data_dir(Path::new(&value)) {
            return Some(path);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("Zotero"));
        candidates.push(home.join("Documents").join("Zotero"));
        candidates.push(home.join("OneDrive").join("Zotero"));
    }

    if let Some(config) = dirs::config_dir() {
        let profiles = config.join("Zotero").join("Zotero").join("Profiles");
        if let Ok(entries) = fs::read_dir(&profiles) {
            for entry in entries.flatten() {
                let prefs = entry.path().join("prefs.js");
                if let Some(path) = prefs_data_dir(&prefs) {
                    candidates.push(path);
                }
            }
        }
    }

    candidates
        .into_iter()
        .find(|path| path.join(ZOTERO_DB).is_file())
}

fn resolve_data_dir(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        if path.file_name().and_then(|name| name.to_str()) == Some(ZOTERO_DB) {
            return path.parent().map(Path::to_path_buf);
        }
        return None;
    }
    if path.join(ZOTERO_DB).is_file() {
        Some(path.to_path_buf())
    } else {
        None
    }
}

fn prefs_data_dir(prefs: &Path) -> Option<PathBuf> {
    let contents = fs::read_to_string(prefs).ok()?;
    for line in contents.lines() {
        if !line.contains("extensions.zotero.dataDir") {
            continue;
        }
        let (_, rest) = line.split_once(',')?;
        let rest = rest.trim();
        let rest = rest.strip_prefix('"')?;
        let end = rest.rfind("\");").or_else(|| rest.rfind("\")"))?;
        let encoded = &rest[..end];
        let decoded = encoded.replace("\\\\", "\\").replace("\\\"", "\"");
        let candidate = PathBuf::from(decoded);
        if candidate.join(ZOTERO_DB).is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn load(data_dir: &Path) -> Result<Library> {
    let database = data_dir.join(ZOTERO_DB);
    if !database.is_file() {
        return Err(anyhow!(
            "Zotero database not found at {}",
            database.display()
        ));
    }

    match load_once(&database, data_dir) {
        Ok(library) => Ok(library),
        Err(first_error) => {
            // Zotero keeps the database open in WAL mode. A read-only
            // connection usually works, but if a writer holds an exclusive
            // lock we take a consistent-enough snapshot and query that.
            let temp = tempfile::tempdir().context("creating a temporary database copy")?;
            for suffix in ["", "-wal", "-shm"] {
                let source = PathBuf::from(format!("{}{suffix}", database.display()));
                if source.is_file() {
                    let file_name = format!("{ZOTERO_DB}{suffix}");
                    fs::copy(&source, temp.path().join(file_name))
                        .with_context(|| format!("copying {}", source.display()))?;
                }
            }
            let copied = temp.path().join(ZOTERO_DB);
            load_once(&copied, data_dir)
                .map(|mut library| {
                    if let LibrarySource::Zotero {
                        database: source_database,
                        ..
                    } = &mut library.source
                    {
                        *source_database = database.clone();
                    }
                    library
                })
                .map_err(|second_error| {
                    anyhow!(
                        "could not read the Zotero database ({first_error}); the snapshot copy also failed ({second_error})"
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
                .into_iter()
                .filter(|(_, value)| !value.trim().is_empty())
                .map(|(key, value)| (humanize_field(&key), value))
                .collect();
            item.extra
                .sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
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

    Ok(Library {
        items: all_items,
        collections,
        tags: Vec::new(),
        source: LibrarySource::Zotero {
            data_dir: data_dir.to_path_buf(),
            database: database.to_path_buf(),
        },
        stats: Default::default(),
    }
    .finish())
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

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn loads_a_minimal_zotero_library() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join(ZOTERO_DB);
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

        let library = load(dir.path()).unwrap();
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
}
