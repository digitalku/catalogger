//! The index: disks ("volumes"), their excluded-folder patterns, and one row
//! per file or folder, searchable by name through an FTS5 trigram index.

use rusqlite::functions::FunctionFlags;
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

pub const SCHEMA_VERSION: i64 = 12;

/// Folders listed but never indexed in a new catalog. The owner can remove them.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    ".Trash-*",
    "$RECYCLE.BIN",
    "System Volume Information",
    "lost+found",
];

/// The pattern Exclude Hidden Folders stands for (Preferences; `meta` key
/// `exclude_hidden`, on in new catalogs). Not stored among the patterns.
pub const HIDDEN_PATTERN: &str = ".*";

/// Whether code files (`filetype::Category::Code`) stay out of the index:
/// Exclude Code Files from Index (Preferences; `meta` key `exclude_code`,
/// off at first).
pub fn exclude_code(conn: &Connection) -> bool {
    meta_bool(conn, "exclude_code", false)
}

/// What a scan of `volume_id` leaves out: its patterns, hidden folders and
/// code files as the catalog says.
pub fn excluder(conn: &Connection, volume_id: i64) -> Result<crate::exclude::Excluder> {
    Ok(crate::exclude::Excluder::new(&patterns_for(conn, volume_id)?).with_code_files(exclude_code(conn)))
}

/// Whether hidden folders (names starting with a dot) stay out of the index.
pub fn exclude_hidden(conn: &Connection) -> bool {
    meta_bool(conn, "exclude_hidden", false)
}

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
    /// The thumbnail is one somebody chose (`set_custom_thumb`).
    pub thumb_custom: bool,
}

const ENTRY_COLS: &str = "e.id, e.volume_id, e.parent_id, e.name, e.path, e.kind, e.size, e.mtime, e.has_thumb, e.thumb_custom";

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
        thumb_custom: r.get::<_, i64>(9)? != 0,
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
         PRAGMA foreign_keys = ON;
         PRAGMA journal_size_limit = 67108864;",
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
        // New catalogs leave hidden folders out; older ones keep what they had.
        conn.execute("INSERT INTO meta (key, value) VALUES ('exclude_hidden', '1')", [])?;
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
    if version < 6 {
        // A file's extension, lowercase (after the last dot), for the type
        // filter: computed from the name, so nothing writes it; the index
        // lets flat view and search pick files of a kind without reading
        // every name. `rtrim(name, <every other character>)` leaves the
        // name up to its last dot.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE entries ADD COLUMN ext TEXT GENERATED ALWAYS AS (
               CASE WHEN kind IN (0, 3) AND instr(name, '.') > 0
                    THEN lower(substr(name, length(rtrim(name, replace(name, '.', ''))) + 1)) END
             ) VIRTUAL;
             CREATE INDEX entries_ext ON entries (volume_id, ext, path) WHERE ext IS NOT NULL;
             PRAGMA user_version = 6;
             COMMIT;",
        )?;
    }
    if version < 7 {
        // Without the path: 134 MB → 18 MB on 1.8 million entries, flat
        // view's filtered pages as fast (measured 2026-12-12); only its total
        // is slower, and it is counted after the first page shows.
        conn.execute_batch(
            "BEGIN;
             DROP INDEX IF EXISTS entries_ext;
             CREATE INDEX entries_ext ON entries (volume_id, ext) WHERE ext IS NOT NULL;
             PRAGMA user_version = 7;
             COMMIT;",
        )?;
    }
    if version < 8 {
        // Star ratings: one row per rated entry (unrated is no row).
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE ratings (
               entry_id INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
               stars INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
               updated_at INTEGER NOT NULL
             );
             CREATE INDEX ratings_stars ON ratings (stars);
             PRAGMA user_version = 8;
             COMMIT;",
        )?;
    }
    if version < 9 {
        // A thumbnail somebody chose (from the clipboard or a file): kept
        // through scans and changes of the file, until removed.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE entries ADD COLUMN thumb_custom INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 9;
             COMMIT;",
        )?;
    }
    if version < 10 {
        // Folder covers (`folder_covers`): only files with a thumbnail, so
        // small, and a folder's pictures are a short range of them.
        conn.execute_batch(
            "BEGIN;
             CREATE INDEX IF NOT EXISTS entries_cover ON entries (volume_id, path) WHERE kind = 0 AND has_thumb IN (1, 3);
             CREATE INDEX IF NOT EXISTS entries_cover_parent ON entries (parent_id, mtime) WHERE kind = 0 AND has_thumb IN (1, 3);
             PRAGMA user_version = 10;
             COMMIT;",
        )?;
    }
    if version < 11 {
        // Where an item came from (a link, or any text): typed, or read from
        // the file's own `user.xdg.origin.url` (`from_file`). An empty `url`
        // is a source cleared by hand: shown as none, and the file's own is
        // not read into it again.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE sources (
               entry_id INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
               url TEXT NOT NULL,
               from_file INTEGER NOT NULL DEFAULT 0,
               updated_at INTEGER NOT NULL
             );
             CREATE VIRTUAL TABLE sources_fts USING fts5 (
               url, content = 'sources', content_rowid = 'entry_id', tokenize = 'trigram'
             );
             CREATE TRIGGER sources_ai AFTER INSERT ON sources BEGIN
               INSERT INTO sources_fts (rowid, url) VALUES (new.entry_id, new.url);
             END;
             CREATE TRIGGER sources_ad AFTER DELETE ON sources BEGIN
               INSERT INTO sources_fts (sources_fts, rowid, url) VALUES ('delete', old.entry_id, old.url);
             END;
             CREATE TRIGGER sources_au AFTER UPDATE ON sources BEGIN
               INSERT INTO sources_fts (sources_fts, rowid, url) VALUES ('delete', old.entry_id, old.url);
               INSERT INTO sources_fts (rowid, url) VALUES (new.entry_id, new.url);
             END;
             PRAGMA user_version = 11;
             COMMIT;",
        )?;
    }
    if version < 12 {
        // Items gone from their disk (trashed, deleted or moved outside, or
        // excluded) wait here with what the catalog knew about them until
        // Clean Up Catalog, and get it back if they return (`park`,
        // `unpark`). Their thumbnail files stay under `old_id`.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE gone (
               id INTEGER PRIMARY KEY,
               old_id INTEGER NOT NULL,
               volume_id INTEGER NOT NULL REFERENCES volumes(id) ON DELETE CASCADE,
               path TEXT NOT NULL,
               name TEXT NOT NULL,
               kind INTEGER NOT NULL,
               size INTEGER NOT NULL,
               mtime INTEGER,
               quick_hash BLOB,
               content_hash BLOB,
               inode INTEGER,
               has_thumb INTEGER NOT NULL,
               thumb_custom INTEGER NOT NULL,
               note TEXT,
               rating INTEGER,
               source_url TEXT,
               source_from_file INTEGER,
               gone_at INTEGER NOT NULL
             );
             CREATE INDEX gone_path ON gone (volume_id, path);
             CREATE INDEX gone_name ON gone (volume_id, name, size);
             CREATE TABLE gone_tags (
               gone_id INTEGER NOT NULL REFERENCES gone(id) ON DELETE CASCADE,
               tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
               PRIMARY KEY (gone_id, tag_id)
             );
             PRAGMA user_version = 12;
             COMMIT;",
        )?;
    }
    Ok(())
}

/// Whether opening this catalog changes its format first (which can take a
/// while on a big one).
pub fn needs_migration(path: &Path) -> bool {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(path, flags)
        .and_then(|c| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)))
        .is_ok_and(|v| v < SCHEMA_VERSION)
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

// ---- size -------------------------------------------------------------------

/// The database's size in bytes (its pages; the `-wal` file apart).
pub fn db_bytes(conn: &Connection) -> i64 {
    let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap_or(0);
    pages * page_size(conn)
}

/// Bytes the database holds unused (deleted rows), given back by Clean Up
/// Catalog (`CatalogDir::clean_up`).
pub fn free_bytes(conn: &Connection) -> i64 {
    let pages: i64 = conn.query_row("PRAGMA freelist_count", [], |r| r.get(0)).unwrap_or(0);
    pages * page_size(conn)
}

fn page_size(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap_or(4096)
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

/// Gives a volume a new identity (Locate…): where it is found from now on.
/// Its entries, and all that hangs on them, stay.
pub fn set_volume_identity(conn: &Connection, id: i64, v: &NewVolume) -> Result<()> {
    conn.execute(
        "UPDATE volumes SET fs_uuid = ?2, fs_label = ?3, fs_type = ?4, capacity = ?5, root_rel = ?6, last_path = ?7 WHERE id = ?1",
        params![id, v.fs_uuid, v.fs_label, v.fs_type, v.capacity, v.root_rel, v.last_path],
    )?;
    Ok(())
}

/// A spread of a volume's files (path and size), at most `n`, to compare
/// with a folder that may hold the same disk.
pub fn sample_files(conn: &Connection, volume_id: i64, n: usize) -> Result<Vec<(String, i64)>> {
    let mut st = conn.prepare(
        "SELECT path, size FROM entries WHERE volume_id = ?1 AND kind = 0
         ORDER BY (id * 2654435761) % 1000003 LIMIT ?2",
    )?;
    let rows = st.query_map(params![volume_id, n as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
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
    let tx = write_tx(conn)?;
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
    // Its parked items move along (their thumbnails go with the others).
    tx.execute(
        "UPDATE gone SET volume_id = ?1, path = CASE WHEN path = '' THEN ?2 ELSE ?2 || '/' || path END WHERE volume_id = ?3",
        params![new, prefix, old],
    )?;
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
    let tx = write_tx(conn)?;
    tx.execute("DELETE FROM entries WHERE volume_id = ?1", [id])?;
    tx.execute("DELETE FROM gone WHERE volume_id = ?1", [id])?;
    tx.execute("DELETE FROM excludes WHERE volume_id = ?1", [id])?;
    tx.execute("DELETE FROM volumes WHERE id = ?1", [id])?;
    tx.commit()
}

/// What removing a volume loses: files (and links), folders, entries with
/// tags, a note, a rating or a source, and identical sets with a copy on it.
pub fn volume_losses(conn: &Connection, id: i64) -> Result<(i64, i64, i64, i64)> {
    let (files, folders): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(kind IN (0, 3)), 0), COALESCE(SUM(kind IN (1, 2, 4) AND path <> ''), 0) FROM entries WHERE volume_id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let marked: i64 = conn.query_row(
        "SELECT COUNT(*) FROM entries e WHERE e.volume_id = ?1
           AND (EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id) OR EXISTS (SELECT 1 FROM notes n WHERE n.entry_id = e.id)
                OR EXISTS (SELECT 1 FROM ratings r WHERE r.entry_id = e.id) OR EXISTS (SELECT 1 FROM sources o WHERE o.entry_id = e.id AND o.url <> ''))",
        [id],
        |r| r.get(0),
    )?;
    let sets: i64 = conn.query_row(
        "SELECT COUNT(*) FROM dupe_sets d WHERE d.state = 'open'
           AND EXISTS (SELECT 1 FROM entries e WHERE e.volume_id = ?1 AND e.content_hash = d.content_hash)",
        [id],
        |r| r.get(0),
    )?;
    Ok((files, folders, marked, sets))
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
    let mut patterns: Vec<String> = st.query_map([volume_id], |r| r.get(0))?.collect::<Result<_>>()?;
    if exclude_hidden(conn) {
        patterns.push(HIDDEN_PATTERN.to_string());
    }
    Ok(patterns)
}

pub fn add_exclude(conn: &Connection, volume_id: Option<i64>, pattern: &str) -> Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM excludes WHERE volume_id IS ?1 AND pattern = ?2)",
        params![volume_id, pattern],
        |r| r.get(0),
    )?;
    if !exists {
        conn.execute("INSERT INTO excludes (volume_id, pattern) VALUES (?1, ?2)", params![volume_id, pattern])?;
        crate::exclude::changed();
    }
    Ok(())
}

pub fn remove_exclude(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM excludes WHERE id = ?1", [id])?;
    crate::exclude::changed();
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
    children_page(conn, volume_id, parent_id, &ListFilter::default(), None, usize::MAX)
}

/// What a listing leaves out: files not of the filter's types (`ext`, an SQL
/// condition on `e.ext`; folders always stay) and, unless shown, excluded
/// folders.
#[derive(Clone, Debug, Default)]
pub struct ListFilter {
    pub ext: Option<String>,
    pub hide_excluded: bool,
    /// Names starting with a dot (Show Hidden Files off).
    pub hide_hidden: bool,
}

impl ListFilter {
    fn sql(&self) -> String {
        let mut c = String::new();
        if self.hide_excluded {
            c.push_str(" AND e.kind <> 2");
        }
        if self.hide_hidden {
            c.push_str(" AND e.name NOT LIKE '.%'");
        }
        if let Some(x) = &self.ext {
            c.push_str(&format!(" AND (e.kind IN (1, 2, 4) OR {x})"));
        }
        c
    }
}

