//! Local recycle bin for deleted library content.
//!
//! The layout is deliberately self-describing so old item-only trash folders
//! remain readable:
//!
//! ```text
//! .trash/<id>/meta.json   deletedAt, originalPath, kind, ...
//! .trash/<id>/payload     the moved file or folder
//! ```
//!
//! `.trash` is excluded from Git and object sync. Entries expire seven days
//! after deletion; `purge_expired` removes them permanently.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::data::library_db;

pub const RETENTION_DAYS: u64 = 7;
pub const RETENTION_SECS: u64 = RETENTION_DAYS * 24 * 60 * 60;

const TRASH_DIR: &str = ".trash";
const META_FILE: &str = "meta.json";
const LEGACY_META_FILE: &str = "metadata.json";
const PAYLOAD: &str = "payload";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Item,
    Folder,
    File,
}

#[derive(Clone, Debug)]
pub struct TrashEntry {
    pub id: String,
    pub name: String,
    pub kind: TrashKind,
    pub original_path: String,
    pub item_key: Option<String>,
    pub deleted_at: u64,
    pub size: u64,
    /// Machine-local database snapshot, when one was captured.
    pub item_snapshot: Option<serde_json::Value>,
    pub(crate) location: PathBuf,
    payload: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredMeta {
    id: String,
    name: String,
    kind: TrashKind,
    original_path: String,
    #[serde(default)]
    item_key: Option<String>,
    deleted_at: u64,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    item_snapshot: Option<serde_json::Value>,
}

impl TrashEntry {
    pub fn remaining_secs(&self, now: u64) -> u64 {
        RETENTION_SECS.saturating_sub(now.saturating_sub(self.deleted_at))
    }

