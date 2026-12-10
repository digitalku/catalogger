//! Scanning a disk, or one folder of it, into the catalog, then making the
//! thumbnails it still lacks. Runs on its own thread with its own connection;
//! the UI hears of it through a channel.

use crate::catalog::{CatalogDir, THUMB_FAILED};
use crate::db::{self, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK};
use crate::exclude::Excluder;
use crate::thumbs;
use rayon::prelude::*;
use rusqlite::Connection;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub enum ScanMsg {
    Walking { files: u64, bytes: u64, current: String },
    Thumbs { done: usize, total: usize },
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
    pub thumbs: usize,
    pub cancelled: bool,
}

#[derive(Clone)]
pub struct ScanJob {
    pub catalog: CatalogDir,
    pub volume_id: i64,
    /// Where the disk's cataloged folder is mounted now.
    pub root: PathBuf,
    /// The folder to scan, relative to `root`; `""` scans the whole disk.
    /// `None` only makes missing thumbnails.
    pub sub: Option<String>,
    pub pictures: bool,
    pub videos: bool,
    pub cancel: Arc<AtomicBool>,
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
    if let Some(sub) = &job.sub {
        walk_phase(job, &conn, sub, tx, &mut summary).map_err(|e| e.to_string())?;
    }
    if !summary.cancelled {
        summary.thumbs = thumb_phase(job, &conn, tx, &mut summary).map_err(|e| e.to_string())?;
    }
    Ok(summary)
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
    last_report: Instant,
}

impl Walker<'_> {
    fn upsert(&mut self, parent: i64, name: &str, path: &str, kind: i64, size: i64, mtime: Option<i64>) -> rusqlite::Result<i64> {
        let id = db::upsert_entry(self.conn, self.volume_id, Some(parent), name, path, kind, size, mtime, self.generation)?;
        self.pending += 1;
        if self.pending >= 2000 {
            self.conn.execute_batch("COMMIT; BEGIN")?;
            self.pending = 0;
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

    /// Indexes what is inside `dir` and returns its total size.
    fn walk(&mut self, dir: &Path, rel: &str, id: i64) -> rusqlite::Result<i64> {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => {
                self.summary.errors += 1;
                return Ok(0);
            }
        };
        let mut total = 0i64;
        for ent in rd {
            if self.cancel.load(Ordering::Relaxed) {
                self.summary.cancelled = true;
                break;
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
                self.summary.files += 1;
                self.upsert(id, &name, &child_rel, KIND_LINK, 0, mtime)?;
            } else if ft.is_dir() {
                self.summary.dirs += 1;
                if self.excluder.is_excluded(&name, &child_rel) {
                    self.upsert(id, &name, &child_rel, KIND_EXCLUDED, 0, mtime)?;
                    continue;
                }
                let cid = self.upsert(id, &name, &child_rel, KIND_DIR, 0, mtime)?;
                // Another filesystem mounted inside is not this disk.
                if md.dev() == self.root_dev {
                    let size = self.walk(&ent.path(), &child_rel, cid)?;
                    db::set_size(self.conn, cid, size)?;
                    total += size;
                }
            } else {
                let size = md.len() as i64;
                self.summary.files += 1;
                self.summary.bytes += size as u64;
                total += size;
                self.upsert(id, &name, &child_rel, KIND_FILE, size, mtime)?;
            }
        }
        Ok(total)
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
    let excluder = Excluder::new(&db::patterns_for(conn, job.volume_id)?);

    conn.execute_batch("BEGIN")?;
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
        last_report: Instant::now(),
    };
    let size = walker.walk(&dir, sub, sub_id)?;
    let cancelled = walker.summary.cancelled;
    db::set_size(conn, sub_id, size)?;
    db::adjust_ancestors(conn, job.volume_id, sub, size - old_size)?;
    if !cancelled {
        let gone = db::delete_stale(conn, job.volume_id, sub, generation)?;
        for id in &gone {
            job.catalog.remove_thumb(job.volume_id, *id);
        }
        summary.removed = conn.changes();
        if sub.is_empty() {
            db::mark_scanned(conn, job.volume_id)?;
        }
    }
    db::refresh_volume_stats(conn, job.volume_id)?;
    conn.execute_batch("COMMIT")?;
    Ok(())
}