/// Where a page of a folder ends: the last row's place in the order
/// (folders first, name without case, id). The next page starts after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderKey {
    pub group: i64,
    pub name: String,
    pub id: i64,
}

impl FolderKey {
    pub fn of(e: &Entry) -> Self {
        Self { group: if matches!(e.kind, KIND_DIR | KIND_EXCLUDED | KIND_CATALOG) { 0 } else { 1 }, name: e.name.clone(), id: e.id }
    }
}

/// One page of a folder's children, after `after` (keyset paging: page
/// 9,000 costs what page 1 does), at most `limit`.
pub fn children_page(conn: &Connection, volume_id: i64, parent_id: i64, filter: &ListFilter, after: Option<&FolderKey>, limit: usize) -> Result<Vec<Entry>> {
    const GROUP: &str = "CASE WHEN e.kind IN (1, 2, 4) THEN 0 ELSE 1 END";
    let keyset = if after.is_some() { format!(" AND ({GROUP}, e.name COLLATE NOCASE, e.id) > (?3, ?4, ?5)") } else { String::new() };
    let mut st = conn.prepare_cached(&format!(
        "SELECT {ENTRY_COLS} FROM entries e WHERE e.volume_id = ?1 AND e.parent_id = ?2{}{keyset}
         ORDER BY {GROUP}, e.name COLLATE NOCASE, e.id LIMIT ?6",
        filter.sql()
    ))?;
    let (g, n, i) = after.map(|k| (k.group, k.name.as_str(), k.id)).unwrap_or((0, "", 0));
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = st.query_map(params![volume_id, parent_id, g, n, i, limit], entry_from_row)?;
    rows.collect()
}

/// How many children a folder lists under `filter`.
pub fn children_count(conn: &Connection, volume_id: i64, parent_id: i64, filter: &ListFilter) -> Result<i64> {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM entries e WHERE e.volume_id = ?1 AND e.parent_id = ?2{}", filter.sql()),
        params![volume_id, parent_id],
        |r| r.get(0),
    )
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
           has_thumb = CASE WHEN entries.thumb_custom = 1
                              OR (entries.kind = excluded.kind AND entries.size = excluded.size
                                  AND entries.mtime IS excluded.mtime)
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

/// Marks a thumbnail as one somebody chose (`has_thumb`: its format), or
/// (`None`) makes the entry's own one wanted again.
pub fn set_custom_thumb(conn: &Connection, id: i64, has_thumb: Option<i64>) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET has_thumb = ?2, thumb_custom = ?3 WHERE id = ?1")?
        .execute(params![id, has_thumb.unwrap_or(0), has_thumb.is_some()])?;
    Ok(())
}

/// Every custom thumbnail: volume, entry id, `has_thumb` (for backups).
pub fn custom_thumbs(conn: &Connection) -> Result<Vec<(i64, i64, i64)>> {
    let mut st = conn.prepare("SELECT volume_id, id, has_thumb FROM entries WHERE thumb_custom = 1 AND has_thumb IN (1, 3)")?;
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
}

