//! The index: disks ("volumes"), their excluded-folder patterns, and one row
//! per file or folder, searchable by name through an FTS5 trigram index.

use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;

pub type Result<T> = rusqlite::Result<T>;

pub const KIND_FILE: i64 = 0;
pub const KIND_DIR: i64 = 1;
/// A folder matched by an exclude pattern: listed, its contents never indexed.
pub const KIND_EXCLUDED: i64 = 2;
pub const KIND_LINK: i64 = 3;
/// A Catalogger catalog folder on the disk: never indexed inside, protected.
pub const KIND_CATALOG: i64 = 4;

pub fn is_dir_kind(kind: i64) -> bool {
    kind == KIND_DIR || kind == KIND_EXCLUDED
}

const SCHEMA_VERSION: i64 = 5;

/// Folders listed but never indexed in a new catalog. The owner can remove them.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    ".Trash-*",
    "$RECYCLE.BIN",
    "System Volume Information",
    "lost+found",
];

#[derive(Clone, Debug)]
pub struct Volume {
    pub id: i64,
    pub name: String,
    pub fs_uuid: Option<String>,
    pub fs_label: Option<String>,
    pub fs_type: Option<String>,
    pub capacity: i64,
    /// The cataloged folder inside its filesystem, e.g. `/` or `/Photos`.
    pub root_rel: String,
    /// Where it was mounted when last seen.
    pub last_path: String,
    #[allow(dead_code)] // shown nowhere yet
    pub added_at: i64,
    pub scanned_at: Option<i64>,
    pub file_count: i64,
    pub dir_count: i64,
    pub total_size: i64,
}

#[derive(Clone, Debug)]
pub struct NewVolume {
    pub name: String,
    pub fs_uuid: Option<String>,
    pub fs_label: Option<String>,
    pub fs_type: Option<String>,
    pub capacity: i64,
    pub root_rel: String,
    pub last_path: String,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: i64,
    pub volume_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    /// Relative to the volume's root: `""` for the root, `a/b/c` below it.
    pub path: String,
    pub kind: i64,
    /// Bytes; a folder's is the total of everything indexed below it.
    pub size: i64,
    pub mtime: Option<i64>,
    pub has_thumb: i64,
}

const ENTRY_COLS: &str = "e.id, e.volume_id, e.parent_id, e.name, e.path, e.kind, e.size, e.mtime, e.has_thumb";

fn entry_from_row(r: &Row) -> Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        volume_id: r.get(1)?,
        parent_id: r.get(2)?,
        name: r.get(3)?,
        path: r.get(4)?,
        kind: r.get(5)?,
        size: r.get(6)?,
        mtime: r.get(7)?,
        has_thumb: r.get(8)?,
    })
}

const VOLUME_COLS: &str = "id, name, fs_uuid, fs_label, fs_type, capacity, root_rel, last_path, \
     added_at, scanned_at, file_count, dir_count, total_size";

fn volume_from_row(r: &Row) -> Result<Volume> {
    Ok(Volume {
        id: r.get(0)?,
        name: r.get(1)?,
        fs_uuid: r.get(2)?,
        fs_label: r.get(3)?,
        fs_type: r.get(4)?,
        capacity: r.get(5)?,
        root_rel: r.get(6)?,
        last_path: r.get(7)?,
        added_at: r.get(8)?,
        scanned_at: r.get(9)?,
        file_count: r.get(10)?,
        dir_count: r.get(11)?,
        total_size: r.get(12)?,
    })
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Opens (and creates or upgrades) the index. Every thread uses its own.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "this catalog was made by a newer Catalogger (format {version})"
        )));
    }
    if version < 1 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE volumes (
               id INTEGER PRIMARY KEY,
               name TEXT NOT NULL,
               fs_uuid TEXT,
               fs_label TEXT,
               fs_type TEXT,
               capacity INTEGER NOT NULL DEFAULT 0,
               root_rel TEXT NOT NULL,
               last_path TEXT NOT NULL,
               added_at INTEGER NOT NULL,
               scanned_at INTEGER,
               file_count INTEGER NOT NULL DEFAULT 0,
               dir_count INTEGER NOT NULL DEFAULT 0,
               total_size INTEGER NOT NULL DEFAULT 0,
               scan_gen INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE excludes (
               id INTEGER PRIMARY KEY,
               volume_id INTEGER REFERENCES volumes(id) ON DELETE CASCADE,
               pattern TEXT NOT NULL
             );
             CREATE TABLE entries (
               id INTEGER PRIMARY KEY,
               volume_id INTEGER NOT NULL REFERENCES volumes(id) ON DELETE CASCADE,
               parent_id INTEGER,
               name TEXT NOT NULL,
               path TEXT NOT NULL,
               kind INTEGER NOT NULL,
               size INTEGER NOT NULL DEFAULT 0,
               mtime INTEGER,
               generation INTEGER NOT NULL DEFAULT 0,
               has_thumb INTEGER NOT NULL DEFAULT 0,
               UNIQUE (volume_id, path)
             );
             CREATE INDEX entries_parent ON entries (volume_id, parent_id);
             CREATE INDEX entries_thumb ON entries (volume_id, has_thumb) WHERE kind = 0;
             CREATE VIRTUAL TABLE entries_fts USING fts5 (
               name, content = 'entries', content_rowid = 'id', tokenize = 'trigram'
             );
             CREATE TRIGGER entries_ai AFTER INSERT ON entries BEGIN
               INSERT INTO entries_fts (rowid, name) VALUES (new.id, new.name);
             END;
             CREATE TRIGGER entries_ad AFTER DELETE ON entries BEGIN
               INSERT INTO entries_fts (entries_fts, rowid, name) VALUES ('delete', old.id, old.name);
             END;
             CREATE TRIGGER entries_au AFTER UPDATE OF name ON entries BEGIN
               INSERT INTO entries_fts (entries_fts, rowid, name) VALUES ('delete', old.id, old.name);
               INSERT INTO entries_fts (rowid, name) VALUES (new.id, new.name);
             END;
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
        for p in DEFAULT_EXCLUDES {
            conn.execute("INSERT INTO excludes (volume_id, pattern) VALUES (NULL, ?1)", [p])?;
        }
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('created_at', ?1)",
            [now().to_string()],
        )?;
    }
    if version < 2 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE tags (
               id INTEGER PRIMARY KEY,
               name TEXT NOT NULL UNIQUE COLLATE NOCASE,
               color TEXT NOT NULL
             );
             CREATE TABLE entry_tags (
               entry_id INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
               tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
               PRIMARY KEY (entry_id, tag_id)
             );
             CREATE INDEX entry_tags_tag ON entry_tags (tag_id);
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
    }
    if version < 3 {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE entries ADD COLUMN quick_hash BLOB;
             ALTER TABLE entries ADD COLUMN content_hash BLOB;
             ALTER TABLE entries ADD COLUMN inode INTEGER;
             CREATE INDEX entries_size ON entries (size) WHERE kind = 0;
             CREATE INDEX entries_hash ON entries (content_hash) WHERE content_hash IS NOT NULL;
             CREATE TABLE dupe_sets (
               content_hash BLOB PRIMARY KEY,
               found_at INTEGER NOT NULL,
               state TEXT NOT NULL DEFAULT 'open',
               copies INTEGER NOT NULL
             );
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
    }
    if version < 4 {
        // Kind 4 (a catalog folder on the disk) is new; older builds must
        // not read a catalog that may hold it. Folders already indexed turn
        // into it on their next scan or sync.
        conn.execute_batch("PRAGMA user_version = 4;")?;
    }
    if version < 5 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE notes (
               entry_id INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
               text TEXT NOT NULL,
               updated_at INTEGER NOT NULL
             );
             CREATE VIRTUAL TABLE notes_fts USING fts5 (
               text, content = 'notes', content_rowid = 'entry_id', tokenize = 'trigram'
             );
             CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
               INSERT INTO notes_fts (rowid, text) VALUES (new.entry_id, new.text);
             END;
             CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
               INSERT INTO notes_fts (notes_fts, rowid, text) VALUES ('delete', old.entry_id, old.text);
             END;
             CREATE TRIGGER notes_au AFTER UPDATE ON notes BEGIN
               INSERT INTO notes_fts (notes_fts, rowid, text) VALUES ('delete', old.entry_id, old.text);
               INSERT INTO notes_fts (rowid, text) VALUES (new.entry_id, new.text);
             END;
             PRAGMA user_version = 5;
             COMMIT;",
        )?;
    }
    Ok(())
}

