//! A catalog is a folder, portable as a whole: copy it to another disk or
//! another machine and it opens there. It holds
//!
//! ```text
//! <catalog>/catalogger.db               the index (SQLite; `catalog.db` before 2026-12-11)
//! <catalog>/thumbs/<volume>/<n>/<id>.jpg   one thumbnail per entry (.png with alpha)
//! ```
//!
//! Nothing inside refers to the catalog's own location, and disks are found by
//! their filesystem UUID, not their mount path, so neither has to stay put.

use std::fs;
use std::path::{Path, PathBuf};

pub const DB_FILE: &str = "catalogger.db";
/// What the index was called first; renamed to `DB_FILE` when opened.
pub const OLD_DB_FILE: &str = "catalog.db";
pub const THUMBS_DIR: &str = "thumbs";

/// `has_thumb` values in `entries` (0: not made yet).
pub const THUMB_JPEG: i64 = 1;
pub const THUMB_FAILED: i64 = 2;
pub const THUMB_PNG: i64 = 3;

/// Clean Up Catalog's compacted copy, beside the database until it replaces it.
const COMPACTING: &str = "catalogger.db.compacting";

/// What Clean Up Catalog did.
#[derive(Debug, Default)]
pub struct CleanUp {
    /// The database with its `-wal`, before and after.
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub thumbs_removed: usize,
    /// Parked items of gone files and folders forgotten (`db::clear_gone`).
    pub forgotten: usize,
    /// What SQLite's check found wrong; nothing was changed then.
    pub damage: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CatalogDir {
    pub root: PathBuf,
}

impl CatalogDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The index: `catalogger.db`, or an old catalog's `catalog.db` that
    /// could not be renamed (read-only media).
    pub fn db_path(&self) -> PathBuf {
        let new = self.root.join(DB_FILE);
        let old = self.root.join(OLD_DB_FILE);
        if !new.exists() && old.is_file() { old } else { new }
    }

    /// Renames an old catalog's `catalog.db` (and a `-wal`/`-shm` left by a
    /// crash, which must stay beside it) to `catalogger.db`. Call it before
    /// any connection opens. A failure leaves the old names in place.
    pub fn upgrade_name(&self) -> std::io::Result<bool> {
        let (old, new) = (self.root.join(OLD_DB_FILE), self.root.join(DB_FILE));
        if new.exists() || !old.is_file() {
            return Ok(false);
        }
        let side = |p: &Path, s: &str| PathBuf::from(format!("{}{s}", p.display()));
        fs::rename(&old, &new)?;
        if side(&old, "-wal").exists()
            && let Err(e) = fs::rename(side(&old, "-wal"), side(&new, "-wal"))
        {
            // The database without its WAL would lose what is in it.
            let _ = fs::rename(&new, &old);
            return Err(e);
        }
        if side(&old, "-shm").exists() && fs::rename(side(&old, "-shm"), side(&new, "-shm")).is_err() {
            // Rebuilt from the WAL when the database opens.
            let _ = fs::remove_file(side(&old, "-shm"));
        }
        Ok(true)
    }

    pub fn thumbs_root(&self) -> PathBuf {
        self.root.join(THUMBS_DIR)
    }

    pub fn volume_thumbs(&self, volume_id: i64) -> PathBuf {
        self.thumbs_root().join(volume_id.to_string())
    }

    pub fn thumb_path(&self, volume_id: i64, entry_id: i64, has_thumb: i64) -> Option<PathBuf> {
        let ext = match has_thumb {
            THUMB_JPEG => "jpg",
            THUMB_PNG => "png",
            _ => return None,
        };
        Some(
            self.volume_thumbs(volume_id)
                .join((entry_id / 1000).to_string())
                .join(format!("{entry_id}.{ext}")),
        )
    }

