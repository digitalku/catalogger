//! Making thumbnails apart from scans: for the folder (or search results) on
//! screen, and for a whole disk when asked (Make All Thumbnails). Runs on its
//! own thread with its own connection and reports finished items in batches.

use crate::catalog::{CatalogDir, THUMB_FAILED};
use crate::db;
use crate::thumbs::{self, Kind};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct ThumbItem {
    pub volume_id: i64,
    pub entry_id: i64,
    /// Where the file is now.
    pub path: PathBuf,
    pub kind: Kind,
    /// Has a thumbnail already: made again only if it is smaller than the
    /// job's size (Make All Thumbnails after Large Thumbnails is turned on).
    pub remake: bool,
}

/// A folder on screen whose cover may lack thumbnails (`ui/covers.rs`):
/// the job finds which, after its own items.
#[derive(Clone, Debug)]
pub struct CoverFolder {
    pub volume_id: i64,
    pub folder_id: i64,
    pub rel: String,
    /// The disk's root, where it is attached now.
    pub root: PathBuf,
}

/// What cover candidates may be: settings of the catalog.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoverRules {
    pub pictures: bool,
    pub videos: bool,
    pub hidden: bool,
}

pub struct ThumbJob {
    pub catalog: CatalogDir,
    pub items: Vec<ThumbItem>,
    /// Folders whose covers get the thumbnails they lack, after `items`.
    pub covers: Vec<CoverFolder>,
    pub cover_rules: CoverRules,
    /// `thumbs::SIZE`, or `thumbs::LARGE` with Large Thumbnails on.
    pub size: u32,
    pub cancel: Arc<AtomicBool>,
    /// While set, the job waits between items (a disk job yields to the
    /// folder on screen).
    pub pause: Arc<AtomicBool>,
}

pub enum ThumbMsg {
    /// Finished items: `(entry_id, has_thumb)`, plus how many are done of all.
    Batch { done: Vec<(i64, i64)>, count: usize, total: usize },
    Done { made: usize, cancelled: bool },
}

/// Whether a file of this name gets a thumbnail under the catalog's settings.
pub fn wanted(name: &str, pictures: bool, videos: bool) -> Option<Kind> {
    let k = thumbs::kind_for(name)?;
    let ok = match k {
        Kind::Picture => pictures,
        Kind::FfmpegPicture => pictures && thumbs::ffmpeg_available(),
        Kind::Video => videos && thumbs::ffmpeg_available(),
    };
    ok.then_some(k)
}

pub fn spawn(job: ThumbJob, tx: async_channel::Sender<ThumbMsg>) {
    std::thread::Builder::new()
        .name("catalogger-thumbs".into())
        .spawn(move || {
            let msg = match run(&job, &tx) {
                Ok(m) => m,
                Err(_) => ThumbMsg::Done { made: 0, cancelled: true },
            };
            let _ = tx.send_blocking(msg);
        })
        .expect("spawn thumbnail thread");
}

/// The files to make thumbnails of so that the covers of `folders` have
/// up to four pictures (own newest first, then from subfolders).
pub fn cover_items(conn: &rusqlite::Connection, folders: &[CoverFolder], rules: CoverRules, cancel: &AtomicBool) -> Vec<ThumbItem> {
    let mut items = Vec::new();
    if !rules.pictures && !rules.videos {
        return items;
    }
    for f in folders {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let have = db::folder_cover(conn, f.volume_id, f.folder_id, &f.rel, rules.hidden).map(|c| c.len()).unwrap_or(4);
        if have >= 4 {
            continue;
        }
        let candidates = db::cover_candidates(conn, f.volume_id, f.folder_id, &f.rel, rules.hidden).unwrap_or_default();
        items.extend(
            candidates
                .into_iter()
                .filter_map(|(entry_id, path)| {
                    let name = path.rsplit('/').next().unwrap_or(&path);
                    let kind = wanted(name, rules.pictures, rules.videos)?;
                    Some(ThumbItem { volume_id: f.volume_id, entry_id, path: crate::ops::abs_path(&f.root, &path), kind, remake: false })
                })
                .take(4 - have),
        );
    }
    items
}