/// Whether `path` is a Catalogger index: an SQLite file with its tables.
/// Opened read-only; anything else (another app's database, not SQLite at
/// all, unreadable) is not.
pub fn is_catalogger_db(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 16];
    let sqlite = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0";
    if !sqlite {
        return false;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = Connection::open_with_flags(path, flags) else { return false };
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('meta', 'volumes', 'entries')",
        [],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n == 3)
}

// ---- meta -------------------------------------------------------------------

pub fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

pub fn meta_bool(conn: &Connection, key: &str, default: bool) -> bool {
    meta_get(conn, key).map(|v| v == "1").unwrap_or(default)
}

// ---- volumes ----------------------------------------------------------------

pub fn volumes(conn: &Connection) -> Result<Vec<Volume>> {
    let mut st = conn.prepare(&format!("SELECT {VOLUME_COLS} FROM volumes ORDER BY name COLLATE NOCASE"))?;
    let rows = st.query_map([], volume_from_row)?;
    rows.collect()
}

#[cfg(test)]
pub fn volume(conn: &Connection, id: i64) -> Result<Option<Volume>> {
    conn.query_row(&format!("SELECT {VOLUME_COLS} FROM volumes WHERE id = ?1"), [id], volume_from_row)
        .optional()
}

pub fn add_volume(conn: &Connection, v: &NewVolume) -> Result<i64> {
    conn.execute(
        "INSERT INTO volumes (name, fs_uuid, fs_label, fs_type, capacity, root_rel, last_path, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![v.name, v.fs_uuid, v.fs_label, v.fs_type, v.capacity, v.root_rel, v.last_path, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn find_volume(conn: &Connection, fs_uuid: Option<&str>, root_rel: &str, last_path: &str) -> Result<Option<i64>> {
    match fs_uuid {
        Some(u) => conn
            .query_row(
                "SELECT id FROM volumes WHERE fs_uuid = ?1 AND root_rel = ?2",
                params![u, root_rel],
                |r| r.get(0),
            )
            .optional(),
        None => conn
            .query_row(
                "SELECT id FROM volumes WHERE fs_uuid IS NULL AND last_path = ?1",
                [last_path],
                |r| r.get(0),
            )
            .optional(),
    }
}

/// `child` relative to `parent` when it is `parent` or lies below it
/// (`""` for the same folder). Both are `/`-separated absolute paths.
fn rel_below(parent: &str, child: &str) -> Option<String> {
    let p = parent.trim_end_matches('/');
    let c = child.trim_end_matches('/');
    if p == c {
        return Some(String::new());
    }
    c.strip_prefix(p)?.strip_prefix('/').map(str::to_string)
}

/// A volume and a folder path relative to some other volume.
pub type VolumeAt = (Volume, String);

/// Volumes overlapping a folder about to be added: those inside it, each
/// with its path in the new one, and one that already contains it, with the
/// folder's path in that one. The same folder counts as neither (see
/// `find_volume`).
pub fn overlapping_volumes(
    conn: &Connection,
    fs_uuid: Option<&str>,
    root_rel: &str,
    last_path: &str,
) -> Result<(Vec<VolumeAt>, Option<VolumeAt>)> {
    let mut below = Vec::new();
    let mut above = None;
    for v in volumes(conn)? {
        let (theirs, ours) = match (fs_uuid, v.fs_uuid.as_deref()) {
            (Some(a), Some(b)) if a == b => (v.root_rel.clone(), root_rel),
            (None, None) => (v.last_path.clone(), last_path),
            _ => continue,
        };
        if let Some(p) = rel_below(ours, &theirs).filter(|p| !p.is_empty()) {
            below.push((v, p));
        } else if let Some(p) = rel_below(&theirs, ours).filter(|p| !p.is_empty()) {
            above = Some((v, p));
        }
    }
    Ok((below, above))
}

/// An exclude pattern of a volume absorbed at `prefix`, as a pattern of the
/// volume that absorbs it, limited to that folder.
pub fn absorbed_pattern(prefix: &str, pattern: &str) -> String {
    let p = pattern.trim().trim_matches('/');
    if p.contains('/') { format!("{prefix}/{p}") } else { format!("{prefix}/**/{p}") }
}

/// Folds volume `old` into `new` as the folder `prefix`: its entries move
/// over with their ids (so thumbnails stay theirs), its own exclude patterns
/// are limited to that folder, and the volume row goes. `new` must not have
/// entries at or below `prefix`. The thumbnail files are the caller's to move.
pub fn absorb_volume(conn: &Connection, new: i64, old: i64, prefix: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let generation: i64 = tx.query_row("SELECT scan_gen FROM volumes WHERE id = ?1", [new], |r| r.get(0))?;
    // The folders down to `prefix`, which the old root becomes.
    let mut parent = upsert_entry(&tx, new, None, "", "", KIND_DIR, 0, None, generation)?;
    let parts: Vec<&str> = prefix.split('/').collect();
    let mut path = String::new();
    for part in &parts[..parts.len() - 1] {
        path = if path.is_empty() { part.to_string() } else { format!("{path}/{part}") };
        parent = match entry_by_path(&tx, new, &path)? {
            Some(e) => e.id,
            None => upsert_entry(&tx, new, Some(parent), part, &path, KIND_DIR, 0, None, generation)?,
        };
    }
    let old_size: i64 = tx
        .query_row("SELECT size FROM entries WHERE volume_id = ?1 AND path = ''", [old], |r| r.get(0))
        .optional()?
        .unwrap_or(0);
    tx.execute(
        "UPDATE entries SET volume_id = ?1,
           path = CASE WHEN path = '' THEN ?2 ELSE ?2 || '/' || path END
         WHERE volume_id = ?3",
        params![new, prefix, old],
    )?;
    tx.execute(
        "UPDATE entries SET parent_id = ?3, name = ?4 WHERE volume_id = ?1 AND path = ?2",
        params![new, prefix, parent, parts[parts.len() - 1]],
    )?;
    adjust_ancestors(&tx, new, prefix, old_size)?;
    for (id, p) in excludes(&tx, Some(old))? {
        let np = absorbed_pattern(prefix, &p);
        tx.execute("DELETE FROM excludes WHERE id = ?1", [id])?;
        add_exclude(&tx, Some(new), &np)?;
    }
    tx.execute("DELETE FROM volumes WHERE id = ?1", [old])?;
    refresh_volume_stats(&tx, new)?;
    tx.commit()
}

pub fn rename_volume(conn: &Connection, id: i64, name: &str) -> Result<()> {
    conn.execute("UPDATE volumes SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

pub fn set_volume_path(conn: &Connection, id: i64, path: &str) -> Result<()> {
    conn.execute("UPDATE volumes SET last_path = ?2 WHERE id = ?1", params![id, path])?;
    Ok(())
}

pub fn remove_volume(conn: &Connection, id: i64) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM entries WHERE volume_id = ?1", [id])?;
    tx.execute("DELETE FROM excludes WHERE volume_id = ?1", [id])?;
    tx.execute("DELETE FROM volumes WHERE id = ?1", [id])?;
    tx.commit()
}

/// Recounts a volume's files, folders and size from its entries.
pub fn refresh_volume_stats(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE volumes SET
           file_count = (SELECT COUNT(*) FROM entries WHERE volume_id = ?1 AND kind IN (0, 3)),
           dir_count = (SELECT COUNT(*) FROM entries WHERE volume_id = ?1 AND kind IN (1, 2, 4) AND path <> ''),
           total_size = COALESCE((SELECT size FROM entries WHERE volume_id = ?1 AND path = ''), 0)
         WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

pub fn next_gen(conn: &Connection, volume_id: i64) -> Result<i64> {
    conn.execute("UPDATE volumes SET scan_gen = scan_gen + 1 WHERE id = ?1", [volume_id])?;
    conn.query_row("SELECT scan_gen FROM volumes WHERE id = ?1", [volume_id], |r| r.get(0))
}

pub fn mark_scanned(conn: &Connection, volume_id: i64) -> Result<()> {
    conn.execute("UPDATE volumes SET scanned_at = ?2 WHERE id = ?1", params![volume_id, now()])?;
    Ok(())
}

// ---- excludes ---------------------------------------------------------------

/// Patterns for one volume, or the global ones with `None`.
pub fn excludes(conn: &Connection, volume_id: Option<i64>) -> Result<Vec<(i64, String)>> {
    let mut st = conn.prepare(
        "SELECT id, pattern FROM excludes WHERE volume_id IS ?1 ORDER BY pattern COLLATE NOCASE",
    )?;
    let rows = st.query_map([volume_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// The global patterns and the volume's own, together.
pub fn patterns_for(conn: &Connection, volume_id: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT pattern FROM excludes WHERE volume_id IS NULL OR volume_id = ?1")?;
    let rows = st.query_map([volume_id], |r| r.get(0))?;
    rows.collect()
}

pub fn add_exclude(conn: &Connection, volume_id: Option<i64>, pattern: &str) -> Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM excludes WHERE volume_id IS ?1 AND pattern = ?2)",
        params![volume_id, pattern],
        |r| r.get(0),
    )?;
    if !exists {
        conn.execute("INSERT INTO excludes (volume_id, pattern) VALUES (?1, ?2)", params![volume_id, pattern])?;
    }
    Ok(())
}

pub fn remove_exclude(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM excludes WHERE id = ?1", [id])?;
    Ok(())
}

// ---- entries ----------------------------------------------------------------

#[cfg(test)]
pub fn entry(conn: &Connection, id: i64) -> Result<Option<Entry>> {
    conn.query_row(&format!("SELECT {ENTRY_COLS} FROM entries e WHERE e.id = ?1"), [id], entry_from_row)
        .optional()
}

pub fn entry_by_path(conn: &Connection, volume_id: i64, path: &str) -> Result<Option<Entry>> {
    conn.query_row(
        &format!("SELECT {ENTRY_COLS} FROM entries e WHERE e.volume_id = ?1 AND e.path = ?2"),
        params![volume_id, path],
        entry_from_row,
    )
    .optional()
}

/// A folder's children: folders first, then by name.
pub fn children(conn: &Connection, volume_id: i64, parent_id: i64) -> Result<Vec<Entry>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {ENTRY_COLS} FROM entries e WHERE e.volume_id = ?1 AND e.parent_id = ?2
         ORDER BY CASE WHEN e.kind IN (1, 2, 4) THEN 0 ELSE 1 END, e.name COLLATE NOCASE"
    ))?;
    let rows = st.query_map(params![volume_id, parent_id], entry_from_row)?;
    rows.collect()
}