    /// Writes a thumbnail file, returning the `has_thumb` value to store.
    pub fn write_thumb(&self, volume_id: i64, entry_id: i64, png: bool, data: &[u8]) -> std::io::Result<i64> {
        let kind = if png { THUMB_PNG } else { THUMB_JPEG };
        let path = self.thumb_path(volume_id, entry_id, kind).unwrap();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // A stale thumbnail of the other format would otherwise linger.
        let other = if png { THUMB_JPEG } else { THUMB_PNG };
        if let Some(p) = self.thumb_path(volume_id, entry_id, other) {
            let _ = fs::remove_file(p);
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, data)?;
        fs::rename(&tmp, &path)?;
        Ok(kind)
    }

    pub fn remove_thumb(&self, volume_id: i64, entry_id: i64) {
        for kind in [THUMB_JPEG, THUMB_PNG] {
            if let Some(p) = self.thumb_path(volume_id, entry_id, kind) {
                let _ = fs::remove_file(p);
            }
        }
    }

    /// Gives a volume's thumbnails to another that took over its entries
    /// (same entry ids, so the same file names).
    pub fn move_volume_thumbs(&self, from: i64, to: i64) {
        let src = self.volume_thumbs(from);
        let dst = self.volume_thumbs(to);
        if !src.is_dir() {
            return;
        }
        if !dst.exists() && fs::rename(&src, &dst).is_ok() {
            return;
        }
        for bucket in fs::read_dir(&src).into_iter().flatten().flatten() {
            let target = dst.join(bucket.file_name());
            let _ = fs::create_dir_all(&target);
            for f in fs::read_dir(bucket.path()).into_iter().flatten().flatten() {
                let _ = fs::rename(f.path(), target.join(f.file_name()));
            }
        }
        let _ = fs::remove_dir_all(&src);
    }

    pub fn remove_volume_thumbs(&self, volume_id: i64) {
        let _ = fs::remove_dir_all(self.volume_thumbs(volume_id));
    }

    /// True when `path` is a catalog folder: it holds `catalogger.db`, or an
    /// old `catalog.db` that is really Catalogger's (another app's file of
    /// that name is not).
    pub fn is_catalog(path: &Path) -> bool {
        path.join(DB_FILE).is_file() || crate::db::is_catalogger_db(&path.join(OLD_DB_FILE))
    }

    /// Backs the catalog's database up into a new folder `name` inside
    /// `parent` (a free name: " (2)" and on if taken), thumbnails left out
    /// but for custom ones (somebody chose them: they cannot be made again).
    /// The backup is a catalog folder of its own: it opens as it is. Made
    /// with `VACUUM INTO`, one consistent copy even while a scan writes.
    pub fn backup_to(&self, parent: &Path, name: &str) -> Result<PathBuf, String> {
        let mut folder = parent.join(name);
        let mut n = 2;
        while folder.exists() {
            folder = parent.join(format!("{name} ({n})"));
            n += 1;
        }
        fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let r = (|| {
            let conn = rusqlite::Connection::open(self.db_path())?;
            conn.busy_timeout(std::time::Duration::from_secs(10))?;
            conn.execute("VACUUM INTO ?1", [folder.join(DB_FILE).to_string_lossy()])?;
            Ok::<_, rusqlite::Error>(())
        })();
        if let Err(e) = r {
            // Nothing half-written stays behind.
            let _ = fs::remove_dir_all(&folder);
            return Err(e.to_string());
        }
        // How it is shown goes along (a restore leaves the one in use).
        let settings = self.root.join(crate::catalog_settings::FILE);
        if settings.exists()
            && let Err(e) = fs::copy(&settings, folder.join(crate::catalog_settings::FILE))
        {
            let _ = fs::remove_dir_all(&folder);
            return Err(format!("{}: {e}", settings.display()));
        }
        let backup = CatalogDir::new(&folder);
        if let Err(e) = backup.copy_custom_thumbs_from(self) {
            let _ = fs::remove_dir_all(&folder);
            return Err(e);
        }
        Ok(folder)
    }

