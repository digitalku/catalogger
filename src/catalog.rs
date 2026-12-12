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
    /// `parent` (a free name: " (2)" and on if taken), thumbnails left out.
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
        Ok(folder)
    }

    /// Replaces this catalog's database with the one of the catalog folder
    /// `backup` (any catalog's: a lost catalog comes back from its backup into
    /// a new one). The database replaced stays beside it as
    /// `catalogger.db.before-restore <date>`, the last three kept; thumbnails
    /// are removed (ids may differ since the backup) and made again. No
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
        Ok(())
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
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 7);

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
        let shelf = tmp.path().join("backups");
        fs::create_dir_all(&shelf).unwrap();
        let b = dir.backup_to(&shelf, "c backup").unwrap();
        assert!(CatalogDir::is_catalog(&b), "a backup opens as a catalog");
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
}