pub fn run(job: &ThumbJob, tx: &async_channel::Sender<ThumbMsg>) -> rusqlite::Result<ThumbMsg> {
    if job.items.is_empty() && job.covers.is_empty() {
        return Ok(ThumbMsg::Done { made: 0, cancelled: false });
    }
    let conn = db::open(&job.catalog.db_path())?;
    let mut made = 0;
    let mut count = 0;
    let total = job.items.len();
    run_items(job, &conn, &job.items, total, &mut made, &mut count, tx)?;
    if !job.covers.is_empty() && !job.cancel.load(Ordering::Relaxed) {
        let more = cover_items(&conn, &job.covers, job.cover_rules, &job.cancel);
        let total = total + more.len();
        run_items(job, &conn, &more, total, &mut made, &mut count, tx)?;
    }
    Ok(ThumbMsg::Done { made, cancelled: job.cancel.load(Ordering::Relaxed) })
}

fn run_items(
    job: &ThumbJob,
    conn: &rusqlite::Connection,
    items: &[ThumbItem],
    total: usize,
    made: &mut usize,
    count: &mut usize,
    tx: &async_channel::Sender<ThumbMsg>,
) -> rusqlite::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    // External disks are often spinning ones: a few readers at a time, one
    // item each, so that a cancel or a pause takes effect quickly.
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("thread pool");
    let mut pending: Vec<(i64, i64)> = Vec::new();
    let mut last_send = Instant::now();
    for chunk in items.chunks(threads) {
        while job.pause.load(Ordering::Relaxed) && !job.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if job.cancel.load(Ordering::Relaxed) {
            break;
        }
        let results: Vec<(&ThumbItem, Option<thumbs::Thumb>)> =
            pool.install(|| chunk.par_iter().filter_map(|it| make_item(job, it).map(|t| (it, t))).collect());
        conn.execute_batch("BEGIN")?;
        for (it, thumb) in results {
            let has = match thumb {
                Some(t) => match job.catalog.write_thumb(it.volume_id, it.entry_id, t.png, &t.data) {
                    Ok(k) => {
                        *made += 1;
                        k
                    }
                    Err(_) => THUMB_FAILED,
                },
                None => THUMB_FAILED,
            };
            db::set_thumb(conn, it.entry_id, has)?;
            if conn.changes() == 0 {
                // Gone from the catalog meanwhile.
                job.catalog.remove_thumb(it.volume_id, it.entry_id);
                continue;
            }
            pending.push((it.entry_id, has));
        }
        conn.execute_batch("COMMIT")?;
        *count += chunk.len();
        if last_send.elapsed() > Duration::from_millis(250) || *count == total {
            last_send = Instant::now();
            let _ = tx.send_blocking(ThumbMsg::Batch { done: std::mem::take(&mut pending), count: *count, total });
        }
    }
    if !pending.is_empty() {
        let _ = tx.send_blocking(ThumbMsg::Batch { done: pending, count: *count, total });
    }
    Ok(())
}

/// The thumbnail of one item: `None` when it is left as it is (one big
/// enough already), `Some(None)` when it cannot be made.
fn make_item(job: &ThumbJob, it: &ThumbItem) -> Option<Option<thumbs::Thumb>> {
    if it.remake {
        let small = [crate::catalog::THUMB_JPEG, crate::catalog::THUMB_PNG]
            .iter()
            .filter_map(|k| job.catalog.thumb_path(it.volume_id, it.entry_id, *k))
            .find(|p| p.exists())
            .is_some_and(|p| thumbs::needs_bigger(&p, job.size));
        // A picture no bigger than the usual size gains nothing (its
        // thumbnail was scaled up to it).
        let tiny = it.kind == Kind::Picture && image::image_dimensions(&it.path).is_ok_and(|(w, h)| w.max(h) <= thumbs::SIZE);
        if !small || tiny {
            return None;
        }
        // One that cannot be made bigger keeps the one it has.
        return thumbs::make(&it.path, it.kind, job.size).map(Some);
    }
    Some(thumbs::make(&it.path, it.kind, job.size))
}