    /// Copies the custom thumbnails this catalog's database names from
    /// `other` (a backup, or the catalog backed up) into this folder.
    fn copy_custom_thumbs_from(&self, other: &CatalogDir) -> Result<(), String> {
        let list = (|| {
            let conn = rusqlite::Connection::open(self.db_path())?;
            crate::db::custom_thumbs(&conn)
        })()
        .map_err(|e| e.to_string())?;
        for (volume_id, id, kind) in list {
            let (Some(from), Some(to)) = (other.thumb_path(volume_id, id, kind), self.thumb_path(volume_id, id, kind)) else { continue };
            if !from.is_file() {
                continue;
            }
            if let Some(dir) = to.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        Ok(())
    }

    /// Replaces this catalog's database with the one of the catalog folder
    /// `backup` (any catalog's: a lost catalog comes back from its backup into
    /// a new one). The database replaced stays beside it as
    /// `catalogger.db.before-restore <date>`, the last three kept; thumbnails
    /// are removed (ids may differ since the backup) and made again, but for
    /// the custom ones the backup holds, which come back with it. No
    /// connection to this catalog may be open.
    pub fn restore_from(&self, backup: &Path, stamp: &str) -> Result<(), String> {
        let source = CatalogDir::new(backup).db_path();
        let incoming = self.root.join(format!("{DB_FILE}.restoring"));
        let _ = fs::remove_file(&incoming);
        // Through SQLite, not a file copy: a backup's WAL (if any) comes along.
        let r = (|| {
            let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let conn = rusqlite::Connection::open_with_flags(&source, flags).or_else(|_| rusqlite::Connection::open(&source))?;
            conn.execute("VACUUM INTO ?1", [incoming.to_string_lossy()])?;
            Ok::<_, rusqlite::Error>(())
        })();
        if let Err(e) = r {
            let _ = fs::remove_file(&incoming);
            return Err(e.to_string());
        }
        let side = |p: &Path, s: &str| PathBuf::from(format!("{}{s}", p.display()));
        let current = self.db_path();
        if current.exists() {
            let kept = self.root.join(format!("{DB_FILE}.before-restore {stamp}"));
            for s in ["", "-wal", "-shm"] {
                let _ = fs::remove_file(side(&kept, s));
            }
            for s in ["", "-wal", "-shm"] {
                if side(&current, s).exists() {
                    fs::rename(side(&current, s), side(&kept, s)).map_err(|e| e.to_string())?;
                }
            }
            // The last three replaced databases stay; older ones go.
            let prefix = format!("{DB_FILE}.before-restore");
            let mut old: Vec<PathBuf> = fs::read_dir(&self.root)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| p.file_name().is_some_and(|n| {
                            let n = n.to_string_lossy();
                            n.starts_with(&prefix) && !n.ends_with("-wal") && !n.ends_with("-shm")
                        }))
                        .collect()
                })
                .unwrap_or_default();
            old.sort();
            while old.len() > 3 {
                let p = old.remove(0);
                for s in ["", "-wal", "-shm"] {
                    let _ = fs::remove_file(side(&p, s));
                }
            }
        }
        fs::rename(&incoming, self.root.join(DB_FILE)).map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(self.thumbs_root());
        fs::create_dir_all(self.thumbs_root()).map_err(|e| e.to_string())?;
        self.copy_custom_thumbs_from(&CatalogDir::new(backup))
    }

    /// Clean Up Catalog: checks the database (`quick_check`; damage stops
    /// it with nothing changed), tidies the search indexes (FTS5
    /// `optimize`), removes thumbnail files no entry uses, then compacts:
    /// `VACUUM INTO` a copy beside the database, which then replaces it. So
    /// nothing goes through `/tmp` or the `-wal`, and the old database stays
    /// whole until the rename. Not `ANALYZE`: planner statistics made search
    /// slower (`DEVELOPMENT.md`). No other connection to this catalog may be
    /// open. `step` is told what it is doing.
    pub fn clean_up(&self, step: &dyn Fn(&str)) -> Result<CleanUp, String> {
        let compacting = self.root.join(COMPACTING);
        let _ = fs::remove_file(&compacting);
        let db_path = self.db_path();
        let mut out = CleanUp { bytes_before: db_files_size(&db_path), ..Default::default() };
        let e = |e: rusqlite::Error| e.to_string();
        let conn = crate::db::open(&db_path).map_err(e)?;

        step("Checking the catalog…");
        let check: Vec<String> = conn
            .prepare("PRAGMA quick_check")
            .map_err(e)?
            .query_map([], |r| r.get(0))
            .map_err(e)?
            .collect::<rusqlite::Result<_>>()
            .map_err(e)?;
        if check != ["ok"] {
            out.damage = Some(check.into_iter().take(5).collect::<Vec<_>>().join("\n"));
            return Ok(out);
        }

        step("Tidying the search indexes…");
        conn.execute_batch(
            "INSERT INTO entries_fts(entries_fts) VALUES ('optimize');
             INSERT INTO notes_fts(notes_fts) VALUES ('optimize');
             INSERT INTO sources_fts(sources_fts) VALUES ('optimize');",
        )
        .map_err(e)?;

        step("Removing unused thumbnails…");
        // Items gone from their disks are forgotten now, and their
        // thumbnails with the other unused ones.
        out.forgotten = crate::db::clear_gone(&conn).map_err(e)?;
        out.thumbs_removed = self.remove_unused_thumbs(&conn).map_err(e)?;
        crate::db::meta_set(&conn, "last_cleanup_at", &crate::db::now().to_string()).map_err(e)?;

        step("Compacting…");
        let need = (crate::db::db_bytes(&conn) - crate::db::free_bytes(&conn)).max(0) as u64;
        if let Some(free) = free_space(&self.root)
            && free < need + 16 * 1024 * 1024
        {
            return Err(format!(
                "Compacting needs about {} free beside the catalog; there is {}. The other steps are done.",
                gtk::glib::format_size(need),
                gtk::glib::format_size(free)
            ));
        }
        let r = conn.execute("VACUUM INTO ?1", [compacting.to_string_lossy()]);
        if let Err(err) = r {
            let _ = fs::remove_file(&compacting);
            return Err(err.to_string());
        }
        // The last connection: closing it checkpoints and removes the `-wal`.
        conn.close().map_err(|(_, err)| err.to_string())?;
        let side = |s: &str| PathBuf::from(format!("{}{s}", db_path.display()));
        for s in ["-wal", "-shm"] {
            let _ = fs::remove_file(side(s));
        }
        fs::rename(&compacting, &db_path).map_err(|err| err.to_string())?;
        out.bytes_after = db_files_size(&db_path);
        Ok(out)
    }

    /// Removes the files under `thumbs/` that no entry uses (gone, or of the
    /// other format), stray `.tmp` files and the folders of removed disks.
    /// Returns how many files went.
    fn remove_unused_thumbs(&self, conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
        use std::collections::HashSet;
        let used: HashSet<(i64, i64, i64)> = conn
            .prepare("SELECT volume_id, id, has_thumb FROM entries WHERE has_thumb IN (1, 3)")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let volumes: HashSet<i64> = conn.prepare("SELECT id FROM volumes")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let files = |dir: &Path| -> Vec<PathBuf> { fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default() };
        let mut removed = 0;
        for vol_dir in files(&self.thumbs_root()) {
            let volume = vol_dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<i64>().ok());
            let Some(volume) = volume.filter(|v| volumes.contains(v)) else {
                if vol_dir.is_dir() {
                    removed += files(&vol_dir).iter().map(|b| files(b).len()).sum::<usize>();
                    let _ = fs::remove_dir_all(&vol_dir);
                }
                continue;
            };
            for bucket in files(&vol_dir).into_iter().filter(|b| b.is_dir()) {
                for f in files(&bucket) {
                    let id = f.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<i64>().ok());
                    let kind = match f.extension().and_then(|e| e.to_str()) {
                        Some("jpg") => THUMB_JPEG,
                        Some("png") => THUMB_PNG,
                        _ => 0,
                    };
                    if id.is_some_and(|id| used.contains(&(volume, id, kind))) {
                        continue;
                    }
                    if fs::remove_file(&f).is_ok() {
                        removed += 1;
                    }
                }
                // Empty now: gone (`remove_dir` refuses one that is not).
                let _ = fs::remove_dir(&bucket);
            }
        }
        Ok(removed)
    }

    /// Creates a new, empty catalog folder. The folder may exist if it is empty.
    pub fn create(path: &Path) -> Result<Self, String> {
        if path.exists() {
            let mut it = fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if it.next().is_some() {
                return Err(format!("“{}” is not empty. Choose a new folder name.", path.display()));
            }
        } else {
            fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        fs::create_dir_all(path.join(THUMBS_DIR)).map_err(|e| e.to_string())?;
        Ok(Self::new(path))
    }
}