/// Inserts or updates one entry, keyed by its path, and returns its id. An
/// entry whose size and modification time are unchanged keeps its thumbnail.
#[allow(clippy::too_many_arguments)]
pub fn upsert_entry(
    conn: &Connection,
    volume_id: i64,
    parent_id: Option<i64>,
    name: &str,
    path: &str,
    kind: i64,
    size: i64,
    mtime: Option<i64>,
    generation: i64,
) -> Result<i64> {
    let mut st = conn.prepare_cached(
        "INSERT INTO entries (volume_id, parent_id, name, path, kind, size, mtime, generation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (volume_id, path) DO UPDATE SET
           parent_id = excluded.parent_id,
           has_thumb = CASE WHEN entries.kind = excluded.kind AND entries.size = excluded.size
                             AND entries.mtime IS excluded.mtime
                            THEN entries.has_thumb ELSE 0 END,
           quick_hash = CASE WHEN entries.kind = excluded.kind AND entries.size = excluded.size
                             AND entries.mtime IS excluded.mtime
                            THEN entries.quick_hash ELSE NULL END,
           content_hash = CASE WHEN entries.kind = excluded.kind AND entries.size = excluded.size
                             AND entries.mtime IS excluded.mtime
                            THEN entries.content_hash ELSE NULL END,
           kind = excluded.kind,
           size = excluded.size,
           mtime = excluded.mtime,
           generation = excluded.generation
         RETURNING id",
    )?;
    st.query_row(params![volume_id, parent_id, name, path, kind, size, mtime, generation], |r| r.get(0))
}

pub fn set_size(conn: &Connection, id: i64, size: i64) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET size = ?2 WHERE id = ?1")?
        .execute(params![id, size])?;
    Ok(())
}

pub fn set_thumb(conn: &Connection, id: i64, has_thumb: i64) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET has_thumb = ?2 WHERE id = ?1")?
        .execute(params![id, has_thumb])?;
    Ok(())
}

/// The SQL condition for `path` and everything below it, binding the path to
/// `?{n}`. Comparing a prefix with `substr` keeps `%` and `_` in names literal.
fn subtree_cond(n: usize) -> String {
    format!("(path = ?{n} OR ?{n} = '' OR substr(path, 1, length(?{n}) + 1) = ?{n} || '/')")
}