    pub fn is_expired(&self, now: u64) -> bool {
        self.deleted_at.saturating_add(RETENTION_SECS) <= now
    }
}

/// Move a library file or folder into the recycle bin. The caller is
/// responsible for updating the library index after this succeeds.
pub fn move_to_trash(
    root: &Path,
    path: &Path,
    kind: TrashKind,
    item_key: Option<&str>,
    item_snapshot: Option<serde_json::Value>,
) -> Result<TrashEntry> {
    if !path.exists() {
        bail!("要删除的内容不存在：{}", path.display());
    }
    let items_dir = root.join("items");
    if path == root || path == items_dir {
        bail!("不能删除书库根目录");
    }
    let original_path = relative_path(root, path)?;
    if original_path == TRASH_DIR || original_path.starts_with(".trash/") {
        bail!("不能把回收站移入自身");
    }
    let name = match kind {
        TrashKind::Item => item_title(path).unwrap_or_else(|| display_name(path)),
        TrashKind::Folder | TrashKind::File => display_name(path),
    };
    let size = path_size(path);

    let trash = root.join(TRASH_DIR);
    fs::create_dir_all(&trash).with_context(|| format!("创建 {}", trash.display()))?;
    let id = unique_id(&trash);
    let pending = trash.join(format!(".pending-{id}"));
    fs::create_dir_all(&pending).with_context(|| format!("创建 {}", pending.display()))?;
    let deleted_at = unix_now();
    let meta = StoredMeta {
        id: id.clone(),
        name: name.clone(),
        kind,
        original_path: original_path.clone(),
        item_key: item_key.map(str::to_string),
        deleted_at,
        size,
        item_snapshot: item_snapshot.clone(),
    };
    let meta_path = pending.join(META_FILE);
    if let Err(error) = write_meta(&meta_path, &meta) {
        let _ = fs::remove_dir_all(&pending);
        return Err(error);
    }
    let payload = pending.join(PAYLOAD);
    if let Err(error) = fs::rename(path, &payload) {
        let _ = fs::remove_dir_all(&pending);
        return Err(error).with_context(|| {
            format!("移入回收站失败：{} → {}", path.display(), payload.display())
        });
    }
    let location = trash.join(&id);
    if let Err(error) = fs::rename(&pending, &location) {
        // Put the content back if the final atomic rename fails.
        let _ = fs::rename(&payload, path);
        let _ = fs::remove_dir_all(&pending);
        return Err(error).with_context(|| format!("完成回收站写入失败：{}", location.display()));
    }
    Ok(TrashEntry {
        id,
        name,
        kind,
        original_path,
        item_key: item_key.map(str::to_string),
        deleted_at,
        size,
        item_snapshot,
        location,
        payload,
    })
}

/// Read all valid trash entries, newest first. Unknown/corrupt folders are
/// skipped rather than making the whole recycle bin unusable.
pub fn load_entries(root: &Path) -> Result<Vec<TrashEntry>> {
    let trash = root.join(TRASH_DIR);
    let read_dir = match fs::read_dir(&trash) {
        Ok(read_dir) => read_dir,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("读取 {}", trash.display())),
    };
    let mut entries = Vec::new();
    for child in read_dir {
        let child = child?;
        let location = child.path();
        let name = child.file_name();
        let name = name.to_string_lossy().to_string();
        if let Some(id) = name.strip_prefix(".pending-") {
            // A crash after moving the payload but before the final rename
            // leaves a complete entry under `.pending-*`. Finish that rename
            // instead of treating the content as garbage.
            let final_path = trash.join(id);
            if !final_path.exists()
                && location.join(META_FILE).is_file()
                && location.join(PAYLOAD).exists()
                && fs::rename(&location, &final_path).is_ok()
                && let Some(entry) = load_stored_entry(&final_path)
            {
                entries.push(entry);
            }
            continue;
        }
        if let Some(entry) = load_stored_entry(&location) {
            entries.push(entry);
        } else if let Some(entry) = load_legacy_entry(&location) {
            entries.push(entry);
        }
    }
    entries.sort_by(|left, right| {
        right
            .deleted_at
            .cmp(&left.deleted_at)
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(entries)
}

/// Restore one entry to its original path. Refuses to overwrite anything that
/// appeared there after deletion. Rebuilds the folder index afterwards.
pub fn restore(root: &Path, id: &str) -> Result<TrashEntry> {
    let entry = find_entry(root, id)?;
    let target = root.join(&entry.original_path);
    if target.exists() {
        bail!("原位置已存在同名内容，无法恢复：{}", entry.original_path);
    }
    let parent = target
        .parent()
        .ok_or_else(|| anyhow!("回收站条目的原路径无效：{}", entry.original_path))?;
    fs::create_dir_all(parent).with_context(|| format!("创建 {}", parent.display()))?;
    fs::rename(&entry.payload, &target).with_context(|| {
        format!(
            "恢复失败：{} → {}",
            entry.payload.display(),
            target.display()
        )
    })?;
    remove_location(&entry.location)?;
    if !root.join(library_db::LIBRARY_DB).is_file() {
        library_db::ensure_library(root)?;
    }
    library_db::reconcile_folder_index(root)?;
    if let (Some(key), Some(snapshot)) = (&entry.item_key, &entry.item_snapshot) {
        restore_item_snapshot(root, key, snapshot)?;
    }
    Ok(entry)
}

/// Permanently delete one entry and its payload.
pub fn permanently_delete(root: &Path, id: &str) -> Result<TrashEntry> {
    let entry = find_entry(root, id)?;
    remove_location(&entry.location)?;
    Ok(entry)
}

/// Permanently delete every entry currently in the bin.
pub fn empty(root: &Path) -> Result<usize> {
    let entries = load_entries(root)?;
    let mut removed = 0usize;
    for entry in entries {
        remove_location(&entry.location)?;
        removed += 1;
    }
    Ok(removed)
}

/// Remove entries whose seven-day retention has elapsed. Returns the removed
/// entries so the UI can report the automatic cleanup.
pub fn purge_expired(root: &Path) -> Result<Vec<TrashEntry>> {
    let now = unix_now();
    let mut removed = Vec::new();
    for entry in load_entries(root)? {
        if entry.is_expired(now) {
            remove_location(&entry.location)?;
            removed.push(entry);
        }
    }
    cleanup_stale_pending(root);
    Ok(removed)
}

fn find_entry(root: &Path, id: &str) -> Result<TrashEntry> {
    load_entries(root)?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| anyhow!("回收站条目不存在：{id}"))
}

fn load_stored_entry(location: &Path) -> Option<TrashEntry> {
    let meta_path = location.join(META_FILE);
    let payload = location.join(PAYLOAD);
    let text = fs::read_to_string(meta_path).ok()?;
    let meta: StoredMeta = serde_json::from_str(&text).ok()?;
    let original_path = safe_relative(&meta.original_path)?;
    let id = location.file_name()?.to_str()?.to_string();
    Some(TrashEntry {
        id,
        name: meta.name,
        kind: meta.kind,
        original_path,
        item_key: meta.item_key,
        deleted_at: meta.deleted_at,
        size: meta.size,
        item_snapshot: meta.item_snapshot,
        location: location.to_path_buf(),
        payload,
    })
}

fn load_legacy_entry(location: &Path) -> Option<TrashEntry> {
    let id = location.file_name()?.to_str()?.to_string();
    if id.starts_with('.') {
        return None;
    }
    let metadata = location.join(LEGACY_META_FILE);
    if metadata.is_file() {
        let value = fs::read_to_string(&metadata)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let key = value
            .as_ref()
            .and_then(|value| value.get("key"))
            .and_then(|value| value.as_str())
            .and_then(clean_key);
        let name = value
            .as_ref()
            .and_then(|value| value.get("title"))
            .and_then(|value| value.as_str())
            .filter(|title| !title.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| legacy_display_name(&id));
        let original_path = key
            .as_ref()
            .map(|key| format!("items/{key}"))
            .unwrap_or_else(|| format!("items/{id}"));
        return Some(TrashEntry {
            id,
            name,
            kind: TrashKind::Item,
            original_path,
            item_key: key,
            deleted_at: modified_secs(location),
            size: path_size(location),
            item_snapshot: None,
            location: location.to_path_buf(),
            payload: location.to_path_buf(),
        });
    }
    if !location.is_dir() && !location.is_file() {
        return None;
    }
    let kind = if location.is_dir() {
        TrashKind::Folder
    } else {
        TrashKind::File
    };
    let name = legacy_display_name(&id);
    let original_path = format!("items/{id}");
    Some(TrashEntry {
        id,
        name,
        kind,
        original_path,
        item_key: None,
        deleted_at: modified_secs(location),
        size: path_size(location),
        item_snapshot: None,
        location: location.to_path_buf(),
        payload: location.to_path_buf(),
    })
}

fn restore_item_snapshot(root: &Path, key: &str, snapshot: &serde_json::Value) -> Result<()> {
    let library = library_db::load(&root.join(library_db::LIBRARY_DB))?;
    let Some(item) = library.items.iter().find(|item| item.key == key) else {
        return Ok(());
    };
    if let Some(status) = snapshot.get("status").and_then(|value| value.as_str())
        && !status.is_empty()
    {
        let _ = library_db::set_item_status(root, item.id, status);
    }
    if let Some(collections) = snapshot
        .get("collectionIds")
        .and_then(|value| value.as_array())
    {
        for collection in collections.iter().filter_map(|value| value.as_i64()) {
            let _ = library_db::set_collection_items(root, collection, &[item.id], true);
        }
    }
    if let Some(projects) = snapshot
        .get("projectIds")
        .and_then(|value| value.as_array())
    {
        for project in projects.iter().filter_map(|value| value.as_i64()) {
            let _ = library_db::set_project_items(root, project, &[item.id], true, "");
        }
    }
    if let Some(relations) = snapshot.get("relations").and_then(|value| value.as_array()) {
        for relation in relations {
            let Some(target_key) = relation.get("targetKey").and_then(|value| value.as_str())
            else {
                continue;
            };
            let Some(target) = library.items.iter().find(|item| item.key == target_key) else {
                continue;
            };
            if target.id == item.id {
                continue;
            }
            let kind = relation
                .get("kind")
                .and_then(|value| value.as_str())
                .unwrap_or("related");
            let note = relation
                .get("note")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let _ = library_db::add_relation(root, item.id, target.id, kind, note);
        }
    }
    Ok(())
}

fn write_meta(path: &Path, meta: &StoredMeta) -> Result<()> {
    let text = serde_json::to_vec_pretty(meta)?;
    fs::write(path, text).with_context(|| format!("写入 {}", path.display()))
}

fn remove_location(location: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(location) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("读取 {}", location.display()));
        }
    };
    let result = if metadata.file_type().is_dir() {
        fs::remove_dir_all(location)
    } else {
        fs::remove_file(location)
    };
    result.with_context(|| format!("永久删除 {}", location.display()))
}