/// The custom thumbnails at `path` and below it: id, path, `has_thumb`.
pub fn custom_thumbs_below(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<(i64, String, i64)>> {
    let mut st = conn.prepare(&format!(
        "SELECT id, path, has_thumb FROM entries WHERE volume_id = ?1 AND thumb_custom = 1 AND has_thumb IN (1, 3) AND {}",
        subtree_cond(2)
    ))?;
    st.query_map(params![volume_id, path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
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

/// A folder's cover: up to four of its pictures (id, `has_thumb`), its own
/// newest first, then from its subfolders in path order. With `hidden`
/// false, nothing named with a dot or inside such a folder.
pub fn folder_cover(conn: &Connection, volume_id: i64, folder_id: i64, path: &str, hidden: bool) -> Result<Vec<(i64, i64)>> {
    let dot = if hidden { "" } else { " AND name NOT LIKE '.%'" };
    let mut out: Vec<(i64, i64)> = conn
        .prepare_cached(&format!(
            "SELECT id, has_thumb FROM entries WHERE parent_id = ?1 AND kind = 0 AND has_thumb IN (1, 3){dot} ORDER BY mtime DESC LIMIT 4"
        ))?
        .query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    if out.len() < 4 {
        let (lo, hi) = below_range(path);
        let hidden_dirs = if hidden { "" } else { " AND instr('/' || substr(path, length(?2) + 1), '/.') = 0" };
        let mut st = conn.prepare_cached(&format!(
            "SELECT id, has_thumb FROM entries WHERE volume_id = ?1 AND path > ?2 AND path < ?3 \
             AND kind = 0 AND has_thumb IN (1, 3) AND parent_id <> ?4{dot}{hidden_dirs} ORDER BY path LIMIT ?5"
        ))?;
        let more = st.query_map(params![volume_id, lo, hi, folder_id, 4 - out.len() as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        for m in more {
            out.push(m?);
        }
    }
    Ok(out)
}

/// Files below a folder without a thumbnail that a cover could use, its
/// own newest first (a few dozen: the caller keeps the pictures and videos).
pub fn cover_candidates(conn: &Connection, volume_id: i64, folder_id: i64, path: &str, hidden: bool) -> Result<Vec<(i64, String)>> {
    let dot = if hidden { "" } else { " AND name NOT LIKE '.%'" };
    let mut out: Vec<(i64, String)> = conn
        .prepare_cached(&format!(
            "SELECT id, path FROM entries WHERE volume_id = ?1 AND parent_id = ?2 AND kind = 0 AND has_thumb = 0{dot} ORDER BY mtime DESC LIMIT 40"
        ))?
        .query_map([volume_id, folder_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    let (lo, hi) = below_range(path);
    let hidden_dirs = if hidden { "" } else { " AND instr('/' || substr(path, length(?2) + 1), '/.') = 0" };
    let mut st = conn.prepare_cached(&format!(
        "SELECT id, path FROM entries WHERE volume_id = ?1 AND path > ?2 AND path < ?3 \
         AND kind = 0 AND has_thumb = 0 AND parent_id <> ?4{dot}{hidden_dirs} ORDER BY path LIMIT 40"
    ))?;
    for m in st.query_map(params![volume_id, lo, hi, folder_id], |r| Ok((r.get(0)?, r.get(1)?)))? {
        out.push(m?);
    }
    Ok(out)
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

/// Parks the rows matching `cond` (on `entries e`, parameters from ?2 on,
/// ?1 the disk) before they are deleted: each that carries something the
/// catalog cannot read again from the disk (tags, a note, a rating, a
/// source, hashes or a thumbnail) goes to `gone`, with its tags, until Clean
/// Up Catalog. Rows with none of these come back the same from a scan.
/// Returns how many were parked.
fn park_where(conn: &Connection, volume_id: i64, cond: &str, extra: &[&dyn rusqlite::ToSql]) -> Result<usize> {
    let before: i64 = conn.query_row("SELECT coalesce(max(id), 0) FROM gone", [], |r| r.get(0))?;
    let mut params: Vec<&dyn rusqlite::ToSql> = vec![&volume_id];
    params.extend_from_slice(extra);
    let now = now();
    let n_now = params.len() + 1;
    params.push(&now);
    let n = conn.execute(
        &format!(
            "INSERT INTO gone (old_id, volume_id, path, name, kind, size, mtime, quick_hash, content_hash, inode,
                               has_thumb, thumb_custom, note, rating, source_url, source_from_file, gone_at)
             SELECT e.id, e.volume_id, e.path, e.name, e.kind, e.size, e.mtime, e.quick_hash, e.content_hash, e.inode,
                    CASE WHEN e.has_thumb IN (1, 3) THEN e.has_thumb ELSE 0 END, e.thumb_custom,
                    (SELECT text FROM notes WHERE entry_id = e.id), (SELECT stars FROM ratings WHERE entry_id = e.id),
                    (SELECT url FROM sources WHERE entry_id = e.id), (SELECT from_file FROM sources WHERE entry_id = e.id), ?{n_now}
             FROM entries e
             WHERE e.volume_id = ?1 AND ({cond})
               AND (e.has_thumb IN (1, 3) OR e.quick_hash IS NOT NULL OR e.content_hash IS NOT NULL
                    OR EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id)
                    OR EXISTS (SELECT 1 FROM notes n WHERE n.entry_id = e.id)
                    OR EXISTS (SELECT 1 FROM ratings r WHERE r.entry_id = e.id)
                    OR EXISTS (SELECT 1 FROM sources o WHERE o.entry_id = e.id))"
        ),
        params.as_slice(),
    )?;
    if n > 0 {
        conn.execute(
            "INSERT OR IGNORE INTO gone_tags (gone_id, tag_id)
             SELECT g.id, t.tag_id FROM gone g JOIN entry_tags t ON t.entry_id = g.old_id WHERE g.id > ?1",
            [before],
        )?;
    }
    Ok(n)
}

/// Parks `path` and everything below it (`park_where`).
pub fn park_subtree(conn: &Connection, volume_id: i64, path: &str) -> Result<usize> {
    park_where(conn, volume_id, &subtree_cond(2).replace("path", "e.path"), &[&path])
}

/// Parks what is below the folder `path`, not the folder itself.
pub fn park_below(conn: &Connection, volume_id: i64, path: &str) -> Result<usize> {
    let (lo, hi) = below_range(path);
    park_where(conn, volume_id, "e.path > ?2 AND e.path < ?3", &[&lo, &hi])
}

/// Parks the entries of `path` not seen by the scan of `generation`.
pub fn park_stale(conn: &Connection, volume_id: i64, path: &str, generation: i64) -> Result<usize> {
    let cond = format!("e.generation < ?3 AND {}", subtree_cond(2).replace("path", "e.path"));
    park_where(conn, volume_id, &cond, &[&path, &generation])
}

/// How many code files and links (`code_sql`) the catalog holds, and how
/// many of them have tags, a note, a rating or a source.
pub fn code_count(conn: &Connection) -> Result<(i64, i64)> {
    conn.query_row(
        &format!(
            "SELECT count(*),
                    coalesce(sum(EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id)
                              OR EXISTS (SELECT 1 FROM notes n WHERE n.entry_id = e.id)
                              OR EXISTS (SELECT 1 FROM ratings r WHERE r.entry_id = e.id)
                              OR EXISTS (SELECT 1 FROM sources o WHERE o.entry_id = e.id AND o.url <> '')), 0)
             FROM entries e WHERE {}",
            code_sql()
        ),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

/// Takes the code files and links of a disk out of the catalog (Exclude
/// Code Files switched on): parked like any deleted item, their sizes taken
/// off their folders' (one update per folder holding some). Returns how
/// many went.
pub fn remove_code(conn: &Connection, volume_id: i64) -> Result<usize> {
    let by_folder: Vec<(i64, String, i64)> = conn
        .prepare(&format!(
            "SELECT p.id, p.path, sum(e.size) FROM entries e JOIN entries p ON p.id = e.parent_id
             WHERE e.volume_id = ?1 AND {} GROUP BY p.id",
            code_sql()
        ))?
        .query_map([volume_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_>>()?;
    for (id, path, bytes) in by_folder.into_iter().filter(|f| f.2 != 0) {
        conn.execute("UPDATE entries SET size = size - ?2 WHERE id = ?1", params![id, bytes])?;
        adjust_ancestors(conn, volume_id, &path, -bytes)?;
    }
    park_where(conn, volume_id, &code_sql(), &[])?;
    conn.execute(&format!("DELETE FROM entries AS e WHERE e.volume_id = ?1 AND {}", code_sql()), [volume_id])
}

/// How many items wait in `gone`.
pub fn gone_count(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT count(*) FROM gone", [], |r| r.get(0))
}

/// Forgets every parked item (Clean Up Catalog).
pub fn clear_gone(conn: &Connection) -> Result<usize> {
    conn.execute("DELETE FROM gone_tags", [])?;
    conn.execute("DELETE FROM gone", [])
}

/// What `unpark` gave back.
#[derive(Debug, Default)]
pub struct Unparked {
    /// Items that got their tags, notes, hashes or thumbnail back.
    pub items: usize,
    /// Of those, items with tags, a note, a rating or a source.
    pub marked: usize,
    /// Thumbnail files to rename from a parked id to the new one:
    /// (volume, old id, new id, `has_thumb`).
    pub thumbs: Vec<(i64, i64, i64, i64)>,
}

/// Entries added to `volume_id` since `max_before` (below `path`) that are
/// items come back: each takes what was parked for it. A parked item
/// matches at the same path and kind (and for a file or link the same size
/// and mtime): restored from the Trash, put back, included again.
/// Otherwise a file matches by name, size and mtime elsewhere on the disk,
/// when exactly one parked file does: moved outside Catalogger. Tags, note,
/// rating and source go to the entry where it has none (a typed source
/// wins over one read from the file), hashes where it has none, and the
/// thumbnail when no entry uses its old id now (the caller renames the file).
pub fn unpark(conn: &Connection, volume_id: i64, path: &str, max_before: i64) -> Result<Unparked> {
    let mut out = Unparked::default();
    let any: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM gone WHERE volume_id = ?1)", [volume_id], |r| r.get(0))?;
    if !any {
        return Ok(out);
    }
    let added: Vec<(i64, String, String, i64, i64, Option<i64>)> = {
        let mut st = conn.prepare(&format!(
            "SELECT id, path, name, kind, size, mtime FROM entries WHERE volume_id = ?1 AND id > ?3 AND {}",
            subtree_cond(2)
        ))?;
        st.query_map(params![volume_id, path, max_before], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
            .collect::<Result<_>>()?
    };
    let sized = |kind: i64| kind == KIND_FILE || kind == KIND_LINK;
    for (id, epath, name, kind, size, mtime) in added {
        let same_path: Option<i64> = conn
            .prepare_cached(
                "SELECT id FROM gone WHERE volume_id = ?1 AND path = ?2 AND kind = ?3
                   AND (?4 = 0 OR (size = ?5 AND mtime IS ?6)) ORDER BY id DESC LIMIT 1",
            )?
            .query_row(params![volume_id, epath, kind, sized(kind) as i64, size, mtime], |r| r.get(0))
            .optional()?;
        let g = match same_path {
            Some(g) => Some(g),
            None if kind == KIND_FILE => {
                let ids: Vec<i64> = conn
                    .prepare_cached("SELECT id FROM gone WHERE volume_id = ?1 AND name = ?2 AND size = ?3 AND kind = 0 AND mtime IS ?4 LIMIT 2")?
                    .query_map(params![volume_id, name, size, mtime], |r| r.get(0))?
                    .collect::<Result<_>>()?;
                if let [g] = ids.as_slice() { Some(*g) } else { None }
            }
            None => None,
        };
        let Some(g) = g else { continue };
        give_back(conn, g, id, &mut out)?;
    }
    Ok(out)
}

/// Puts what was parked as `gone` row `g` on entry `id`, then forgets it.
fn give_back(conn: &Connection, g: i64, id: i64, out: &mut Unparked) -> Result<()> {
    type Row = (i64, i64, Option<Vec<u8>>, Option<Vec<u8>>, Option<i64>, i64, i64, Option<String>, Option<i64>, Option<String>, Option<i64>);
    let (old_id, volume_id, quick, content, inode, has_thumb, custom, note, rating, url, from_file): Row = conn.query_row(
        "SELECT old_id, volume_id, quick_hash, content_hash, inode, has_thumb, thumb_custom, note, rating, source_url, source_from_file FROM gone WHERE id = ?1",
        [g],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?)),
    )?;
    let now = now();
    let tags = conn.execute("INSERT OR IGNORE INTO entry_tags (entry_id, tag_id) SELECT ?1, tag_id FROM gone_tags WHERE gone_id = ?2", params![id, g])?;
    let mut marked = tags > 0;
    if let Some(text) = &note {
        marked |= conn.execute("INSERT OR IGNORE INTO notes (entry_id, text, updated_at) VALUES (?1, ?2, ?3)", params![id, text, now])? > 0;
    }
    if let Some(stars) = rating {
        marked |= conn.execute("INSERT OR IGNORE INTO ratings (entry_id, stars, updated_at) VALUES (?1, ?2, ?3)", params![id, stars, now])? > 0;
    }
    if let Some(url) = &url {
        let typed = from_file == Some(0);
        let verb = if typed { "INSERT OR REPLACE" } else { "INSERT OR IGNORE" };
        marked |= conn.execute(&format!("{verb} INTO sources (entry_id, url, from_file, updated_at) VALUES (?1, ?2, ?3, ?4)"), params![id, url, from_file.unwrap_or(0), now])? > 0
            && !url.is_empty();
    }
    if quick.is_some() || content.is_some() {
        conn.execute(
            "UPDATE entries SET quick_hash = ?2, content_hash = ?3, inode = ?4 WHERE id = ?1 AND quick_hash IS NULL AND content_hash IS NULL",
            params![id, quick, content, inode],
        )?;
    }
    if has_thumb != 0 {
        // The file under the old id is another's when an entry has that id
        // now, or had it after this one left (ids are reused): then a new
        // thumbnail is made.
        let taken: bool = old_id != id
            && conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM entries WHERE id = ?1) OR EXISTS (SELECT 1 FROM gone WHERE old_id = ?1 AND id > ?2)",
                params![old_id, g],
                |r| r.get(0),
            )?;
        if !taken {
            conn.execute("UPDATE entries SET has_thumb = ?2, thumb_custom = ?3 WHERE id = ?1", params![id, has_thumb, custom])?;
            if old_id != id {
                out.thumbs.push((volume_id, old_id, id, has_thumb));
            }
        }
    }
    conn.execute("DELETE FROM gone WHERE id = ?1", [g])?;
    out.items += 1;
    out.marked += marked as usize;
    Ok(())
}

/// Deletes everything below the folder `path`, not the folder itself.
/// Returns the ids that had thumbnails.
pub fn delete_below(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<i64>> {
    let (lo, hi) = below_range(path);
    let mut st = conn.prepare("SELECT id FROM entries WHERE volume_id = ?1 AND path > ?2 AND path < ?3 AND has_thumb IN (1, 3)")?;
    let thumbs = st.query_map(params![volume_id, lo, hi], |r| r.get(0))?.collect::<Result<Vec<i64>>>()?;
    conn.execute("DELETE FROM entries WHERE volume_id = ?1 AND path > ?2 AND path < ?3", params![volume_id, lo, hi])?;
    Ok(thumbs)
}

/// How many entries are below the folder `path`, and how many of them have
/// tags, a note, a rating or a source.
pub fn count_below_marked(conn: &Connection, volume_id: i64, path: &str) -> Result<(i64, i64)> {
    let (lo, hi) = below_range(path);
    conn.query_row(
        "SELECT count(*),
                coalesce(sum(EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id)
                          OR EXISTS (SELECT 1 FROM notes n WHERE n.entry_id = e.id)
                          OR EXISTS (SELECT 1 FROM ratings r WHERE r.entry_id = e.id) OR EXISTS (SELECT 1 FROM sources o WHERE o.entry_id = e.id AND o.url <> '')), 0)
         FROM entries e WHERE e.volume_id = ?1 AND e.path > ?2 AND e.path < ?3",
        params![volume_id, lo, hi],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

/// The excluded folders at or below `path` (This Folder, Including Not
/// Indexed walks their insides).
pub fn excluded_below(conn: &Connection, volume_id: i64, path: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare(&format!("SELECT path FROM entries WHERE volume_id = ?1 AND kind = {KIND_EXCLUDED} AND {}", subtree_cond(2)))?;
    let rows = st.query_map(params![volume_id, path], |r| r.get(0))?;
    rows.collect()
}

/// Deletes what is below the excluded folders at or under `path` (rows a
/// scan wrote there before it heard of the exclude). Returns ids with
/// thumbnails.
pub fn clear_below_excluded(conn: &Connection, volume_id: i64, path: &str) -> Result<()> {
    let (lo, hi) = below_range(path);
    let excluded: Vec<String> = conn
        .prepare("SELECT path FROM entries WHERE volume_id = ?1 AND kind = 2 AND path > ?2 AND path < ?3")?
        .query_map(params![volume_id, lo, hi], |r| r.get(0))?
        .collect::<Result<_>>()?;
    for p in excluded {
        park_below(conn, volume_id, &p)?;
        delete_below(conn, volume_id, &p)?;
    }
    Ok(())
}

/// Sets the size of every folder at or below `path`, and of the folders
/// above it, to the total of the files below each, from the catalog. For
/// when folders were excluded while a scan was summing them up.
pub fn recompute_sizes(conn: &Connection, volume_id: i64, path: &str) -> Result<()> {
    let (lo, hi) = below_range(path);
    let mut folders: Vec<String> = conn
        .prepare("SELECT path FROM entries WHERE volume_id = ?1 AND kind = 1 AND path > ?2 AND path < ?3")?
        .query_map(params![volume_id, lo, hi], |r| r.get(0))?
        .collect::<Result<_>>()?;
    // The folder itself and those above it.
    let mut p = path;
    loop {
        folders.push(p.to_string());
        if p.is_empty() {
            break;
        }
        p = p.rfind('/').map(|i| &p[..i]).unwrap_or("");
    }
    let mut sum = conn.prepare_cached("SELECT COALESCE(SUM(size), 0) FROM entries WHERE volume_id = ?1 AND kind = 0 AND path > ?2 AND path < ?3")?;
    let mut set = conn.prepare_cached("UPDATE entries SET size = ?3 WHERE volume_id = ?1 AND path = ?2")?;
    for f in folders {
        let (lo, hi) = below_range(&f);
        let total: i64 = sum.query_row(params![volume_id, lo, hi], |r| r.get(0))?;
        set.execute(params![volume_id, f, total])?;
    }
    Ok(())
}

/// Deletes what a scan of `path` did not see again, parked first
/// (`park_stale`). Returns how many rows went.
pub fn delete_stale(conn: &Connection, volume_id: i64, path: &str, generation: i64) -> Result<usize> {
    park_stale(conn, volume_id, path, generation)?;
    conn.execute(
        &format!("DELETE FROM entries WHERE volume_id = ?1 AND generation < ?3 AND {}", subtree_cond(2)),
        params![volume_id, path, generation],
    )
}

/// Moves `old` (and everything below it) to `new` within one volume.
/// Runs `f` in a transaction of its own, or in the caller's if one is open.
/// Folds the WAL into the database and empties it (after a scan, when a
/// catalog closes). Skipped quietly while another connection reads.
pub fn checkpoint(conn: &Connection) {
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
}

/// A transaction that takes the write lock at once, waiting (busy timeout)
/// for a scan's next commit. A plain one reads first and, when a scan has
/// committed meanwhile, fails at its first write with "database is locked"
/// without waiting (WAL: its snapshot is stale).
pub fn write_tx(conn: &Connection) -> Result<rusqlite::Transaction<'_>> {
    rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
}

fn in_tx<T>(conn: &Connection, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    if !conn.is_autocommit() {
        return f(conn);
    }
    let tx = write_tx(conn)?;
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
/// forgotten: the tags, note, rating and source of each that has exactly one
/// look-alike (kind, size, mtime) among the entries added since `max_before`
/// move to it,
/// so a file renamed or moved outside Catalogger keeps them. Ambiguous
/// matches carry nothing.
pub fn carry_marks(conn: &Connection, volume_id: i64, path: &str, generation: i64, max_before: i64) -> Result<usize> {
    let mut st = conn.prepare(&format!(
        "SELECT s.id, n.id FROM entries s
         JOIN entries n ON n.volume_id = s.volume_id AND n.id > ?4 AND n.kind = s.kind
                       AND n.size = s.size AND n.mtime IS s.mtime
         WHERE s.volume_id = ?1 AND s.generation < ?3 AND {}
           AND (EXISTS (SELECT 1 FROM entry_tags WHERE entry_id = s.id) OR EXISTS (SELECT 1 FROM notes WHERE entry_id = s.id)
                OR EXISTS (SELECT 1 FROM ratings WHERE entry_id = s.id) OR EXISTS (SELECT 1 FROM sources WHERE entry_id = s.id))",
        subtree_cond(2).replace("path", "s.path")
    ))?;
    let pairs: Vec<(i64, i64)> = st.query_map(params![volume_id, path, generation, max_before], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    let count = |f: &dyn Fn(&(i64, i64)) -> i64, v: i64| pairs.iter().filter(|p| f(p) == v).count();
    let mut moved = 0;
    for &(s, n) in &pairs {
        if count(&|p| p.0, s) == 1 && count(&|p| p.1, n) == 1 {
            conn.execute("UPDATE OR IGNORE entry_tags SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            conn.execute("UPDATE OR IGNORE notes SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            conn.execute("UPDATE OR IGNORE ratings SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            // The new entry may have read its file's own source; a typed one
            // (or one cleared by hand) wins.
            conn.execute(
                "DELETE FROM sources WHERE entry_id = ?2 AND from_file = 1
                   AND EXISTS (SELECT 1 FROM sources WHERE entry_id = ?1 AND from_file = 0)",
                params![s, n],
            )?;
            conn.execute("UPDATE OR IGNORE sources SET entry_id = ?2 WHERE entry_id = ?1", params![s, n])?;
            moved += 1;
        }
    }
    Ok(moved)
}

/// Gives the entries copied from `from` (volume, path) to `to` the tags,
/// notes, ratings and sources of their originals, matched by their path
/// below the copied item. What a copy has already is kept, but a source it
/// read from its own file gives way to the original's.
pub fn copy_marks(conn: &Connection, from: (i64, &str), to: (i64, &str)) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO sources (entry_id, url, from_file, updated_at)
             SELECT d.id, t.url, t.from_file, t.updated_at FROM sources t
             JOIN entries s ON s.id = t.entry_id
             JOIN entries d ON d.volume_id = ?3 AND d.path = ?4 || substr(s.path, length(?2) + 1)
             WHERE s.volume_id = ?1 AND {}
             ON CONFLICT (entry_id) DO UPDATE SET url = excluded.url, from_file = excluded.from_file, updated_at = excluded.updated_at
             WHERE sources.from_file = 1",
            subtree_cond(2).replace("path", "s.path")
        ),
        params![from.0, from.1, to.0, to.1],
    )?;
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO ratings (entry_id, stars, updated_at)
             SELECT d.id, t.stars, t.updated_at FROM ratings t
             JOIN entries s ON s.id = t.entry_id
             JOIN entries d ON d.volume_id = ?3 AND d.path = ?4 || substr(s.path, length(?2) + 1)
             WHERE s.volume_id = ?1 AND {}",
            subtree_cond(2).replace("path", "s.path")
        ),
        params![from.0, from.1, to.0, to.1],
    )?;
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

/// Gives one entry the marks of another (a merge): tags are joined; the
/// note, rating and source are `from`'s where `to` has none, or with
/// `incoming_wins` wherever `from` has one (a source read from the file is
/// always replaced, as in `copy_marks`).
pub fn merge_marks(conn: &Connection, from: i64, to: i64, incoming_wins: bool) -> Result<()> {
    // An upsert, not INSERT OR REPLACE, so the notes' search triggers run.
    let wins = |set: &str| if incoming_wins { format!("DO UPDATE SET {set}, updated_at = excluded.updated_at") } else { "DO NOTHING".into() };
    conn.execute(
        &format!("INSERT INTO ratings (entry_id, stars, updated_at) SELECT ?2, stars, updated_at FROM ratings WHERE entry_id = ?1 ON CONFLICT (entry_id) {}", wins("stars = excluded.stars")),
        params![from, to],
    )?;
    conn.execute(
        &format!("INSERT INTO notes (entry_id, text, updated_at) SELECT ?2, text, updated_at FROM notes WHERE entry_id = ?1 ON CONFLICT (entry_id) {}", wins("text = excluded.text")),
        params![from, to],
    )?;
    conn.execute("INSERT OR IGNORE INTO entry_tags (entry_id, tag_id) SELECT ?2, tag_id FROM entry_tags WHERE entry_id = ?1", params![from, to])?;
    conn.execute(
        &format!(
            "INSERT INTO sources (entry_id, url, from_file, updated_at)
             SELECT ?2, url, from_file, updated_at FROM sources WHERE entry_id = ?1
             ON CONFLICT (entry_id) DO UPDATE SET url = excluded.url, from_file = excluded.from_file, updated_at = excluded.updated_at
             WHERE {}",
            if incoming_wins { "excluded.url <> '' OR sources.from_file = 1" } else { "sources.from_file = 1" }
        ),
        params![from, to],
    )?;
    Ok(())
}

/// Forgets an entry's hashes (its content changed under the same size and
/// time, as a replaced file can).
pub fn clear_hashes(conn: &Connection, id: i64) -> Result<()> {
    conn.prepare_cached("UPDATE entries SET quick_hash = NULL, content_hash = NULL, inode = NULL WHERE id = ?1")?.execute([id])?;
    Ok(())
}

// ---- ratings ----------------------------------------------------------------

/// The ratings (1–5 stars) of each of `entry_ids` that has one.
pub fn ratings_of(conn: &Connection, entry_ids: &[i64]) -> Result<std::collections::HashMap<i64, u8>> {
    let mut st = conn.prepare_cached("SELECT stars FROM ratings WHERE entry_id = ?1")?;
    let mut out = std::collections::HashMap::new();
    for id in entry_ids {
        if let Some(n) = st.query_row([id], |r| r.get::<_, u8>(0)).optional()? {
            out.insert(*id, n);
        }
    }
    Ok(out)
}

/// Sets the same rating on entries (`None`: unrated). Returns what each had
/// before, for Undo.
pub fn set_rating(conn: &Connection, entry_ids: &[i64], stars: Option<u8>) -> Result<Vec<(i64, Option<u8>)>> {
    let before = ratings_of(conn, entry_ids)?;
    in_tx(conn, |tx| {
        let mut del = tx.prepare_cached("DELETE FROM ratings WHERE entry_id = ?1")?;
        let mut put = tx.prepare_cached(
            "INSERT INTO ratings (entry_id, stars, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (entry_id) DO UPDATE SET stars = excluded.stars, updated_at = excluded.updated_at",
        )?;
        for id in entry_ids {
            match stars {
                Some(n) => put.execute(params![id, n.clamp(1, 5), now()])?,
                None => del.execute([id])?,
            };
        }
        Ok(())
    })?;
    Ok(entry_ids.iter().map(|id| (*id, before.get(id).copied())).collect())
}

/// Puts back ratings as `set_rating` returned them.
pub fn restore_ratings(conn: &Connection, before: &[(i64, Option<u8>)]) -> Result<()> {
    for (id, stars) in before {
        set_rating(conn, &[*id], *stars)?;
    }
    Ok(())
}

/// How many entries have 1, 2, 3, 4 and 5 stars.
pub fn rating_counts(conn: &Connection) -> Result<[i64; 5]> {
    let mut out = [0; 5];
    let mut st = conn.prepare_cached("SELECT stars, COUNT(*) FROM ratings GROUP BY stars")?;
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (s, n) = r?;
        if (1..=5).contains(&s) {
            out[s as usize - 1] = n;
        }
    }
    Ok(out)
}

/// An SQL condition (on `entries e`): rated `min` stars or more.
pub fn rated_at_least(min: u8) -> String {
    format!("e.id IN (SELECT entry_id FROM ratings WHERE stars >= {})", min.clamp(1, 5))
}

// ---- sources ----------------------------------------------------------------

/// Where an item came from, as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Empty: cleared by hand (shown as none).
    pub url: String,
    /// Read from the file's own attributes, not typed.
    pub from_file: bool,
}

/// The stored sources of each of `entry_ids` that has a row, cleared ones
/// (empty) included.
pub fn sources_of(conn: &Connection, entry_ids: &[i64]) -> Result<std::collections::HashMap<i64, Source>> {
    let mut st = conn.prepare_cached("SELECT url, from_file FROM sources WHERE entry_id = ?1")?;
    let mut out = std::collections::HashMap::new();
    for id in entry_ids {
        if let Some(s) = st.query_row([id], |r| Ok(Source { url: r.get(0)?, from_file: r.get(1)? })).optional()? {
            out.insert(*id, s);
        }
    }
    Ok(out)
}

/// Types the same source on entries (trimmed). A blank one clears it: an
/// entry that had a source keeps an empty row, so its file's own is not
/// read into it again.
pub fn set_source(conn: &Connection, entry_ids: &[i64], text: &str) -> Result<()> {
    let text = text.trim();
    in_tx(conn, |tx| {
        let mut clear = tx.prepare_cached("UPDATE sources SET url = '', from_file = 0, updated_at = ?2 WHERE entry_id = ?1 AND (url <> '' OR from_file = 1)")?;
        let mut put = tx.prepare_cached(
            "INSERT INTO sources (entry_id, url, from_file, updated_at) VALUES (?1, ?2, 0, ?3)
             ON CONFLICT (entry_id) DO UPDATE SET url = excluded.url, from_file = 0, updated_at = excluded.updated_at
             WHERE sources.url <> excluded.url OR sources.from_file = 1",
        )?;
        for id in entry_ids {
            if text.is_empty() {
                clear.execute(params![id, now()])?;
            } else {
                put.execute(params![id, text, now()])?;
            }
        }
        Ok(())
    })
}

/// Puts back sources as `sources_of` gave them before a change (`None`:
/// no row).
pub fn restore_sources(conn: &Connection, before: &[(i64, Option<Source>)]) -> Result<()> {
    in_tx(conn, |tx| {
        let mut del = tx.prepare_cached("DELETE FROM sources WHERE entry_id = ?1")?;
        let mut put = tx.prepare_cached(
            "INSERT INTO sources (entry_id, url, from_file, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (entry_id) DO UPDATE SET url = excluded.url, from_file = excluded.from_file, updated_at = excluded.updated_at",
        )?;
        for (id, s) in before {
            match s {
                None => del.execute([id])?,
                Some(s) => put.execute(params![id, s.url, s.from_file, now()])?,
            };
        }
        Ok(())
    })
}

/// The source a file says it came from (its attributes), for its entry: set
/// when it has none, or replaces one read from the file before; a typed or
/// cleared source stays.
pub fn source_from_file(conn: &Connection, entry_id: i64, url: &str) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO sources (entry_id, url, from_file, updated_at) VALUES (?1, ?2, 1, ?3)
         ON CONFLICT (entry_id) DO UPDATE SET url = excluded.url, updated_at = excluded.updated_at
         WHERE sources.from_file = 1 AND sources.url <> excluded.url",
    )?
    .execute(params![entry_id, url, now()])?;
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
    let words: Vec<String> = match crate::query::parse(query) {
        Ok(Some(node)) => crate::query::note_words(&node).into_iter().filter(|w| w.chars().count() >= 3).collect(),
        _ => Vec::new(),
    };
    let mut out = std::collections::HashMap::new();
    if words.is_empty() {
        return Ok(out);
    }
    // The notes of the rows shown, cut around the first match (only the rows
    // shown are looked at, so this costs nothing on big catalogs).
    let lowered: Vec<Vec<char>> = words.iter().map(|w| w.chars().flat_map(char::to_lowercase).collect()).collect();
    for (id, text) in notes_of(conn, entry_ids)? {
        if let Some(s) = snippet(&text, &lowered) {
            out.insert(id, s);
        }
    }
    Ok(out)
}

/// The part of `text` around the first of `words` (lowercase) found in it,
/// case folded, with `[` `]` around the match and `…` where it is cut. On
/// one line.
fn snippet(text: &str, words: &[Vec<char>]) -> Option<String> {
    let chars: Vec<char> = text.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
    let folded: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let (start, len) = words
        .iter()
        .filter(|w| !w.is_empty())
        .filter_map(|w| folded.windows(w.len()).position(|x| x == w.as_slice()).map(|p| (p, w.len())))
        .min()?;
    const BEFORE: usize = 60;
    const AFTER: usize = 140;
    let mut from = start.saturating_sub(BEFORE);
    let mut to = (start + len + AFTER).min(chars.len());
    // Cut at spaces where it can.
    if from > 0 && let Some(p) = chars[from..start].iter().position(|c| *c == ' ') {
        from += p + 1;
    }
    if to < chars.len() && let Some(p) = chars[start + len..to].iter().rposition(|c| *c == ' ') {
        to = start + len + p;
    }
    let part = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    out += &part(from, start);
    out.push('[');
    out += &part(start, start + len);
    out.push(']');
    out += &part(start + len, to);
    if to < chars.len() {
        out.push('…');
    }
    Some(out)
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

/// The inodes stored with the content hashes of `ids` (those that have one).
pub fn hashed_inodes(conn: &Connection, ids: &[i64]) -> Result<std::collections::HashMap<i64, i64>> {
    let mut st = conn.prepare_cached("SELECT inode FROM entries WHERE id = ?1 AND inode IS NOT NULL")?;
    let mut out = std::collections::HashMap::new();
    for &id in ids {
        if let Some(i) = st.query_row([id], |r| r.get::<_, i64>(0)).optional()? {
            out.insert(id, i);
        }
    }
    Ok(out)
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

/// How many items of one disk carry each tag (`folder` set: the items of
/// that folder and below it), as a search there would find them: with
/// `hide_hidden`, none in a hidden folder. Tags with none are left out.
/// The folder's range on `(volume_id, path)` is walked, so the time follows
/// the folder's size (about 0.15 ms per thousand entries).
pub fn tag_counts_within(conn: &Connection, volume_id: i64, folder: &str, hide_hidden: bool) -> Result<std::collections::HashMap<i64, i64>> {
    let mut sql = "SELECT et.tag_id, COUNT(*) FROM entries e JOIN entry_tags et ON et.entry_id = e.id WHERE e.volume_id = ?1 AND e.path <> ''".to_string();
    let mut args: Vec<rusqlite::types::Value> = vec![volume_id.into()];
    if !folder.is_empty() {
        let (lo, hi) = below_range(folder);
        sql.push_str(" AND e.path > ?2 AND e.path < ?3");
        args.push(lo.into());
        args.push(hi.into());
    }
    if hide_hidden {
        sql.push_str(&format!(" AND {}", not_hidden_below(folder)));
    }
    sql.push_str(" GROUP BY et.tag_id");
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(rusqlite::params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?;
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

/// The tag of that name (case ignored) other than `except`, if any.
pub fn tag_named(conn: &Connection, name: &str, except: i64) -> Result<Option<i64>> {
    conn.query_row("SELECT id FROM tags WHERE name = ?1 AND id <> ?2", params![name, except], |r| r.get(0)).optional()
}

/// Merges tag `from` into `into`: what carries `from` gets `into`, and
/// `from` goes.
pub fn merge_tags(conn: &Connection, from: i64, into: i64) -> Result<()> {
    in_tx(conn, |tx| {
        tx.execute("INSERT OR IGNORE INTO entry_tags (entry_id, tag_id) SELECT entry_id, ?2 FROM entry_tags WHERE tag_id = ?1", params![from, into])?;
        tx.execute("DELETE FROM tags WHERE id = ?1", [from])?;
        Ok(())
    })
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
/// Files of a disk without a thumbnail (`has_thumb` 0); with `made`, also
/// those with one made, not chosen (to make bigger). With their `has_thumb`.
pub fn thumb_todo(conn: &Connection, volume_id: i64, made: bool) -> Result<Vec<(i64, String, String, i64)>> {
    let mut st = conn.prepare(&format!(
        "SELECT id, path, name, has_thumb FROM entries WHERE volume_id = ?1 AND kind = 0 AND (has_thumb = 0{})",
        if made { " OR (has_thumb IN (1, 3) AND thumb_custom = 0)" } else { "" }
    ))?;
    let rows = st.query_map([volume_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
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

/// A word as an FTS5 phrase (quoted, so its characters are not syntax).
fn fts_phrase(word: &str) -> String {
    format!("\"{}\"", word.replace('"', "\"\""))
}

/// What flat view lists below a folder.
#[cfg(test)]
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
/// condition on `e.ext`, see `filetype`).
#[cfg(test)]
pub fn subtree_files(conn: &Connection, volume_id: i64, path: &str, filter: Option<&str>, limit: usize) -> Result<Flat> {
    let entries = subtree_page(conn, volume_id, path, filter, None, limit)?;
    let (total, bytes, excluded) = subtree_count(conn, volume_id, path, filter)?;
    Ok(Flat { entries, total, bytes, excluded })
}

/// An SQL condition leaving out hidden entries below `under`: a name
/// starting with a dot anywhere in the part of the path below it (so also
/// what is inside a hidden folder). `under` itself may be hidden: one who
/// went into a hidden folder sees what is in it.
pub fn not_hidden_below(under: &str) -> String {
    // substr counts characters, as length() would.
    let from = if under.is_empty() { 1 } else { under.chars().count() + 2 };
    format!("(substr(e.path, {from}) NOT LIKE '.%' AND instr(substr(e.path, {from}), '/.') = 0)")
}

/// An SQL condition: a code file or link (`filetype::Category::Code`, by
/// extension), as Exclude Code Files from Index leaves out. Extensions only
/// hold `[a-z0-9_+-]`, so they are safe as literals; no extension is NULL,
/// which `coalesce` keeps from turning `-is:code` into NULL.
pub fn code_sql() -> String {
    let exts: Vec<String> = crate::filetype::Category::Code.exts().iter().map(|e| format!("'{e}'")).collect();
    format!("(e.kind IN (0, 3) AND coalesce(e.ext, '') IN ({}))", exts.join(", "))
}

/// An SQL condition leaving out the files directly in the folder `parent_id`
/// (Show Subfolder Contents lists them with the folder, before the rest).
pub fn not_directly_in(parent_id: i64) -> String {
    format!("e.parent_id IS NOT {parent_id}")
}

/// One page of the files below a folder: files and links below `path` in path order, after
/// the path `after` (keyset paging), at most `limit`.
pub fn subtree_page(conn: &Connection, volume_id: i64, path: &str, filter: Option<&str>, after: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
    let (lo, hi) = below_range(path);
    let from = after.map(str::to_string).unwrap_or(lo);
    let cond = format!("e.volume_id = ?1 AND e.path > ?2 AND e.path < ?3 AND e.kind IN (0, 3) AND {}", filter.unwrap_or("1"));
    let mut st = conn.prepare(&format!("SELECT {ENTRY_COLS} FROM entries e WHERE {cond} ORDER BY e.path LIMIT ?4"))?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = st.query_map(params![volume_id, from, hi, limit], entry_from_row)?;
    rows.collect()
}

/// How many files match below `path` and their size, and how many excluded
/// folders are below.
pub fn subtree_count(conn: &Connection, volume_id: i64, path: &str, filter: Option<&str>) -> Result<(i64, i64, i64)> {
    let (lo, hi) = below_range(path);
    let range = "e.volume_id = ?1 AND e.path > ?2 AND e.path < ?3";
    let cond = format!("{range} AND e.kind IN (0, 3) AND {}", filter.unwrap_or("1"));
    let (total, bytes) = conn.query_row(&format!("SELECT COUNT(*), COALESCE(SUM(e.size), 0) FROM entries e WHERE {cond}"), params![volume_id, lo, hi], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    let excluded = conn.query_row(&format!("SELECT COUNT(*) FROM entries e WHERE {range} AND e.kind = 2"), params![volume_id, lo, hi], |r| r.get(0))?;
    Ok((total, bytes, excluded))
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

/// The SQL condition (on `entries e`) of a query tree; values go in `args`.
/// `folders`: plain words may also match a folder above the item (see
/// `own_sql`); always under `-`, so `-arsip` leaves out what is inside a
/// folder of that name.
fn query_sql(node: &crate::query::Node, args: &mut Vec<rusqlite::types::Value>, folders: bool) -> String {
    use crate::query::{Flag, Node, Term};
    match node {
        Node::And(v) => v.iter().map(|n| query_sql(n, args, folders)).collect::<Vec<_>>().join(" AND "),
        Node::Or(v) => format!("({})", v.iter().map(|n| query_sql(n, args, folders)).collect::<Vec<_>>().join(" OR ")),
        // Total: items with no tags or notes at all are "without" too.
        Node::Not(n) => format!("NOT ({})", query_sql(n, args, true)),
        Node::Term(Term::Tag(t)) => {
            args.push(t.clone().into());
            "e.id IN (SELECT et.entry_id FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE t.name = ?)".into()
        }
        Node::Term(Term::Note(n)) => {
            if n.chars().count() < 3 {
                args.push(format!("%{}%", like_escape(n)).into());
                "e.id IN (SELECT entry_id FROM notes WHERE text LIKE ? ESCAPE '\\')".into()
            } else {
                args.push(fts_phrase(n).into());
                "e.id IN (SELECT rowid FROM notes_fts WHERE notes_fts MATCH ?)".into()
            }
        }
        Node::Term(Term::Is(Flag::Tagged)) => "e.id IN (SELECT entry_id FROM entry_tags)".into(),
        Node::Term(Term::Is(Flag::Untagged)) => "e.id NOT IN (SELECT entry_id FROM entry_tags)".into(),
        Node::Term(Term::Is(Flag::Noted)) => "e.id IN (SELECT entry_id FROM notes)".into(),
        Node::Term(Term::Source(t)) => {
            if t.chars().count() < 3 {
                args.push(format!("%{}%", like_escape(t)).into());
                "e.id IN (SELECT entry_id FROM sources WHERE url LIKE ? ESCAPE '\\')".into()
            } else {
                args.push(fts_phrase(t).into());
                "e.id IN (SELECT rowid FROM sources_fts WHERE sources_fts MATCH ?)".into()
            }
        }
        Node::Term(Term::Is(Flag::Sourced)) => "e.id IN (SELECT entry_id FROM sources WHERE url <> '')".into(),
        Node::Term(Term::Is(Flag::Unsourced)) => "e.id NOT IN (SELECT entry_id FROM sources WHERE url <> '')".into(),
        Node::Term(Term::Is(Flag::Rated)) => "e.id IN (SELECT entry_id FROM ratings)".into(),
        Node::Term(Term::Is(Flag::Unrated)) => "e.id NOT IN (SELECT entry_id FROM ratings)".into(),
        Node::Term(Term::Is(Flag::Code)) => code_sql(),
        Node::Term(Term::Rating(cmp, n)) => {
            let op = match cmp {
                crate::query::Cmp::Eq => "=",
                crate::query::Cmp::Ge => ">=",
                crate::query::Cmp::Le => "<=",
            };
            format!("e.id IN (SELECT entry_id FROM ratings WHERE stars {op} {n})")
        }
        Node::Term(Term::Word { text, pattern: true }) => {
            args.push(like_escape(text).into());
            "e.name LIKE ? ESCAPE '\\'".into()
        }
        Node::Term(Term::Word { text, pattern: false }) => {
            // The item's own name, note or tags, or a folder above it.
            let own = word_sql(text, args);
            if !folders {
                return own;
            }
            args.push(text.to_lowercase().into());
            format!("({own} OR in_folders(e.path, ?))")
        }
    }
}

/// A plain word in the item itself: a name or note holding it (trigram
/// index from three characters, names by LIKE below that), or a tag name.
fn word_sql(text: &str, args: &mut Vec<rusqlite::types::Value>) -> String {
    let tag = "e.id IN (SELECT et.entry_id FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE t.name LIKE ? ESCAPE '\\')";
    let like = format!("%{}%", like_escape(text));
    if text.chars().count() < 3 {
        args.push(like.clone().into());
        args.push(like.into());
        format!("(e.name LIKE ? ESCAPE '\\' OR {tag})")
    } else {
        args.push(fts_phrase(text).into());
        args.push(fts_phrase(text).into());
        args.push(like.into());
        format!("(e.id IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH ?) OR e.id IN (SELECT rowid FROM notes_fts WHERE notes_fts MATCH ?) OR {tag})")
    }
}

/// At least one term not under `-` matches the item itself (a word in its
/// name, note or tags, a pattern, a field), so that words matching only
/// folders above do not list everything inside them. `None` when every
/// term is under `-`. SQLite starts from these (indexed) sets.
fn own_sql(node: &crate::query::Node, args: &mut Vec<rusqlite::types::Value>) -> Option<String> {
    use crate::query::{Node, Term};
    match node {
        Node::And(v) | Node::Or(v) => {
            let parts: Vec<String> = v.iter().filter_map(|n| own_sql(n, args)).collect();
            (!parts.is_empty()).then(|| format!("({})", parts.join(" OR ")))
        }
        Node::Not(_) => None,
        Node::Term(Term::Word { text, pattern: false }) => Some(word_sql(text, args)),
        n => Some(query_sql(n, args, false)),
    }
}

/// How many terms are not under `-`: with more than one, plain words may
/// match folders above the item.
pub fn positive_terms(node: &crate::query::Node) -> usize {
    use crate::query::Node;
    match node {
        Node::And(v) | Node::Or(v) => v.iter().map(positive_terms).sum(),
        Node::Not(_) => 0,
        Node::Term(_) => 1,
    }
}

/// `in_folders(path, word)`: a folder above the item (the part of its path
/// before the last `/`) holds `word` (lower case already), case ignored.
pub fn in_folders(path: &str, word: &str) -> bool {
    let Some(i) = path.rfind('/') else { return false };
    let dirs = &path[..i];
    if dirs.is_ascii() && word.is_ascii() {
        let w = word.as_bytes();
        w.is_empty() || dirs.as_bytes().windows(w.len()).any(|x| x.eq_ignore_ascii_case(w))
    } else {
        dirs.to_lowercase().contains(word)
    }
}

/// Searches with the query language of `query.rs`: names, notes and tag
/// names by word, `tag:`, `note:`, `is:`, `OR`, `-` and parentheses. A
/// query that does not parse finds nothing (the search bar says why before
/// it gets here). `filter` (an SQL condition on `e.ext`) keeps only files of
/// those types.
#[cfg(test)]
pub fn search(conn: &Connection, query: &str, within: Option<(i64, &str)>, filter: Option<&str>, hide_hidden: bool, limit: usize) -> Result<Vec<Entry>> {
    search_ranked(conn, query, within, filter, hide_hidden, limit).map(|r| r.rows)
}

/// Search results in order, and how many of the first are the best
/// matches (exact names, `rank::BEST`).
pub struct Ranked {
    pub rows: Vec<Entry>,
    pub best: usize,
}

/// How many items a search finds in all (it lists at most its limit).
pub fn search_count(conn: &Connection, query: &str, within: Option<(i64, &str)>, filter: Option<&str>, hide_hidden: bool) -> Result<i64> {
    let Some((_, from, args)) = search_from(conn, query, within, filter, hide_hidden)? else { return Ok(0) };
    conn.query_row(&format!("SELECT count(*) {from}"), rusqlite::params_from_iter(args), |r| r.get(0))
}

/// The `FROM … WHERE …` of a search and its parameters; `None` when the
/// query does not parse.
fn search_from(
    conn: &Connection,
    query: &str,
    within: Option<(i64, &str)>,
    filter: Option<&str>,
    hide_hidden: bool,
) -> Result<Option<(crate::query::Node, String, Vec<rusqlite::types::Value>)>> {
    let Ok(Some(node)) = crate::query::parse(query) else { return Ok(None) };
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    // With one term, it must match the item itself: no folders above
    // (as before, and without testing every match twice).
    let several = positive_terms(&node) > 1;
    let cond = query_sql(&node, &mut args, several);
    let mut sql = format!("FROM entries e WHERE ({cond})");
    if several && let Some(own) = own_sql(&node, &mut args) {
        sql.push_str(&format!(" AND {own}"));
    }
    conn.create_scalar_function("in_folders", 2, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
        let path = ctx.get_raw(0).as_str().unwrap_or("");
        let word = ctx.get_raw(1).as_str().unwrap_or("");
        Ok(in_folders(path, word))
    })?;
    sql.push_str(" AND e.path <> ''");
    if let Some(f) = filter {
        sql.push_str(&format!(" AND e.kind IN (0, 3) AND {f}"));
    }
    if hide_hidden {
        sql.push_str(&format!(" AND {}", not_hidden_below(within.map(|w| w.1).unwrap_or(""))));
    }
    // One disk, or one folder of it and what is below.
    if let Some((v, folder)) = within {
        sql.push_str(" AND e.volume_id = ?");
        args.push(v.into());
        if !folder.is_empty() {
            let (lo, hi) = below_range(folder);
            sql.push_str(" AND e.path > ? AND e.path < ?");
            args.push(lo.into());
            args.push(hi.into());
        }
    }
    Ok(Some((node, sql, args)))
}

/// `search`, best matches first when the query has plain words to rank by
/// (`rank.rs`): the best `limit`, not the first found.
pub fn search_ranked(conn: &Connection, query: &str, within: Option<(i64, &str)>, filter: Option<&str>, hide_hidden: bool, limit: usize) -> Result<Ranked> {
    let Some((node, from, mut args)) = search_from(conn, query, within, filter, hide_hidden)? else { return Ok(Ranked { rows: Vec::new(), best: 0 }) };
    let mut sql = format!("SELECT {ENTRY_COLS} {from}");
    let ranker = crate::rank::Ranker::new(&node).map(std::sync::Arc::new);
    let Some(ranker) = ranker else {
        // Nothing to rank by: the first `limit` found, then sorted (sorting
        // every match first costs seconds when millions match).
        sql.push_str(" LIMIT ?");
        args.push((limit as i64).into());
        let mut st = conn.prepare(&sql)?;
        let mut rows: Vec<Entry> = st.query_map(rusqlite::params_from_iter(args), entry_from_row)?.collect::<Result<_>>()?;
        // As `COLLATE NOCASE`: ASCII letters folded.
        rows.sort_by_cached_key(|e| e.name.to_ascii_lowercase());
        return Ok(Ranked { rows, best: 0 });
    };
    if ranker.single_letters() {
        let order = |e: &Entry| (ranker.rank(&e.name, is_folder_kind(e.kind), &e.path), !is_folder_kind(e.kind), e.name.to_ascii_lowercase());
        // One letter matches most names: rank the first ten times `limit`
        // found instead of every match.
        sql.push_str(" LIMIT ?");
        args.push((limit as i64 * 10).into());
        let mut st = conn.prepare(&sql)?;
        let mut rows: Vec<Entry> = st.query_map(rusqlite::params_from_iter(args), entry_from_row)?.collect::<Result<_>>()?;
        rows.sort_by_cached_key(order);
        rows.truncate(limit);
        let best = rows.iter().take_while(|e| ranker.rank(&e.name, is_folder_kind(e.kind), &e.path) <= crate::rank::BEST).count();
        return Ok(Ranked { rows, best });
    }
    // The best `limit` by rank (`rank.rs`), folders first, then by name:
    // SQLite keeps only those while it reads every match (0.4 s at most
    // for two letters on 1.8 million names).
    let r = ranker.clone();
    conn.create_scalar_function("name_rank", 3, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, move |ctx| {
        let name = ctx.get_raw(0).as_str().unwrap_or("");
        let kind: i64 = ctx.get(1)?;
        let path = ctx.get_raw(2).as_str().unwrap_or("");
        Ok(r.rank(name, is_folder_kind(kind), path))
    })?;
    sql.push_str(&format!(
        " ORDER BY name_rank(e.name, e.kind, e.path), e.kind IN ({KIND_DIR}, {KIND_EXCLUDED}, {KIND_CATALOG}) DESC, e.name COLLATE NOCASE LIMIT ?"
    ));
    args.push((limit as i64).into());
    let rows: Vec<Entry> = {
        let mut st = conn.prepare(&sql)?;
        st.query_map(rusqlite::params_from_iter(args), entry_from_row)?.collect::<Result<_>>()?
    };
    conn.remove_function("name_rank", 3)?;
    let best = rows.iter().take_while(|e| ranker.rank(&e.name, is_folder_kind(e.kind), &e.path) <= crate::rank::BEST).count();
    Ok(Ranked { rows, best })
}

/// Folders (also excluded ones and catalog folders) for search order.
fn is_folder_kind(kind: i64) -> bool {
    matches!(kind, KIND_DIR | KIND_EXCLUDED | KIND_CATALOG)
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
    fn search_order() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        // Many weaker matches first in the table, the exact ones last.
        for i in 0..50 {
            let n = format!("mywallpaper{i:02}.jpg");
            upsert_entry(&c, v, Some(root), &n, &n, KIND_FILE, 1, None, 1).unwrap();
        }
        for n in ["hd-wallpaper.png", "Wallpapers", "wallpaper.jpg", "Wallpaper"] {
            let kind = if n.contains('.') { KIND_FILE } else { KIND_DIR };
            upsert_entry(&c, v, Some(root), n, n, kind, 1, None, 1).unwrap();
        }
        let r = search_ranked(&c, "wallpaper", None, None, false, 5).unwrap();
        let names: Vec<&str> = r.rows.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Wallpaper", "wallpaper.jpg", "Wallpapers", "hd-wallpaper.png", "mywallpaper00.jpg"]);
        assert_eq!(r.best, 2);
        // Short words rank too.
        assert_eq!(search_ranked(&c, "hd", None, None, false, 1).unwrap().rows[0].name, "hd-wallpaper.png");
        // One letter: the first found, ranked.
        upsert_entry(&c, v, Some(root), "W", "W", KIND_DIR, 1, None, 1).unwrap();
        let r = search_ranked(&c, "w", None, None, false, 6).unwrap();
        assert_eq!((r.rows[0].name.as_str(), r.rows.len(), r.best), ("W", 6, 1));
        // Nothing to rank by: name order, no best.
        let r = search_ranked(&c, "*.png", None, None, false, 10).unwrap();
        assert_eq!((r.rows.len(), r.best), (1, 0));
    }

    /// Timings on a big catalog: `CATALOGGER_BIG=<catalog folder> cargo test
    /// --release bench_search -- --ignored --nocapture` (on a copy: it is
    /// opened, so migrated).
    #[test]
    #[ignore]
    fn bench_search() {
        let Ok(dir) = std::env::var("CATALOGGER_BIG") else { return };
        let c = open(&std::path::Path::new(&dir).join("catalogger.db")).unwrap();
        for q in ["lib", "python", "doc python", "python doc", "share icons png", "lib python3 test", "icons *.svg", "zz", "in py", "a"] {
            let t = std::time::Instant::now();
            let r = search_ranked(&c, q, None, None, false, 2000).unwrap();
            println!("{q:>20}: {:>5} rows, best {:>4}, {:>6.0} ms", r.rows.len(), r.best, t.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Parking on a big catalog (`CATALOGGER_BIG`, a copy: it is migrated):
    /// a folder of about 100,000 items deleted with and without parking,
    /// and the lookups of a scan adding 100,000 items with them parked.
    #[test]
    #[ignore]
    fn bench_park() {
        let Ok(dir) = std::env::var("CATALOGGER_BIG") else { return };
        let c = open(&std::path::Path::new(&dir).join("catalogger.db")).unwrap();
        let (v, path, n): (i64, String, i64) = c
            .query_row(
                "SELECT d.volume_id, d.path, (SELECT count(*) FROM entries e WHERE e.volume_id = d.volume_id AND e.path > d.path || '/' AND e.path < d.path || '0') AS n
                 FROM entries d WHERE d.kind = 1 AND d.path != '' AND d.path NOT LIKE '%/%/%' ORDER BY abs(n - 100000) LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        println!("{path}: {n} items");
        let time = |label: &str, f: &dyn Fn()| {
            c.execute_batch("BEGIN").unwrap();
            let t = std::time::Instant::now();
            f();
            println!("{label:>40}: {:>6.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            c.execute_batch("ROLLBACK").unwrap();
        };
        time("delete", &|| drop(delete_subtree(&c, v, &path).unwrap()));
        time("park (as it is) + delete", &|| {
            let p = park_subtree(&c, v, &path).unwrap();
            delete_subtree(&c, v, &path).unwrap();
            print!("{p} parked; ");
        });
        let all_thumbs = |c: &Connection| {
            c.execute(&format!("UPDATE entries SET has_thumb = 1 WHERE volume_id = ?1 AND {}", subtree_cond(2)), params![v, path]).unwrap();
        };
        time("park (all with thumbnails) + delete", &|| {
            all_thumbs(&c);
            let t = std::time::Instant::now();
            let p = park_subtree(&c, v, &path).unwrap();
            delete_subtree(&c, v, &path).unwrap();
            print!("{p} parked in {:.0} ms; ", t.elapsed().as_secs_f64() * 1000.0);
        });
        // The newest 100,000 entries of the disk outside that folder, as if a
        // scan had just added them.
        let since = |c: &Connection| -> i64 {
            c.query_row(
                &format!("SELECT id FROM entries WHERE volume_id = ?1 AND NOT {} ORDER BY id DESC LIMIT 1 OFFSET 100000", subtree_cond(2)),
                params![v, path],
                |r| r.get(0),
            )
            .unwrap()
        };
        time("unpark 100,000 new, empty gone", &|| drop(unpark(&c, v, "", since(&c)).unwrap()));
        time("unpark 100,000 new, 100,000 parked", &|| {
            all_thumbs(&c);
            park_subtree(&c, v, &path).unwrap();
            delete_subtree(&c, v, &path).unwrap();
            let max = since(&c);
            let t = std::time::Instant::now();
            let u = unpark(&c, v, "", max).unwrap();
            print!("{} matched in {:.0} ms; ", u.items, t.elapsed().as_secs_f64() * 1000.0);
        });
    }

    #[test]
    fn search_folder_words() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let mut ids = std::collections::HashMap::new();
        ids.insert(String::new(), root);
        for (p, kind) in [
            ("Dokumen", KIND_DIR),
            ("Dokumen/Pajak", KIND_DIR),
            ("Dokumen/Pajak/Kos", KIND_DIR),
            ("Dokumen/Pajak/Kos/kwitansi.jpg", KIND_FILE),
            ("Dokumen/Pajak/Kos/bukti bayar kos.jpg", KIND_FILE),
            ("Dokumen/Pajak/2024", KIND_DIR),
            ("Dokumen/Pajak/2024/spt.pdf", KIND_FILE),
            ("Arsip", KIND_DIR),
            ("Arsip/Pajak Kos 2023", KIND_DIR),
            ("Arsip/kos lama.txt", KIND_FILE),
            ("Foto", KIND_DIR),
            ("Foto/kosan.jpg", KIND_FILE),
            ("pajak kos.pdf", KIND_FILE),
        ] {
            let (parent, name) = p.rsplit_once('/').unwrap_or(("", p));
            let id = upsert_entry(&c, v, Some(ids[parent]), name, p, kind, 1, None, 1).unwrap();
            ids.insert(p.to_string(), id);
        }
        let names = |q: &str| -> Vec<String> { search_ranked(&c, q, None, None, false, 100).unwrap().rows.into_iter().map(|e| e.path).collect() };
        // The folder Kos inside Pajak, first after the exact name; a file
        // inside it only when its own name holds a word.
        let r = search_ranked(&c, "pajak kos", None, None, false, 100).unwrap();
        let got: Vec<&str> = r.rows.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(got, ["pajak kos.pdf", "Dokumen/Pajak/Kos", "Arsip/Pajak Kos 2023", "Dokumen/Pajak/Kos/bukti bayar kos.jpg"]);
        assert_eq!(r.best, 2);
        // One word: as before (names only).
        assert_eq!(names("pajak").len(), 3);
        assert!(!names("kos").contains(&"Dokumen/Pajak/Kos/kwitansi.jpg".to_string()));
        // A pattern for the item, a word for a folder above.
        assert_eq!(names("pajak *.pdf"), ["pajak kos.pdf", "Dokumen/Pajak/2024/spt.pdf"]);
        // `-` leaves out what is inside a folder of that name too.
        let r = names("kos -arsip");
        assert!(r.iter().all(|p| !p.starts_with("Arsip")), "{r:?}");
        assert!(r.contains(&"Foto/kosan.jpg".to_string()));
        // Within a folder: the folders above it count.
        let r = search_ranked(&c, "pajak kos", Some((v, "Dokumen")), None, false, 100).unwrap();
        assert_eq!(r.rows.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["Dokumen/Pajak/Kos", "Dokumen/Pajak/Kos/bukti bayar kos.jpg"]);
        // Only negative words: no own-term needed.
        assert!(names("-kos").contains(&"Dokumen/Pajak/2024/spt.pdf".to_string()));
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

        assert_eq!(search(&c, "holi", None, None, false, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "*.mkv", None, None, false, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "mo", Some((v, "")), None, false, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "holi", Some((v, "Photos 100%")), None, false, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "holi", Some((v, "Photos")), None, false, 10).unwrap().len(), 0, "a folder only, not its namesakes");
        assert_eq!(search(&c, "mo", Some((v, "Photos 100%")), None, false, 10).unwrap().len(), 0);
        assert_eq!(search(&c, "day jpg", None, None, false, 10).unwrap().len(), 1);

        move_subtree(&c, v, "Photos 100%", "Pics", root).unwrap();
        assert_eq!(entry(&c, a).unwrap().unwrap().path, "Pics/Holiday.JPG");
        assert_eq!(search(&c, "pics", None, None, false, 10).unwrap().len(), 1);

        adjust_ancestors(&c, v, "Pics/Holiday.JPG", 7).unwrap();
        assert_eq!(entry(&c, photos).unwrap().unwrap().size, 7);
        assert_eq!(entry(&c, root).unwrap().unwrap().size, 7);

        // Stale: only generation-2 rows of the subtree survive.
        assert!(delete_stale(&c, v, "", 2).unwrap() > 0);
        assert!(entry(&c, a).unwrap().is_some());
        assert!(entry(&c, root).unwrap().is_none());
        assert_eq!(search(&c, "movie", None, None, false, 10).unwrap().len(), 0);
        delete_subtree(&c, v, "Pics/Holiday.JPG").unwrap();
        assert!(entry(&c, a).unwrap().is_none());
    }

    #[test]
    fn keyset_pages() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        // Names that sort by case-folded name, ties broken by id.
        for name in ["b.jpg", "A.txt", "a.JPG", "c", "Zed.png", "y.txt"] {
            let kind = if name == "c" { KIND_DIR } else { KIND_FILE };
            upsert_entry(&c, v, Some(root), name, name, kind, 1, None, 1).unwrap();
        }
        upsert_entry(&c, v, Some(root), "old.roost", "old.roost", KIND_EXCLUDED, 0, None, 1).unwrap();
        let all = ListFilter::default();
        let whole: Vec<String> = children_page(&c, v, root, &all, None, 100).unwrap().into_iter().map(|e| e.name).collect();
        let mut paged = Vec::new();
        let mut after = None;
        loop {
            let page = children_page(&c, v, root, &all, after.as_ref(), 2).unwrap();
            if page.is_empty() {
                break;
            }
            after = page.last().map(FolderKey::of);
            paged.extend(page.into_iter().map(|e| e.name));
        }
        assert_eq!(paged, whole, "pages add up to the whole, in order");
        assert_eq!(&whole[..2], ["c", "old.roost"], "folders first");
        assert_eq!(children_count(&c, v, root, &all).unwrap(), 7);
        let pics = ListFilter { ext: crate::filetype::TypeFilter::from_id("pictures").sql("e.ext"), hide_excluded: true, hide_hidden: false };
        let names: Vec<String> = children_page(&c, v, root, &pics, None, 100).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["c", "a.JPG", "b.jpg", "Zed.png"]);
        assert_eq!(children_count(&c, v, root, &pics).unwrap(), 4);
        // Flat view pages by path.
        let p1 = subtree_page(&c, v, "", None, None, 3).unwrap();
        let p2 = subtree_page(&c, v, "", None, Some(&p1[2].path), 3).unwrap();
        let mut flat: Vec<String> = p1.iter().chain(p2.iter()).map(|e| e.path.clone()).collect();
        let whole: Vec<String> = subtree_page(&c, v, "", None, None, 100).unwrap().into_iter().map(|e| e.path).collect();
        flat.truncate(whole.len());
        assert_eq!(flat, whole);
    }

    #[test]
    fn wal_stays_small() {
        let (d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let tx = write_tx(&c).unwrap();
        for i in 0..20_000 {
            upsert_entry(&tx, v, Some(root), &format!("f{i}"), &format!("f{i}"), KIND_FILE, i, None, 1).unwrap();
        }
        tx.commit().unwrap();
        let wal = d.path().join("catalog.db-wal");
        assert!(std::fs::metadata(&wal).unwrap().len() > 1_000_000, "a big write fills the WAL");
        checkpoint(&c);
        assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0, "emptied");
    }

    #[test]
    fn is_code() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let web = upsert_entry(&c, v, Some(root), "web", "web", KIND_DIR, 0, None, 1).unwrap();
        for (name, path) in [("invoice.js", "web/invoice.js"), ("invoice.pdf", "web/invoice.pdf"), ("invoice", "web/invoice"), ("Invoice.JSON", "web/Invoice.JSON")] {
            upsert_entry(&c, v, Some(web), name, path, KIND_FILE, 1, None, 1).unwrap();
        }
        upsert_entry(&c, v, Some(web), "invoice.js", "web/invoice.js", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(web), "lib.js", "web/lib.js", KIND_DIR, 0, None, 1).unwrap();
        let find = |q: &str| -> Vec<String> {
            let mut p: Vec<String> = search(&c, q, None, None, false, 100).unwrap().into_iter().map(|e| e.path).collect();
            p.sort();
            p
        };
        assert_eq!(find("invoice is:code"), ["web/Invoice.JSON", "web/invoice.js"]);
        // No extension stays out of it, and so does a folder named like code.
        assert_eq!(find("invoice -is:code"), ["web/invoice", "web/invoice.pdf"]);
        assert_eq!(find("is:code"), ["web/Invoice.JSON", "web/invoice.js"]);
    }

    #[test]
    fn hidden_names() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let git = upsert_entry(&c, v, Some(root), ".git", ".git", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(root), "a", "a", KIND_DIR, 0, None, 1).unwrap();
        let y = upsert_entry(&c, v, Some(a), ".y", "a/.y", KIND_DIR, 0, None, 1).unwrap();
        for (parent, name, path) in [(git, "config", ".git/config"), (a, ".hidden", "a/.hidden"), (a, "b.txt", "a/b.txt"), (root, ".bashrc", ".bashrc"), (y, "z", "a/.y/z")] {
            upsert_entry(&c, v, Some(parent), name, path, KIND_FILE, 1, None, 1).unwrap();
        }
        let flat = |under: &str, hide: bool| -> Vec<String> {
            let cond = hide.then(|| not_hidden_below(under));
            subtree_page(&c, v, under, cond.as_deref(), None, 100).unwrap().into_iter().map(|e| e.path).collect()
        };
        assert_eq!(flat("", true), ["a/b.txt"]);
        assert_eq!(flat("", false).len(), 5);
        assert_eq!(flat(".git", true), [".git/config"], "inside a hidden folder one went into");
        assert_eq!(flat("a", true), ["a/b.txt"]);
        let names = |hide: bool| children_page(&c, v, a, &ListFilter { hide_hidden: hide, ..Default::default() }, None, 100).unwrap().len();
        assert_eq!((names(true), names(false)), (1, 3));
        assert_eq!(search(&c, "config", None, None, true, 10).unwrap().len(), 0);
        assert_eq!(search(&c, "config", Some((v, ".git")), None, true, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "config", None, None, false, 10).unwrap().len(), 1);
    }

    #[test]
    fn ext_column() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let ext = |name: &str, kind: i64| -> Option<String> {
            let id = upsert_entry(&c, v, Some(root), name, name, kind, 0, None, 1).unwrap();
            c.query_row("SELECT ext FROM entries WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(ext("Holiday.JPG", KIND_FILE).as_deref(), Some("jpg"));
        assert_eq!(ext("a.tar.gz", KIND_FILE).as_deref(), Some("gz"));
        assert_eq!(ext("Café.Ünï.Png", KIND_FILE).as_deref(), Some("png"));
        assert_eq!(ext(".bashrc", KIND_FILE).as_deref(), Some("bashrc"));
        assert_eq!(ext("ends.", KIND_FILE).as_deref(), Some(""));
        assert_eq!(ext("README", KIND_FILE), None);
        assert_eq!(ext("photos.jpg", KIND_DIR), None, "folders have none");
        assert_eq!(ext("link.mkv", KIND_LINK).as_deref(), Some("mkv"));
        // Same as `TypeFilter::matches`.
        for name in ["Holiday.JPG", "a.tar.gz", ".bashrc", "README"] {
            let f = crate::filetype::TypeFilter::extensions("jpg, gz, bashrc");
            let n: i64 = c.query_row(&format!("SELECT count(*) FROM entries e WHERE e.name = ?1 AND {}", f.sql("e.ext").unwrap()), [name], |r| r.get(0)).unwrap();
            assert_eq!(n == 1, f.matches(name), "{name}");
        }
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
        let jpg = crate::filetype::TypeFilter::extensions("jpg").sql("e.ext");
        let f = subtree_files(&c, v, "P", jpg.as_deref(), 100).unwrap();
        assert_eq!(paths(&f), vec!["P/2024/b.jpg", "P/a.JPG"]);
        // Show Subfolder Contents: the folder's own files left out (listed with it).
        let below = not_directly_in(p);
        let f = subtree_files(&c, v, "P", Some(&below), 100).unwrap();
        assert_eq!(paths(&f), vec!["P/2024/b.jpg", "P/2024/c.pdf"]);
        assert_eq!((f.total, f.bytes, f.excluded), (2, 6, 1));
        // The whole disk, capped: the total still counts everything.
        let f = subtree_files(&c, v, "", None, 2).unwrap();
        assert_eq!((f.entries.len(), f.total, f.bytes), (2, 5, 31));
        assert_eq!(count_below(&c, v, "P").unwrap(), 5);
        assert_eq!(count_below(&c, v, "").unwrap(), 9);
        // Search with a filter leaves out other files and folders.
        assert_eq!(search(&c, "P", None, None, false, 10).unwrap().len(), 7);
        let docs = crate::filetype::TypeFilter::from_id("documents").sql("e.ext");
        let r = search(&c, "P", None, docs.as_deref(), false, 10).unwrap();
        assert_eq!(r.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["P.txt", "c.pdf"], "the exact name first");
    }

    #[test]
    fn rename_merges_tags() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(root), "a.jpg", "a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        let b = upsert_entry(&c, v, Some(root), "b.jpg", "b.jpg", KIND_FILE, 20, Some(6), 1).unwrap();
        let fav = create_tag(&c, "fav", "red").unwrap();
        let bali = create_tag(&c, "bali", "blue").unwrap();
        set_tag(&c, &[a], fav, true).unwrap();
        set_tag(&c, &[a, b], bali, true).unwrap();
        assert_eq!(tag_named(&c, "FAV", bali).unwrap(), Some(fav));
        assert_eq!(tag_named(&c, "Bali", bali).unwrap(), None, "its own name in another case");
        merge_tags(&c, bali, fav).unwrap();
        assert_eq!(tags(&c).unwrap().iter().map(|t| (t.name.as_str(), t.count)).collect::<Vec<_>>(), vec![("fav", 2)]);
    }

    #[test]
    fn tag_counts_in_a_folder_or_a_disk() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let day = upsert_entry(&c, v, Some(trip), "Day 1", "Trip/Day 1", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(trip), "a.jpg", "Trip/a.jpg", KIND_FILE, 1, None, 1).unwrap();
        let b = upsert_entry(&c, v, Some(day), "b.jpg", "Trip/Day 1/b.jpg", KIND_FILE, 1, None, 1).unwrap();
        let hid = upsert_entry(&c, v, Some(trip), ".cache", "Trip/.cache", KIND_DIR, 0, None, 1).unwrap();
        let h = upsert_entry(&c, v, Some(hid), "h.jpg", "Trip/.cache/h.jpg", KIND_FILE, 1, None, 1).unwrap();
        let out = upsert_entry(&c, v, Some(root), "out.jpg", "out.jpg", KIND_FILE, 1, None, 1).unwrap();
        // "Trip 2" sorts inside Trip's range only if the range is wrong.
        let near = upsert_entry(&c, v, Some(root), "Trip 2.jpg", "Trip 2.jpg", KIND_FILE, 1, None, 1).unwrap();
        let (sun, sea, home) = (create_tag(&c, "sun", "red").unwrap(), create_tag(&c, "sea", "blue").unwrap(), create_tag(&c, "home", "green").unwrap());
        set_tag(&c, &[a, b, h], sun, true).unwrap();
        set_tag(&c, &[b], sea, true).unwrap();
        set_tag(&c, &[out, near], home, true).unwrap();
        let counts = |f: &str, hide: bool| {
            let mut m: Vec<(i64, i64)> = tag_counts_within(&c, v, f, hide).unwrap().into_iter().collect();
            m.sort();
            m
        };
        assert_eq!(counts("Trip", false), vec![(sun, 3), (sea, 1)]);
        assert_eq!(counts("Trip", true), vec![(sun, 2), (sea, 1)], "not in a hidden folder");
        assert_eq!(counts("Trip/Day 1", true), vec![(sun, 1), (sea, 1)]);
        assert_eq!(counts("", true), vec![(sun, 2), (sea, 1), (home, 2)], "the whole disk");
        assert!(counts("Trip/Day 1/none", true).is_empty());
        assert!(tag_counts_within(&c, v + 1, "", true).unwrap().is_empty(), "another disk");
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
        assert_eq!(search(&c, "tag:\"summer 2024\"", None, None, false, 10).unwrap().len(), 2);
        assert_eq!(search(&c, "tag:fav tag:\"Summer 2024\"", None, None, false, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "tag:fav b.jpg", None, None, false, 10).unwrap().len(), 0);
        assert_eq!(search(&c, "tag:nope", None, None, false, 10).unwrap().len(), 0);
        // The query language: OR, negation (total), is:, words finding tag names.
        let names = |q: &str| {
            let mut v: Vec<String> = search(&c, q, None, None, false, 10).unwrap().into_iter().map(|e| e.name).collect();
            v.sort();
            v
        };
        assert_eq!(names("tag:fav OR b.jpg"), vec!["a.jpg", "b.jpg"]);
        assert_eq!(names("jpg -tag:fav"), vec!["b.jpg"]);
        assert_eq!(names("is:untagged"), vec!["Trip"]);
        assert_eq!(names("is:tagged -(tag:fav)"), vec!["b.jpg"]);
        assert_eq!(names("summer"), vec!["a.jpg", "b.jpg"], "a word finds tag names");
        assert_eq!(names("fa"), vec!["a.jpg"], "short words too");
        assert_eq!(names("tga:fav"), Vec::<String>::new(), "a query with a mistake finds nothing");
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
        let names = |q: &str| search(&c, q, None, None, false, 10).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        // A word matches a name or a note; every word must match one.
        assert_eq!(names("invoice"), vec!["invoice.txt", "2024.pdf"], "the name before the note");
        assert_eq!(names("invoice 2024"), vec!["2024.pdf"]);
        assert_eq!(names("invoice bali"), vec!["2024.pdf"]);
        assert_eq!(names("note:invoice"), vec!["2024.pdf"]);
        assert_eq!(names("note:\"cat on\""), vec!["b.jpg"]);
        assert_eq!(names("note:at"), vec!["b.jpg"], "short words: LIKE");
        assert!(names("note:nothing").is_empty());
        assert_eq!(snippet("Pay the INVOICE\nsoon", &[vec!['i', 'n', 'v']]).unwrap(), "Pay the [INV]OICE soon");
        let long = format!("{} needle {}", "word ".repeat(40), "tail ".repeat(60));
        let s = snippet(&long, &[vec!['n', 'e', 'e', 'd', 'l', 'e']]).unwrap();
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("[needle]") && s.len() < 230, "{s}");
        assert!(snippet("nothing here", &[vec!['z', 'z', 'z']]).is_none());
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

    #[test]
    fn folder_cover_picks() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let pic = |parent: i64, path: &str, mtime: i64, thumb: bool| {
            let name = path.rsplit('/').next().unwrap();
            let id = upsert_entry(&c, v, Some(parent), name, path, KIND_FILE, 1, Some(mtime), 1).unwrap();
            if thumb {
                set_thumb(&c, id, 1).unwrap();
            }
            id
        };
        let old = pic(trip, "Trip/old.jpg", 1, true);
        let new = pic(trip, "Trip/new.jpg", 5, true);
        pic(trip, "Trip/none.jpg", 9, false);
        pic(trip, "Trip/.dot.jpg", 9, true);
        let sub = upsert_entry(&c, v, Some(trip), "a", "Trip/a", KIND_DIR, 0, None, 1).unwrap();
        let s1 = pic(sub, "Trip/a/1.jpg", 1, true);
        let s2 = pic(sub, "Trip/a/2.jpg", 1, true);
        let hid = upsert_entry(&c, v, Some(trip), ".h", "Trip/.h", KIND_DIR, 0, None, 1).unwrap();
        let h1 = pic(hid, "Trip/.h/x.jpg", 1, true);
        let ids = |hidden: bool| folder_cover(&c, v, trip, "Trip", hidden).unwrap().into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        // Own newest first, then subfolders in path order; at most four.
        assert_eq!(ids(false), vec![new, old, s1, s2]);
        // Hidden files shown: the dot file is the newest, `.h` sorts first.
        assert_eq!(ids(true)[1..], [new, old, h1]);
        // From the root: what is below, hidden folders left out.
        let r = folder_cover(&c, v, root, "", false).unwrap();
        assert_eq!(r.len(), 4);
        assert!(!r.iter().any(|(id, _)| *id == h1));
        // Candidates: files without a thumbnail, own first.
        let cand = cover_candidates(&c, v, trip, "Trip", false).unwrap();
        assert_eq!(cand.iter().map(|(_, p)| p.as_str()).collect::<Vec<_>>(), vec!["Trip/none.jpg"]);
    }

    #[test]
    fn ratings_set_undo_search_copy() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(trip), "a.jpg", "Trip/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        let b = upsert_entry(&c, v, Some(trip), "b.jpg", "Trip/b.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        let names = |q: &str| search(&c, q, None, None, false, 10).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(set_rating(&c, &[a], Some(5)).unwrap(), vec![(a, None)]);
        let before = set_rating(&c, &[a, b], Some(3)).unwrap();
        assert_eq!(before, vec![(a, Some(5)), (b, None)]);
        assert_eq!(names("rating:3"), vec!["a.jpg", "b.jpg"]);
        restore_ratings(&c, &before).unwrap();
        assert_eq!(names("rating:>=4"), vec!["a.jpg"]);
        assert_eq!(names("rating:<=4"), Vec::<String>::new());
        assert_eq!(names("is:unrated -is:rated"), vec!["b.jpg", "Trip"]);
        assert_eq!(rating_counts(&c).unwrap(), [0, 0, 0, 0, 1]);
        // The filter's condition on a folder's page: folders stay.
        let f = ListFilter { ext: Some(rated_at_least(4)), ..Default::default() };
        assert_eq!(children_page(&c, v, trip, &f, None, 10).unwrap().len(), 1);
        // A rescan keeps it; a copy carries it; a delete takes it away.
        upsert_entry(&c, v, Some(trip), "a.jpg", "Trip/a.jpg", KIND_FILE, 11, Some(6), 2).unwrap();
        assert_eq!(ratings_of(&c, &[a]).unwrap()[&a], 5);
        let trip2 = upsert_entry(&c, v, Some(root), "Trip 2", "Trip 2", KIND_DIR, 0, None, 1).unwrap();
        let a2 = upsert_entry(&c, v, Some(trip2), "a.jpg", "Trip 2/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        copy_marks(&c, (v, "Trip"), (v, "Trip 2")).unwrap();
        assert_eq!(ratings_of(&c, &[a2]).unwrap()[&a2], 5);
        delete_subtree(&c, v, "Trip").unwrap();
        assert_eq!(rating_counts(&c).unwrap(), [0, 0, 0, 0, 1]);
        set_rating(&c, &[a2], None).unwrap();
        assert_eq!(rating_counts(&c).unwrap(), [0; 5]);
    }

    #[test]
    fn sources_set_undo_search_carry_copy() {
        let (_d, c, v) = setup();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let trip = upsert_entry(&c, v, Some(root), "Trip", "Trip", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(trip), "a.jpg", "Trip/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        let b = upsert_entry(&c, v, Some(trip), "b.jpg", "Trip/b.jpg", KIND_FILE, 20, Some(5), 1).unwrap();
        let only_rated = upsert_entry(&c, v, Some(root), "r.png", "r.png", KIND_FILE, 30, Some(7), 1).unwrap();
        let names = |q: &str| search(&c, q, None, None, false, 10).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        let src = |id: i64| sources_of(&c, &[id]).unwrap().remove(&id);
        let typed = |u: &str| Some(Source { url: u.into(), from_file: false });
        let read = |u: &str| Some(Source { url: u.into(), from_file: true });

        // Read from the file; typed over it; a file never replaces typed.
        source_from_file(&c, a, "https://cdn.example.com/a.jpg").unwrap();
        assert_eq!(src(a), read("https://cdn.example.com/a.jpg"));
        source_from_file(&c, a, "https://cdn.example.com/a2.jpg").unwrap();
        assert_eq!(src(a), read("https://cdn.example.com/a2.jpg"));
        set_source(&c, &[a], "  https://www.pinterest.com/pin/1  ").unwrap();
        source_from_file(&c, a, "https://cdn.example.com/a.jpg").unwrap();
        assert_eq!(src(a), typed("https://www.pinterest.com/pin/1"));
        // Cleared by hand: an empty row the file does not fill again; an
        // item that never had one gets no row.
        source_from_file(&c, b, "https://example.org/b").unwrap();
        set_source(&c, &[b, trip], "").unwrap();
        assert_eq!(src(b), typed(""));
        assert_eq!(src(trip), None);
        source_from_file(&c, b, "https://example.org/b").unwrap();
        assert_eq!(src(b), typed(""));

        // Several at once, then Undo.
        let before: Vec<(i64, Option<Source>)> = [a, b, trip].iter().map(|&id| (id, src(id))).collect();
        set_source(&c, &[a, b, trip], "Budi's phone").unwrap();
        assert_eq!(names("source:\"budi's\""), vec!["a.jpg", "b.jpg", "Trip"]);
        restore_sources(&c, &before).unwrap();
        assert_eq!(src(a), typed("https://www.pinterest.com/pin/1"));
        assert_eq!(src(b), typed(""));
        assert_eq!(src(trip), None);

        // Search: `source:` (trigram, LIKE when short, colons in the value),
        // flags; plain words do not look in sources.
        assert_eq!(names("source:pinterest"), vec!["a.jpg"]);
        assert_eq!(names("source:https://www.pinterest.com/pin"), vec!["a.jpg"]);
        assert_eq!(names("source:pi"), vec!["a.jpg"]);
        assert!(names("pinterest").is_empty());
        assert_eq!(names("is:sourced"), vec!["a.jpg"]);
        assert_eq!(names("is:unsourced -source:pin"), vec!["b.jpg", "r.png", "Trip"]);

        // Copied: the copy gets the original's, over what its file said.
        let trip2 = upsert_entry(&c, v, Some(root), "Trip 2", "Trip 2", KIND_DIR, 0, None, 1).unwrap();
        let a2 = upsert_entry(&c, v, Some(trip2), "a.jpg", "Trip 2/a.jpg", KIND_FILE, 10, Some(5), 1).unwrap();
        source_from_file(&c, a2, "https://cdn.example.com/a.jpg").unwrap();
        copy_marks(&c, (v, "Trip"), (v, "Trip 2")).unwrap();
        assert_eq!(src(a2), typed("https://www.pinterest.com/pin/1"));

        // Renamed outside: the source moves to the one look-alike, over what
        // the new entry read; an item with only a rating keeps it too.
        set_rating(&c, &[only_rated], Some(4)).unwrap();
        let before = max_entry_id(&c).unwrap();
        c.execute("UPDATE entries SET generation = 2 WHERE id NOT IN (?1, ?2)", [a, only_rated]).unwrap();
        let moved = upsert_entry(&c, v, Some(root), "moved.jpg", "moved.jpg", KIND_FILE, 10, Some(5), 2).unwrap();
        source_from_file(&c, moved, "https://cdn.example.com/a.jpg").unwrap();
        let renamed = upsert_entry(&c, v, Some(root), "q.png", "q.png", KIND_FILE, 30, Some(7), 2).unwrap();
        assert_eq!(carry_marks(&c, v, "", 2, before).unwrap(), 2);
        delete_stale(&c, v, "", 2).unwrap();
        assert_eq!(src(moved), typed("https://www.pinterest.com/pin/1"));
        assert_eq!(ratings_of(&c, &[renamed]).unwrap()[&renamed], 4);
    }
}
