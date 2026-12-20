//! Scanning a disk, or one folder of it, into the catalog, then hashing the
//! files that may have identical copies (`dupes`). Thumbnails are not made
//! here but while browsing (`thumbjob`). Runs on its own thread with its own
//! connection; the UI hears of it through a channel.

use crate::catalog::CatalogDir;
use crate::db::{self, KIND_CATALOG, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK};
use crate::exclude::Excluder;
use rusqlite::Connection;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub enum ScanMsg {
    Walking { files: u64, bytes: u64, current: String },
    /// The last phase: files compared for identical copies.
    Hashing { done: usize, total: usize },
    Done(Summary),
    Failed(String),
}

#[derive(Debug, Default, Clone)]
pub struct Summary {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub errors: u64,
    pub removed: u64,
    pub cancelled: bool,
    /// Sets of identical files newly found.
    pub dupes_opened: usize,
    /// Items come back that got their tags, notes, ratings or sources back
    /// (`db::unpark`).
    pub restored: usize,
}

#[derive(Clone)]
pub struct ScanJob {
    pub catalog: CatalogDir,
    pub volume_id: i64,
    /// Where the disk's cataloged folder is mounted now.
    pub root: PathBuf,
    /// The folder to scan, relative to `root`; `""` scans the whole disk.
    pub sub: String,
    pub cancel: Arc<AtomicBool>,
    /// Look for identical files at the end, reading files on these attached
    /// disks (by volume id); `None` skips that phase.
    pub dupes: Option<HashMap<i64, PathBuf>>,
}

pub fn spawn(job: ScanJob, tx: async_channel::Sender<ScanMsg>) {
    std::thread::Builder::new()
        .name("catalogger-scan".into())
        .spawn(move || {
            let msg = match run(&job, &tx) {
                Ok(s) => ScanMsg::Done(s),
                Err(e) => ScanMsg::Failed(e),
            };
            let _ = tx.send_blocking(msg);
        })
        .expect("spawn scan thread");
}

pub fn run(job: &ScanJob, tx: &async_channel::Sender<ScanMsg>) -> Result<Summary, String> {
    let conn = db::open(&job.catalog.db_path()).map_err(|e| e.to_string())?;
    let mut summary = Summary::default();
    walk_phase(job, &conn, &job.sub, tx, &mut summary).map_err(|e| e.to_string())?;
    if !summary.cancelled
        && let Some(roots) = &job.dupes
    {
        dupe_phase(job, &conn, roots, tx, &mut summary).map_err(|e| e.to_string())?;
    }
    Ok(summary)
}

fn dupe_phase(
    job: &ScanJob,
    conn: &Connection,
    roots: &HashMap<i64, PathBuf>,
    tx: &async_channel::Sender<ScanMsg>,
    summary: &mut Summary,
) -> rusqlite::Result<()> {
    let min = crate::dupes::min_kb(conn).saturating_mul(1024);
    let todo = db::hash_todo(conn, job.volume_id, &job.sub, min)?;
    let mut last = Instant::now() - Duration::from_secs(1);
    let (opened, finished) = crate::dupes::hash_files(conn, todo, roots, &job.cancel, |done, total| {
        if last.elapsed() > Duration::from_millis(120) || done == total {
            last = Instant::now();
            let _ = tx.try_send(ScanMsg::Hashing { done, total });
        }
    })?;
    summary.dupes_opened = opened;
    summary.cancelled = !finished;
    Ok(())
}

struct Walker<'a> {
    conn: &'a Connection,
    volume_id: i64,
    generation: i64,
    excluder: Excluder,
    root_dev: u64,
    cancel: &'a AtomicBool,
    tx: &'a async_channel::Sender<ScanMsg>,
    summary: &'a mut Summary,
    pending: usize,
    last_commit: Instant,
    last_report: Instant,
    /// The `exclude::changes()` the patterns were read at.
    patterns_seen: u64,
    /// Whether files' own sources are read: not on network and FUSE disks
    /// (a round trip each), and no more once the filesystem says it keeps
    /// no attributes.
    read_sources: bool,
}