fn cleanup_stale_pending(root: &Path) {
    let trash = root.join(TRASH_DIR);
    let Ok(read_dir) = fs::read_dir(&trash) else {
        return;
    };
    let now = unix_now();
    for child in read_dir.flatten() {
        let name = child.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".pending-") {
            continue;
        }
        let path = child.path();
        if path.join(PAYLOAD).exists() {
            // Never delete content a crash left behind; load_entries will
            // finalize complete pending entries on the next scan.
            continue;
        }
        if now.saturating_sub(modified_secs(&path)) > 24 * 60 * 60 {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn unique_id(trash: &Path) -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let mut counter = 0u32;
    loop {
        let id = if counter == 0 {
            stamp.to_string()
        } else {
            format!("{stamp}-{counter}")
        };
        if !trash.join(&id).exists() && !trash.join(format!(".pending-{id}")).exists() {
            return id;
        }
        counter += 1;
    }
}

fn item_title(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path.join(LEGACY_META_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("title")
        .and_then(|value| value.as_str())
        .filter(|title| !title.trim().is_empty())
        .map(str::to_string)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("item")
        .to_string()
}

fn legacy_display_name(name: &str) -> String {
    let Some((base, suffix)) = name.rsplit_once('-') else {
        return name.to_string();
    };
    if !base.is_empty() && suffix.chars().all(|character| character.is_ascii_digit()) {
        base.to_string()
    } else {
        name.to_string()
    }
}

fn relative_path(root: &Path, path: &Path) -> Result<String> {
    let relative = path
        .strip_prefix(root)
        .with_context(|| format!("路径不在书库内：{}", path.display()))?;
    let text = relative
        .to_str()
        .map(|value| value.replace('\\', "/"))
        .ok_or_else(|| anyhow!("路径不是有效的 UTF-8：{}", path.display()))?;
    safe_relative(&text).ok_or_else(|| anyhow!("非法相对路径：{text}"))
}

fn safe_relative(raw: &str) -> Option<String> {
    let value = raw.trim().replace('\\', "/");
    if value.is_empty()
        || value.starts_with('/')
        || value == TRASH_DIR
        || value.starts_with(".trash/")
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(value)
}

fn clean_key(raw: &str) -> Option<String> {
    let value = raw.trim().trim_matches('/').replace('\\', "/");
    safe_relative(&value)
}

fn modified_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_else(unix_now)
}

fn path_size(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.file_type().is_symlink() {
        return metadata.len();
    }
    if metadata.is_file() {
        return metadata.len();
    }
    let Ok(read_dir) = fs::read_dir(path) else {
        return 0;
    };
    read_dir
        .flatten()
        .map(|entry| path_size(&entry.path()))
        .sum()
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(root: &Path, relative: &str, content: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn file_round_trip_keeps_content_and_cleans_up() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let original = write_file(&root, "items/a/paper.pdf", "pdf-bytes");

        let entry = move_to_trash(&root, &original, TrashKind::File, None, None).unwrap();
        assert!(!original.exists());
        assert_eq!(load_entries(&root).unwrap().len(), 1);
        assert_eq!(load_entries(&root).unwrap()[0].name, "paper.pdf");
        assert!(entry.location.starts_with(root.join(".trash")));

        restore(&root, &entry.id).unwrap();
        assert_eq!(fs::read_to_string(&original).unwrap(), "pdf-bytes");
        assert!(load_entries(&root).unwrap().is_empty());
    }

    #[test]
    fn folder_round_trip_keeps_nested_files() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        write_file(&root, "items/group/alpha/notes.md", "alpha");
        let folder = root.join("items/group");

        let entry = move_to_trash(&root, &folder, TrashKind::Folder, None, None).unwrap();
        assert!(!folder.exists());
        restore(&root, &entry.id).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("items/group/alpha/notes.md")).unwrap(),
            "alpha"
        );
    }

    #[test]
    fn permanent_delete_and_empty_remove_payloads() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let first = write_file(&root, "items/a/first.txt", "first");
        let second = write_file(&root, "items/a/second.txt", "second");
        let first_entry = move_to_trash(&root, &first, TrashKind::File, None, None).unwrap();
        let second_entry = move_to_trash(&root, &second, TrashKind::File, None, None).unwrap();

        permanently_delete(&root, &first_entry.id).unwrap();
        assert!(!first_entry.location.exists());
        assert_eq!(load_entries(&root).unwrap().len(), 1);
        assert_eq!(empty(&root).unwrap(), 1);
        assert!(load_entries(&root).unwrap().is_empty());
        assert!(!second_entry.location.exists());
    }

    #[test]
    fn restore_refuses_to_overwrite_a_new_file() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let original = write_file(&root, "items/a/paper.txt", "old");
        let entry = move_to_trash(&root, &original, TrashKind::File, None, None).unwrap();
        write_file(&root, "items/a/paper.txt", "new");
        let error = restore(&root, &entry.id).unwrap_err();
        assert!(format!("{error:#}").contains("已存在"));
        assert_eq!(load_entries(&root).unwrap().len(), 1);
    }

    #[test]
    fn expired_entries_are_purged() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let original = write_file(&root, "items/a/paper.txt", "old");
        let entry = move_to_trash(&root, &original, TrashKind::File, None, None).unwrap();
        let meta_path = entry.location.join(META_FILE);
        let mut meta: StoredMeta =
            serde_json::from_str(&fs::read_to_string(&meta_path).unwrap()).unwrap();
        meta.deleted_at = unix_now().saturating_sub(RETENTION_SECS + 1);
        write_meta(&meta_path, &meta).unwrap();

        let removed = purge_expired(&root).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(load_entries(&root).unwrap().is_empty());
        assert!(!entry.location.exists());
    }

    #[test]
    fn item_restore_keeps_status_collections_and_relations() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        library_db::ensure_library(&root).unwrap();
        let (source_key, _) =
            library_db::create_manual_item_in(&root, &root.join("items"), "Source").unwrap();
        let (target_key, _) =
            library_db::create_manual_item_in(&root, &root.join("items"), "Target").unwrap();
        let source = library_db::load(&root.join(library_db::LIBRARY_DB))
            .unwrap()
            .items
            .into_iter()
            .find(|item| item.key == source_key)
            .unwrap();
        let target = library_db::load(&root.join(library_db::LIBRARY_DB))
            .unwrap()
            .items
            .into_iter()
            .find(|item| item.key == target_key)
            .unwrap();
        let (collection, _) = library_db::create_collection(&root, "Reading", None).unwrap();
        library_db::set_collection_items(&root, collection, &[source.id], true).unwrap();
        library_db::set_item_status(&root, source.id, "reading").unwrap();
        library_db::add_relation(&root, source.id, target.id, "related", "note").unwrap();

        let trashed = library_db::trash_item(&root, source.id, &source.key).unwrap();
        let entry = load_entries(&root)
            .unwrap()
            .into_iter()
            .find(|entry| entry.location == trashed)
            .unwrap();
        assert_eq!(entry.item_key.as_deref(), Some(source_key.as_str()));
        assert!(entry.item_snapshot.is_some());

        restore(&root, &entry.id).unwrap();
        let restored = library_db::load(&root.join(library_db::LIBRARY_DB))
            .unwrap()
            .items
            .into_iter()
            .find(|item| item.key == source_key)
            .unwrap();
        assert_eq!(restored.status, "reading");
        assert!(restored.collection_ids.contains(&collection));
        assert!(
            restored
                .relations
                .iter()
                .any(|relation| relation.target_key == target_key)
        );
    }

    #[test]
    fn legacy_item_folder_is_still_readable() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("library");
        let legacy = root.join(".trash/Alpha-1700000000");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("notes.md"), "# Alpha\n").unwrap();
        fs::write(
            legacy.join("metadata.json"),
            r#"{"key":"Alpha","title":"Alpha paper","type":"manuscript","creators":[],"tags":[]}"#,
        )
        .unwrap();

        let entries = load_entries(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, TrashKind::Item);
        assert_eq!(entries[0].original_path, "items/Alpha");
        restore(&root, &entries[0].id).unwrap();
        assert!(root.join("items/Alpha/notes.md").is_file());
    }
}