/// The ids and thumbnail kinds of `path` and everything below it.
pub fn subtree_thumbs(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<(i64, i64)>> {
    let mut st = conn.prepare(&format!(
        "SELECT id, has_thumb FROM entries WHERE volume_id = ?1 AND has_thumb IN (1, 3) AND {}",
        subtree_cond(2)
    ))?;
    let rows = st.query_map(params![volume_id, path], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// Deletes `path` and everything below it. Returns the ids that had thumbnails.
pub fn delete_subtree(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<i64>> {
    let thumbs = subtree_thumbs(conn, volume_id, path)?.into_iter().map(|(id, _)| id).collect();
    conn.execute(
        &format!("DELETE FROM entries WHERE volume_id = ?1 AND {}", subtree_cond(2)),
        params![volume_id, path],
    )?;
    Ok(thumbs)
}

/// Deletes what a scan of `path` did not see again. Returns ids with thumbnails.
pub fn delete_stale(conn: &Connection, volume_id: i64, path: &str, generation: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare(&format!(
        "SELECT id FROM entries WHERE volume_id = ?1 AND generation < ?3 AND has_thumb IN (1, 3) AND {}",
        subtree_cond(2)
    ))?;
    let thumbs: Vec<i64> = st
        .query_map(params![volume_id, path, generation], |r| r.get(0))?
        .collect::<Result<_>>()?;
    conn.execute(
        &format!("DELETE FROM entries WHERE volume_id = ?1 AND generation < ?3 AND {}", subtree_cond(2)),
        params![volume_id, path, generation],
    )?;
    Ok(thumbs)
}

/// Moves `old` (and everything below it) to `new` within one volume.
/// Runs `f` in a transaction of its own, or in the caller's if one is open.
fn in_tx<T>(conn: &Connection, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    if !conn.is_autocommit() {
        return f(conn);
    }
    let tx = conn.unchecked_transaction()?;
    let r = f(&tx)?;
    tx.commit()?;
    Ok(r)
}

pub fn move_subtree(conn: &Connection, volume_id: i64, old: &str, new: &str, new_parent: i64) -> Result<()> {
    let name = new.rsplit('/').next().unwrap_or(new);
    in_tx(conn, |tx| {
        tx.execute(
            &format!(
                "UPDATE entries SET path = ?3 || substr(path, length(?2) + 1)
                 WHERE volume_id = ?1 AND path <> ?2 AND {}",
                subtree_cond(2)
            ),
            params![volume_id, old, new],
        )?;
        tx.execute(
            "UPDATE entries SET path = ?3, name = ?4, parent_id = ?5 WHERE volume_id = ?1 AND path = ?2",
            params![volume_id, old, new, name, new_parent],
        )?;
        Ok(())
    })
}

/// The highest entry id so far: entries added afterwards have higher ones.
pub fn max_entry_id(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COALESCE(MAX(id), 0) FROM entries", [], |r| r.get(0))
}

/// Before the entries of `path` not seen in this scan (`generation`) are
/// forgotten: the tags and note of each that has exactly one look-alike
/// (kind, size, mtime) among the entries added since `max_before` move to it,
/// so a file renamed or moved outside Catalogger keeps them. Ambiguous
/// matches carry nothing.
pub fn carry_marks(conn: &Connection, volume_id: i64, path: &str, generation: i64, max_before: i64) -> Result<usize> {
    let mut st = conn.prepare(&format!(
        "SELECT s.id, n.id FROM entries s
         JOIN entries n ON n.volume_id = s.volume_id AND n.id > ?4 AND n.kind = s.kind
                       AND n.size = s.size AND n.mtime IS s.mtime
         WHERE s.volume_id = ?1 AND s.generation < ?3 AND {}
           AND (EXISTS (SELECT 1 FROM entry_tags WHERE entry_id = s.id) OR EXISTS (SELECT 1 FROM notes WHERE entry_id = s.id))",
        subtree_cond(2).replace("path", "s.path")
    ))?;
    let pairs: Vec<(i64, i64)> = st.query_map(params![volume_id, path, generation, max_before], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    let count = |f: &dyn Fn(&(i64, i64)) -> i64, v: i64| pairs.iter().filter(|p| f(p) == v).count();
    let mut moved = 0;
    for &(s, n) in &pairs {
        if count(&|p| p.0, s) == 1 && count(&|p| p.1, n) == 1 {
            conn.execute("UPDATE OR IGNORE entry_tags SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            conn.execute("UPDATE OR IGNORE notes SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            moved += 1;
        }
    }
    Ok(moved)
}

/// Gives the entries copied from `from` (volume, path) to `to` the tags and
/// notes of their originals, matched by their path below the copied item.
pub fn copy_marks(conn: &Connection, from: (i64, &str), to: (i64, &str)) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO notes (entry_id, text, updated_at)
             SELECT d.id, t.text, t.updated_at FROM notes t
             JOIN entries s ON s.id = t.entry_id
             JOIN entries d ON d.volume_id = ?3 AND d.path = ?4 || substr(s.path, length(?2) + 1)
             WHERE s.volume_id = ?1 AND {}",
            subtree_cond(2).replace("path", "s.path")
        ),
        params![from.0, from.1, to.0, to.1],
    )?;
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO entry_tags (entry_id, tag_id)
             SELECT d.id, t.tag_id FROM entry_tags t
             JOIN entries s ON s.id = t.entry_id
             JOIN entries d ON d.volume_id = ?3 AND d.path = ?4 || substr(s.path, length(?2) + 1)
             WHERE s.volume_id = ?1 AND {}",
            subtree_cond(2).replace("path", "s.path")
        ),
        params![from.0, from.1, to.0, to.1],
    )?;
    Ok(())
}

// ---- notes ------------------------------------------------------------------

/// The notes of each of `entry_ids` that has one.
pub fn notes_of(conn: &Connection, entry_ids: &[i64]) -> Result<std::collections::HashMap<i64, String>> {
    let mut st = conn.prepare_cached("SELECT text FROM notes WHERE entry_id = ?1")?;
    let mut out = std::collections::HashMap::new();
    for id in entry_ids {
        if let Some(t) = st.query_row([id], |r| r.get::<_, String>(0)).optional()? {
            out.insert(*id, t);
        }
    }
    Ok(out)
}

/// Sets the same note on entries; an empty (or blank) note removes it.
pub fn set_note(conn: &Connection, entry_ids: &[i64], text: &str) -> Result<()> {
    let blank = text.trim().is_empty();
    in_tx(conn, |tx| {
        let mut del = tx.prepare_cached("DELETE FROM notes WHERE entry_id = ?1")?;
        let mut put = tx.prepare_cached(
            "INSERT INTO notes (entry_id, text, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (entry_id) DO UPDATE SET text = excluded.text, updated_at = excluded.updated_at
             WHERE text <> excluded.text",
        )?;
        for id in entry_ids {
            if blank {
                del.execute([id])?;
            } else {
                put.execute(params![id, text, now()])?;
            }
        }
        Ok(())
    })
}

/// For search results found by a note: the matching part of it, with
/// `[` `]` around the match, by entry id.
pub fn note_snippets(conn: &Connection, query: &str, entry_ids: &[i64]) -> Result<std::collections::HashMap<i64, String>> {
    let words: Vec<String> = query_words(query)
        .into_iter()
        .filter_map(|w| match w.strip_prefix("note:") {
            Some(n) => Some(n.to_string()),
            None => (!w.starts_with("tag:") && !w.contains(['*', '?'])).then_some(w),
        })
        .filter(|w| w.chars().count() >= 3)
        .collect();
    let mut out = std::collections::HashMap::new();
    if words.is_empty() {
        return Ok(out);
    }
    // Any of the words: the snippet shows whichever matched.
    let q = words.iter().map(|w| fts_phrase(w)).collect::<Vec<_>>().join(" OR ");
    let mut st = conn.prepare_cached("SELECT snippet(notes_fts, 0, '[', ']', '…', 40) FROM notes_fts WHERE notes_fts MATCH ?1 AND rowid = ?2")?;
    for id in entry_ids {
        if let Some(s) = st.query_row(params![q, id], |r| r.get::<_, String>(0)).optional()? {
            out.insert(*id, s.replace('\n', " "));
        }
    }
    Ok(out)
}

// ---- duplicates -------------------------------------------------------------

/// Names never reported as duplicates.
const DUPE_SKIP_NAMES: &str = "'Thumbs.db', '.DS_Store', 'desktop.ini'";

/// A file that may have identical copies and is not hashed yet.
#[derive(Clone, Debug)]
pub struct HashTodo {
    pub id: i64,
    pub volume_id: i64,
    pub path: String,
    pub size: i64,
    pub quick: Option<Vec<u8>>,
}

/// The files a scan of `path` on `volume_id` should hash: every file without a
/// full hash, on any disk, whose size (at least `min_size`) is shared with
/// another file and is the size of a file below `path`. Biggest first.
pub fn hash_todo(conn: &Connection, volume_id: i64, path: &str, min_size: i64) -> Result<Vec<HashTodo>> {
    let mut st = conn.prepare(&format!(
        "WITH here AS (SELECT DISTINCT size FROM entries
                       WHERE volume_id = ?1 AND kind = 0 AND size >= ?3 AND size > 0
                         AND name NOT IN ({DUPE_SKIP_NAMES}) AND {})
         SELECT e.id, e.volume_id, e.path, e.size, e.quick_hash FROM entries e
         WHERE e.kind = 0 AND e.content_hash IS NULL AND e.size IN (SELECT size FROM here)
           AND e.name NOT IN ({DUPE_SKIP_NAMES})
           AND EXISTS (SELECT 1 FROM entries o WHERE o.kind = 0 AND o.size = e.size AND o.id <> e.id)
         ORDER BY e.size DESC",
        subtree_cond(2)
    ))?;
    let rows = st.query_map(params![volume_id, path, min_size], |r| {
        Ok(HashTodo { id: r.get(0)?, volume_id: r.get(1)?, path: r.get(2)?, size: r.get(3)?, quick: r.get(4)? })
    })?;
    rows.collect()
}

