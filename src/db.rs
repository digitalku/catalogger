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

pub fn is_dir_kind(kind: i64) -> bool {
    kind == KIND_DIR || kind == KIND_EXCLUDED
}

const SCHEMA_VERSION: i64 = 1;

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
    Ok(())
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
           dir_count = (SELECT COUNT(*) FROM entries WHERE volume_id = ?1 AND kind IN (1, 2) AND path <> ''),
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
         ORDER BY CASE WHEN e.kind IN (1, 2) THEN 0 ELSE 1 END, e.name COLLATE NOCASE"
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
pub fn move_subtree(conn: &Connection, volume_id: i64, old: &str, new: &str, new_parent: i64) -> Result<()> {
    let name = new.rsplit('/').next().unwrap_or(new);
    let tx = conn.unchecked_transaction()?;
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
    tx.commit()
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
pub fn search(conn: &Connection, query: &str, volume_id: Option<i64>, limit: usize) -> Result<Vec<Entry>> {
    let mut fts = Vec::new();
    let mut likes = Vec::new();
    for word in query.split_whitespace() {
        if word.contains(['*', '?']) {
            likes.push(like_escape(word));
        } else if word.chars().count() < 3 {
            likes.push(format!("%{}%", like_escape(word)));
        } else {
            fts.push(format!("\"{}\"", word.replace('"', "\"\"")));
        }
    }
    if fts.is_empty() && likes.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT {ENTRY_COLS} FROM entries e");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    if !fts.is_empty() {
        sql.push_str(" JOIN entries_fts f ON f.rowid = e.id WHERE entries_fts MATCH ?");
        args.push(fts.join(" ").into());
    } else {
        sql.push_str(" WHERE 1");
    }
    for l in likes {
        sql.push_str(" AND e.name LIKE ? ESCAPE '\\'");
        args.push(l.into());
    }
    sql.push_str(" AND e.path <> ''");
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

        assert_eq!(search(&c, "holi", None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "*.mkv", None, 10).unwrap().len(), 1);
        assert_eq!(search(&c, "mo", Some(v), 10).unwrap().len(), 1);
        assert_eq!(search(&c, "day jpg", None, 10).unwrap().len(), 1);

        move_subtree(&c, v, "Photos 100%", "Pics", root).unwrap();
        assert_eq!(entry(&c, a).unwrap().unwrap().path, "Pics/Holiday.JPG");
        assert_eq!(search(&c, "pics", None, 10).unwrap().len(), 1);

        adjust_ancestors(&c, v, "Pics/Holiday.JPG", 7).unwrap();
        assert_eq!(entry(&c, photos).unwrap().unwrap().size, 7);
        assert_eq!(entry(&c, root).unwrap().unwrap().size, 7);

        // Stale: only generation-2 rows of the subtree survive.
        let gone = delete_stale(&c, v, "", 2).unwrap();
        assert!(gone.is_empty());
        assert!(entry(&c, a).unwrap().is_some());
        assert!(entry(&c, root).unwrap().is_none());
        assert_eq!(search(&c, "movie", None, 10).unwrap().len(), 0);
        delete_subtree(&c, v, "Pics/Holiday.JPG").unwrap();
        assert!(entry(&c, a).unwrap().is_none());
    }
}