/// The database file and its `-wal`, in bytes.
fn db_files_size(db: &Path) -> u64 {
    let len = |p: PathBuf| fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    len(db.to_path_buf()) + len(PathBuf::from(format!("{}-wal", db.display())))
}

/// Free bytes on the filesystem holding `dir`, when it can be told.
fn free_space(dir: &Path) -> Option<u64> {
    use gtk::gio::prelude::*;
    let info = gtk::gio::File::for_path(dir).query_filesystem_info("filesystem::free", None::<&gtk::gio::Cancellable>).ok()?;
    info.has_attribute("filesystem::free").then(|| info.attribute_uint64("filesystem::free"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_name_is_upgraded_with_its_wal() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = CatalogDir::create(&tmp.path().join("c")).unwrap();
        drop(crate::db::open(&dir.db_path()).unwrap());
        // As an old catalog left after a crash: catalog.db with its WAL.
        fs::rename(dir.root.join(DB_FILE), dir.root.join(OLD_DB_FILE)).unwrap();
        fs::write(dir.root.join("catalog.db-wal"), "").unwrap();
        assert!(CatalogDir::is_catalog(&dir.root));
        assert_eq!(dir.db_path(), dir.root.join(OLD_DB_FILE));
        assert!(dir.upgrade_name().unwrap());
        assert!(dir.root.join("catalogger.db").is_file() && dir.root.join("catalogger.db-wal").is_file());
        assert!(!dir.root.join("catalog.db").exists() && !dir.root.join("catalog.db-wal").exists());
        assert!(!dir.upgrade_name().unwrap(), "only once");
        let conn = crate::db::open(&dir.db_path()).unwrap();
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), crate::db::SCHEMA_VERSION);

        // Another app's catalog.db: not SQLite, or SQLite without our tables.
        let other = tmp.path().join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("catalog.db"), "plain text").unwrap();
        assert!(!CatalogDir::is_catalog(&other));
        fs::remove_file(other.join("catalog.db")).unwrap();
        rusqlite::Connection::open(other.join("catalog.db")).unwrap().execute_batch("CREATE TABLE items (x);").unwrap();
        assert!(!CatalogDir::is_catalog(&other));
    }

    #[test]
    fn backup_and_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = CatalogDir::create(&tmp.path().join("c")).unwrap();
        let conn = crate::db::open(&dir.db_path()).unwrap();
        let tag = crate::db::create_tag(&conn, "keep", "blue").unwrap();
        fs::write(dir.thumbs_root().join("x.jpg"), "thumb").unwrap();
        fs::write(dir.root.join(crate::catalog_settings::FILE), r#"{"view": "list"}"#).unwrap();
        let shelf = tmp.path().join("backups");
        fs::create_dir_all(&shelf).unwrap();
        let b = dir.backup_to(&shelf, "c backup").unwrap();
        assert!(CatalogDir::is_catalog(&b), "a backup opens as a catalog");
        assert_eq!(crate::catalog_settings::CatalogSettings::load(&b).unwrap().view, "list", "with its settings");
        assert!(!b.join(THUMBS_DIR).exists(), "without thumbnails");
        assert_eq!(dir.backup_to(&shelf, "c backup").unwrap(), shelf.join("c backup (2)"));
        // Changed after the backup, then restored.
        crate::db::delete_tag(&conn, tag).unwrap();
        drop(conn);
        dir.restore_from(&b, "2026-12-12 10.00").unwrap();
        let conn = crate::db::open(&dir.db_path()).unwrap();
        assert_eq!(crate::db::tags(&conn).unwrap().len(), 1, "the tag is back");
        assert!(dir.root.join("catalogger.db.before-restore 2026-12-12 10.00").is_file());
        assert!(!dir.thumbs_root().join("x.jpg").exists());
        drop(conn);
        // Four more restores: the last three replaced databases stay.
        for m in ["11", "12", "13", "14"] {
            dir.restore_from(&b, &format!("2026-12-12 {m}.00")).unwrap();
        }
        let kept: Vec<String> = {
            let mut v: Vec<String> = fs::read_dir(&dir.root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("before-restore")).collect();
            v.sort();
            v
        };
        assert_eq!(kept, ["catalogger.db.before-restore 2026-12-12 12.00", "catalogger.db.before-restore 2026-12-12 13.00", "catalogger.db.before-restore 2026-12-12 14.00"]);
        // Into a new, empty catalog (the original lost).
        let fresh = CatalogDir::create(&tmp.path().join("again")).unwrap();
        fresh.restore_from(&b, "x").unwrap();
        let conn = crate::db::open(&fresh.db_path()).unwrap();
        assert_eq!(crate::db::tags(&conn).unwrap().len(), 1);
    }

    #[test]
    fn clean_up_shrinks_and_keeps_marks() {
        use crate::db;
        let tmp = tempfile::tempdir().unwrap();
        let dir = CatalogDir::create(&tmp.path().join("c")).unwrap();
        let conn = db::open(&dir.db_path()).unwrap();
        let disk = |name: &str| {
            db::add_volume(
                &conn,
                &db::NewVolume { name: name.into(), fs_uuid: None, fs_label: None, fs_type: None, capacity: 0, root_rel: format!("/{name}"), last_path: format!("/{name}") },
            )
            .unwrap()
        };
        let (keep, gone) = (disk("Keep"), disk("Gone"));
        let root = db::upsert_entry(&conn, keep, None, "", "", db::KIND_DIR, 0, None, 1).unwrap();
        let photo = db::upsert_entry(&conn, keep, Some(root), "bali.jpg", "bali.jpg", db::KIND_FILE, 1, Some(1), 1).unwrap();
        let tag = db::create_tag(&conn, "trip", "blue").unwrap();
        db::set_tag(&conn, &[photo], tag, true).unwrap();
        db::set_note(&conn, &[photo], "sunset at the beach").unwrap();
        db::set_rating(&conn, &[photo], Some(5)).unwrap();
        db::set_source(&conn, &[photo], "https://example.com/photo").unwrap();
        let kind = dir.write_thumb(keep, photo, false, b"chosen").unwrap();
        db::set_custom_thumb(&conn, photo, Some(kind)).unwrap();
        // A big disk, then removed: its rows leave unused pages behind.
        let groot = db::upsert_entry(&conn, gone, None, "", "", db::KIND_DIR, 0, None, 1).unwrap();
        conn.execute_batch("BEGIN").unwrap();
        for i in 0..20_000 {
            let n = format!("file number {i} with a long name to fill pages.txt");
            db::upsert_entry(&conn, gone, Some(groot), &n, &n, db::KIND_FILE, i, Some(i), 1).unwrap();
        }
        conn.execute_batch("COMMIT").unwrap();
        let old = dir.write_thumb(gone, groot, false, b"old").unwrap();
        db::set_thumb(&conn, groot, old).unwrap();
        db::remove_volume(&conn, gone).unwrap();
        assert!(db::free_bytes(&conn) > 1_000_000, "{}", db::free_bytes(&conn));
        // Unused thumbnails: an entry's that is gone, a stray .tmp; a left-over copy.
        let stray = dir.thumb_path(keep, 999_999, THUMB_JPEG).unwrap();
        fs::create_dir_all(stray.parent().unwrap()).unwrap();
        fs::write(&stray, "x").unwrap();
        fs::write(stray.with_extension("tmp"), "x").unwrap();
        fs::write(dir.root.join(COMPACTING), "half").unwrap();
        drop(conn);

        let steps = std::cell::RefCell::new(Vec::new());
        let out = dir.clean_up(&|s: &str| steps.borrow_mut().push(s.to_string())).unwrap();
        assert!(out.damage.is_none());
        assert_eq!(steps.borrow().len(), 4);
        assert!(out.bytes_after + 1_000_000 < out.bytes_before, "{out:?}");
        assert_eq!(out.thumbs_removed, 3, "the stray, its .tmp, the removed disk's");
        assert!(!dir.volume_thumbs(gone).exists() && !stray.exists());
        assert!(!dir.root.join(COMPACTING).exists());

        let conn = db::open(&dir.db_path()).unwrap();
        assert_eq!(db::free_bytes(&conn), 0);
        let e = db::entry(&conn, photo).unwrap().unwrap();
        assert!(e.thumb_custom && fs::read(dir.thumb_path(keep, photo, kind).unwrap()).unwrap() == b"chosen");
        assert_eq!(db::tags_of(&conn, &[photo]).unwrap()[&photo].len(), 1);
        assert_eq!(db::ratings_of(&conn, &[photo]).unwrap()[&photo], 5);
        assert_eq!(db::sources_of(&conn, &[photo]).unwrap()[&photo].url, "https://example.com/photo");
        let names = |q: &str| db::search(&conn, q, None, None, false, 10).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names("sunset"), vec!["bali.jpg"]);
        assert_eq!(names("bali"), vec!["bali.jpg"]);
        assert!(db::meta_get(&conn, "last_cleanup_at").is_some());
    }

    #[test]
    fn custom_thumbs_kept_in_backups() {
        use crate::db;
        let tmp = tempfile::tempdir().unwrap();
        let dir = CatalogDir::create(&tmp.path().join("c")).unwrap();
        let conn = db::open(&dir.db_path()).unwrap();
        let v = db::add_volume(
            &conn,
            &db::NewVolume { name: "D".into(), fs_uuid: None, fs_label: None, fs_type: None, capacity: 0, root_rel: "/".into(), last_path: "/x".into() },
        )
        .unwrap();
        let root = db::upsert_entry(&conn, v, None, "", "", db::KIND_DIR, 0, None, 1).unwrap();
        let a = db::upsert_entry(&conn, v, Some(root), "a.blend", "a.blend", db::KIND_FILE, 1, Some(1), 1).unwrap();
        let b = db::upsert_entry(&conn, v, Some(root), "b.jpg", "b.jpg", db::KIND_FILE, 1, Some(1), 1).unwrap();
        let kind = dir.write_thumb(v, a, false, b"chosen").unwrap();
        db::set_custom_thumb(&conn, a, Some(kind)).unwrap();
        let own = dir.write_thumb(v, b, false, b"own").unwrap();
        db::set_thumb(&conn, b, own).unwrap();
        // The file changes: a custom thumbnail stays, the file's own goes.
        db::upsert_entry(&conn, v, Some(root), "a.blend", "a.blend", db::KIND_FILE, 2, Some(2), 2).unwrap();
        db::upsert_entry(&conn, v, Some(root), "b.jpg", "b.jpg", db::KIND_FILE, 2, Some(2), 2).unwrap();
        assert_eq!(db::entry(&conn, a).unwrap().unwrap().has_thumb, kind);
        assert_eq!(db::entry(&conn, b).unwrap().unwrap().has_thumb, 0);
        drop(conn);
        let shelf = tmp.path().join("backups");
        fs::create_dir_all(&shelf).unwrap();
        let bk = dir.backup_to(&shelf, "c backup").unwrap();
        let backup = CatalogDir::new(&bk);
        assert_eq!(fs::read(backup.thumb_path(v, a, kind).unwrap()).unwrap(), b"chosen");
        assert!(!backup.thumb_path(v, b, own).unwrap().exists(), "the file's own stays out");
        let fresh = CatalogDir::create(&tmp.path().join("again")).unwrap();
        fresh.restore_from(&bk, "x").unwrap();
        assert_eq!(fs::read(fresh.thumb_path(v, a, kind).unwrap()).unwrap(), b"chosen");
        let conn = db::open(&fresh.db_path()).unwrap();
        assert!(db::entry(&conn, a).unwrap().unwrap().thumb_custom);
    }
}