/// Gives the files of a copy made by Catalogger the hashes of their
/// originals, so they need no reading. Only where the size matches.
pub fn copy_hashes(conn: &Connection, from: (i64, &str), to: (i64, &str)) -> Result<()> {
    conn.execute(
        &format!(
            "UPDATE entries AS d SET quick_hash = s.quick_hash, content_hash = s.content_hash, inode = NULL
             FROM entries AS s
             WHERE s.volume_id = ?1 AND {} AND s.kind = 0 AND s.content_hash IS NOT NULL
               AND d.volume_id = ?3 AND d.path = ?4 || substr(s.path, length(?2) + 1)
               AND d.kind = 0 AND d.size = s.size AND d.content_hash IS NULL",
            subtree_cond(2).replace("path", "s.path")
        ),
        params![from.0, from.1, to.0, to.1],
    )?;
    Ok(())
}

pub fn set_quick_hash(conn: &Connection, id: i64, hash: &[u8]) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET quick_hash = ?2 WHERE id = ?1")?.execute(params![id, hash])?;
    Ok(())
}

pub fn set_content_hash(conn: &Connection, id: i64, hash: &[u8], inode: i64) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET content_hash = ?2, inode = ?3 WHERE id = ?1")?.execute(params![id, hash, inode])?;
    Ok(())
}

/// Whether another file has the same size and quick hash, so a full hash is
/// worth reading for.
pub fn quick_hash_shared(conn: &Connection, id: i64, size: i64, quick: &[u8]) -> Result<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM entries WHERE kind = 0 AND size = ?2 AND quick_hash = ?3 AND id <> ?1)")?
        .query_row(params![id, size, quick], |r| r.get(0))
}