impl Walker<'_> {
    fn upsert(&mut self, parent: i64, name: &str, path: &str, kind: i64, size: i64, mtime: Option<i64>) -> rusqlite::Result<i64> {
        let id = db::upsert_entry(self.conn, self.volume_id, Some(parent), name, path, kind, size, mtime, self.generation)?;
        self.pending += 1;
        // By count and by time, so that a slow disk never holds the write
        // lock long enough to keep a thumbnail job waiting.
        if self.pending >= 2000 || self.last_commit.elapsed() > Duration::from_secs(1) {
            self.conn.execute_batch("COMMIT; BEGIN IMMEDIATE")?;
            self.pending = 0;
            self.last_commit = Instant::now();
        }
        if self.last_report.elapsed() > Duration::from_millis(120) {
            self.last_report = Instant::now();
            let _ = self.tx.try_send(ScanMsg::Walking {
                files: self.summary.files,
                bytes: self.summary.bytes,
                current: path.to_string(),
            });
        }
        Ok(id)
    }

    /// Reads the patterns again if they changed since; true if they did.
    fn reload_patterns(&mut self) -> rusqlite::Result<bool> {
        let now = crate::exclude::changes();
        if now == self.patterns_seen {
            return Ok(false);
        }
        self.patterns_seen = now;
        self.excluder = db::excluder(self.conn, self.volume_id)?;
        Ok(true)
    }

    /// Indexes what is inside `dir` and returns its total size, or `None` when
    /// `dir` was excluded while it was being walked (it is then left alone).
    fn walk(&mut self, dir: &Path, rel: &str, id: i64) -> rusqlite::Result<Option<i64>> {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => {
                self.summary.errors += 1;
                return Ok(Some(0));
            }
        };
        let mut total = 0i64;
        let name_of = rel.rsplit('/').next().unwrap_or(rel).to_string();
        // The patterns this folder was last checked against.
        let mut checked = self.patterns_seen;
        for ent in rd {
            if self.cancel.load(Ordering::Relaxed) {
                self.summary.cancelled = true;
                break;
            }
            // Excluded meanwhile (from the menu or the scan's own box): stop
            // here. A reload in a folder below counts too: each folder checks
            // itself against patterns newer than it last saw.
            self.reload_patterns()?;
            if checked != self.patterns_seen {
                checked = self.patterns_seen;
                if !rel.is_empty() && self.excluder.is_excluded(&name_of, rel) {
                    return Ok(None);
                }
            }
            let Ok(ent) = ent else {
                self.summary.errors += 1;
                continue;
            };
            let name = ent.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(md) = ent.metadata() else {
                self.summary.errors += 1;
                continue;
            };
            let mtime = Some(md.mtime());
            let ft = md.file_type();
            if ft.is_symlink() {
                if self.excluder.skips_file(&name) {
                    continue;
                }
                self.summary.files += 1;
                self.upsert(id, &name, &child_rel, KIND_LINK, 0, mtime)?;
            } else if ft.is_dir() {
                self.summary.dirs += 1;
                // A catalog (this one too) is never indexed inside.
                if CatalogDir::is_catalog(&ent.path()) {
                    self.upsert(id, &name, &child_rel, KIND_CATALOG, 0, mtime)?;
                    continue;
                }
                if self.excluder.is_excluded(&name, &child_rel) {
                    self.upsert(id, &name, &child_rel, KIND_EXCLUDED, 0, mtime)?;
                    continue;
                }
                let cid = self.upsert(id, &name, &child_rel, KIND_DIR, 0, mtime)?;
                // Another filesystem mounted inside is not this disk.
                if md.dev() == self.root_dev {
                    match self.walk(&ent.path(), &child_rel, cid)? {
                        Some(size) => {
                            db::set_size(self.conn, cid, size)?;
                            total += size;
                        }
                        // Excluded while it was walked: listed as excluded.
                        None => {
                            self.upsert(id, &name, &child_rel, KIND_EXCLUDED, 0, mtime)?;
                        }
                    }
                }
            } else {
                // A code file with Exclude Code Files on: not cataloged, and
                // (as what is in an excluded folder) not in its folder's size.
                if self.excluder.skips_file(&name) {
                    continue;
                }
                let size = md.len() as i64;
                self.summary.files += 1;
                self.summary.bytes += size as u64;
                total += size;
                let fid = self.upsert(id, &name, &child_rel, KIND_FILE, size, mtime)?;
                if self.read_sources {
                    match crate::sources::read(&ent.path()) {
                        Ok(Some(url)) => db::source_from_file(self.conn, fid, &url)?,
                        Ok(None) => {}
                        Err(crate::sources::Unsupported) => self.read_sources = false,
                    }
                }
            }
        }
        Ok(Some(total))
    }
}

