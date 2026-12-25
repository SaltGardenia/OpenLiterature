use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Component, Path, PathBuf},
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

pub(crate) const LIBRARY_DB: &str = "library.sqlite";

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
                    let LibrarySource::Local {
                        database: source_database,
                        ..
                    } = &mut library.source;
                    *source_database = database.to_path_buf();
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

    let mut projects: Vec<crate::data::model::Project> = Vec::new();
    if table_exists(&connection, "projects") {
        let mut statement = connection.prepare(
            "SELECT projectID, key, name, description, status, dateAdded FROM projects ORDER BY name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(crate::data::model::Project {
                id: row.get(0)?,
                key: row.get(1)?,
                name: row.get(2)?,
                description: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                status: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                created: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            })
        })?;
        for row in rows {
            projects.push(row?);
        }
    }

    let mut statuses: HashMap<i64, String> = HashMap::new();
    if table_exists(&connection, "itemStatus") {
        let mut statement = connection.prepare("SELECT itemID, status FROM itemStatus")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (item_id, status) = row?;
            if !status.trim().is_empty() {
                statuses.insert(item_id, status);
            }
        }
    }

    let mut item_projects: HashMap<i64, Vec<i64>> = HashMap::new();
    if table_exists(&connection, "projectItems") {
        let mut statement = connection.prepare("SELECT projectID, itemID FROM projectItems")?;
        let rows =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        for row in rows {
            let (project_id, item_id) = row?;
            if items.contains_key(&item_id) {
                item_projects.entry(item_id).or_default().push(project_id);
            }
        }
    }

    let mut relations: HashMap<i64, Vec<(i64, String, String)>> = HashMap::new();
    if table_exists(&connection, "itemRelations") {
        let mut statement = connection.prepare(
            "SELECT itemID, targetItemID, kind, note FROM itemRelations ORDER BY kind, targetItemID",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        })?;
        for row in rows {
            let (item_id, target_id, kind, note) = row?;
            if items.contains_key(&item_id) {
                relations
                    .entry(item_id)
                    .or_default()
                    .push((target_id, kind, note));
            }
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
        item.status = statuses.remove(&id).unwrap_or_default();
        item.project_ids = item_projects.remove(&id).unwrap_or_default();
        item.project_ids.sort_unstable();
        item.project_ids.dedup();
        all_items.push(item.finish());
    }
    all_items.sort_by(|a, b| b.date_added.cmp(&a.date_added));

    // Relations are resolved after every item's metadata is loaded so the
    // target title/key shown by the agent is accurate.
    if !relations.is_empty() {
        let index: HashMap<i64, (String, String)> = all_items
            .iter()
            .map(|item| (item.id, (item.key.clone(), item.title.clone())))
            .collect();
        for item in &mut all_items {
            if let Some(list) = relations.remove(&item.id) {
                item.relations = list
                    .into_iter()
                    .filter_map(|(target_id, kind, note)| {
                        let (target_key, target_title) = index.get(&target_id)?.clone();
                        Some(crate::data::model::ItemRelation {
                            kind,
                            target_id,
                            target_key,
                            target_title,
                            note,
                        })
                    })
                    .collect();
            }
        }
    }

    let mut library = Library {
        items: all_items,
        collections,
        tags: Vec::new(),
        projects,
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
    // Folder paths are authoritative: drop index rows whose entry folder is
    // gone (for example after deleting a regular folder that contained entries).
    let database = root.join(LIBRARY_DB);
    if database.is_file() {
        let existing = load(&database)?;
        for item in existing.items {
            if !item.folder.is_dir() {
                remove_item(root, item.id, &item.key)?;
            }
        }
    }
    let mut folders = Vec::new();
    collect_index_folders(&items_dir, &items_dir, 0, &mut folders);
    folders.sort();
    for folder in folders {
        let metadata_path = folder.join("metadata.json");
        let Ok(text) = fs::read_to_string(&metadata_path) else {
            continue;
        };
        let Ok(metadata) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        // The folder path is authoritative. Keeping `key` relative to
        // `items/` lets entries live inside user-created folders without a
        // separate path column.
        let Some(key) = relative_key(&items_dir, &folder) else {
            continue;
        };
        if item_key_exists(root, &key) {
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
            .filter(|name| folder.join(name).is_file())
            .map(|name| format!("items/{key}/{name}"));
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
            key: key.clone(),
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
        write_metadata_key(&metadata_path, &key)?;
    }
    Ok(())
}

/// Collect folders that directly contain `metadata.json`. An entry folder is a
/// leaf: folders below it hold attachments, not more entries.
fn collect_index_folders(items_dir: &Path, dir: &Path, depth: usize, output: &mut Vec<PathBuf>) {
    if depth > 32 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_dir() && !kind.is_symlink())
                .unwrap_or(false)
        })
        .map(|entry| entry.path())
        .filter(|path| {
            !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('.'))
        })
        .collect();
    children.sort();
    for child in children {
        if child.join("metadata.json").is_file() {
            output.push(child);
        } else {
            collect_index_folders(items_dir, &child, depth + 1, output);
        }
    }
}