/// Brings `dupe_sets` in line with the hashes: new sets open, an ignored set
/// reopens when it gains a copy, sets down to one copy go. Hard links (same
/// disk and inode) count once. Returns how many sets were opened.
pub fn update_dupe_sets(conn: &Connection) -> Result<usize> {
    in_tx(conn, |tx| {
        let mut st = tx.prepare(
            "SELECT content_hash, COUNT(DISTINCT volume_id || ':' || COALESCE(inode, -id)) AS n FROM entries
             WHERE kind = 0 AND content_hash IS NOT NULL
             GROUP BY content_hash HAVING n > 1",
        )?;
        let found: Vec<(Vec<u8>, i64)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
        let mut opened = 0;
        for (hash, n) in &found {
            let old: Option<(String, i64)> = tx
                .query_row("SELECT state, copies FROM dupe_sets WHERE content_hash = ?1", [hash], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match old {
                None => {
                    tx.execute("INSERT INTO dupe_sets (content_hash, found_at, state, copies) VALUES (?1, ?2, 'open', ?3)", params![hash, now(), n])?;
                    opened += 1;
                }
                Some((state, copies)) if state == "ignored" && *n > copies => {
                    tx.execute("UPDATE dupe_sets SET state = 'open', copies = ?2, found_at = ?3 WHERE content_hash = ?1", params![hash, n, now()])?;
                    opened += 1;
                }
                Some(_) => {
                    tx.execute("UPDATE dupe_sets SET copies = ?2 WHERE content_hash = ?1", params![hash, n])?;
                }
            }
        }
        let keep: std::collections::HashSet<Vec<u8>> = found.into_iter().map(|(h, _)| h).collect();
        let all: Vec<Vec<u8>> = tx.prepare("SELECT content_hash FROM dupe_sets")?.query_map([], |r| r.get(0))?.collect::<Result<_>>()?;
        for h in all.iter().filter(|h| !keep.contains(*h)) {
            tx.execute("DELETE FROM dupe_sets WHERE content_hash = ?1", [h])?;
        }
        Ok(opened)
    })
}

#[derive(Clone, Debug)]
pub struct DupeSet {
    pub hash: Vec<u8>,
    pub copies: Vec<Entry>,
}

/// The open sets (or the one of `hash`), biggest waste first, each with its
/// copies, oldest first.
pub fn dupe_sets(conn: &Connection, hash: Option<&[u8]>) -> Result<Vec<DupeSet>> {
    let hashes: Vec<Vec<u8>> = match hash {
        Some(h) => vec![h.to_vec()],
        None => conn
            .prepare(
                "SELECT d.content_hash FROM dupe_sets d WHERE d.state = 'open'
                 ORDER BY (SELECT MAX(size) FROM entries WHERE content_hash = d.content_hash) * (d.copies - 1) DESC",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_>>()?,
    };
    let mut st = conn.prepare(&format!("SELECT {ENTRY_COLS} FROM entries e WHERE e.kind = 0 AND e.content_hash = ?1 ORDER BY e.mtime, e.id"))?;
    let mut out = Vec::new();
    for h in hashes {
        let copies: Vec<Entry> = st.query_map([&h], entry_from_row)?.collect::<Result<_>>()?;
        if copies.len() > 1 {
            out.push(DupeSet { hash: h, copies });
        }
    }
    Ok(out)
}

pub fn open_dupe_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM dupe_sets WHERE state = 'open'", [], |r| r.get(0)).unwrap_or(0)
}

pub fn ignore_dupe_set(conn: &Connection, hash: &[u8]) -> Result<()> {
    conn.execute("UPDATE dupe_sets SET state = 'ignored' WHERE content_hash = ?1", [hash])?;
    Ok(())
}

/// The content hash of an entry that has identical copies, if it has.
pub fn dupe_hash_of(conn: &Connection, id: i64) -> Option<Vec<u8>> {
    conn.query_row(
        "SELECT e.content_hash FROM entries e JOIN dupe_sets d ON d.content_hash = e.content_hash WHERE e.id = ?1",
        [id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// Which of `ids` have identical copies somewhere in the catalog.
pub fn with_copies(conn: &Connection, ids: &[i64]) -> Result<std::collections::HashSet<i64>> {
    let mut st = conn.prepare_cached(
        "SELECT 1 FROM entries e JOIN dupe_sets d ON d.content_hash = e.content_hash WHERE e.id = ?1",
    )?;
    let mut out = std::collections::HashSet::new();
    for id in ids {
        if st.exists([id])? {
            out.insert(*id);
        }
    }
    Ok(out)
}

// ---- tags -------------------------------------------------------------------

/// The colours a tag can have, as CSS class suffixes.
pub const TAG_COLORS: &[&str] = &["blue", "green", "yellow", "orange", "red", "purple", "brown", "gray"];

#[derive(Clone, Debug)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub color: String,
    /// How many entries carry it.
    pub count: i64,
}

pub fn tags(conn: &Connection) -> Result<Vec<Tag>> {
    let mut st = conn.prepare(
        "SELECT t.id, t.name, t.color, (SELECT COUNT(*) FROM entry_tags et WHERE et.tag_id = t.id)
         FROM tags t ORDER BY t.name COLLATE NOCASE",
    )?;
    let rows = st.query_map([], |r| Ok(Tag { id: r.get(0)?, name: r.get(1)?, color: r.get(2)?, count: r.get(3)? }))?;
    rows.collect()
}

/// Makes a tag, or finds the one of that name (case ignored).
pub fn create_tag(conn: &Connection, name: &str, color: &str) -> Result<i64> {
    conn.execute("INSERT OR IGNORE INTO tags (name, color) VALUES (?1, ?2)", params![name, color])?;
    conn.query_row("SELECT id FROM tags WHERE name = ?1", [name], |r| r.get(0))
}

pub fn rename_tag(conn: &Connection, id: i64, name: &str) -> Result<()> {
    conn.execute("UPDATE tags SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

pub fn set_tag_color(conn: &Connection, id: i64, color: &str) -> Result<()> {
    conn.execute("UPDATE tags SET color = ?2 WHERE id = ?1", params![id, color])?;
    Ok(())
}

pub fn delete_tag(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM tags WHERE id = ?1", [id])?;
    Ok(())
}

/// Puts a tag on entries, or takes it off.
pub fn set_tag(conn: &Connection, entry_ids: &[i64], tag_id: i64, on: bool) -> Result<()> {
    in_tx(conn, |tx| {
        let sql = if on {
            "INSERT OR IGNORE INTO entry_tags (entry_id, tag_id) VALUES (?1, ?2)"
        } else {
            "DELETE FROM entry_tags WHERE entry_id = ?1 AND tag_id = ?2"
        };
        let mut st = tx.prepare_cached(sql)?;
        for id in entry_ids {
            st.execute(params![id, tag_id])?;
        }
        Ok(())
    })
}

/// The tag ids of each of `entry_ids` that has any.
pub fn tags_of(conn: &Connection, entry_ids: &[i64]) -> Result<std::collections::HashMap<i64, Vec<i64>>> {
    let mut out: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
    let mut st = conn.prepare_cached(
        "SELECT et.entry_id, et.tag_id FROM entry_tags et JOIN tags t ON t.id = et.tag_id
         WHERE et.entry_id = ?1 ORDER BY t.name COLLATE NOCASE",
    )?;
    for id in entry_ids {
        for r in st.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (e, t) = r?;
            out.entry(e).or_default().push(t);
        }
    }
    Ok(out)
}

/// Adds `delta` bytes to every folder above `path` (not `path` itself).
pub fn adjust_ancestors(conn: &Connection, volume_id: i64, path: &str, delta: i64) -> Result<()> {
    if delta == 0 || path.is_empty() {
        return Ok(());
    }
    let mut st = conn.prepare_cached("UPDATE entries SET size = size + ?3 WHERE volume_id = ?1 AND path = ?2")?;
    let mut p = path;
    loop {
        p = match p.rfind('/') {
            Some(i) => &p[..i],
            None => "",
        };
        st.execute(params![volume_id, p, delta])?;
        if p.is_empty() {
            break;
        }
    }
    Ok(())
}

/// Files of a volume that still need a thumbnail: (id, path, name).
pub fn thumb_todo(conn: &Connection, volume_id: i64) -> Result<Vec<(i64, String, String)>> {
    let mut st = conn.prepare(
        "SELECT id, path, name FROM entries WHERE volume_id = ?1 AND kind = 0 AND has_thumb = 0",
    )?;
    let rows = st.query_map([volume_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

// ---- search -----------------------------------------------------------------

fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '%' | '_' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '*' => out.push('%'),
            '?' => out.push('_'),
            c => out.push(c),
        }
    }
    out
}

/// Searches names. Every word must match. Words of three or more characters
/// use the trigram index; shorter ones, and words with `*` or `?` (matched
/// against the whole name, as in `*.mkv`), fall back to `LIKE`.
/// Splits a query into words; double quotes keep spaces in one
/// (`tag:"summer 2024"`).
/// A word as an FTS5 phrase (quoted, so its characters are not syntax).
fn fts_phrase(word: &str) -> String {
    format!("\"{}\"", word.replace('"', "\"\""))
}

fn query_words(query: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in query.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// What flat view lists below a folder.
pub struct Flat {
    /// Files and links below the folder, by path, at most `limit`.
    pub entries: Vec<Entry>,
    /// How many match in all, and their size (more than `entries` when capped).
    pub total: i64,
    pub bytes: i64,
    /// Excluded folders below, whose contents are not in the catalog.
    pub excluded: i64,
}

/// Everything below `path` as a range of the `(volume_id, path)` index:
/// after `path/`, before `path0` (`'0'` is the character after `/`).
fn below_range(path: &str) -> (String, String) {
    if path.is_empty() { (String::new(), "\u{10FFFF}".into()) } else { (format!("{path}/"), format!("{path}0")) }
}

/// Every file and link below `path` (flat view), passing `filter` (an SQL
/// condition on `e.name`, see `filetype`).
pub fn subtree_files(conn: &Connection, volume_id: i64, path: &str, filter: Option<&str>, limit: usize) -> Result<Flat> {
    let (lo, hi) = below_range(path);
    let range = "e.volume_id = ?1 AND e.path > ?2 AND e.path < ?3";
    let cond = format!("{range} AND e.kind IN (0, 3) AND {}", filter.unwrap_or("1"));
    let mut st = conn.prepare(&format!("SELECT {ENTRY_COLS} FROM entries e WHERE {cond} ORDER BY e.path LIMIT ?4"))?;
    let entries: Vec<Entry> = st.query_map(params![volume_id, lo, hi, limit as i64], entry_from_row)?.collect::<Result<_>>()?;
    let (total, bytes) = if entries.len() < limit {
        (entries.len() as i64, entries.iter().map(|e| e.size).sum())
    } else {
        conn.query_row(&format!("SELECT COUNT(*), COALESCE(SUM(e.size), 0) FROM entries e WHERE {cond}"), params![volume_id, lo, hi], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
    };
    let excluded = conn.query_row(&format!("SELECT COUNT(*) FROM entries e WHERE {range} AND e.kind = 2"), params![volume_id, lo, hi], |r| r.get(0))?;
    Ok(Flat { entries, total, bytes, excluded })
}

/// The catalog folders at `path` or below it, by their paths.
pub fn catalogs_below(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<String>> {
    let (lo, hi) = below_range(path);
    let mut st = conn.prepare_cached(
        "SELECT path FROM entries WHERE volume_id = ?1 AND kind = 4 AND (path = ?4 OR (path > ?2 AND path < ?3)) ORDER BY path",
    )?;
    st.query_map(params![volume_id, lo, hi, path], |r| r.get(0))?.collect()
}

/// How many entries (files, folders, links) are indexed below `path`.
pub fn count_below(conn: &Connection, volume_id: i64, path: &str) -> Result<i64> {
    let (lo, hi) = below_range(path);
    conn.query_row("SELECT COUNT(*) FROM entries WHERE volume_id = ?1 AND path > ?2 AND path < ?3", params![volume_id, lo, hi], |r| r.get(0))
}

/// Searches names and notes: every word must match a name or a note;
/// `tag:NAME` keeps entries with that tag, `note:TEXT` those whose note has
/// it. `filter` (an SQL condition on `e.name`) keeps only files of those types.
pub fn search(conn: &Connection, query: &str, volume_id: Option<i64>, filter: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
    // Each word narrows the results: a name or a note matching it.
    let mut conds: Vec<String> = Vec::new();
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    for word in query_words(query) {
        let word = word.as_str();
        if let Some(t) = word.strip_prefix("tag:").filter(|t| !t.is_empty()) {
            conds.push("e.id IN (SELECT et.entry_id FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE t.name = ?)".into());
            args.push(t.to_string().into());
        } else if let Some(n) = word.strip_prefix("note:").filter(|n| !n.is_empty()) {
            if n.chars().count() < 3 {
                conds.push("e.id IN (SELECT entry_id FROM notes WHERE text LIKE ? ESCAPE '\\')".into());
                args.push(format!("%{}%", like_escape(n)).into());
            } else {
                conds.push("e.id IN (SELECT rowid FROM notes_fts WHERE notes_fts MATCH ?)".into());
                args.push(fts_phrase(n).into());
            }
        } else if word.contains(['*', '?']) {
            conds.push("e.name LIKE ? ESCAPE '\\'".into());
            args.push(like_escape(word).into());
        } else if word.chars().count() < 3 {
            conds.push("e.name LIKE ? ESCAPE '\\'".into());
            args.push(format!("%{}%", like_escape(word)).into());
        } else {
            conds.push(
                "(e.id IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH ?) OR e.id IN (SELECT rowid FROM notes_fts WHERE notes_fts MATCH ?))"
                    .into(),
            );
            args.push(fts_phrase(word).into());
            args.push(fts_phrase(word).into());
        }
    }
    if conds.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT {ENTRY_COLS} FROM entries e WHERE {}", conds.join(" AND "));
    sql.push_str(" AND e.path <> ''");
    if let Some(f) = filter {
        sql.push_str(&format!(" AND e.kind IN (0, 3) AND {f}"));
    }
    if let Some(v) = volume_id {
        sql.push_str(" AND e.volume_id = ?");
        args.push(v.into());
    }
    sql.push_str(" ORDER BY e.name COLLATE NOCASE LIMIT ?");
    args.push((limit as i64).into());
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(rusqlite::params_from_iter(args), entry_from_row)?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Connection, i64) {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("catalog.db")).unwrap();
        let v = add_volume(
            &conn,
            &NewVolume {
                name: "Disk".into(),
                fs_uuid: Some("u1".into()),
                fs_label: None,
                fs_type: None,
                capacity: 0,
                root_rel: "/".into(),
                last_path: "/media/disk".into(),
            },
        )
        .unwrap();
        (dir, conn, v)
    }

    #[test]
    fn upsert_search_move_delete() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let photos = upsert_entry(&c, v, Some(root), "Photos 100%", "Photos 100%", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(photos), "Holiday.JPG", "Photos 100%/Holiday.JPG", KIND_FILE, 10, Some(5), 1).unwrap();
        upsert_entry(&c, v, Some(root), "movie.mkv", "movie.mkv", KIND_FILE, 20, Some(5), 1).unwrap();
        set_thumb(&c, a, 1).unwrap();

        // Same size and mtime keeps the thumbnail; a change drops it.
        assert_eq!(upsert_entry(&c, v, Some(photos), "Holiday.JPG", "Photos 100%/Holiday.JPG", KIND_FILE, 10, Some(5), 2).unwrap(), a);
        assert_eq!(entry(&c, a).unwrap().unwrap().has_thumb, 1);
        upsert_entry(&c, v, Some(photos), "Holiday.JPG", "Photos 100%/Holiday.JPG", KIND_FILE, 11, Some(5), 2).unwrap();
        assert_eq!(entry(&c, a).unwrap().unwrap().has_thumb, 0);

        assert_eq!(search(&c, "holi", None, None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "*.mkv", None, None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "mo", Some(v), None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "day jpg", None, None, 10).unwrap().len(), 1);

        move_subtree(&c, v, "Photos 100%", "Pics", root).unwrap();
        assert_eq!(entry(&c, a).unwrap().unwrap().path, "Pics/Holiday.JPG");
        assert_eq!(search(&c, "pics", None, None, 10).unwrap().len(), 1);

        adjust_ancestors(&c, v, "Pics/Holiday.JPG", 7).unwrap();
        assert_eq!(entry(&c, photos).unwrap().unwrap().size, 7);
        assert_eq!(entry(&c, root).unwrap().unwrap().size, 7);

        // Stale: only generation-2 rows of the subtree survive.
        let gone = delete_stale(&c, v, "", 2).unwrap();
        assert!(gone.is_empty());
        assert!(entry(&c, a).unwrap().is_some());
        assert!(entry(&c, root).unwrap().is_none());
        assert_eq!(search(&c, "movie", None, None, 10).unwrap().len(), 0);
        delete_subtree(&c, v, "Pics/Holiday.JPG").unwrap();
        assert!(entry(&c, a).unwrap().is_none());
    }

    #[test]
    fn flat_listing_and_filter() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let p = upsert_entry(&c, v, Some(root), "P", "P", KIND_DIR, 0, None, 1).unwrap();
        let deep = upsert_entry(&c, v, Some(p), "2024", "P/2024", KIND_DIR, 0, None, 1).unwrap();
        upsert_entry(&c, v, Some(p), "a.JPG", "P/a.JPG", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(deep), "b.jpg", "P/2024/b.jpg", KIND_FILE, 2, None, 1).unwrap();
        upsert_entry(&c, v, Some(deep), "c.pdf", "P/2024/c.pdf", KIND_FILE, 4, None, 1).unwrap();
        upsert_entry(&c, v, Some(deep), "Lib.roost", "P/2024/Lib.roost", KIND_EXCLUDED, 0, None, 1).unwrap();
        // A sibling whose name starts like the folder is not below it.
        let p2 = upsert_entry(&c, v, Some(root), "P2", "P2", KIND_DIR, 0, None, 1).unwrap();
        upsert_entry(&c, v, Some(p2), "d.jpg", "P2/d.jpg", KIND_FILE, 8, None, 1).unwrap();
        upsert_entry(&c, v, Some(root), "P.txt", "P.txt", KIND_FILE, 16, None, 1).unwrap();

        let paths = |f: &Flat| f.entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
        let f = subtree_files(&c, v, "P", None, 100).unwrap();
        assert_eq!(paths(&f), vec!["P/2024/b.jpg", "P/2024/c.pdf", "P/a.JPG"]);
        assert_eq!((f.total, f.bytes, f.excluded), (3, 7, 1));
        let jpg = crate::filetype::TypeFilter::extensions("jpg").sql("e.name");
        let f = subtree_files(&c, v, "P", jpg.as_deref(), 100).unwrap();
        assert_eq!(paths(&f), vec!["P/2024/b.jpg", "P/a.JPG"]);
        // The whole disk, capped: the total still counts everything.
        let f = subtree_files(&c, v, "", None, 2).unwrap();
        assert_eq!((f.entries.len(), f.total, f.bytes), (2, 5, 31));
        assert_eq!(count_below(&c, v, "P").unwrap(), 5);
        assert_eq!(count_below(&c, v, "").unwrap(), 9);
        // Search with a filter leaves out other files and folders.
        assert_eq!(search(&c, "P", None, None, 10).unwrap().len(), 7);
        let docs = crate::filetype::TypeFilter::from_id("documents").sql("e.name");
        let r = search(&c, "P", None, docs.as_deref(), 10).unwrap();
        assert_eq!(r.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["c.pdf", "P.txt"]);
    }

    #[test]
    fn tags_search_carry_copy() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(trip), "a.jpg", "Trip/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        let b = upsert_entry(&c, v, Some(root), "b.jpg", "b.jpg", KIND_FILE, 20, Some(6), 1).unwrap();
        let summer = create_tag(&c, "Summer 2024", "yellow").unwrap();
        assert_eq!(create_tag(&c, "summer 2024", "red").unwrap(), summer, "names are case-insensitive");
        let fav = create_tag(&c, "fav", "red").unwrap();
        set_tag(&c, &[a, b], summer, true).unwrap();
        set_tag(&c, &[a], fav, true).unwrap();
        assert_eq!(search(&c, "tag:\"summer 2024\"", None, None, 10).unwrap().len(), 2);
        assert_eq!(search(&c, "tag:fav tag:\"Summer 2024\"", None, None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "tag:fav b.jpg", None, None, 10).unwrap().len(), 0);
        assert_eq!(search(&c, "tag:nope", None, None, 10).unwrap().len(), 0);
        assert_eq!(tags_of(&c, &[a, b]).unwrap()[&a], vec![fav, summer]);
        assert_eq!(tags(&c).unwrap().iter().map(|t| t.count).collect::<Vec<_>>(), vec![1, 2]);

        // Copied: the copy of Trip gets the tags of what is inside.
        let trip2 = upsert_entry(&c, v, Some(root), "Trip 2", "Trip 2", KIND_DIR, 0, None, 1).unwrap();
        let a2 = upsert_entry(&c, v, Some(trip2), "a.jpg", "Trip 2/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        copy_marks(&c, (v, "Trip"), (v, "Trip 2")).unwrap();
        assert_eq!(tags_of(&c, &[a2]).unwrap()[&a2], vec![fav, summer]);

        // Renamed outside: b.jpg gone (old generation), c.jpg new with the same size and time.
        let before = max_entry_id(&c).unwrap();
        for (id, p) in [(root, ""), (trip, "Trip"), (a, "Trip/a.jpg"), (trip2, "Trip 2"), (a2, "Trip 2/a.jpg")] {
            c.execute("UPDATE entries SET generation = 2 WHERE id = ?1", [id]).unwrap();
            let _ = p;
        }
        let new_c = upsert_entry(&c, v, Some(root), "c.jpg", "c.jpg", KIND_FILE, 20, Some(6), 2).unwrap();
        assert_eq!(carry_marks(&c, v, "", 2, before).unwrap(), 1);
        delete_stale(&c, v, "", 2).unwrap();
        assert_eq!(tags_of(&c, &[new_c]).unwrap()[&new_c], vec![summer]);
        // Deleting an entry takes its tags along.
        delete_subtree(&c, v, "Trip").unwrap();
        assert_eq!(tags(&c).unwrap().iter().map(|t| t.count).collect::<Vec<_>>(), vec![1, 2]);
        delete_tag(&c, summer).unwrap();
        assert!(tags_of(&c, &[new_c]).unwrap().is_empty());
    }

    #[test]
    fn notes_search_carry_copy() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(trip), "2024.pdf", "Trip/2024.pdf", KIND_FILE, 10, Some(5), 1).unwrap();
        let b = upsert_entry(&c, v, Some(root), "b.jpg", "b.jpg", KIND_FILE, 20, Some(6), 1).unwrap();
        let inv = upsert_entry(&c, v, Some(root), "invoice.txt", "invoice.txt", KIND_FILE, 30, Some(7), 1).unwrap();
        set_note(&c, &[a], "Hotel invoice from Bali\nPaid in cash").unwrap();
        set_note(&c, &[b], "the cat on the roof").unwrap();
        let names = |q: &str| search(&c, q, None, None, 10).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        // A word matches a name or a note; every word must match one.
        assert_eq!(names("invoice"), vec!["2024.pdf", "invoice.txt"]);
        assert_eq!(names("invoice 2024"), vec!["2024.pdf"]);
        assert_eq!(names("invoice bali"), vec!["2024.pdf"]);
        assert_eq!(names("note:invoice"), vec!["2024.pdf"]);
        assert_eq!(names("note:\"cat on\""), vec!["b.jpg"]);
        assert_eq!(names("note:at"), vec!["b.jpg"], "short words: LIKE");
        assert!(names("note:nothing").is_empty());
        let snip = note_snippets(&c, "invoice", &[a, inv]).unwrap();
        assert_eq!(snip.len(), 1);
        assert!(snip[&a].contains("[invoice]") && !snip[&a].contains('\n'), "{}", snip[&a]);
        // Changed and emptied notes leave the search too.
        set_note(&c, &[b], "a dog").unwrap();
        assert!(names("note:cat").is_empty());
        assert_eq!(notes_of(&c, &[a, b, inv]).unwrap().len(), 2);
        set_note(&c, &[b], "  ").unwrap();
        assert!(names("dog").is_empty());
        assert_eq!(notes_of(&c, &[b]).unwrap().len(), 0);

        // Copied: the copy gets the note.
        let trip2 = upsert_entry(&c, v, Some(root), "Trip 2", "Trip 2", KIND_DIR, 0, None, 1).unwrap();
        let a2 = upsert_entry(&c, v, Some(trip2), "2024.pdf", "Trip 2/2024.pdf", KIND_FILE, 10, Some(5), 1).unwrap();
        copy_marks(&c, (v, "Trip"), (v, "Trip 2")).unwrap();
        assert!(notes_of(&c, &[a2]).unwrap()[&a2].starts_with("Hotel"));
        // Renamed outside: the note moves to the one look-alike.
        set_note(&c, &[inv], "keep me").unwrap();
        let before = max_entry_id(&c).unwrap();
        c.execute("UPDATE entries SET generation = 2 WHERE id <> ?1", [inv]).unwrap();
        let renamed = upsert_entry(&c, v, Some(root), "bill.txt", "bill.txt", KIND_FILE, 30, Some(7), 2).unwrap();
        assert_eq!(carry_marks(&c, v, "", 2, before).unwrap(), 1);
        delete_stale(&c, v, "", 2).unwrap();
        assert_eq!(notes_of(&c, &[renamed]).unwrap()[&renamed], "keep me");
        assert_eq!(names("note:keep"), vec!["bill.txt"]);
        // Deleted: the note goes with it, and out of the search.
        delete_subtree(&c, v, "Trip").unwrap();
        assert_eq!(names("note:hotel"), vec!["2024.pdf"], "only the copy is left");
    }
}