fn walk_phase(
    job: &ScanJob,
    conn: &Connection,
    sub: &str,
    tx: &async_channel::Sender<ScanMsg>,
    summary: &mut Summary,
) -> rusqlite::Result<()> {
    let dir = if sub.is_empty() { job.root.clone() } else { job.root.join(sub) };
    let md = fs::metadata(&dir).map_err(|e| rusqlite::Error::InvalidPath(PathBuf::from(format!("{}: {e}", dir.display()))))?;
    let generation = db::next_gen(conn, job.volume_id)?;
    let patterns_seen = crate::exclude::changes();
    let patterns_at_start = patterns_seen;
    let excluder = db::excluder(conn, job.volume_id)?;
    let read_sources = !db::volume(conn, job.volume_id)?.and_then(|v| v.fs_uuid).is_some_and(|u| u.contains("://"));

    conn.execute_batch("BEGIN IMMEDIATE")?;
    let max_before = db::max_entry_id(conn)?;
    let (sub_id, old_size) = if sub.is_empty() {
        let id = db::upsert_entry(conn, job.volume_id, None, "", "", KIND_DIR, 0, Some(md.mtime()), generation)?;
        (id, 0)
    } else {
        let Some(e) = db::entry_by_path(conn, job.volume_id, sub)? else {
            conn.execute_batch("ROLLBACK")?;
            return Err(rusqlite::Error::QueryReturnedNoRows);
        };
        conn.execute("UPDATE entries SET generation = ?2, mtime = ?3 WHERE id = ?1", rusqlite::params![e.id, generation, md.mtime()])?;
        (e.id, e.size)
    };
    let mut walker = Walker {
        conn,
        volume_id: job.volume_id,
        generation,
        excluder,
        root_dev: md.dev(),
        cancel: &job.cancel,
        tx,
        summary,
        pending: 0,
        last_commit: Instant::now(),
        last_report: Instant::now(),
        patterns_seen,
        read_sources,
    };
    let walked = walker.walk(&dir, sub, sub_id)?;
    let walker_patterns = walker.patterns_seen;
    let cancelled = walker.summary.cancelled;
    // The scanned folder itself excluded meanwhile: the exclude set its size.
    if let Some(size) = walked {
        db::set_size(conn, sub_id, size)?;
        db::adjust_ancestors(conn, job.volume_id, sub, size - old_size)?;
    }
    // Folders excluded while this scan ran: rows written below them before
    // it heard of it go…
    let excluded_meanwhile = walker_patterns != patterns_at_start;
    if excluded_meanwhile {
        db::clear_below_excluded(conn, job.volume_id, sub)?;
    }
    if !cancelled {
        // Renamed or moved outside Catalogger: the look-alike keeps the tags.
        db::carry_marks(conn, job.volume_id, sub, generation, max_before)?;
        // What is gone waits, parked, until Clean Up Catalog…
        summary.removed = db::delete_stale(conn, job.volume_id, sub, generation)? as u64;
        if sub.is_empty() {
            db::mark_scanned(conn, job.volume_id)?;
        }
    }
    // …and the sizes it summed up are counted again, from what is left (the
    // rows not seen again are gone by now, so they no longer count).
    if excluded_meanwhile {
        db::recompute_sizes(conn, job.volume_id, sub)?;
    }
    // …and what came back (restored, put back, included again) gets what
    // was parked for it.
    let back = db::unpark(conn, job.volume_id, sub, max_before)?;
    summary.restored = back.marked;
    db::refresh_volume_stats(conn, job.volume_id)?;
    conn.execute_batch("COMMIT")?;
    crate::ops::move_thumbs(conn, &job.catalog, &back.thumbs);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_folders_are_not_indexed() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("Docs")).unwrap();
        fs::write(disk.join("Docs/a.txt"), "hello").unwrap();
        // The catalog in use lives on the disk it scans.
        let cat = CatalogDir::create(&disk.join("My Catalog")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        // Another one, still with the old file name.
        let old = CatalogDir::create(&disk.join("Archive/Old")).unwrap();
        drop(db::open(&old.db_path()).unwrap());
        fs::rename(old.root.join("catalogger.db"), old.root.join("catalog.db")).unwrap();
        // Another app's catalog.db is an ordinary file.
        fs::create_dir_all(disk.join("Stranger")).unwrap();
        fs::write(disk.join("Stranger/catalog.db"), "not ours").unwrap();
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
        let job = ScanJob {
            catalog: cat.clone(),
            volume_id: v,
            root: disk.clone(),
            sub: String::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            dupes: None,
        };
        run(&job, &tx).unwrap();
        let kind = |p: &str| db::entry_by_path(&conn, v, p).unwrap().map(|e| e.kind);
        assert_eq!(kind("My Catalog"), Some(KIND_CATALOG));
        assert_eq!(kind("My Catalog/catalogger.db"), None, "nothing inside is indexed");
        assert_eq!(kind("Archive/Old"), Some(KIND_CATALOG));
        assert_eq!(kind("Archive/Old/thumbs"), None);
        assert_eq!(kind("Stranger"), Some(KIND_DIR));
        assert_eq!(kind("Stranger/catalog.db"), Some(KIND_FILE));
        assert_eq!(db::catalogs_below(&conn, v, "").unwrap(), vec!["Archive/Old", "My Catalog"]);
        assert_eq!(db::catalogs_below(&conn, v, "Archive/Old").unwrap(), vec!["Archive/Old"]);
        assert!(db::catalogs_below(&conn, v, "Docs").unwrap().is_empty());

        // A folder that becomes a catalog loses what was indexed inside.
        fs::write(disk.join("Docs/catalogger.db"), "").unwrap();
        run(&job, &tx).unwrap();
        assert_eq!(kind("Docs"), Some(KIND_CATALOG));
        assert_eq!(kind("Docs/a.txt"), None);
    }

    #[test]
    fn code_files_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("proj/node_modules/x")).unwrap();
        fs::write(disk.join("proj/app.js"), "0123456789").unwrap();
        fs::write(disk.join("proj/readme.md"), "hello").unwrap();
        fs::write(disk.join("proj/node_modules/x/index.js"), "abc").unwrap();
        fs::write(disk.join("proj/node_modules/x/README.md"), "ab").unwrap();
        std::os::unix::fs::symlink("app.js", disk.join("proj/lib.so")).unwrap();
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
        let job = ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: String::new(), cancel: Arc::new(AtomicBool::new(false)), dupes: None };
        let has = |p: &str| db::entry_by_path(&conn, v, p).unwrap().is_some();
        let size = |p: &str| db::entry_by_path(&conn, v, p).unwrap().unwrap().size;
        run(&job, &tx).unwrap();
        assert!(has("proj/app.js") && has("proj/lib.so"));
        let app = db::entry_by_path(&conn, v, "proj/app.js").unwrap().unwrap();
        let tag = db::create_tag(&conn, "keep", "blue").unwrap();
        db::set_tag(&conn, &[app.id], tag, true).unwrap();
        assert_eq!(db::code_count(&conn).unwrap(), (3, 1));
        assert_eq!((size("proj"), size("")), (20, 20));

        // Switched on: code files and links leave; folders and other files
        // stay. Sizes count what the catalog holds, as for excluded folders.
        crate::ops::set_exclude_code(&cat, true, &[v]).unwrap();
        assert!(!has("proj/app.js") && !has("proj/lib.so") && !has("proj/node_modules/x/index.js"));
        assert!(has("proj/readme.md") && has("proj/node_modules/x") && has("proj/node_modules/x/README.md"));
        assert_eq!(db::code_count(&conn).unwrap(), (0, 0));
        assert_eq!((size("proj"), size("proj/node_modules"), size("")), (7, 2, 7));
        assert_eq!(db::volume(&conn, v).unwrap().unwrap().file_count, 2);
        // A scan leaves them out with the same sizes; so does a folder sync.
        run(&job, &tx).unwrap();
        assert!(!has("proj/app.js") && !has("proj/node_modules/x/index.js"));
        assert_eq!((size("proj"), size("")), (7, 7));
        fs::write(disk.join("proj/new.py"), "x").unwrap();
        fs::write(disk.join("proj/new.txt"), "x").unwrap();
        crate::ops::sync_folder(&cat, v, &disk, "proj").unwrap();
        assert!(!has("proj/new.py") && has("proj/new.txt"));
        assert_eq!((size("proj"), size("")), (8, 8));
        // Renamed into code it leaves, its size too; renamed back it returns.
        crate::ops::rename(&cat, v, &disk, "proj/new.txt", "new.ts").unwrap();
        assert!(!has("proj/new.ts"));
        assert_eq!((size("proj"), size("")), (7, 7));
        crate::ops::rename(&cat, v, &disk, "proj/new.ts", "new.txt").unwrap();
        assert!(has("proj/new.txt"));
        assert_eq!((size("proj"), size("")), (8, 8));

        // Switched off: a folder sync brings a folder's back, counted once;
        // the next scan brings the rest, with their tags.
        crate::ops::set_exclude_code(&cat, false, &[v]).unwrap();
        crate::ops::sync_folder(&cat, v, &disk, "proj").unwrap();
        assert!(has("proj/app.js") && has("proj/new.py"));
        assert_eq!((size("proj"), size("")), (19, 19));
        run(&job, &tx).unwrap();
        assert_eq!((size("proj"), size("")), (22, 22));
        let app = db::entry_by_path(&conn, v, "proj/app.js").unwrap().unwrap();
        assert_eq!(db::tags_of(&conn, &[app.id]).unwrap().get(&app.id), Some(&vec![tag]));
        assert!(has("proj/lib.so") && has("proj/node_modules/x/index.js"));
    }

    #[test]
    fn scan_excludes_and_rescans() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("Pictures/Library.roost/inner")).unwrap();
        fs::create_dir_all(disk.join("Docs")).unwrap();
        fs::write(disk.join("Docs/a.txt"), "hello").unwrap();
        fs::write(disk.join("Pictures/Library.roost/inner/secret.txt"), "x").unwrap();
        image::RgbImage::from_pixel(40, 30, image::Rgb([1, 2, 3])).save(disk.join("Pictures/p.png")).unwrap();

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
        db::add_exclude(&conn, Some(v), "*.roost").unwrap();
        let (tx, _rx) = async_channel::unbounded();
        let mut job = ScanJob {
            catalog: cat.clone(),
            volume_id: v,
            root: disk.clone(),
            sub: String::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            dupes: None,
        };
        run(&job, &tx).unwrap();
        let lib = db::entry_by_path(&conn, v, "Pictures/Library.roost").unwrap().unwrap();
        assert_eq!(lib.kind, KIND_EXCLUDED);
        assert!(db::entry_by_path(&conn, v, "Pictures/Library.roost/inner").unwrap().is_none());
        let p = db::entry_by_path(&conn, v, "Pictures/p.png").unwrap().unwrap();
        assert_eq!(p.has_thumb, 0, "scans make no thumbnails");
        db::set_thumb(&conn, p.id, crate::catalog::THUMB_JPEG).unwrap();
        let vol = db::volume(&conn, v).unwrap().unwrap();
        assert_eq!(vol.file_count, 2);
        assert!(vol.scanned_at.is_some());

        // A folder rescan picks up a new file and forgets a removed one.
        fs::remove_file(disk.join("Docs/a.txt")).unwrap();
        fs::write(disk.join("Docs/b.txt"), "hello world").unwrap();
        job.sub = "Docs".into();
        run(&job, &tx).unwrap();
        assert!(db::entry_by_path(&conn, v, "Docs/a.txt").unwrap().is_none());
        assert!(db::entry_by_path(&conn, v, "Docs/b.txt").unwrap().is_some());
        let root = db::entry_by_path(&conn, v, "").unwrap().unwrap();
        let docs = db::entry_by_path(&conn, v, "Docs").unwrap().unwrap();
        assert_eq!(docs.size, 11);
        let pics = db::entry_by_path(&conn, v, "Pictures").unwrap().unwrap();
        assert_eq!(root.size, docs.size + pics.size);
        // The thumbnail survives an unchanged rescan of the whole disk.
        job.sub = String::new();
        run(&job, &tx).unwrap();
        let p2 = db::entry_by_path(&conn, v, "Pictures/p.png").unwrap().unwrap();
        assert_eq!((p2.id, p2.has_thumb), (p.id, crate::catalog::THUMB_JPEG));
    }

    #[test]
    fn a_disk_absorbs_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("traveling/Old.roost")).unwrap();
        fs::create_dir_all(disk.join("other")).unwrap();
        fs::write(disk.join("traveling/a.jpg"), "aaaa").unwrap();
        fs::write(disk.join("traveling/Old.roost/x.txt"), "x").unwrap();
        fs::write(disk.join("other/b.txt"), "bb").unwrap();
        let cat = CatalogDir::create(&tmp.path().join("cat")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        let vol = |name: &str, path: &std::path::Path| {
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
        let (tx, _rx) = async_channel::unbounded();
        let scan = |v: i64, root: &std::path::Path| {
            run(&ScanJob { catalog: cat.clone(), volume_id: v, root: root.into(), sub: String::new(), cancel: Arc::default(), dupes: None }, &tx).unwrap();
        };
        let t = vol("traveling", &disk.join("traveling"));
        db::add_exclude(&conn, Some(t), "*.roost").unwrap();
        scan(t, &disk.join("traveling"));
        let a = db::entry_by_path(&conn, t, "a.jpg").unwrap().unwrap();
        db::set_thumb(&conn, a.id, crate::catalog::THUMB_JPEG).unwrap();

        let disk_path = disk.to_string_lossy().into_owned();
        let (below, above) = db::overlapping_volumes(&conn, None, "/", &disk_path).unwrap();
        assert!(above.is_none());
        assert_eq!(below.iter().map(|(v, p)| (v.id, p.as_str())).collect::<Vec<_>>(), vec![(t, "traveling")]);
        let (below, above) = db::overlapping_volumes(&conn, None, "/", &disk.join("traveling/Old.roost").to_string_lossy()).unwrap();
        assert!(below.is_empty());
        assert_eq!(above.map(|(v, p)| (v.id, p)), Some((t, "Old.roost".to_string())));

        let w = vol("WD", &disk);
        db::absorb_volume(&conn, w, t, "traveling").unwrap();
        assert!(db::volume(&conn, t).unwrap().is_none());
        assert_eq!(db::excludes(&conn, Some(w)).unwrap()[0].1, "traveling/**/*.roost");
        scan(w, &disk);
        let a2 = db::entry_by_path(&conn, w, "traveling/a.jpg").unwrap().unwrap();
        assert_eq!((a2.id, a2.has_thumb), (a.id, crate::catalog::THUMB_JPEG));
        assert_eq!(db::entry_by_path(&conn, w, "traveling/Old.roost").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert_eq!(db::search(&conn, "a.jpg", None, None, false, 10).unwrap().len(), 1);
        let root = db::entry_by_path(&conn, w, "").unwrap().unwrap();
        assert_eq!(root.size, 6);
        assert_eq!(db::volume(&conn, w).unwrap().unwrap().file_count, 2);
    }
}
