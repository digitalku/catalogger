//! Finding identical files, in stages so that most files are never read:
//! same size (from the catalog), then a quick hash of three 64 KiB blocks,
//! then a BLAKE3 hash of the whole file, stored in the catalog so each file
//! is read once and copies on detached disks still count. Runs as the last
//! phase of a scan (`scanner`), on the files the catalog picks
//! (`db::hash_todo`).

use crate::db;
use rusqlite::Connection;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const BLOCK: u64 = 64 * 1024;

/// The smallest file checked when none is set: 1 MB.
pub const DEFAULT_MIN_KB: i64 = 1024;

/// The smallest file checked, in KB, as Preferences sets it: `dupes_min_kb`,
/// else the older `dupes_min_mb` (whole MB, up to 1.3.1) in KB, else 1 MB.
pub fn min_kb(conn: &Connection) -> i64 {
    let get = |key| db::meta_get(conn, key).and_then(|v| v.parse::<i64>().ok());
    get("dupes_min_kb")
        .or_else(|| get("dupes_min_mb").map(|mb| mb.saturating_mul(1024)))
        .unwrap_or(DEFAULT_MIN_KB)
        .max(0)
}

/// Sets the smallest file checked, in KB. The older `dupes_min_mb` is left
/// as it was, for an older Catalogger opening the catalog.
pub fn set_min_kb(conn: &Connection, kb: i64) -> rusqlite::Result<()> {
    db::meta_set(conn, "dupes_min_kb", &kb.max(0).to_string())
}

/// A hash of the first, middle and last 64 KiB (the whole of a small file).
pub fn quick_hash(path: &Path, size: u64) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; BLOCK as usize];
    let starts: Vec<u64> = if size <= 3 * BLOCK { vec![0] } else { vec![0, size / 2, size - BLOCK] };
    for s in starts {
        f.seek(SeekFrom::Start(s))?;
        let mut left = if size <= 3 * BLOCK { size } else { BLOCK };
        while left > 0 {
            let n = f.read(&mut buf[..left.min(BLOCK) as usize])?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            left -= n as u64;
        }
    }
    Ok(h.finalize().as_bytes().to_vec())
}

/// The BLAKE3 hash of a whole file, and its inode (to tell hard links).
pub fn full_hash(path: &Path, cancel: &AtomicBool) -> std::io::Result<Option<(Vec<u8>, i64)>> {
    let mut f = File::open(path)?;
    let inode = f.metadata()?.ino() as i64;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some((h.finalize().as_bytes().to_vec(), inode)))
}

/// What the catalog knows of a hashed file: its size and mtime (a change of
/// either clears the hash at the next scan) and the inode it was hashed at
/// (`None` for hashes given to Catalogger's own copies).
#[derive(Clone, Copy, Debug)]
pub struct Stored {
    pub size: i64,
    pub mtime: Option<i64>,
    pub inode: Option<i64>,
}

/// True when the file still looks as the catalog has it, by `stat` alone: a
/// regular file of the stored size, mtime and (when stored) inode. Its stored
/// hash then still stands without reading it.
pub fn unchanged(path: &Path, stored: &Stored) -> bool {
    let Ok(md) = std::fs::symlink_metadata(path) else { return false };
    md.is_file()
        && md.len() as i64 == stored.size
        && stored.mtime == Some(md.mtime())
        && stored.inode.is_none_or(|i| i == md.ino() as i64)
}

/// `same_bytes`, reporting the bytes compared as it goes and giving up
/// (`Ok(None)`) when `cancel` is set.
pub fn same_bytes_with(a: &Path, b: &Path, progress: &mut dyn FnMut(u64), cancel: &AtomicBool) -> std::io::Result<Option<bool>> {
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(Some(false));
    }
    let (mut ba, mut bb) = (vec![0u8; 1024 * 1024], vec![0u8; 1024 * 1024]);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(Some(true));
        }
        fb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(Some(false));
        }
        progress(n as u64);
    }
}

/// How many copies of a set could go to the Trash now: those on attached
/// disks but one (the copy kept). A set with none is one nothing can be done
/// about until a disk is attached; Attached Disks Only hides it.
pub fn trashable_now(volumes: impl IntoIterator<Item = i64>, attached: impl Fn(i64) -> bool) -> usize {
    volumes.into_iter().filter(|v| attached(*v)).count().saturating_sub(1)
}

