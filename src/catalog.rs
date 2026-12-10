//! A catalog is a folder, portable as a whole: copy it to another disk or
//! another machine and it opens there. It holds
//!
//! ```text
//! <catalog>/catalog.db                  the index (SQLite)
//! <catalog>/thumbs/<volume>/<n>/<id>.jpg   one thumbnail per entry (.png with alpha)
//! ```
//!
//! Nothing inside refers to the catalog's own location, and disks are found by
//! their filesystem UUID, not their mount path, so neither has to stay put.

use std::fs;
use std::path::{Path, PathBuf};

pub const DB_FILE: &str = "catalog.db";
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

    pub fn db_path(&self) -> PathBuf {
        self.root.join(DB_FILE)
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

    /// True when `path` looks like a catalog folder.
    pub fn is_catalog(path: &Path) -> bool {
        path.join(DB_FILE).is_file()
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