fn canonicalize_lenient_path(path: &Path) -> PathBuf {
    if let Ok(resolved) = fs::canonicalize(path) {
        return resolved;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(parent) = fs::canonicalize(parent)
    {
        return parent.join(name);
    }
    path.to_path_buf()
}

/// Whether `path` belongs to the library tree, even when the caller reached it
/// through a symlink (for example `/tmp` vs `/private/tmp`).
pub fn is_inside_items(root: &Path, path: &Path) -> bool {
    let items = canonicalize_lenient_path(&root.join("items"));
    let path = canonicalize_lenient_path(path);
    path != items && path.starts_with(&items)
}

fn relative_key(items_dir: &Path, folder: &Path) -> Option<String> {
    let relative = folder.strip_prefix(items_dir).ok()?;
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn write_metadata_key(path: &Path, key: &str) -> Result<()> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(());
    };
    let Ok(mut metadata) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let Some(object) = metadata.as_object_mut() else {
        return Ok(());
    };
    if object.get("key").and_then(|value| value.as_str()) == Some(key) {
        return Ok(());
    }
    object.insert("key".into(), key.into());
    fs::write(path, serde_json::to_string_pretty(&metadata)?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// True when `dir` is an entry folder or lives below one. Entries are the
/// smallest unit, so no entry or regular folder may be nested inside them.
fn inside_entry(items_dir: &Path, dir: &Path) -> bool {
    let mut cursor = Some(dir);
    while let Some(path) = cursor {
        if path == items_dir || !path.starts_with(items_dir) {
            return false;
        }
        if path.join("metadata.json").is_file() {
            return true;
        }
        cursor = path.parent();
    }
    false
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
CREATE TABLE IF NOT EXISTS projects (
    projectID INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    dateAdded TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS projectItems (
    projectID INTEGER NOT NULL,
    itemID INTEGER NOT NULL,
    role TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (projectID, itemID)
);
CREATE TABLE IF NOT EXISTS itemStatus (
    itemID INTEGER PRIMARY KEY,
    status TEXT NOT NULL DEFAULT '',
    updated TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS itemRelations (
    itemID INTEGER NOT NULL,
    targetItemID INTEGER NOT NULL,
    kind TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (itemID, targetItemID, kind)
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

/// Reconcile the folder tree with the local index: add rows for entry folders
/// created outside the app (for example by a sync pull) and drop rows whose
/// entry folder no longer exists. Rows that still have a folder are untouched,
/// so existing metadata is preserved.
pub fn reconcile_folder_index(root: &Path) -> Result<()> {
    rebuild_index_from_folders(root)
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

/// Create an entry in a regular folder inside `items/`. Entry folders are
/// leaves, so `parent` may not itself be an entry (or live inside one).
pub fn create_manual_item_in(root: &Path, parent: &Path, title: &str) -> Result<(String, PathBuf)> {
    let title = title.trim();
    if title.is_empty() {
        return Err(anyhow!("a title is required"));
    }
    ensure_library(root)?;

    let items_dir = root.join("items");
    let parent = if parent.starts_with(&items_dir) {
        parent.to_path_buf()
    } else {
        items_dir.clone()
    };
    if inside_entry(&items_dir, &parent) {
        return Err(anyhow!("条目文件夹不能包含其他条目"));
    }
    fs::create_dir_all(&parent).with_context(|| format!("creating {}", parent.display()))?;

    let base = manual_folder_key(title);
    let mut name = base.clone();
    let mut counter = 2;
    while parent.join(&name).exists() {
        name = format!("{base}-{counter}");
        counter += 1;
    }

    let folder = parent.join(&name);
    let key = relative_key(&items_dir, &folder)
        .ok_or_else(|| anyhow!("could not derive an item key for {}", folder.display()))?;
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

fn field_or_insert_connection(
    connection: &Connection,
    table: &str,
    id_column: &str,
    name_column: &str,
    value: &str,
) -> Result<i64> {
    if let Ok(id) = connection.query_row(
        &format!("SELECT {id_column} FROM {table} WHERE {name_column} = ?1"),
        params![value],
        |row| row.get(0),
    ) {
        return Ok(id);
    }
    connection.execute(
        &format!("INSERT INTO {table} ({name_column}) VALUES (?1)"),
        params![value],
    )?;
    Ok(connection.last_insert_rowid())
}

/// Editable metadata for an existing item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
        for table in [
            "itemStatus",
            "projectItems",
            "collectionItems",
            "itemRelations",
        ] {
            if table_exists(&transaction, table) {
                let _ = transaction.execute(
                    &format!("DELETE FROM {table} WHERE itemID = ?1"),
                    params![item_id],
                );
            }
        }
        if table_exists(&transaction, "itemRelations") {
            let _ = transaction.execute(
                "DELETE FROM itemRelations WHERE targetItemID = ?1",
                params![item_id],
            );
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

/// Move a folder inside `items/` and keep the index consistent. The folder may
/// be an entry or a regular folder containing entries.
pub fn move_tree(root: &Path, source: &Path, destination: &Path) -> Result<()> {
    let items_dir = root.join("items");
    let items_canonical = canonicalize_lenient_path(&items_dir);
    let source_canonical = canonicalize_lenient_path(source);
    let destination_parent = destination.parent().unwrap_or(&items_dir);
    let destination_parent_canonical = canonicalize_lenient_path(destination_parent);
    let Some(destination_name) = destination.file_name() else {
        return Err(anyhow!("destination has no folder name"));
    };
    let destination_canonical = destination_parent_canonical.join(destination_name);
    if !source.is_dir() {
        return Err(anyhow!("can only move folders with this helper"));
    }
    if source_canonical == items_canonical || !source_canonical.starts_with(&items_canonical) {
        return Err(anyhow!("source folder is outside the library"));
    }
    if destination_canonical == items_canonical
        || !destination_canonical.starts_with(&items_canonical)
    {
        return Err(anyhow!("destination folder is outside the library"));
    }
    if destination_canonical.starts_with(&source_canonical) {
        return Err(anyhow!("cannot move a folder into itself"));
    }
    if inside_entry(&items_canonical, &destination_parent_canonical) {
        return Err(anyhow!("条目文件夹不能包含其他文件夹"));
    }
    if destination.exists() {
        return Err(anyhow!("目标已存在：{}", destination.display()));
    }

    fs::rename(source, destination)
        .with_context(|| format!("moving {} to {}", source.display(), destination.display()))?;

    let updated = reindex_after_move(
        root,
        &items_canonical,
        &source_canonical,
        &destination_canonical,
    )
    .and_then(|_| rewrite_metadata_tree(&items_canonical, &destination_canonical));
    if let Err(error) = updated {
        // Put the folder back if the index refresh failed. The reverse reindex
        // restores the keys and attachment paths that were already changed.
        if fs::rename(destination, source).is_ok() {
            let _ = reindex_after_move(
                root,
                &items_canonical,
                &destination_canonical,
                &source_canonical,
            );
            let _ = rewrite_metadata_tree(&items_canonical, &source_canonical);
        }
        return Err(error);
    }
    Ok(())
}

fn reindex_after_move(root: &Path, items_dir: &Path, old: &Path, new: &Path) -> Result<()> {
    let (Some(old_rel), Some(new_rel)) =
        (relative_key(items_dir, old), relative_key(items_dir, new))
    else {
        return Ok(());
    };
    let database = root.join(LIBRARY_DB);
    if !database.is_file() {
        return Ok(());
    }
    let mut connection = Connection::open(&database)
        .with_context(|| format!("opening {} for writing", database.display()))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;

    let mut keys = Vec::new();
    {
        let mut statement = transaction.prepare("SELECT itemID, key FROM items")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            keys.push(row?);
        }
    }
    let old_child_prefix = format!("{old_rel}/");
    let entry_ids: HashSet<i64> = keys
        .iter()
        .filter(|(_, key)| key == &old_rel || key.starts_with(&old_child_prefix))
        .map(|(id, _)| *id)
        .collect();
    let mut attachment_parents: HashMap<i64, i64> = HashMap::new();
    {
        let mut statement = transaction.prepare(
            "SELECT itemID, parentItemID FROM itemAttachments WHERE parentItemID IS NOT NULL",
        )?;
        let rows =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        for row in rows {
            let (item_id, parent_id) = row?;
            attachment_parents.insert(item_id, parent_id);
        }
    }

    for (item_id, key) in &keys {
        let belongs_to_tree = key == &old_rel
            || key.starts_with(&old_child_prefix)
            || attachment_parents
                .get(item_id)
                .is_some_and(|parent| entry_ids.contains(parent));
        if !belongs_to_tree {
            continue;
        }
        let suffix = key
            .strip_prefix(&old_rel)
            .ok_or_else(|| anyhow!("invalid item key during move"))?;
        transaction.execute(
            "UPDATE items SET key = ?1 WHERE itemID = ?2",
            params![format!("{new_rel}{suffix}"), item_id],
        )?;
    }

    let old_path_prefix = format!("items/{old_rel}/");
    let new_path_prefix = format!("items/{new_rel}/");
    let mut path_updates = Vec::new();
    {
        let mut statement = transaction
            .prepare("SELECT itemID, path FROM itemAttachments WHERE path IS NOT NULL")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (item_id, path) = row?;
            if let Some(rest) = path.strip_prefix(&old_path_prefix) {
                path_updates.push((item_id, format!("{new_path_prefix}{rest}")));
            } else {
                let absolute = PathBuf::from(&path);
                if absolute.starts_with(old)
                    && let Ok(rest) = absolute.strip_prefix(old)
                {
                    path_updates.push((item_id, new.join(rest).to_string_lossy().into_owned()));
                }
            }
        }
    }
    for (item_id, path) in path_updates {
        transaction.execute(
            "UPDATE itemAttachments SET path = ?1 WHERE itemID = ?2",
            params![path, item_id],
        )?;
    }

    transaction.commit()?;
    Ok(())
}

fn rewrite_metadata_tree(items_dir: &Path, dir: &Path) -> Result<()> {
    let metadata = dir.join("metadata.json");
    if metadata.is_file() {
        if let Some(key) = relative_key(items_dir, dir) {
            write_metadata_key(&metadata, &key)?;
        }
        return Ok(());
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry
            .file_type()
            .map(|kind| kind.is_dir() && !kind.is_symlink())
            .unwrap_or(false)
            && !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('.'))
        {
            rewrite_metadata_tree(items_dir, &path)?;
        }
    }
    Ok(())
}

/// Detach a file that is about to move out of an entry folder. The record is
/// looked up from the file path so tools and the sidebar behave the same way.
pub fn detach_file_path(root: &Path, path: &Path) -> Result<()> {
    let items_dir = canonicalize_lenient_path(&root.join("items"));
    let path = canonicalize_lenient_path(path);
    if !path.starts_with(&items_dir) {
        return Ok(());
    }
    let database = root.join(LIBRARY_DB);
    if !database.is_file() {
        return Ok(());
    }
    let connection = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("opening {} read-only", database.display()))?;
    let mut statement = connection.prepare("SELECT key FROM items")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut owners = Vec::new();
    for row in rows {
        let key = row?;
        let folder = items_dir.join(&key);
        if folder.is_dir() && path.starts_with(&folder) {
            owners.push((folder.as_os_str().len(), key, folder));
        }
    }
    drop(statement);
    drop(connection);
    owners.sort_by_key(|(length, _, _)| *length);
    let Some((_, key, folder)) = owners.pop() else {
        return Ok(());
    };
    let relative = path.strip_prefix(&folder).unwrap_or(path.as_path());
    remove_file_record(root, &key, &relative.to_string_lossy())
}

/// Drop the index row for a file removed from an item folder.
pub fn remove_file_record(root: &Path, key: &str, relative: &str) -> Result<()> {
    let database = root.join(LIBRARY_DB);
    if !database.is_file() {
        return Ok(());
    }
    let connection = Connection::open(&database)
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
/// Create a collection and return its id and stable key.
pub fn create_collection(root: &Path, name: &str, parent: Option<i64>) -> Result<(i64, String)> {
    let name = name.trim();
    if name.is_empty() {
        return Err(anyhow!("集合名称不能为空"));
    }
    let database = root.join(LIBRARY_DB);
    let connection = Connection::open(&database)
        .with_context(|| format!("opening {} for writing", database.display()))?;
    connection.execute_batch(SCHEMA)?;
    if let Some(parent_id) = parent {
        let exists: bool = connection
            .query_row(
                "SELECT 1 FROM collections WHERE collectionID = ?1",
                params![parent_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !exists {
            return Err(anyhow!("父集合不存在：{parent_id}"));
        }
    }
    let base = slug_key(name);
    let mut key = base.clone();
    let mut counter = 2;
    while collection_key_exists(&connection, &key) {
        key = format!("{base}-{counter}");
        counter += 1;
    }
    connection.execute(
        "INSERT INTO collections (collectionName, parentCollectionID, key) VALUES (?1, ?2, ?3)",
        params![name, parent, key],
    )?;
    let id = connection.last_insert_rowid();
    Ok((id, key))
}

fn collection_key_exists(connection: &Connection, key: &str) -> bool {
    connection
        .query_row(
            "SELECT 1 FROM collections WHERE key = ?1",
            params![key],
            |_| Ok(()),
        )
        .is_ok()
}

/// Rename a collection without changing its id or children.
pub fn rename_collection(root: &Path, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(anyhow!("集合名称不能为空"));
    }
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let changed = connection.execute(
        "UPDATE collections SET collectionName = ?1 WHERE collectionID = ?2",
        params![name, id],
    )?;
    if changed == 0 {
        return Err(anyhow!("集合不存在：{id}"));
    }
    Ok(())
}

/// Move a collection under another collection, rejecting cycles.
pub fn move_collection(root: &Path, id: i64, parent: Option<i64>) -> Result<()> {
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    if let Some(parent_id) = parent {
        if parent_id == id {
            return Err(anyhow!("不能把集合移动到自身下面"));
        }
        let mut current = Some(parent_id);
        let mut guard = 0;
        while let Some(candidate) = current {
            if candidate == id {
                return Err(anyhow!("不能把集合移动到自己的子集合下面"));
            }
            guard += 1;
            if guard > 64 {
                break;
            }
            current = connection
                .query_row(
                    "SELECT parentCollectionID FROM collections WHERE collectionID = ?1",
                    params![candidate],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .unwrap_or(None);
        }
    }
    connection.execute(
        "UPDATE collections SET parentCollectionID = ?1 WHERE collectionID = ?2",
        params![parent, id],
    )?;
    Ok(())
}

/// Delete a collection; child collections are re-parented to its parent.
pub fn delete_collection(root: &Path, id: i64) -> Result<()> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;
    let parent: Option<i64> = transaction
        .query_row(
            "SELECT parentCollectionID FROM collections WHERE collectionID = ?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|_| anyhow!("集合不存在：{id}"))?;
    transaction.execute(
        "UPDATE collections SET parentCollectionID = ?1 WHERE parentCollectionID = ?2",
        params![parent, id],
    )?;
    transaction.execute(
        "DELETE FROM collectionItems WHERE collectionID = ?1",
        params![id],
    )?;
    transaction.execute(
        "DELETE FROM collections WHERE collectionID = ?1",
        params![id],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Add or remove items from a collection and return the number of rows touched.
pub fn set_collection_items(
    root: &Path,
    collection_id: i64,
    item_ids: &[i64],
    add: bool,
) -> Result<usize> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let exists: bool = connection
        .query_row(
            "SELECT 1 FROM collections WHERE collectionID = ?1",
            params![collection_id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if !exists {
        return Err(anyhow!("集合不存在：{collection_id}"));
    }
    let transaction = connection.transaction()?;
    let mut touched = 0usize;
    for item_id in item_ids {
        let item_exists: bool = transaction
            .query_row(
                "SELECT 1 FROM items WHERE itemID = ?1",
                params![item_id],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !item_exists {
            continue;
        }
        touched += if add {
            transaction.execute(
                "INSERT OR IGNORE INTO collectionItems (collectionID, itemID) VALUES (?1, ?2)",
                params![collection_id, item_id],
            )?
        } else {
            transaction.execute(
                "DELETE FROM collectionItems WHERE collectionID = ?1 AND itemID = ?2",
                params![collection_id, item_id],
            )?
        };
    }
    transaction.commit()?;
    Ok(touched)
}

/// Rename a tag. When the target name already exists the two tags are merged.
pub fn rename_tag(root: &Path, old: &str, new: &str) -> Result<usize> {
    let old = old.trim();
    let new = new.trim();
    if old.is_empty() || new.is_empty() {
        return Err(anyhow!("标签名不能为空"));
    }
    if old == new {
        return Ok(0);
    }
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let old_id: i64 = connection
        .query_row(
            "SELECT tagID FROM tags WHERE name = ?1",
            params![old],
            |row| row.get(0),
        )
        .map_err(|_| anyhow!("标签不存在：{old}"))?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
        params![new],
    )?;
    let new_id: i64 = transaction.query_row(
        "SELECT tagID FROM tags WHERE name = ?1",
        params![new],
        |row| row.get(0),
    )?;
    let affected: usize = transaction.query_row(
        "SELECT COUNT(DISTINCT itemID) FROM itemTags WHERE tagID = ?1",
        params![old_id],
        |row| row.get::<_, i64>(0).map(|value| value as usize),
    )?;
    transaction.execute(
        "INSERT OR IGNORE INTO itemTags (itemID, tagID, type)
         SELECT itemID, ?1, type FROM itemTags WHERE tagID = ?2",
        params![new_id, old_id],
    )?;
    transaction.execute("DELETE FROM itemTags WHERE tagID = ?1", params![old_id])?;
    transaction.execute("DELETE FROM tags WHERE tagID = ?1", params![old_id])?;
    transaction.execute(
        "DELETE FROM itemTags WHERE rowid NOT IN
         (SELECT MIN(rowid) FROM itemTags GROUP BY itemID, tagID)",
        [],
    )?;
    transaction.commit()?;
    Ok(affected)
}

/// Delete a tag and every item association that uses it.
pub fn delete_tag(root: &Path, name: &str) -> Result<usize> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let tag_id: i64 = connection
        .query_row(
            "SELECT tagID FROM tags WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .map_err(|_| anyhow!("标签不存在：{name}"))?;
    let transaction = connection.transaction()?;
    let affected: usize = transaction.query_row(
        "SELECT COUNT(DISTINCT itemID) FROM itemTags WHERE tagID = ?1",
        params![tag_id],
        |row| row.get::<_, i64>(0).map(|value| value as usize),
    )?;
    transaction.execute("DELETE FROM itemTags WHERE tagID = ?1", params![tag_id])?;
    transaction.execute("DELETE FROM tags WHERE tagID = ?1", params![tag_id])?;
    transaction.commit()?;
    Ok(affected)
}

/// Set (or clear) an item's reading status.
pub fn set_item_status(root: &Path, item_id: i64, status: &str) -> Result<()> {
    let status = status.trim();
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    if status.is_empty() {
        connection.execute("DELETE FROM itemStatus WHERE itemID = ?1", params![item_id])?;
    } else {
        connection.execute(
            "INSERT OR REPLACE INTO itemStatus (itemID, status, updated) VALUES (?1, ?2, datetime('now'))",
            params![item_id, status],
        )?;
    }
    Ok(())
}

/// Add a typed relation between two items.
pub fn add_relation(
    root: &Path,
    item_id: i64,
    target_id: i64,
    kind: &str,
    note: &str,
) -> Result<()> {
    if item_id == target_id {
        return Err(anyhow!("不能建立指向自身的条目关系"));
    }
    let kind = kind.trim();
    if kind.is_empty() {
        return Err(anyhow!("关系类型不能为空"));
    }
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    for id in [item_id, target_id] {
        let exists: bool = connection
            .query_row("SELECT 1 FROM items WHERE itemID = ?1", params![id], |_| {
                Ok(true)
            })
            .unwrap_or(false);
        if !exists {
            return Err(anyhow!("条目不存在：{id}"));
        }
    }
    connection.execute(
        "INSERT OR REPLACE INTO itemRelations (itemID, targetItemID, kind, note)
         VALUES (?1, ?2, ?3, ?4)",
        params![item_id, target_id, kind, note],
    )?;
    Ok(())
}

/// Remove a typed relation between two items.
pub fn remove_relation(root: &Path, item_id: i64, target_id: i64, kind: &str) -> Result<()> {
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    connection.execute(
        "DELETE FROM itemRelations WHERE itemID = ?1 AND targetItemID = ?2 AND kind = ?3",
        params![item_id, target_id, kind],
    )?;
    Ok(())
}

/// Create a research project and return its id and stable key.
pub fn create_project(root: &Path, name: &str, description: &str) -> Result<(i64, String)> {
    let name = name.trim();
    if name.is_empty() {
        return Err(anyhow!("项目名称不能为空"));
    }
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let base = slug_key(name);
    let mut key = base.clone();
    let mut counter = 2;
    while connection
        .query_row(
            "SELECT 1 FROM projects WHERE key = ?1",
            params![key],
            |_| Ok(()),
        )
        .is_ok()
    {
        key = format!("{base}-{counter}");
        counter += 1;
    }
    connection.execute(
        "INSERT INTO projects (key, name, description, status, dateAdded)
         VALUES (?1, ?2, ?3, 'active', datetime('now'))",
        params![key, name, description.trim()],
    )?;
    let id = connection.last_insert_rowid();
    Ok((id, key))
}

/// Update a project's name, description or status. Empty strings leave a field
/// unchanged.
pub fn update_project(
    root: &Path,
    id: i64,
    name: Option<&str>,
    description: Option<&str>,
    status: Option<&str>,
) -> Result<()> {
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let mut changed = 0;
    if let Some(name) = name.map(str::trim).filter(|value| !value.is_empty()) {
        changed += connection.execute(
            "UPDATE projects SET name = ?1 WHERE projectID = ?2",
            params![name, id],
        )?;
    }
    if let Some(description) = description {
        changed += connection.execute(
            "UPDATE projects SET description = ?1 WHERE projectID = ?2",
            params![description.trim(), id],
        )?;
    }
    if let Some(status) = status.map(str::trim).filter(|value| !value.is_empty()) {
        changed += connection.execute(
            "UPDATE projects SET status = ?1 WHERE projectID = ?2",
            params![status, id],
        )?;
    }
    if changed == 0 {
        return Err(anyhow!("项目不存在：{id}"));
    }
    Ok(())
}

/// Delete a project and its item links.
pub fn delete_project(root: &Path, id: i64) -> Result<()> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;
    transaction.execute("DELETE FROM projectItems WHERE projectID = ?1", params![id])?;
    let changed = transaction.execute("DELETE FROM projects WHERE projectID = ?1", params![id])?;
    if changed == 0 {
        return Err(anyhow!("项目不存在：{id}"));
    }
    transaction.commit()?;
    Ok(())
}

/// Add or remove items from a project.
pub fn set_project_items(
    root: &Path,
    project_id: i64,
    item_ids: &[i64],
    add: bool,
    role: &str,
) -> Result<usize> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;
    let mut touched = 0usize;
    for item_id in item_ids {
        touched += if add {
            transaction.execute(
                "INSERT OR REPLACE INTO projectItems (projectID, itemID, role) VALUES (?1, ?2, ?3)",
                params![project_id, item_id, role.trim()],
            )?
        } else {
            transaction.execute(
                "DELETE FROM projectItems WHERE projectID = ?1 AND itemID = ?2",
                params![project_id, item_id],
            )?
        };
    }
    transaction.commit()?;
    Ok(touched)
}

/// Index an attachment whose file has already been placed inside the item
/// folder. `relative_path` is relative to the library root.
pub fn add_attachment_record(
    root: &Path,
    item_id: i64,
    item_key: &str,
    relative_path: &str,
    content_type: &str,
    title: &str,
) -> Result<i64> {
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let attachment_type = field_or_insert_connection(
        &connection,
        "itemTypes",
        "itemTypeID",
        "typeName",
        "attachment",
    )?;
    let key = unique_attachment_key(&connection, item_key);
    connection.execute(
        "INSERT INTO items (itemTypeID, key, dateAdded, dateModified) VALUES (?1, ?2, datetime('now'), datetime('now'))",
        params![attachment_type, key],
    )?;
    let attachment_id = connection.last_insert_rowid();
    connection.execute(
        "INSERT INTO itemAttachments (itemID, parentItemID, contentType, path, linkMode)
         VALUES (?1, ?2, ?3, ?4, 0)",
        params![
            attachment_id,
            item_id,
            if content_type.trim().is_empty() {
                "application/octet-stream"
            } else {
                content_type
            },
            relative_path
        ],
    )?;
    let _ = title;
    Ok(attachment_id)
}

/// Copy a local file into an item folder and index it as an attachment.
pub fn add_attachment(
    root: &Path,
    item_id: i64,
    item_key: &str,
    source: &Path,
    title: &str,
) -> Result<(i64, String)> {
    if !source.is_file() {
        return Err(anyhow!("附件不存在：{}", source.display()));
    }
    let folder = root.join("items").join(item_key);
    fs::create_dir_all(&folder)?;
    let original = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment");
    let (stem, extension) = split_extension(original);
    let mut file_name = original.to_string();
    let mut counter = 2;
    while folder.join(&file_name).exists() {
        file_name = format!("{stem}-{counter}{extension}");
        counter += 1;
    }
    let destination = folder.join(&file_name);
    fs::copy(source, &destination)
        .with_context(|| format!("copying {} to {}", source.display(), destination.display()))?;

    let relative = format!("items/{item_key}/{file_name}");
    let content_type = guess_content_type(&destination);
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let attachment_type = field_or_insert_connection(
        &connection,
        "itemTypes",
        "itemTypeID",
        "typeName",
        "attachment",
    )?;
    let key = unique_attachment_key(&connection, item_key);
    connection.execute(
        "INSERT INTO items (itemTypeID, key, dateAdded, dateModified) VALUES (?1, ?2, datetime('now'), datetime('now'))",
        params![attachment_type, key],
    )?;
    let attachment_id = connection.last_insert_rowid();
    connection.execute(
        "INSERT INTO itemAttachments (itemID, parentItemID, contentType, path, linkMode)
         VALUES (?1, ?2, ?3, ?4, 0)",
        params![attachment_id, item_id, content_type, relative],
    )?;
    let display = if title.trim().is_empty() {
        file_name
    } else {
        title.trim().to_string()
    };
    Ok((attachment_id, display))
}

fn unique_attachment_key(connection: &Connection, item_key: &str) -> String {
    let mut counter = 2;
    let mut key = format!("{item_key}-att");
    while connection
        .query_row("SELECT 1 FROM items WHERE key = ?1", params![key], |_| {
            Ok(())
        })
        .is_ok()
    {
        key = format!("{item_key}-att-{counter}");
        counter += 1;
    }
    key
}

fn split_extension(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name.to_string(), String::new()),
    }
}

/// Remove an attachment record. The file stays on disk so a mistaken call is
/// recoverable; `pdf_rename` and `library_get` stop reporting it.
pub fn remove_attachment(root: &Path, attachment_id: i64) -> Result<String> {
    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let (path, key): (Option<String>, String) = connection
        .query_row(
            "SELECT ia.path, i.key FROM itemAttachments ia
             JOIN items i ON i.itemID = ia.itemID WHERE ia.itemID = ?1",
            params![attachment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| anyhow!("附件不存在：{attachment_id}"))?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "DELETE FROM itemAttachments WHERE itemID = ?1",
        params![attachment_id],
    )?;
    transaction.execute(
        "DELETE FROM items WHERE itemID = ?1",
        params![attachment_id],
    )?;
    transaction.commit()?;
    Ok(path.unwrap_or(key))
}

/// Rename the primary PDF of an item, keeping the index and metadata in sync.
pub fn rename_pdf(root: &Path, item_id: i64, item_key: &str, new_name: &str) -> Result<String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err(anyhow!("PDF 文件名不能为空"));
    }
    let new_name = if new_name.to_ascii_lowercase().ends_with(".pdf") {
        new_name.to_string()
    } else {
        format!("{new_name}.pdf")
    };
    if new_name.contains('/') || new_name.contains('\\') || new_name == "." || new_name == ".." {
        return Err(anyhow!("PDF 文件名不能包含路径分隔符"));
    }
    let connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let (attachment_id, raw_path): (i64, Option<String>) = connection
        .query_row(
            "SELECT ia.itemID, ia.path FROM itemAttachments ia
             JOIN items i ON i.itemID = ia.itemID
             WHERE ia.parentItemID = ?1 AND lower(ia.contentType) LIKE '%pdf%'
             ORDER BY ia.itemID LIMIT 1",
            params![item_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| anyhow!("该条目没有 PDF 附件"))?;
    let old_path = resolve_attachment_path(root, item_key, raw_path.as_deref())
        .ok_or_else(|| anyhow!("PDF 附件路径无效"))?;
    let folder = old_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join("items").join(item_key));
    let destination = folder.join(&new_name);
    if destination.exists() && destination != old_path {
        return Err(anyhow!("目标文件已存在：{}", destination.display()));
    }
    fs::rename(&old_path, &destination).with_context(|| {
        format!(
            "renaming {} to {}",
            old_path.display(),
            destination.display()
        )
    })?;
    let relative = destination
        .strip_prefix(root)
        .unwrap_or(&destination)
        .display()
        .to_string();
    connection.execute(
        "UPDATE itemAttachments SET path = ?1 WHERE itemID = ?2",
        params![relative, attachment_id],
    )?;
    // Keep metadata.json's `pdf` field in sync when it points at this file.
    let metadata_path = folder.join("metadata.json");
    if let Ok(text) = fs::read_to_string(&metadata_path) {
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(object) = value.as_object_mut() {
                object.insert("pdf".into(), serde_json::json!(new_name));
                let _ = fs::write(
                    &metadata_path,
                    serde_json::to_string_pretty(&value).unwrap_or_default(),
                );
            }
        }
    }
    Ok(relative)
}

/// Move an item folder into `.trash` and remove its index rows. The folder and
/// a small database snapshot are retained so the recycle bin can restore the
/// item's content, status, collections, projects and relations.
pub fn trash_item(root: &Path, item_id: i64, key: &str) -> Result<PathBuf> {
    let folder = root.join("items").join(key);
    let trash = root.join(".trash");
    fs::create_dir_all(&trash)?;
    if !folder.exists() {
        remove_item(root, item_id, key)?;
        return Ok(trash);
    }
    let snapshot = load(&root.join(LIBRARY_DB)).ok().and_then(|library| {
        library
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(trash_item_snapshot)
    });
    let entry = crate::data::trash::move_to_trash(
        root,
        &folder,
        crate::data::trash::TrashKind::Item,
        Some(key),
        snapshot,
    )?;
    remove_item(root, item_id, key)?;
    Ok(entry.location)
}

fn trash_item_snapshot(item: &Item) -> serde_json::Value {
    serde_json::json!({
        "status": item.status,
        "collectionIds": item.collection_ids,
        "projectIds": item.project_ids,
        "relations": item.relations.iter().map(|relation| serde_json::json!({
            "targetKey": relation.target_key,
            "kind": relation.kind,
            "note": relation.note,
        })).collect::<Vec<_>>(),
    })
}

/// Merge `source` into `target`: tags, collections, projects, relations,
/// attachments and notes are combined, then the source is trashed.
pub fn merge_items(
    root: &Path,
    target_id: i64,
    target_key: &str,
    source_id: i64,
    source_key: &str,
) -> Result<MergeSummary> {
    if target_id == source_id {
        return Err(anyhow!("不能把条目合并到自身"));
    }
    let library = load(&root.join(LIBRARY_DB))?;
    let target = library
        .items
        .iter()
        .find(|item| item.id == target_id)
        .ok_or_else(|| anyhow!("目标条目不存在：{target_id}"))?
        .clone();
    let source = library
        .items
        .iter()
        .find(|item| item.id == source_id)
        .ok_or_else(|| anyhow!("源条目不存在：{source_id}"))?
        .clone();

    let mut connection = Connection::open(root.join(LIBRARY_DB))?;
    connection.execute_batch(SCHEMA)?;
    let transaction = connection.transaction()?;
    let mut summary = MergeSummary::default();

    for tag in &source.tags {
        transaction.execute(
            "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
            params![tag],
        )?;
        let tag_id: i64 = transaction.query_row(
            "SELECT tagID FROM tags WHERE name = ?1",
            params![tag],
            |row| row.get(0),
        )?;
        let inserted = transaction.execute(
            "INSERT OR IGNORE INTO itemTags (itemID, tagID, type) VALUES (?1, ?2, 0)",
            params![target_id, tag_id],
        )?;
        summary.tags += inserted;
    }
    for collection_id in &source.collection_ids {
        summary.collections += transaction.execute(
            "INSERT OR IGNORE INTO collectionItems (collectionID, itemID) VALUES (?1, ?2)",
            params![collection_id, target_id],
        )?;
    }
    for project_id in &source.project_ids {
        summary.projects += transaction.execute(
            "INSERT OR IGNORE INTO projectItems (projectID, itemID, role) VALUES (?1, ?2, '')",
            params![project_id, target_id],
        )?;
    }
    for relation in &source.relations {
        if relation.target_id == target_id {
            continue;
        }
        summary.relations += transaction.execute(
            "INSERT OR IGNORE INTO itemRelations (itemID, targetItemID, kind, note)
             VALUES (?1, ?2, ?3, ?4)",
            params![target_id, relation.target_id, relation.kind, relation.note],
        )?;
    }
    // Preserve a second PDF as a distinct attachment instead of silently
    // dropping it when both items carry one.
    let target_folder = root.join("items").join(target_key);
    let source_folder = root.join("items").join(source_key);
    fs::create_dir_all(&target_folder)?;
    let target_has_pdf = target
        .attachments
        .iter()
        .any(|attachment| attachment.content_type.to_ascii_lowercase().contains("pdf"));
    for attachment in &source.attachments {
        let Some(path) = attachment.path.as_ref().filter(|path| path.is_file()) else {
            continue;
        };
        let is_pdf = attachment.content_type.to_ascii_lowercase().contains("pdf");
        let file_name = if is_pdf && !target_has_pdf && summary.moved_pdfs == 0 {
            summary.moved_pdfs += 1;
            "paper.pdf".to_string()
        } else {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("attachment");
            format!("{source_key}-{name}")
        };
        let destination = target_folder.join(&file_name);
        if !destination.exists() {
            fs::copy(path, &destination).with_context(|| {
                format!("copying {} to {}", path.display(), destination.display())
            })?;
            summary.attachments += 1;
        }
        let relative = format!("items/{target_key}/{file_name}");
        transaction.execute(
            "UPDATE itemAttachments SET parentItemID = ?1, path = ?2 WHERE itemID = ?3",
            params![target_id, relative, attachment.id],
        )?;
    }
    // Append source notes to the target note.
    let source_note = fs::read_to_string(source_folder.join("notes.md")).unwrap_or_default();
    if !source_note.trim().is_empty() {
        let target_note_path = target_folder.join("notes.md");
        let existing = fs::read_to_string(&target_note_path).unwrap_or_default();
        let merged = format!(
            "{}\n\n## 合并自《{}》\n\n{}\n",
            existing.trim_end(),
            source.title,
            source_note.trim()
        );
        fs::write(&target_note_path, merged)?;
        summary.note_chars = source_note.chars().count();
    }
    // Move source relations that point at the source onto the target.
    transaction.execute(
        "UPDATE OR IGNORE itemRelations SET targetItemID = ?1 WHERE targetItemID = ?2",
        params![target_id, source_id],
    )?;
    transaction.execute(
        "DELETE FROM itemRelations WHERE itemID = ?1 OR targetItemID = ?1",
        params![source_id],
    )?;
    transaction.commit()?;
    drop(connection);

    trash_item(root, source_id, source_key)?;
    summary.source_key = source_key.to_string();
    summary.target_key = target_key.to_string();
    Ok(summary)
}

#[derive(Clone, Debug, Default)]
pub struct MergeSummary {
    pub source_key: String,
    pub target_key: String,
    pub tags: usize,
    pub collections: usize,
    pub projects: usize,
    pub relations: usize,
    pub attachments: usize,
    pub moved_pdfs: usize,
    pub note_chars: usize,
}

pub(crate) fn slug_key(text: &str) -> String {
    let mut output = String::new();
    let mut last_dash = false;
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
            last_dash = false;
        } else if character.is_alphanumeric() {
            output.push(character);
            last_dash = false;
        } else if !last_dash && !output.is_empty() {
            output.push('-');
            last_dash = true;
        }
    }
    let output = output.trim_matches('-').to_string();
    if output.is_empty() {
        "item".to_string()
    } else {
        output.chars().take(64).collect()
    }
}

pub fn attach_item_folders(library: &mut Library) {
    let LibrarySource::Local { data_dir, .. } = &library.source;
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
    #[test]
    fn deleting_a_folder_and_reconciling_drops_nested_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let group = root.join("items").join("group");
        fs::create_dir_all(&group).unwrap();
        create_manual_item_in(&root, &group, "Nested").unwrap();
        assert_eq!(load(&root.join(LIBRARY_DB)).unwrap().items.len(), 1);

        fs::remove_dir_all(&group).unwrap();
        reconcile_folder_index(&root).unwrap();
        let library = ensure_library(&root).unwrap();
        assert!(library.items.is_empty());
    }

    fn test_record(key: &str, title: &str, tags: &[&str], doi: &str) -> NewItemRecord {
        NewItemRecord {
            key: key.to_string(),
            item_type: "journalArticle".to_string(),
            title: title.to_string(),
            creators: vec![("Ada".to_string(), "Lovelace".to_string())],
            date: "2020".to_string(),
            publication: "Testing".to_string(),
            volume: String::new(),
            issue: String::new(),
            pages: String::new(),
            doi: doi.to_string(),
            url: String::new(),
            isbn: String::new(),
            issn: String::new(),
            publisher: String::new(),
            language: String::new(),
            abstract_note: String::new(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            metadata: BTreeMap::new(),
            pdf_relative_path: None,
        }
    }

    #[test]
    fn manages_collections_tags_status_relations_and_projects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let first = add_item(&root, &test_record("alpha", "Alpha", &["old"], "")).unwrap();
        let second = add_item(&root, &test_record("beta", "Beta", &["old"], "")).unwrap();

        let (collection, _) = create_collection(&root, "Reading", None).unwrap();
        assert_eq!(
            set_collection_items(&root, collection, &[first], true).unwrap(),
            1
        );
        assert_eq!(rename_tag(&root, "old", "new").unwrap(), 2);

        set_item_status(&root, first, "reading").unwrap();
        add_relation(&root, first, second, "related", "same line").unwrap();

        let (project, _) = create_project(&root, "Thesis", "main project").unwrap();
        set_project_items(&root, project, &[first, second], true, "core").unwrap();

        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let alpha = library
            .items
            .iter()
            .find(|item| item.key == "alpha")
            .unwrap();
        assert_eq!(alpha.collection_ids, vec![collection]);
        assert_eq!(alpha.tags, vec!["new".to_string()]);
        assert_eq!(alpha.status, "reading");
        assert_eq!(alpha.relations.len(), 1);
        assert_eq!(alpha.relations[0].target_key, "beta");
        assert_eq!(alpha.project_ids, vec![project]);
        assert_eq!(library.projects.len(), 1);

        rename_collection(&root, collection, "Read Later").unwrap();
        delete_collection(&root, collection).unwrap();
        assert!(load(&root.join(LIBRARY_DB)).unwrap().collections.is_empty());
    }

    #[test]
    fn moves_nested_entries_and_updates_metadata_and_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let group = root.join("items").join("group");
        let (key, folder) = create_manual_item_in(&root, &group, "Nested Paper").unwrap();
        assert_eq!(key, "group/Nested-Paper");
        assert!(folder.join("metadata.json").is_file());

        let source_pdf = dir.path().join("paper.pdf");
        fs::write(&source_pdf, b"%PDF-1.4").unwrap();
        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library.items.iter().find(|item| item.key == key).unwrap();
        add_attachment(&root, item.id, &item.key, &source_pdf, "Paper").unwrap();

        let archive = root.join("items").join("archive");
        fs::create_dir_all(&archive).unwrap();
        let destination = archive.join("Nested-Paper");
        move_tree(&root, &folder, &destination).unwrap();

        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library
            .items
            .iter()
            .find(|item| item.key == "archive/Nested-Paper")
            .expect("moved item keeps its index row");
        assert_eq!(item.folder, destination);
        let metadata: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(destination.join("metadata.json")).unwrap())
                .unwrap();
        assert_eq!(metadata["key"], "archive/Nested-Paper");
        assert!(
            item.attachments
                .iter()
                .any(|attachment| attachment.title == "paper.pdf"
                    && attachment.path.as_ref().is_some_and(|path| path.is_file()))
        );
    }

    #[test]
    fn moves_a_folder_containing_entries_as_one_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let archive = root.join("items").join("archive");
        let (key, _) = create_manual_item_in(&root, &archive, "Inside Archive").unwrap();
        assert_eq!(key, "archive/Inside-Archive");

        let group = root.join("items").join("group");
        fs::create_dir_all(&group).unwrap();
        let destination = group.join("archive");
        move_tree(&root, &archive, &destination).unwrap();

        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library
            .items
            .iter()
            .find(|item| item.key == "group/archive/Inside-Archive")
            .expect("descendant entry key is rewritten");
        assert_eq!(item.folder, destination.join("Inside-Archive"));
        let metadata: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(item.folder.join("metadata.json")).unwrap())
                .unwrap();
        assert_eq!(metadata["key"], "group/archive/Inside-Archive");
    }

    #[test]
    fn rebuilds_nested_entries_from_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let group = root.join("items").join("group");
        let (key, _) = create_manual_item_in(&root, &group, "Recovered Paper").unwrap();
        assert_eq!(key, "group/Recovered-Paper");

        fs::remove_file(root.join(LIBRARY_DB)).unwrap();
        ensure_library(&root).unwrap();

        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library
            .items
            .iter()
            .find(|item| item.key == "group/Recovered-Paper")
            .expect("nested entry is rebuilt from its metadata file");
        assert_eq!(item.folder, root.join("items/group/Recovered-Paper"));
    }

    #[test]
    fn reconciles_folders_added_after_the_database_exists() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        ensure_library(&source).unwrap();
        ensure_library(&target).unwrap();
        let (key, folder) =
            create_manual_item_in(&source, &source.join("items"), "Synced Paper").unwrap();
        fs::rename(&folder, target.join("items").join("Synced-Paper")).unwrap();

        assert!(
            load(&target.join(LIBRARY_DB))
                .unwrap()
                .items
                .iter()
                .all(|item| item.key != key)
        );
        reconcile_folder_index(&target).unwrap();
        let library = load(&target.join(LIBRARY_DB)).unwrap();
        assert!(library.items.iter().any(|item| item.key == "Synced-Paper"));
    }

    #[test]
    fn rejects_nesting_a_folder_inside_an_entry_and_trashes_nested_keys_safely() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let (key, folder) = create_manual_item_in(&root, &root.join("items"), "An Entry").unwrap();
        let regular = root.join("items").join("regular");
        fs::create_dir_all(&regular).unwrap();

        assert!(move_tree(&root, &regular, &folder.join("regular")).is_err());
        assert!(regular.is_dir());

        let library = load(&root.join(LIBRARY_DB)).unwrap();
        let item = library.items.iter().find(|item| item.key == key).unwrap();
        let trashed = trash_item(&root, item.id, &item.key).unwrap();
        assert!(trashed.starts_with(root.join(".trash")));
        assert!(!trashed.is_file());
        assert!(!folder.exists());
        assert!(load(&root.join(LIBRARY_DB)).unwrap().items.is_empty());
    }

    #[test]
    fn merges_duplicates_and_trashes_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        ensure_library(&root).unwrap();
        let target = add_item(
            &root,
            &test_record("target", "Same Paper", &["keep"], "10.1/x"),
        )
        .unwrap();
        let source = add_item(
            &root,
            &test_record("source", "Same Paper", &["extra"], "10.1/x"),
        )
        .unwrap();
        for key in ["target", "source"] {
            let folder = root.join("items").join(key);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("notes.md"), format!("# {key}\n")).unwrap();
        }
        let (collection, _) = create_collection(&root, "Duplicates", None).unwrap();
        set_collection_items(&root, collection, &[source], true).unwrap();
        add_relation(&root, source, target, "related", "").unwrap();

        let summary = merge_items(&root, target, "target", source, "source").unwrap();
        assert_eq!(summary.attachments, 0);
        let library = load(&root.join(LIBRARY_DB)).unwrap();
        assert_eq!(library.items.len(), 1);
        let item = library
            .items
            .iter()
            .find(|item| item.key == "target")
            .unwrap();
        assert!(item.tags.contains(&"extra".to_string()));
        assert_eq!(item.collection_ids, vec![collection]);
        assert!(root.join(".trash").is_dir());
        assert!(
            fs::read_to_string(root.join("items/target/notes.md"))
                .unwrap()
                .contains("合并自")
        );
    }
}