fn thumb_phase(
    job: &ScanJob,
    conn: &Connection,
    tx: &async_channel::Sender<ScanMsg>,
    summary: &mut Summary,
) -> rusqlite::Result<usize> {
    let use_ffmpeg = thumbs::ffmpeg_available();
    let todo: Vec<(i64, String, thumbs::Kind)> = db::thumb_todo(conn, job.volume_id)?
        .into_iter()
        .filter_map(|(id, path, name)| {
            let k = thumbs::kind_for(&name)?;
            let wanted = match k {
                thumbs::Kind::Picture => job.pictures,
                thumbs::Kind::FfmpegPicture => job.pictures && use_ffmpeg,
                thumbs::Kind::Video => job.videos && use_ffmpeg,
            };
            wanted.then_some((id, path, k))
        })
        .collect();
    let total = todo.len();
    if total == 0 {
        return Ok(0);
    }
    let _ = tx.try_send(ScanMsg::Thumbs { done: 0, total });
    // External disks are often spinning ones: a few readers at a time.
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("thread pool");
    let mut done = 0;
    let mut made = 0;
    for chunk in todo.chunks(24) {
        if job.cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let results: Vec<(i64, Option<thumbs::Thumb>)> = pool.install(|| {
            chunk
                .par_iter()
                .map(|(id, path, k)| (*id, thumbs::make(&job.root.join(path), *k)))
                .collect()
        });
        conn.execute_batch("BEGIN")?;
        for (id, thumb) in results {
            let has = match thumb {
                Some(t) => match job.catalog.write_thumb(job.volume_id, id, t.png, &t.data) {
                    Ok(k) => {
                        made += 1;
                        k
                    }
                    Err(_) => THUMB_FAILED,
                },
                None => THUMB_FAILED,
            };
            db::set_thumb(conn, id, has)?;
        }
        conn.execute_batch("COMMIT")?;
        done += chunk.len();
        let _ = tx.try_send(ScanMsg::Thumbs { done, total });
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            sub: Some(String::new()),
            pictures: true,
            videos: false,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let s = run(&job, &tx).unwrap();
        assert_eq!(s.thumbs, 1);
        let lib = db::entry_by_path(&conn, v, "Pictures/Library.roost").unwrap().unwrap();
        assert_eq!(lib.kind, KIND_EXCLUDED);
        assert!(db::entry_by_path(&conn, v, "Pictures/Library.roost/inner").unwrap().is_none());
        let p = db::entry_by_path(&conn, v, "Pictures/p.png").unwrap().unwrap();
        assert!(cat.thumb_path(v, p.id, p.has_thumb).unwrap().is_file());
        let vol = db::volume(&conn, v).unwrap().unwrap();
        assert_eq!(vol.file_count, 2);
        assert!(vol.scanned_at.is_some());

        // A folder rescan picks up a new file and forgets a removed one.
        fs::remove_file(disk.join("Docs/a.txt")).unwrap();
        fs::write(disk.join("Docs/b.txt"), "hello world").unwrap();
        job.sub = Some("Docs".into());
        run(&job, &tx).unwrap();
        assert!(db::entry_by_path(&conn, v, "Docs/a.txt").unwrap().is_none());
        assert!(db::entry_by_path(&conn, v, "Docs/b.txt").unwrap().is_some());
        let root = db::entry_by_path(&conn, v, "").unwrap().unwrap();
        let docs = db::entry_by_path(&conn, v, "Docs").unwrap().unwrap();
        assert_eq!(docs.size, 11);
        let pics = db::entry_by_path(&conn, v, "Pictures").unwrap().unwrap();
        assert_eq!(root.size, docs.size + pics.size);
        // The thumbnail survives an unchanged rescan of the whole disk.
        job.sub = Some(String::new());
        let s = run(&job, &tx).unwrap();
        assert_eq!(s.thumbs, 0);
        assert_eq!(db::entry_by_path(&conn, v, "Pictures/p.png").unwrap().unwrap().id, p.id);
    }
}