/// Every file of a disk still without a thumbnail, for Make All Thumbnails;
/// with `remake`, also those with one made (not chosen), which the job
/// makes again if smaller than its size.
pub fn disk_items(conn: &rusqlite::Connection, volume_id: i64, root: &std::path::Path, pictures: bool, videos: bool, remake: bool) -> Vec<ThumbItem> {
    db::thumb_todo(conn, volume_id, remake)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(entry_id, path, name, has)| {
            let kind = wanted(&name, pictures, videos)?;
            Some(ThumbItem { volume_id, entry_id, path: crate::ops::abs_path(root, &path), kind, remake: has != 0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::THUMB_JPEG;
    use crate::db::KIND_FILE;
    use std::fs;

    fn setup() -> (tempfile::TempDir, CatalogDir, rusqlite::Connection, i64, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(&disk).unwrap();
        image::RgbImage::from_pixel(40, 30, image::Rgb([1, 2, 3])).save(disk.join("a.jpg")).unwrap();
        fs::write(disk.join("broken.png"), "not a picture").unwrap();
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
        let root = db::upsert_entry(&conn, v, None, "", "", db::KIND_DIR, 0, None, 1).unwrap();
        for n in ["a.jpg", "broken.png", "notes.txt"] {
            db::upsert_entry(&conn, v, Some(root), n, n, KIND_FILE, 1, None, 1).unwrap();
        }
        (tmp, cat, conn, v, disk)
    }

    #[test]
    fn makes_and_stores_failures() {
        let (_tmp, cat, conn, v, disk) = setup();
        let items = disk_items(&conn, v, &disk, true, true, false);
        assert_eq!(items.len(), 2, "the text file is not wanted");
        let (tx, rx) = async_channel::unbounded();
        let job = ThumbJob { catalog: cat.clone(), items, covers: Vec::new(), cover_rules: CoverRules::default(), size: thumbs::SIZE, cancel: Arc::default(), pause: Arc::default() };
        let ThumbMsg::Done { made, cancelled } = run(&job, &tx).unwrap() else { panic!() };
        assert_eq!((made, cancelled), (1, false));
        let a = db::entry_by_path(&conn, v, "a.jpg").unwrap().unwrap();
        assert_eq!(a.has_thumb, THUMB_JPEG);
        assert!(cat.thumb_path(v, a.id, a.has_thumb).unwrap().is_file());
        assert_eq!(db::entry_by_path(&conn, v, "broken.png").unwrap().unwrap().has_thumb, THUMB_FAILED);
        let mut seen = 0;
        while let Ok(ThumbMsg::Batch { done, .. }) = rx.try_recv() {
            seen += done.len();
        }
        assert_eq!(seen, 2);
        // Nothing left to do on the next visit.
        assert!(disk_items(&conn, v, &disk, true, true, false).is_empty());
    }

    #[test]
    fn large_thumbnails_remake_the_usual_ones_only() {
        let (_tmp, cat, conn, v, disk) = setup();
        image::RgbImage::from_pixel(1200, 900, image::Rgb([9, 9, 9])).save(disk.join("big.jpg")).unwrap();
        let root = db::entry_by_path(&conn, v, "").unwrap().unwrap().id;
        db::upsert_entry(&conn, v, Some(root), "big.jpg", "big.jpg", KIND_FILE, 1, None, 1).unwrap();
        let run_with = |size: u32, remake: bool| {
            let items = disk_items(&conn, v, &disk, true, true, remake);
            let (tx, _rx) = async_channel::unbounded();
            let job = ThumbJob { catalog: cat.clone(), items, covers: Vec::new(), cover_rules: CoverRules::default(), size, cancel: Arc::default(), pause: Arc::default() };
            let ThumbMsg::Done { made, .. } = run(&job, &tx).unwrap() else { panic!() };
            made
        };
        let dims = |name: &str| {
            let e = db::entry_by_path(&conn, v, name).unwrap().unwrap();
            image::image_dimensions(cat.thumb_path(v, e.id, e.has_thumb).unwrap()).unwrap()
        };
        assert_eq!(run_with(thumbs::SIZE, false), 2);
        assert_eq!(dims("big.jpg"), (256, 192));
        // Turned on: only the 256 px one is made again (the 40 px picture's
        // thumbnail is as big as it gets).
        assert_eq!(run_with(thumbs::LARGE, true), 1);
        assert_eq!(dims("big.jpg"), (512, 384));
        assert_eq!(run_with(thumbs::LARGE, true), 0, "nothing more to do");
    }

    #[test]
    fn cancel_is_honoured() {
        let (_tmp, cat, conn, v, disk) = setup();
        let items = disk_items(&conn, v, &disk, true, true, false);
        let (tx, _rx) = async_channel::unbounded();
        let job = ThumbJob { catalog: cat, items, covers: Vec::new(), cover_rules: CoverRules::default(), size: thumbs::SIZE, cancel: Arc::new(AtomicBool::new(true)), pause: Arc::default() };
        let ThumbMsg::Done { made, cancelled } = run(&job, &tx).unwrap() else { panic!() };
        assert_eq!((made, cancelled), (0, true));
        assert_eq!(db::entry_by_path(&conn, v, "a.jpg").unwrap().unwrap().has_thumb, 0);
    }
}