/// True when two files have the same bytes, read now.
#[cfg(test)]
pub fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ba, mut bb) = (vec![0u8; 256 * 1024], vec![0u8; 256 * 1024]);
    loop {
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Hashes `todo` where its disk is attached (`roots`), then brings the sets
/// up to date. Files whose quick hash no other file shares are not read
/// further. `progress` gets (done, total). Returns the sets opened and
/// whether it ran to the end.
pub fn hash_files(
    conn: &Connection,
    todo: Vec<db::HashTodo>,
    roots: &HashMap<i64, PathBuf>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> rusqlite::Result<(usize, bool)> {
    let todo: Vec<db::HashTodo> = todo.into_iter().filter(|t| roots.contains_key(&t.volume_id)).collect();
    let total = todo.len();
    let path_of = |t: &db::HashTodo| crate::ops::abs_path(&roots[&t.volume_id], &t.path);
    // Quick hashes first (stored, so they are read once).
    let mut quick: HashMap<i64, Vec<u8>> = HashMap::new();
    for (i, t) in todo.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Ok((db::update_dupe_sets(conn)?, false));
        }
        let q = match &t.quick {
            Some(q) => q.clone(),
            None => match quick_hash(&path_of(t), t.size as u64) {
                Ok(q) => {
                    db::set_quick_hash(conn, t.id, &q)?;
                    q
                }
                Err(_) => continue,
            },
        };
        quick.insert(t.id, q);
        // Quick hashes fill the first half of the bar.
        progress(i.div_ceil(2), total);
    }
    // Full hashes of what still looks alike.
    let mut full = Vec::new();
    for t in &todo {
        if let Some(q) = quick.get(&t.id)
            && db::quick_hash_shared(conn, t.id, t.size, q)?
        {
            full.push(t);
        }
    }
    let base = total / 2;
    let n = full.len().max(1);
    for (i, t) in full.iter().enumerate() {
        match full_hash(&path_of(t), cancel) {
            Ok(Some((h, inode))) => db::set_content_hash(conn, t.id, &h, inode)?,
            Ok(None) => return Ok((db::update_dupe_sets(conn)?, false)),
            Err(_) => {}
        }
        progress(base + (i + 1) * (total - base) / n, total);
    }
    Ok((db::update_dupe_sets(conn)?, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CatalogDir;
    use crate::scanner::{self, ScanJob};
    use std::sync::Arc;
    use std::fs;

    #[test]
    fn scans_find_copies_not_look_alikes_or_hard_links() {
        let tmp = tempfile::tempdir().unwrap();
        let (disk, other) = (tmp.path().join("disk"), tmp.path().join("other"));
        fs::create_dir_all(disk.join("a")).unwrap();
        fs::create_dir_all(&other).unwrap();
        // Over the default smallest size of 1 MB.
        let big: Vec<u8> = (0..1_100_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(disk.join("a/one.bin"), &big).unwrap();
        fs::write(disk.join("copy.bin"), &big).unwrap();
        let mut alike = big.clone();
        alike[700_000] ^= 1; // same size, start, middle block and end
        fs::write(disk.join("alike.bin"), &alike).unwrap();
        fs::hard_link(disk.join("a/one.bin"), disk.join("link.bin")).unwrap();
        fs::write(disk.join("small.bin"), b"tiny").unwrap();
        fs::write(disk.join("small2.bin"), b"tiny").unwrap();
        fs::write(other.join("e.bin"), &big).unwrap();

        let cat = CatalogDir::create(&tmp.path().join("cat")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        let vol = |name: &str, path: &Path| {
            db::add_volume(
                &conn,
                &db::NewVolume {
                    name: name.into(),
                    fs_uuid: None,
                    fs_label: None,
                    fs_type: None,
                    capacity: 0,
                    root_rel: "/".into(),
                    last_path: path.to_string_lossy().into(),
                },
            )
            .unwrap()
        };
        let (v, w) = (vol("D", &disk), vol("E", &other));
        let roots = HashMap::from([(v, disk.clone()), (w, other.clone())]);
        let (tx, _rx) = async_channel::unbounded();
        let scan = |id: i64, root: &Path, dupes: bool| {
            let job = ScanJob {
                catalog: cat.clone(),
                volume_id: id,
                root: root.into(),
                sub: String::new(),
                cancel: Arc::default(),
                dupes: dupes.then(|| roots.clone()),
            };
            scanner::run(&job, &tx).unwrap()
        };

        assert_eq!(scan(v, &disk, true).dupes_opened, 1);
        let sets = db::dupe_sets(&conn, None).unwrap();
        assert_eq!(sets.len(), 1);
        let mut names: Vec<String> = sets[0].copies.iter().map(|e| e.path.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["a/one.bin", "copy.bin", "link.bin"]);
        // The hard link and its original count once: two copies.
        let copies: i64 = conn.query_row("SELECT copies FROM dupe_sets", [], |r| r.get(0)).unwrap();
        assert_eq!(copies, 2);
        // Files under the smallest size are left alone.
        let small: Option<Vec<u8>> = conn.query_row("SELECT quick_hash FROM entries WHERE path = 'small.bin'", [], |r| r.get(0)).unwrap();
        assert!(small.is_none());
        // The look-alike was read in full (its quick hash matched) and found
        // different; an unchanged rescan has nothing left to read.
        assert!(db::hash_todo(&conn, v, "", 1024 * 1024).unwrap().is_empty());
        assert_eq!(scan(v, &disk, true).dupes_opened, 0);

        // Ignored, it stays quiet until a further copy appears: here on the
        // second disk, scanned for the first time.
        db::ignore_dupe_set(&conn, &sets[0].hash).unwrap();
        assert_eq!(db::open_dupe_count(&conn), 0);
        assert_eq!(scan(w, &other, true).dupes_opened, 1);
        assert_eq!(db::dupe_sets(&conn, None).unwrap()[0].copies.len(), 4);

        // A same-size twin on another attached disk is read in the same scan.
        let x: Vec<u8> = (0..1_300_000u32).map(|i| (i % 13) as u8).collect();
        fs::write(other.join("x.bin"), &x).unwrap();
        scan(w, &other, false);
        fs::write(disk.join("x2.bin"), &x).unwrap();
        assert_eq!(scan(v, &disk, true).dupes_opened, 1);
        assert!(same_bytes(&disk.join("x2.bin"), &other.join("x.bin")).unwrap());
        assert!(!same_bytes(&disk.join("copy.bin"), &disk.join("alike.bin")).unwrap());

        // A copy that is gone closes its set.
        fs::remove_file(disk.join("x2.bin")).unwrap();
        scan(v, &disk, true);
        assert_eq!(db::open_dupe_count(&conn), 1);
    }

    #[test]
    fn smallest_file_checked_in_kb_reads_the_older_mb() {
        let tmp = tempfile::tempdir().unwrap();
        let cat = CatalogDir::create(&tmp.path().join("cat")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        assert_eq!(min_kb(&conn), 1024);
        db::meta_set(&conn, "dupes_min_mb", "5").unwrap();
        assert_eq!(min_kb(&conn), 5120);
        set_min_kb(&conn, 100).unwrap();
        assert_eq!(min_kb(&conn), 100);
        // The older key stays, for an older Catalogger.
        assert_eq!(db::meta_get(&conn, "dupes_min_mb").as_deref(), Some("5"));
        set_min_kb(&conn, 0).unwrap();
        assert_eq!(min_kb(&conn), 0);
    }

    #[test]
    fn a_limit_of_100_kb_finds_200_kb_copies_not_50_kb_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(&disk).unwrap();
        let mid: Vec<u8> = (0..200 * 1024u32).map(|i| (i % 7) as u8).collect();
        let small: Vec<u8> = (0..50 * 1024u32).map(|i| (i % 5) as u8).collect();
        fs::write(disk.join("mid1.bin"), &mid).unwrap();
        fs::write(disk.join("mid2.bin"), &mid).unwrap();
        fs::write(disk.join("small1.bin"), &small).unwrap();
        fs::write(disk.join("small2.bin"), &small).unwrap();

        let cat = CatalogDir::create(&tmp.path().join("cat")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        let v = db::add_volume(
            &conn,
            &db::NewVolume {
                name: "D".into(),
                fs_uuid: None,
                fs_label: None,
                fs_type: None,
                capacity: 0,
                root_rel: "/".into(),
                last_path: disk.to_string_lossy().into(),
            },
        )
        .unwrap();
        let (tx, _rx) = async_channel::unbounded();
        let scan = || {
            let job = ScanJob {
                catalog: cat.clone(),
                volume_id: v,
                root: disk.clone(),
                sub: String::new(),
                cancel: Arc::default(),
                dupes: Some(HashMap::from([(v, disk.clone())])),
            };
            scanner::run(&job, &tx).unwrap()
        };

        // At the default 1 MB, neither pair is checked.
        assert_eq!(scan().dupes_opened, 0);
        set_min_kb(&conn, 100).unwrap();
        assert_eq!(scan().dupes_opened, 1);
        let sets = db::dupe_sets(&conn, None).unwrap();
        let mut names: Vec<String> = sets[0].copies.iter().map(|e| e.path.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["mid1.bin", "mid2.bin"]);
    }

    #[test]
    fn copies_trashable_with_the_disks_attached() {
        let attached = |v: i64| v == 1 || v == 2;
        // Three copies, of which none, one, two and three on attached disks.
        assert_eq!(trashable_now([3, 4, 4], attached), 0);
        assert_eq!(trashable_now([1, 3, 4], attached), 0);
        assert_eq!(trashable_now([1, 2, 3], attached), 1);
        assert_eq!(trashable_now([1, 1, 2], attached), 2);
    }
}
