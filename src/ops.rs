//! File operations done through Catalogger, written to the disk and the
//! catalog together, and the light sync that brings one folder of an attached
//! disk up to date when it is opened. Each runs off the UI thread with its
//! own connection.

use crate::catalog::CatalogDir;
use crate::db::{self, KIND_CATALOG, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK};
use crate::exclude::Excluder;
use gtk::gio;
use gtk::prelude::*;
use rusqlite::Connection;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// What the UI should do after an operation.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Folders to scan again, per volume, because their contents are new.
    pub rescan: Vec<(i64, String)>,
    /// Whether anything in the catalog changed.
    pub changed: bool,
    /// Items that failed, with why.
    pub errors: Vec<String>,
    /// Stopped before the end (the Stop button); what was done stays done.
    pub stopped: bool,
    /// Files a merge left out (`FileRule::Skip`).
    pub skipped: usize,
    /// Items come back (from the Trash, or put back) that got their tags,
    /// notes, ratings or sources back (`db::unpark`).
    pub restored: usize,
    /// Each item put somewhere: where from, where it is now, for Undo.
    pub done: Vec<Done>,
    /// Something was overwritten or merged into, which no Undo brings back.
    pub lossy: bool,
}

/// One item a copy or move put somewhere (`Outcome::done`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub from: PathBuf,
    pub to: PathBuf,
    /// What is at `to` (`ident`), so Undo touches it only while it is the same.
    pub ident: Option<(u64, u64)>,
}

/// The device and inode of what is at `p` (a link itself, not where it points).
pub fn ident(p: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()))
}

impl Outcome {
    pub fn merge(&mut self, o: Outcome) {
        self.rescan.extend(o.rescan);
        self.changed |= o.changed;
        self.errors.extend(o.errors);
        self.stopped |= o.stopped;
        self.skipped += o.skipped;
        self.restored += o.restored;
        self.done.extend(o.done);
        self.lossy |= o.lossy;
    }
}

/// Errors as one short text: items failing for the same reason are put
/// together ("f1.bin, f2.bin and 98 more: not supported"), at most 5 names.
pub fn summarize(errors: &[String]) -> String {
    let mut by_reason: Vec<(String, Vec<String>)> = Vec::new();
    for e in errors {
        let (name, why) = e.split_once(": ").unwrap_or(("", e));
        match by_reason.iter_mut().find(|(w, _)| w == why) {
            Some((_, names)) => names.push(name.to_string()),
            None => by_reason.push((why.to_string(), vec![name.to_string()])),
        }
    }
    by_reason
        .into_iter()
        .map(|(why, names)| {
            let shown: Vec<&str> = names.iter().take(5).map(String::as_str).filter(|n| !n.is_empty()).collect();
            let more = names.len().saturating_sub(5);
            let list = if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") };
            if list.is_empty() { why } else { format!("{list}: {why}") }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The error text of an item stopped half-way (removed again).
const STOPPED: &str = "stopped";

/// Whether an error is the Stop button's.
fn is_stop(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::Interrupted
}

fn stopped() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped")
}

pub fn join_rel(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") }
}

pub fn parent_rel(rel: &str) -> &str {
    rel.rfind('/').map(|i| &rel[..i]).unwrap_or("")
}

pub fn abs_path(root: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() { root.to_path_buf() } else { root.join(rel) }
}

pub fn validate_name(name: &str) -> Result<&str, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("The name is empty".into());
    }
    if n == "." || n == ".." || n.contains('/') || n.contains('\0') {
        return Err(format!("“{n}” cannot be used as a name"));
    }
    Ok(n)
}

fn current_gen(conn: &Connection, volume_id: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT scan_gen FROM volumes WHERE id = ?1", [volume_id], |r| r.get(0))
}

/// A folder's kind: a catalog, excluded by a pattern, or indexed.
fn folder_kind(abs: &Path, name: &str, rel: &str, excluder: &Excluder) -> i64 {
    if CatalogDir::is_catalog(abs) {
        KIND_CATALOG
    } else if excluder.is_excluded(name, rel) {
        KIND_EXCLUDED
    } else {
        KIND_DIR
    }
}

fn mtime_of(md: &fs::Metadata) -> Option<i64> {
    Some(md.mtime())
}

/// Records what a file says it came from, if it says anything.
fn source_from_file(conn: &Connection, id: i64, abs: &Path) -> rusqlite::Result<()> {
    match crate::sources::read(abs) {
        Ok(Some(url)) => db::source_from_file(conn, id, &url),
        _ => Ok(()),
    }
}

/// Records `rel`, which now exists on the disk, under its parent. A file is
/// recorded whole; a folder is recorded empty and returned for a scan.
fn record_new(conn: &Connection, volume_id: i64, root: &Path, rel: &str, excluder: &Excluder, out: &mut Outcome) -> rusqlite::Result<()> {
    let parent = parent_rel(rel);
    let Some(parent_entry) = db::entry_by_path(conn, volume_id, parent)? else {
        // The parent is not in the catalog (an excluded or unscanned folder).
        return Ok(());
    };
    if parent_entry.kind != KIND_DIR {
        return Ok(());
    }
    let Ok(md) = fs::symlink_metadata(abs_path(root, rel)) else { return Ok(()) };
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let generation = current_gen(conn, volume_id)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        if excluder.skips_file(name) {
            return Ok(());
        }
        db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, KIND_LINK, 0, mtime_of(&md), generation)?;
    } else if ft.is_dir() {
        let kind = folder_kind(&abs_path(root, rel), name, rel, excluder);
        db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, kind, 0, mtime_of(&md), generation)?;
        if kind == KIND_DIR {
            out.rescan.push((volume_id, rel.to_string()));
        }
    } else {
        let size = md.len() as i64;
        // A code file with Exclude Code Files on: not cataloged, as a scan.
        if excluder.skips_file(name) {
            return Ok(());
        }
        let id = db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, KIND_FILE, size, mtime_of(&md), generation)?;
        db::adjust_ancestors(conn, volume_id, rel, size)?;
        source_from_file(conn, id, &abs_path(root, rel))?;
    }
    out.changed = true;
    Ok(())
}

/// Records what was just copied from `src` to `new_rel` of `dest`, a folder
/// scanned at once, and gives the copies the tags of their originals.
fn record_copy(conn: &Connection, cat: &CatalogDir, src: &Item, dest: &Item, new_rel: &str, ex: &Excluder, out: &mut Outcome) -> Result<(), String> {
    record_new(conn, dest.volume_id, &dest.root, new_rel, ex, out).map_err(|e| e.to_string())?;
    if let Some(i) = out.rescan.iter().position(|(v, r)| *v == dest.volume_id && r == new_rel) {
        out.rescan.remove(i);
        let (tx, _) = async_channel::unbounded();
        let job = crate::scanner::ScanJob {
            catalog: cat.clone(),
            volume_id: dest.volume_id,
            root: dest.root.clone(),
            sub: new_rel.to_string(),
            cancel: Default::default(),
            // The copies take their originals' hashes below instead.
            dupes: None,
        };
        crate::scanner::run(&job, &tx)?;
    }
    db::copy_marks(conn, (src.volume_id, &src.rel), (dest.volume_id, new_rel)).map_err(|e| e.to_string())?;
    copy_custom_thumbs(conn, cat, (src.volume_id, &src.rel), (dest.volume_id, new_rel));
    db::copy_hashes(conn, (src.volume_id, &src.rel), (dest.volume_id, new_rel)).map_err(|e| e.to_string())
}

/// Gives the copies of entries with a custom thumbnail the same picture.
fn copy_custom_thumbs(conn: &Connection, cat: &CatalogDir, from: (i64, &str), to: (i64, &str)) {
    for (id, path, kind) in db::custom_thumbs_below(conn, from.0, from.1).unwrap_or_default() {
        let dest = format!("{}{}", to.1, &path[from.1.len()..]);
        let Ok(Some(d)) = db::entry_by_path(conn, to.0, &dest) else { continue };
        let Some(src) = cat.thumb_path(from.0, id, kind) else { continue };
        let Ok(data) = std::fs::read(&src) else { continue };
        if let Ok(kind) = cat.write_thumb(to.0, d.id, kind == crate::catalog::THUMB_PNG, &data) {
            let _ = db::set_custom_thumb(conn, d.id, Some(kind));
        }
    }
}

/// Forgets `rel` and everything below it, and its thumbnails.
fn forget(conn: &Connection, cat: &CatalogDir, volume_id: i64, rel: &str) -> rusqlite::Result<bool> {
    let Some(e) = db::entry_by_path(conn, volume_id, rel)? else { return Ok(false) };
    for id in db::delete_subtree(conn, volume_id, rel)? {
        cat.remove_thumb(volume_id, id);
    }
    db::adjust_ancestors(conn, volume_id, rel, -e.size)?;
    Ok(true)
}

/// As `forget`, for an item that may come back (moved to the Trash, or
/// excluded): what the catalog knew about it is parked first
/// (`db::park_subtree`), and its thumbnail files stay, until Clean Up
/// Catalog.
fn forget_parked(conn: &Connection, volume_id: i64, rel: &str) -> rusqlite::Result<bool> {
    let Some(e) = db::entry_by_path(conn, volume_id, rel)? else { return Ok(false) };
    db::park_subtree(conn, volume_id, rel)?;
    db::delete_subtree(conn, volume_id, rel)?;
    db::adjust_ancestors(conn, volume_id, rel, -e.size)?;
    Ok(true)
}

/// Renames parked thumbnail files to their entries' new ids; one that
/// cannot be moved is made again.
pub fn move_thumbs(conn: &Connection, cat: &CatalogDir, thumbs: &[(i64, i64, i64, i64)]) {
    for &(volume_id, old, new, kind) in thumbs {
        let (Some(from), Some(to)) = (cat.thumb_path(volume_id, old, kind), cat.thumb_path(volume_id, new, kind)) else { continue };
        let moved = to.parent().is_some_and(|d| fs::create_dir_all(d).is_ok()) && fs::rename(&from, &to).is_ok();
        if !moved {
            let _ = conn.execute("UPDATE entries SET has_thumb = 0, thumb_custom = 0 WHERE id = ?1", [new]);
        }
    }
}

fn excluder(conn: &Connection, volume_id: i64) -> rusqlite::Result<Excluder> {
    db::excluder(conn, volume_id)
}

fn finish(conn: &Connection, volume_ids: impl IntoIterator<Item = i64>) {
    let mut seen = Vec::new();
    for v in volume_ids {
        if !seen.contains(&v) {
            let _ = db::refresh_volume_stats(conn, v);
            seen.push(v);
        }
    }
}

// ---- Locate ------------------------------------------------------------------

/// How well a folder matches what the catalog holds for a disk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Likeness {
    /// The disk's top folders and files found there by name.
    pub top_found: usize,
    pub top_total: usize,
    /// Sampled files found there with the same size.
    pub sample_found: usize,
    pub sample_total: usize,
}

impl Likeness {
    /// At least half of what was looked for is there.
    pub fn good(&self) -> bool {
        let (f, t) = if self.sample_total > 0 { (self.sample_found, self.sample_total) } else { (self.top_found, self.top_total) };
        t == 0 || f * 2 >= t
    }
}

/// Compares `folder` with the catalog's record of `volume_id` (Locate…).
pub fn likeness(conn: &Connection, volume_id: i64, folder: &Path) -> rusqlite::Result<Likeness> {
    let mut l = Likeness::default();
    if let Some(root) = db::entry_by_path(conn, volume_id, "")? {
        for e in db::children(conn, volume_id, root.id)? {
            l.top_total += 1;
            if fs::symlink_metadata(folder.join(&e.name)).is_ok() {
                l.top_found += 1;
            }
        }
    }
    for (path, size) in db::sample_files(conn, volume_id, 50)? {
        l.sample_total += 1;
        if fs::metadata(folder.join(&path)).is_ok_and(|m| m.len() as i64 == size) {
            l.sample_found += 1;
        }
    }
    Ok(l)
}

// ---- New Folder -------------------------------------------------------------

pub fn create_folder(cat: &CatalogDir, volume_id: i64, root: &Path, parent: &str, name: &str) -> Result<Outcome, String> {
    let name = validate_name(name)?;
    let rel = join_rel(parent, name);
    let abs = abs_path(root, &rel);
    fs::create_dir(&abs).map_err(|e| format!("Could not create “{name}”: {e}"))?;
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut out = Outcome::default();
    record_new(&conn, volume_id, root, &rel, &excluder(&conn, volume_id).map_err(|e| e.to_string())?, &mut out)
        .map_err(|e| e.to_string())?;
    out.rescan.clear(); // it is empty
    finish(&conn, [volume_id]);
    Ok(out)
}

/// Makes an empty file in folder `parent` and records it; never replaces
/// one already there.
pub fn create_file(cat: &CatalogDir, volume_id: i64, root: &Path, parent: &str, name: &str) -> Result<Outcome, String> {
    let name = validate_name(name)?;
    let rel = join_rel(parent, name);
    let abs = abs_path(root, &rel);
    fs::OpenOptions::new().write(true).create_new(true).open(&abs).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("“{name}” already exists"),
        _ => format!("Could not create “{name}”: {e}"),
    })?;
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut out = Outcome::default();
    record_new(&conn, volume_id, root, &rel, &excluder(&conn, volume_id).map_err(|e| e.to_string())?, &mut out)
        .map_err(|e| e.to_string())?;
    finish(&conn, [volume_id]);
    Ok(out)
}

// ---- Rename -----------------------------------------------------------------

pub fn rename(cat: &CatalogDir, volume_id: i64, root: &Path, rel: &str, new_name: &str) -> Result<Outcome, String> {
    let new_name = validate_name(new_name)?;
    let new_rel = join_rel(parent_rel(rel), new_name);
    if new_rel == rel {
        return Ok(Outcome::default());
    }
    let (from, to) = (abs_path(root, rel), abs_path(root, &new_rel));
    // A change of case alone is a rename on every filesystem but would look
    // like a clash on a case-insensitive one.
    if to.symlink_metadata().is_ok() && !rel.eq_ignore_ascii_case(&new_rel) {
        return Err(format!("“{new_name}” already exists"));
    }
    fs::rename(&from, &to).map_err(|e| format!("Could not rename: {e}"))?;
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut out = Outcome { changed: true, ..Default::default() };
    let r: rusqlite::Result<()> = (|| {
        let Some(e) = db::entry_by_path(&conn, volume_id, rel)? else {
            return record_new(&conn, volume_id, root, &new_rel, &excluder(&conn, volume_id)?, &mut out);
        };
        let parent_id = e.parent_id.unwrap_or(0);
        db::move_subtree(&conn, volume_id, rel, &new_rel, parent_id)?;
        // Renamed into a code file with Exclude Code Files on: it leaves the
        // catalog (parked with its marks), its size off its folders'.
        if matches!(e.kind, KIND_FILE | KIND_LINK) && excluder(&conn, volume_id)?.skips_file(new_name) {
            db::park_subtree(&conn, volume_id, &new_rel)?;
            db::delete_subtree(&conn, volume_id, &new_rel)?;
            db::adjust_ancestors(&conn, volume_id, &new_rel, -e.size)?;
            return Ok(());
        }
        if db::is_dir_kind(e.kind) {
            let ex = excluder(&conn, volume_id)?;
            let now_excluded = ex.is_excluded(new_name, &new_rel);
            if now_excluded && e.kind == KIND_DIR {
                forget_parked(&conn, volume_id, &new_rel)?;
                let generation = current_gen(&conn, volume_id)?;
                db::upsert_entry(&conn, volume_id, e.parent_id, new_name, &new_rel, KIND_EXCLUDED, 0, e.mtime, generation)?;
            } else if !now_excluded && e.kind == KIND_EXCLUDED {
                conn.execute("UPDATE entries SET kind = 1 WHERE id = ?1", [e.id])?;
                out.rescan.push((volume_id, new_rel.clone()));
            }
        }
        Ok(())
    })();
    r.map_err(|e| e.to_string())?;
    finish(&conn, [volume_id]);
    Ok(out)
}

// ---- Trash and delete -------------------------------------------------------

pub fn trash(cat: &CatalogDir, volume_id: i64, root: &Path, rels: &[String], permanently: bool) -> Outcome {
    trash_with(cat, volume_id, root, rels, permanently, &mut |_, _, _| {}, &AtomicBool::new(false))
}

/// `trash`, reporting (done, total, name) as it goes and stopping when
/// `cancel` is set. Moving to the trash counts items; deleting counts every
/// file and folder inside (the total from the catalog), removed one by one.
pub fn trash_with(
    cat: &CatalogDir,
    volume_id: i64,
    root: &Path,
    rels: &[String],
    permanently: bool,
    progress: &mut dyn FnMut(u64, u64, &str),
    cancel: &AtomicBool,
) -> Outcome {
    let mut out = Outcome::default();
    let conn = match db::open(&cat.db_path()) {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.to_string());
            return out;
        }
    };
    let total: u64 = if permanently {
        rels.iter().map(|r| db::count_below(&conn, volume_id, r).unwrap_or(0) as u64 + 1).sum()
    } else {
        rels.len() as u64
    };
    let mut done = 0u64;
    for rel in rels {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let abs = abs_path(root, rel);
        let name = rel.rsplit('/').next().unwrap_or(rel);
        progress(done, total, name);
        let res = if permanently {
            let mut step = || {
                done += 1;
                if done.is_multiple_of(64) {
                    progress(done.min(total), total, name);
                }
            };
            match remove_counting(&abs, &mut step, cancel) {
                Ok(()) => Ok(()),
                Err(e) if is_stop(&e) => {
                    // Partly deleted: what is left is looked at again.
                    out.stopped = true;
                    out.rescan.push((volume_id, rel.clone()));
                    out.changed = true;
                    break;
                }
                Err(e) => Err(e.to_string()),
            }
        } else {
            done += 1;
            gio::File::for_path(&abs).trash(None::<&gio::Cancellable>).map_err(|e| e.message().to_string())
        };
        let forgotten = |rel: &str| if permanently { forget(&conn, cat, volume_id, rel) } else { forget_parked(&conn, volume_id, rel) };
        match res {
            Ok(()) => match forgotten(rel) {
                Ok(c) => out.changed |= c,
                Err(e) => out.errors.push(format!("{name}: {e}")),
            },
            Err(e) => out.errors.push(format!("{name}: {e}")),
        }
    }
    progress(done.min(total), total, "");
    finish(&conn, [volume_id]);
    out
}

/// Now as the Trash writes a `DeletionDate` (local time), a little early:
/// trashing that starts now is found by `untrash` with it.
pub fn trash_stamp() -> String {
    gtk::glib::DateTime::now_local()
        .and_then(|t| t.add_seconds(-2.0))
        .and_then(|t| t.format("%Y-%m-%dT%H:%M:%S"))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Puts `rels` of a disk back from the Trash (Undo after Move to Trash): for
/// each, the Trash entry with its original path deleted at `since`
/// (`trash_stamp`) or later, the newest. It is renamed back and its
/// `.trashinfo` removed; then the folders they are in are synced, so the
/// catalog gets them back with what was parked for them. An item whose
/// place is taken, or not found in the Trash, stays there (an error).
pub fn untrash(cat: &CatalogDir, volume_id: i64, root: &Path, rels: &[String], since: &str) -> Outcome {
    let mut out = Outcome::default();
    let mut parents: Vec<String> = Vec::new();
    for rel in rels {
        let abs = abs_path(root, rel);
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if fs::symlink_metadata(&abs).is_ok() {
            out.errors.push(format!("{name}: something else has its name now; it stays in the Trash"));
            continue;
        }
        let Some((file, info)) = find_in_trash(&abs, since) else {
            out.errors.push(format!("{name}: not found in the Trash"));
            continue;
        };
        match fs::rename(&file, &abs) {
            Ok(()) => {
                let _ = fs::remove_file(&info);
                let parent = parent_rel(rel).to_string();
                if !parents.contains(&parent) {
                    parents.push(parent);
                }
            }
            Err(e) => out.errors.push(format!("{name}: {e}")),
        }
    }
    for p in parents {
        match sync_folder(cat, volume_id, root, &p) {
            Ok(o) => out.merge(o),
            Err(e) => out.errors.push(e),
        }
        out.changed = true;
    }
    out
}

/// The Trash entry (its file, its `.trashinfo`) of `abs`, deleted at
/// `since` or later; the newest. Looked for in the Trash of the disk (a
/// `.Trash-<uid>` or `.Trash/<uid>` in a folder above it) and in the home
/// Trash (the user's data folder; the host's when sandboxed).
fn find_in_trash(abs: &Path, since: &str) -> Option<(PathBuf, PathBuf)> {
    let uid = unsafe { libc::getuid() };
    let mut trashes: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let home_trash = |base: PathBuf| (base.join("Trash"), None::<PathBuf>);
    trashes.push(home_trash(gtk::glib::user_data_dir()));
    if let Some(home) = std::env::var_os("HOME") {
        let t = home_trash(PathBuf::from(home).join(".local/share"));
        if !trashes.iter().any(|x| x.0 == t.0) {
            trashes.push(t);
        }
    }
    for top in abs.ancestors().skip(1) {
        for t in [top.join(format!(".Trash-{uid}")), top.join(".Trash").join(uid.to_string())] {
            if t.is_dir() {
                trashes.push((t, Some(top.to_path_buf())));
            }
        }
    }
    let mut best: Option<(String, PathBuf, PathBuf)> = None;
    for (trash, top) in trashes {
        let Ok(rd) = fs::read_dir(trash.join("info")) else { continue };
        for ent in rd.flatten() {
            let info = ent.path();
            let Some(stem) = info.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".trashinfo")) else { continue };
            let Ok(text) = fs::read_to_string(&info) else { continue };
            let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
            let (Some(path), Some(date)) = (field("Path="), field("DeletionDate=")) else { continue };
            if date < since {
                continue;
            }
            use std::os::unix::ffi::OsStringExt;
            let orig = PathBuf::from(std::ffi::OsString::from_vec(percent_decode(path)));
            let orig = match &top {
                Some(top) if orig.is_relative() => top.join(orig),
                _ => orig,
            };
            if orig != abs {
                continue;
            }
            let file = trash.join("files").join(stem);
            if fs::symlink_metadata(&file).is_err() {
                continue;
            }
            if best.as_ref().is_none_or(|b| date > b.0.as_str()) {
                best = Some((date.to_string(), file, info));
            }
        }
    }
    best.map(|(_, f, i)| (f, i))
}

/// `%XX` escapes in a `.trashinfo` path, as bytes.
fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

// ---- Copy and move ----------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Item {
    pub volume_id: i64,
    pub root: PathBuf,
    pub rel: String,
}

/// A free name in `dir`: `name`, else `name (2)`, `name (3)`, ...
fn free_name(dir: &Path, name: &str) -> String {
    if dir.join(name).symlink_metadata().is_err() {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|n| dir.join(n).symlink_metadata().is_err())
        .unwrap()
}

fn copy_tree(src: &Path, dst: &Path, progress: &mut dyn FnMut(u64), cancel: &AtomicBool) -> std::io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(stopped());
    }
    let md = fs::symlink_metadata(src)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)?;
    } else if ft.is_dir() {
        fs::create_dir(dst)?;
        for ent in fs::read_dir(src)? {
            let ent = ent?;
            copy_tree(&ent.path(), &dst.join(ent.file_name()), progress, cancel)?;
        }
        if let Ok(m) = md.modified() {
            let _ = fs::File::open(dst).and_then(|f| f.set_modified(m));
        }
    } else {
        copy_file(src, dst, &md, progress, cancel)?;
    }
    Ok(())
}

/// One file in pieces, so a big one shows its progress and stops when asked.
fn copy_file(src: &Path, dst: &Path, md: &fs::Metadata, progress: &mut dyn FnMut(u64), cancel: &AtomicBool) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut from = fs::File::open(src)?;
    let mut to = fs::File::create(dst)?;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
        progress(n as u64);
    }
    to.set_permissions(md.permissions())?;
    // Where it came from, for other programs too.
    crate::sources::copy_attrs(src, dst);
    if let Ok(m) = md.modified() {
        let _ = to.set_modified(m);
    }
    Ok(())
}

/// Deletes a file or a folder, file by file, calling `step` for each one
/// removed; stops when asked.
fn remove_counting(p: &Path, step: &mut dyn FnMut(), cancel: &AtomicBool) -> std::io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(stopped());
    }
    let md = fs::symlink_metadata(p)?;
    if md.is_dir() {
        for ent in fs::read_dir(p)? {
            remove_counting(&ent?.path(), step, cancel)?;
        }
        fs::remove_dir(p)?;
    } else {
        fs::remove_file(p)?;
    }
    step();
    Ok(())
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

// ---- Paste and merge ----------------------------------------------------------

/// What a merge does with a file whose name is taken (`OnClash::Merge`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileRule {
    /// The incoming file gets a free name, “a (2).jpg”.
    #[default]
    Rename,
    /// The file there is overwritten.
    Replace,
    /// The file there stays; the incoming one is left out (and, on a move,
    /// where it was).
    Skip,
}

/// What a paste does with a name already taken in the target folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnClash {
    /// The incoming item gets a free name, “name (2)”.
    #[default]
    KeepBoth,
    /// Folders of one name are merged level by level, files of one name
    /// follow the rule; anything else keeps both.
    Merge(FileRule),
}

/// What two items of one name are to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashKind {
    /// Two folders that can be merged.
    Folders,
    /// Two files.
    Files,
    /// Anything else (a file and a folder, a link, a catalog folder, a
    /// folder and one inside it): both are always kept.
    Other,
}

/// A name a paste would take that is taken.
#[derive(Clone, Debug)]
pub struct Clash {
    pub name: String,
    pub kind: ClashKind,
    /// The incoming item and the one there.
    pub src: PathBuf,
    pub dst: PathBuf,
}

fn clash_kind(src: &Path, dst: &Path) -> ClashKind {
    let (Ok(a), Ok(b)) = (fs::symlink_metadata(src), fs::symlink_metadata(dst)) else { return ClashKind::Other };
    if a.is_dir() && b.is_dir() {
        // A catalog folder is never merged into nor taken apart.
        if CatalogDir::is_catalog(src) || CatalogDir::is_catalog(dst) || src.starts_with(dst) || dst.starts_with(src) {
            ClashKind::Other
        } else {
            ClashKind::Folders
        }
    } else if a.is_file() && b.is_file() {
        ClashKind::Files
    } else {
        ClashKind::Other
    }
}

/// The incoming items whose names are taken in `dest_dir`, for the question
/// before a paste. Items already in that folder are left out (a copy there
/// is a duplicate with a free name, a move does nothing), and so is a folder
/// that would go inside itself.
pub fn clashes(paths: &[PathBuf], dest_dir: &Path) -> Vec<Clash> {
    paths
        .iter()
        .filter_map(|src| {
            let name = src.file_name()?.to_string_lossy().into_owned();
            if src.parent() == Some(dest_dir) || dest_dir.starts_with(src) {
                return None;
            }
            let dst = dest_dir.join(&name);
            dst.symlink_metadata().ok()?;
            Some(Clash { kind: clash_kind(src, &dst), name, src: src.clone(), dst })
        })
        .collect()
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Gives `to` the custom thumbnail of `from`.
fn copy_custom_thumb(conn: &Connection, cat: &CatalogDir, from: &db::Entry, to: &db::Entry) {
    let Some(src) = cat.thumb_path(from.volume_id, from.id, from.has_thumb) else { return };
    let Ok(data) = fs::read(&src) else { return };
    if let Ok(kind) = cat.write_thumb(to.volume_id, to.id, from.has_thumb == crate::catalog::THUMB_PNG, &data) {
        let _ = db::set_custom_thumb(conn, to.id, Some(kind));
    }
}

impl Outcome {
    /// Takes one item's result; true when the paste is to stop.
    fn take(&mut self, r: Result<Outcome, String>, name: &str) -> bool {
        match r {
            Ok(o) => {
                let stop = o.stopped;
                self.merge(o);
                stop
            }
            Err(e) if e == STOPPED => {
                self.stopped = true;
                true
            }
            Err(e) => {
                self.errors.push(format!("{name}: {e}"));
                false
            }
        }
    }
}

/// One paste's work, for its items and the folders merged below them. An
/// item is one of a cataloged disk (`Item`) or a path from another app.
struct Paster<'a> {
    conn: &'a Connection,
    cat: &'a CatalogDir,
    cut: bool,
    on_clash: OnClash,
    progress: &'a mut dyn FnMut(&str, u64),
    cancel: &'a AtomicBool,
}

impl Paster<'_> {
    /// Puts `src` into the folder `dest` as `name`, or, when that name is
    /// taken, as `on_clash` says.
    fn put(&mut self, src: &Path, item: Option<&Item>, dest: &Item, name: &str) -> Result<Outcome, String> {
        let dest_dir = abs_path(&dest.root, &dest.rel);
        let there = dest_dir.join(name);
        if there.symlink_metadata().is_err() {
            return self.place(src, item, dest, name);
        }
        let OnClash::Merge(rule) = self.on_clash else {
            return self.place(src, item, dest, &free_name(&dest_dir, name));
        };
        match (clash_kind(src, &there), rule) {
            (ClashKind::Folders, _) => {
                let folder = Item { volume_id: dest.volume_id, root: dest.root.clone(), rel: join_rel(&dest.rel, name) };
                Ok(self.merge_dir(src, item, &folder))
            }
            (ClashKind::Files, FileRule::Replace) => self.replace(src, item, dest, name),
            (ClashKind::Files, FileRule::Skip) => {
                // Counted as done, so the bar reaches its end.
                (self.progress)(name, fs::symlink_metadata(src).map(|m| m.len()).unwrap_or(0));
                Ok(Outcome { skipped: 1, ..Default::default() })
            }
            _ => self.place(src, item, dest, &free_name(&dest_dir, name)),
        }
    }

    /// Copies a file or folder whole; a stopped or failed copy is removed
    /// again, so nothing half-done is left behind.
    fn copy(&mut self, src: &Path, dst: &Path, label: &str) -> Result<(), String> {
        let progress = &mut *self.progress;
        copy_tree(src, dst, &mut |n| progress(label, n), self.cancel).map_err(|e| {
            let _ = remove_tree(dst);
            if is_stop(&e) { STOPPED.to_string() } else { e.to_string() }
        })
    }

    /// Puts `src` into `dest` as `new_name`, a name free there, and records
    /// it: a move on one disk keeps the entries (ids, marks, thumbnails), a
    /// copy takes its original's marks, a file from another app is new.
    fn place(&mut self, src: &Path, item: Option<&Item>, dest: &Item, new_name: &str) -> Result<Outcome, String> {
        let dst = abs_path(&dest.root, &dest.rel).join(new_name);
        let mut o = self.place_inner(src, item, dest, new_name)?;
        o.done.push(Done { from: src.to_path_buf(), to: dst.clone(), ident: ident(&dst) });
        Ok(o)
    }

    fn place_inner(&mut self, src: &Path, item: Option<&Item>, dest: &Item, new_name: &str) -> Result<Outcome, String> {
        let (conn, cat, cut) = (self.conn, self.cat, self.cut);
        let new_rel = join_rel(&dest.rel, new_name);
        let dst = abs_path(&dest.root, &dest.rel).join(new_name);
        let mut o = Outcome { changed: true, ..Default::default() };
        let ex = excluder(conn, dest.volume_id).map_err(err)?;
        let Some(item) = item else {
            if !(cut && fs::rename(src, &dst).is_ok()) {
                self.copy(src, &dst, new_name)?;
            }
            record_new(conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(err)?;
            if cut && src.exists() {
                remove_tree(src).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
            }
            return Ok(o);
        };
        if cut && fs::rename(src, &dst).is_ok() {
            if item.volume_id == dest.volume_id {
                // One disk: the entries move with their ids and thumbnails.
                let e = db::entry_by_path(conn, item.volume_id, &item.rel).map_err(err)?;
                let parent = db::entry_by_path(conn, dest.volume_id, &dest.rel).map_err(err)?;
                match (e, parent) {
                    (Some(e), Some(p)) if p.kind == KIND_DIR => {
                        db::adjust_ancestors(conn, item.volume_id, &item.rel, -e.size).map_err(err)?;
                        db::move_subtree(conn, item.volume_id, &item.rel, &new_rel, p.id).map_err(err)?;
                        db::adjust_ancestors(conn, dest.volume_id, &new_rel, e.size).map_err(err)?;
                        if e.kind == KIND_DIR && ex.is_excluded(new_name, &new_rel) {
                            forget_parked(conn, dest.volume_id, &new_rel).map_err(err)?;
                            record_new(conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(err)?;
                        } else if e.kind == KIND_EXCLUDED && !ex.is_excluded(new_name, &new_rel) {
                            conn.execute("UPDATE entries SET kind = 1 WHERE volume_id = ?1 AND path = ?2", rusqlite::params![dest.volume_id, new_rel]).map_err(err)?;
                            o.rescan.push((dest.volume_id, new_rel.clone()));
                        }
                    }
                    (_, _) => {
                        forget(conn, cat, item.volume_id, &item.rel).map_err(err)?;
                        record_new(conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(err)?;
                    }
                }
            } else {
                record_copy(conn, cat, item, dest, &new_rel, &ex, &mut o)?;
                forget(conn, cat, item.volume_id, &item.rel).map_err(err)?;
            }
            return Ok(o);
        }
        // Copy, then for a move across disks remove the original.
        self.copy(src, &dst, new_name)?;
        record_copy(conn, cat, item, dest, &new_rel, &ex, &mut o)?;
        if cut {
            remove_tree(src).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
            forget(conn, cat, item.volume_id, &item.rel).map_err(err)?;
        }
        Ok(o)
    }

    /// Merges the folder `src` into `folder`, the folder of its name: what
    /// is missing there is put there, folders on both sides are merged in
    /// turn, files of one name follow the rule. The folder's own tags join
    /// those there (its note, rating and source where that has none). On a
    /// move the source folder is removed once empty, never with anything
    /// still in it.
    fn merge_dir(&mut self, src: &Path, item: Option<&Item>, folder: &Item) -> Outcome {
        let mut o = Outcome { changed: true, lossy: true, ..Default::default() };
        let (conn, cat) = (self.conn, self.cat);
        let label = folder.rel.rsplit('/').next().unwrap_or(&folder.rel).to_string();
        if let Some(item) = item
            && let (Ok(Some(from)), Ok(Some(to))) = (db::entry_by_path(conn, item.volume_id, &item.rel), db::entry_by_path(conn, folder.volume_id, &folder.rel))
        {
            if let Err(e) = db::merge_marks(conn, from.id, to.id, false) {
                o.errors.push(format!("{label}: {e}"));
            }
            if from.thumb_custom && !to.thumb_custom {
                copy_custom_thumb(conn, cat, &from, &to);
            }
        }
        let mut names: Vec<std::ffi::OsString> = match fs::read_dir(src) {
            Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.file_name()).collect(),
            Err(e) => {
                o.errors.push(format!("{label}: {e}"));
                return o;
            }
        };
        names.sort();
        for os_name in names {
            if self.cancel.load(Ordering::Relaxed) {
                o.stopped = true;
                break;
            }
            let name = os_name.to_string_lossy().into_owned();
            let child = src.join(&os_name);
            let child_item = item.map(|i| Item { volume_id: i.volume_id, root: i.root.clone(), rel: join_rel(&i.rel, &name) });
            let r = self.put(&child, child_item.as_ref(), folder, &name);
            if o.take(r, &name) {
                break;
            }
        }
        if self.cut
            && !o.stopped
            && fs::remove_dir(src).is_ok()
            && let Some(item) = item
            && let Err(e) = forget(conn, cat, item.volume_id, &item.rel)
        {
            o.errors.push(format!("{label}: {e}"));
        }
        o
    }

    /// Puts the file `src` over the file of its name in `dest`. A copy is
    /// written beside it under a hidden name and renamed over it only when
    /// whole, so a stop or an error leaves the old file as it was.
    fn replace(&mut self, src: &Path, item: Option<&Item>, dest: &Item, name: &str) -> Result<Outcome, String> {
        let (conn, cat) = (self.conn, self.cat);
        let dest_dir = abs_path(&dest.root, &dest.rel);
        let dst = dest_dir.join(name);
        let rel = join_rel(&dest.rel, name);
        let mut o = Outcome { changed: true, lossy: true, ..Default::default() };
        let incoming = match item {
            Some(i) => db::entry_by_path(conn, i.volume_id, &i.rel).map_err(err)?,
            None => None,
        };
        let old = db::entry_by_path(conn, dest.volume_id, &rel).map_err(err)?;
        let parent = db::entry_by_path(conn, dest.volume_id, &dest.rel).map_err(err)?.filter(|p| p.kind == KIND_DIR);
        let moved = self.cut && fs::rename(src, &dst).is_ok();
        if !moved {
            let md = fs::metadata(src).map_err(err)?;
            let part = dest_dir.join(format!(".{name}.catalogger-part"));
            let progress = &mut *self.progress;
            copy_file(src, &part, &md, &mut |n| progress(name, n), self.cancel).and_then(|()| fs::rename(&part, &dst)).map_err(|e| {
                let _ = fs::remove_file(&part);
                if is_stop(&e) { STOPPED.to_string() } else { e.to_string() }
            })?;
        }
        if moved
            && let (Some(i), Some(s), Some(p)) = (item, &incoming, &parent)
            && i.volume_id == dest.volume_id
        {
            // One disk: the moved entry takes the old one's place, with its
            // marks where it has none.
            if let Some(d) = &old {
                db::merge_marks(conn, d.id, s.id, false).map_err(err)?;
                if d.thumb_custom && !s.thumb_custom {
                    copy_custom_thumb(conn, cat, d, s);
                }
                forget(conn, cat, dest.volume_id, &rel).map_err(err)?;
            }
            db::adjust_ancestors(conn, i.volume_id, &i.rel, -s.size).map_err(err)?;
            db::move_subtree(conn, i.volume_id, &i.rel, &rel, p.id).map_err(err)?;
            db::adjust_ancestors(conn, dest.volume_id, &rel, s.size).map_err(err)?;
            return Ok(o);
        }
        // The old entry takes the new file: its size, no hashes or made
        // thumbnail; the incoming file's marks where it has them.
        if parent.is_some() {
            let ex = excluder(conn, dest.volume_id).map_err(err)?;
            record_new(conn, dest.volume_id, &dest.root, &rel, &ex, &mut o).map_err(err)?;
            if let Some(d) = &old {
                db::adjust_ancestors(conn, dest.volume_id, &rel, -d.size).map_err(err)?;
            }
            if let Some(new) = db::entry_by_path(conn, dest.volume_id, &rel).map_err(err)? {
                db::clear_hashes(conn, new.id).map_err(err)?;
                if !new.thumb_custom {
                    cat.remove_thumb(dest.volume_id, new.id);
                    db::set_thumb(conn, new.id, 0).map_err(err)?;
                }
                if let Some(s) = &incoming {
                    db::merge_marks(conn, s.id, new.id, true).map_err(err)?;
                    if s.thumb_custom {
                        copy_custom_thumb(conn, cat, s, &new);
                    }
                    db::copy_hashes(conn, (s.volume_id, &s.path), (dest.volume_id, &rel)).map_err(err)?;
                }
            }
        }
        if self.cut {
            if !moved {
                fs::remove_file(src).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
            }
            if let Some(i) = item {
                forget(conn, cat, i.volume_id, &i.rel).map_err(err)?;
            }
        }
        Ok(o)
    }
}

/// Copies (or, with `cut`, moves) items into a folder of an attached disk;
/// names taken there are dealt with as `on_clash` says.
pub fn paste(
    cat: &CatalogDir,
    items: &[Item],
    dest: &Item,
    cut: bool,
    on_clash: OnClash,
    progress: &mut dyn FnMut(&str, u64),
    cancel: &AtomicBool,
) -> Outcome {
    let mut out = Outcome::default();
    let conn = match db::open(&cat.db_path()) {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.to_string());
            return out;
        }
    };
    let dest_dir = abs_path(&dest.root, &dest.rel);
    let mut volumes = vec![dest.volume_id];
    let mut p = Paster { conn: &conn, cat, cut, on_clash, progress, cancel };
    for item in items {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let src = abs_path(&item.root, &item.rel);
        let name = item.rel.rsplit('/').next().unwrap_or(&item.rel).to_string();
        if dest_dir.starts_with(&src) {
            out.errors.push(format!("{name}: cannot be put inside itself"));
            continue;
        }
        let here = src.parent() == Some(dest_dir.as_path());
        if cut && here {
            continue; // already here
        }
        volumes.push(item.volume_id);
        // A copy into its own folder is a duplicate beside it.
        let r = if here { p.place(&src, Some(item), dest, &free_name(&dest_dir, &name)) } else { p.put(&src, Some(item), dest, &name) };
        if out.take(r, &name) {
            break;
        }
    }
    finish(&conn, volumes);
    out
}

/// Copies (or, with `cut`, moves) files from outside the catalog, dropped
/// in from another app, into a folder of an attached disk, and records them;
/// names taken there are dealt with as `on_clash` says.
pub fn paste_external(
    cat: &CatalogDir,
    paths: &[PathBuf],
    dest: &Item,
    cut: bool,
    on_clash: OnClash,
    progress: &mut dyn FnMut(&str, u64),
    cancel: &AtomicBool,
) -> Outcome {
    let mut out = Outcome::default();
    let conn = match db::open(&cat.db_path()) {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.to_string());
            return out;
        }
    };
    let dest_dir = abs_path(&dest.root, &dest.rel);
    let mut p = Paster { conn: &conn, cat, cut, on_clash, progress, cancel };
    for src in paths {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        if dest_dir.starts_with(src) {
            out.errors.push(format!("{name}: cannot be put inside itself"));
            continue;
        }
        let here = src.parent() == Some(dest_dir.as_path());
        if cut && here {
            continue;
        }
        let r = if here { p.place(src, None, dest, &free_name(&dest_dir, &name)) } else { p.put(src, None, dest, &name) };
        if out.take(r, &name) {
            break;
        }
    }
    finish(&conn, [dest.volume_id]);
    out
}

// ---- Undo -------------------------------------------------------------------

/// The item of an attached location (`roots`: its id and where it is
/// attached) at `p`; the innermost location when they nest.
pub fn item_of(roots: &[(i64, PathBuf)], p: &Path) -> Option<Item> {
    roots
        .iter()
        .filter_map(|(id, root)| Some((root.as_os_str().len(), *id, root, p.strip_prefix(root).ok()?)))
        .max_by_key(|x| x.0)
        .map(|(_, volume_id, root, rel)| Item { volume_id, root: root.clone(), rel: rel.to_string_lossy().into_owned() })
}

/// Moves items back where they were (Undo of a move, and its Redo): each
/// `Done` is an item now at `to` (while still `ident`) going to `from`,
/// under that name, never over something there. In the catalog as any
/// move: on one disk the entries keep their marks; a place outside the
/// catalog (where a file dropped in from another app came from) only
/// forgets them.
pub fn move_back(cat: &CatalogDir, roots: &[(i64, PathBuf)], items: &[Done], progress: &mut dyn FnMut(&str, u64), cancel: &AtomicBool) -> Outcome {
    let mut out = Outcome::default();
    let conn = match db::open(&cat.db_path()) {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.to_string());
            return out;
        }
    };
    let mut volumes = Vec::new();
    let mut p = Paster { conn: &conn, cat, cut: true, on_clash: OnClash::KeepBoth, progress, cancel };
    for d in items {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let name = d.to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (Some(back_dir), Some(back_name)) = (d.from.parent(), d.from.file_name()) else { continue };
        let back_name = back_name.to_string_lossy().into_owned();
        if d.ident.is_some() && ident(&d.to) != d.ident {
            out.errors.push(format!("{name}: not where it was put; left alone"));
            continue;
        }
        if d.from.symlink_metadata().is_ok() {
            out.errors.push(format!("{back_name}: something else has its name now; left where it is"));
            continue;
        }
        if !back_dir.is_dir() {
            out.errors.push(format!("{name}: the folder it came from is gone; left where it is"));
            continue;
        }
        let src_item = item_of(roots, &d.to);
        if let Some(i) = &src_item {
            volumes.push(i.volume_id);
        }
        let r = match item_of(roots, back_dir) {
            Some(dest) => {
                volumes.push(dest.volume_id);
                p.place(&d.to, src_item.as_ref(), &dest, &back_name)
            }
            // Outside the catalog: moved there, and forgotten here.
            None => (|| {
                if fs::rename(&d.to, &d.from).is_err() {
                    p.copy(&d.to, &d.from, &back_name)?;
                    remove_tree(&d.to).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
                }
                if let Some(i) = &src_item {
                    forget(&conn, cat, i.volume_id, &i.rel).map_err(err)?;
                }
                Ok(Outcome { changed: true, done: vec![Done { from: d.to.clone(), to: d.from.clone(), ident: ident(&d.from) }], ..Default::default() })
            })(),
        };
        if out.take(r, &name) {
            break;
        }
    }
    finish(&conn, volumes);
    out
}

/// Moves items made by an operation (copies, a new folder, items back from
/// the Trash) to the Trash, for Undo; each only while it is still the same
/// (`ident`). `done` lists the paths trashed.
pub fn trash_made(cat: &CatalogDir, roots: &[(i64, PathBuf)], items: &[(PathBuf, Option<(u64, u64)>)], progress: &mut dyn FnMut(u64, u64, &str), cancel: &AtomicBool) -> Outcome {
    let mut out = Outcome::default();
    let mut groups: Vec<(Item, Vec<String>)> = Vec::new();
    for (p, id) in items {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if ident(p).is_none() || (id.is_some() && ident(p) != *id) {
            out.errors.push(format!("{name}: not where it was put; left alone"));
            continue;
        }
        let Some(item) = item_of(roots, p) else {
            out.errors.push(format!("{name}: its location is not attached"));
            continue;
        };
        match groups.iter_mut().find(|g| g.0.volume_id == item.volume_id) {
            Some(g) => g.1.push(item.rel),
            None => groups.push((item.clone(), vec![item.rel])),
        }
    }
    for (item, rels) in groups {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let o = trash_with(cat, item.volume_id, &item.root, &rels, false, progress, cancel);
        for rel in &rels {
            let p = abs_path(&item.root, rel);
            if p.symlink_metadata().is_err() {
                out.done.push(Done { from: p.clone(), to: p, ident: None });
            }
        }
        out.merge(o);
    }
    out
}

// ---- Folder sync ------------------------------------------------------------

/// Brings one cataloged folder of an attached disk up to date with what is in
/// it now: new and changed files are recorded, removed ones forgotten. Folders
/// that are new, or whose modification time changed, are returned for a scan;
/// so is a folder whose exclude pattern no longer applies.
pub fn sync_folder(cat: &CatalogDir, volume_id: i64, root: &Path, rel: &str) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    sync_folder_with(&conn, cat, volume_id, root, rel).map_err(|e| e.to_string())
}

fn sync_folder_with(conn: &Connection, cat: &CatalogDir, volume_id: i64, root: &Path, rel: &str) -> rusqlite::Result<Outcome> {
    let mut out = Outcome::default();
    let Some(dir) = db::entry_by_path(conn, volume_id, rel)? else { return Ok(out) };
    if dir.kind != KIND_DIR {
        return Ok(out);
    }
    let Ok(rd) = fs::read_dir(abs_path(root, rel)) else { return Ok(out) };
    let ex = excluder(conn, volume_id)?;
    let generation = current_gen(conn, volume_id)?;
    let mut known: HashMap<String, db::Entry> =
        db::children(conn, volume_id, dir.id)?.into_iter().map(|e| (e.name.clone(), e)).collect();
    let tx = db::write_tx(conn)?;
    let max_before = db::max_entry_id(&tx)?;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        let child_rel = join_rel(rel, &name);
        let Ok(md) = ent.metadata() else { continue };
        let ft = md.file_type();
        let kind = if ft.is_symlink() {
            KIND_LINK
        } else if ft.is_dir() {
            folder_kind(&ent.path(), &name, &child_rel, &ex)
        } else {
            KIND_FILE
        };
        // A code file with Exclude Code Files on is not cataloged (a row
        // still there, from a rename, is let go below as gone).
        if matches!(kind, KIND_FILE | KIND_LINK) && ex.skips_file(&name) {
            continue;
        }
        let mtime = mtime_of(&md);
        let old = known.remove(&name);
        match old {
            Some(e) if e.kind == kind => match kind {
                KIND_FILE if e.size != md.len() as i64 || e.mtime != mtime => {
                    let size = md.len() as i64;
                    let id = db::upsert_entry(&tx, volume_id, Some(dir.id), &name, &child_rel, kind, size, mtime, generation)?;
                    source_from_file(&tx, id, &ent.path())?;
                    out.changed = true;
                }
                KIND_DIR if e.mtime != mtime => {
                    out.rescan.push((volume_id, child_rel));
                }
                _ => {}
            },
            other => {
                if other.is_some() {
                    // Its kind changed: a file became a folder, or an exclude
                    // applies now. Parked, in case it comes back as it was.
                    db::park_subtree(&tx, volume_id, &child_rel)?;
                    db::delete_subtree(&tx, volume_id, &child_rel)?;
                }
                let size = if kind == KIND_FILE { md.len() as i64 } else { 0 };
                let id = db::upsert_entry(&tx, volume_id, Some(dir.id), &name, &child_rel, kind, size, mtime, generation)?;
                if kind == KIND_FILE {
                    source_from_file(&tx, id, &ent.path())?;
                }
                if kind == KIND_DIR {
                    out.rescan.push((volume_id, child_rel));
                }
                out.changed = true;
            }
        }
    }
    // Gone entries that reappear under another name in this folder (renamed
    // outside Catalogger) take the new name, keeping ids, thumbnails and tags.
    let added: Vec<db::Entry> = db::children(&tx, volume_id, dir.id)?.into_iter().filter(|e| e.id > max_before).collect();
    let looks_like = |old: &db::Entry, new: &db::Entry| {
        old.kind == new.kind && old.mtime == new.mtime && (old.kind != KIND_FILE || old.size == new.size)
    };
    let gone: Vec<db::Entry> = known.into_values().collect();
    for e in &gone {
        let matches: Vec<&db::Entry> = added.iter().filter(|n| looks_like(e, n)).collect();
        let renamed = match matches.as_slice() {
            [n] if gone.iter().filter(|g| looks_like(g, n)).count() == 1 => Some(*n),
            _ => None,
        };
        if let Some(n) = renamed {
            tx.execute("DELETE FROM entries WHERE id = ?1", [n.id])?;
            db::move_subtree(&tx, volume_id, &e.path, &n.path, dir.id)?;
        } else {
            // Gone from the disk (deleted, trashed or moved outside):
            // parked, with its thumbnails, until Clean Up Catalog.
            db::park_subtree(&tx, volume_id, &e.path)?;
            db::delete_subtree(&tx, volume_id, &e.path)?;
        }
        out.changed = true;
    }
    // The folder's size from what it holds now (as a scan counts it), so a
    // size that drifted is set right too.
    let held: i64 = tx.query_row("SELECT coalesce(sum(size), 0) FROM entries WHERE parent_id = ?1", [dir.id], |r| r.get(0))?;
    let delta = held - dir.size;
    if delta != 0 {
        db::set_size(&tx, dir.id, dir.size + delta)?;
        db::adjust_ancestors(&tx, volume_id, rel, delta)?;
        out.changed = true;
    }
    tx.execute("UPDATE entries SET mtime = ?2 WHERE id = ?1", rusqlite::params![dir.id, fs::metadata(abs_path(root, rel)).ok().and_then(|m| mtime_of(&m))])?;
    // Items back (restored from the Trash, put back): what was parked.
    let back = db::unpark(&tx, volume_id, rel, max_before)?;
    out.restored += back.marked;
    if out.changed {
        db::refresh_volume_stats(&tx, volume_id)?;
    }
    tx.commit()?;
    move_thumbs(conn, cat, &back.thumbs);
    Ok(out)
}

// ---- Exclude and include ---------------------------------------------------

/// What excluding a disk's folders by some patterns would do.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExcludePreview {
    /// The indexed folders that would leave the index, topmost only.
    pub folders: Vec<String>,
    /// Entries below them, forgotten.
    pub items: i64,
    /// Of those, the ones with tags or a note.
    pub marked: i64,
}

/// The indexed folders of a disk that `patterns` match, nothing below one
/// already matched, and what is below them.
pub fn exclude_preview(conn: &Connection, volume_id: i64, patterns: &[String]) -> rusqlite::Result<ExcludePreview> {
    let ex = Excluder::new(patterns);
    let mut st = conn.prepare("SELECT path, name FROM entries WHERE volume_id = ?1 AND kind = ?2 AND path <> '' ORDER BY path")?;
    let dirs = st.query_map(rusqlite::params![volume_id, KIND_DIR], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = ExcludePreview::default();
    let mut taken = std::collections::HashSet::new();
    for d in dirs {
        let (rel, name) = d?;
        let mut up = rel.as_str();
        let mut inside = false;
        while let Some(i) = up.rfind('/') {
            up = &up[..i];
            if taken.contains(up) {
                inside = true;
                break;
            }
        }
        if inside || !ex.is_excluded(&name, &rel) {
            continue;
        }
        let (items, marked) = db::count_below_marked(conn, volume_id, &rel)?;
        out.items += items;
        out.marked += marked;
        taken.insert(rel.clone());
        out.folders.push(rel);
    }
    Ok(out)
}

/// Adds `patterns` to a disk's excludes and takes the folders they match
/// out of the index: what is below them is forgotten (with its thumbnails),
/// the folders stay, marked excluded, with their own tags and notes.
pub fn exclude_folders(cat: &CatalogDir, volume_id: i64, patterns: &[String]) -> Result<Outcome, String> {
    add_excludes(cat, Some(volume_id), patterns, &[volume_id])
}

/// Adds `patterns` for one disk (`scope`) or every disk (`None`), and takes
/// the folders they match on `volumes` out of the index at once, as
/// `exclude_folders` does: on attached and detached disks alike.
pub fn add_excludes(cat: &CatalogDir, scope: Option<i64>, patterns: &[String], volumes: &[i64]) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let r: rusqlite::Result<()> = (|| {
        let tx = db::write_tx(&conn)?;
        for p in patterns {
            db::add_exclude(&tx, scope, p)?;
        }
        take_out(&tx, volumes, patterns)?;
        tx.commit()
    })();
    r.map_err(|e| e.to_string())?;
    finish(&conn, volumes.iter().copied());
    Ok(Outcome { changed: true, ..Default::default() })
}

/// The indexed folders of `volumes` that `patterns` match become excluded,
/// their contents parked (their thumbnails stay until Clean Up Catalog).
fn take_out(conn: &Connection, volumes: &[i64], patterns: &[String]) -> rusqlite::Result<()> {
    for &volume_id in volumes {
        for rel in exclude_preview(conn, volume_id, patterns)?.folders {
            let Some(e) = db::entry_by_path(conn, volume_id, &rel)? else { continue };
            // Parked (with their thumbnails) until Clean Up Catalog: Include
            // in Index gives back what they carried.
            db::park_below(conn, volume_id, &rel)?;
            db::delete_below(conn, volume_id, &rel)?;
            db::adjust_ancestors(conn, volume_id, &rel, -e.size)?;
            conn.execute("UPDATE entries SET kind = ?2, size = 0 WHERE id = ?1", rusqlite::params![e.id, KIND_EXCLUDED])?;
        }
    }
    Ok(())
}

/// Exclude Hidden Folders, switched: on, the hidden folders of every disk
/// leave the index at once; off, those no pattern keeps out come back (now on
/// attached disks, `volumes` saying which are, at the next scan otherwise).
pub fn set_exclude_hidden(cat: &CatalogDir, on: bool, volumes: &[(i64, bool)]) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    db::meta_set(&conn, "exclude_hidden", if on { "1" } else { "0" }).map_err(|e| e.to_string())?;
    crate::exclude::changed();
    if !on {
        let mut out = Outcome { changed: true, ..Default::default() };
        for &(v, attached) in volumes {
            out.merge(include_unmatched(cat, v, attached)?);
        }
        return Ok(out);
    }
    let ids: Vec<i64> = volumes.iter().map(|v| v.0).collect();
    (|| {
        let tx = db::write_tx(&conn)?;
        take_out(&tx, &ids, &[db::HIDDEN_PATTERN.to_string()])?;
        tx.commit()
    })()
    .map_err(|e| e.to_string())?;
    finish(&conn, ids);
    Ok(Outcome { changed: true, ..Default::default() })
}

/// Exclude Code Files from Index, switched: on, the code files of every disk
/// leave the catalog at once (parked, their sizes taken off their folders');
/// off, they come back at each disk's next scan.
pub fn set_exclude_code(cat: &CatalogDir, on: bool, volumes: &[i64]) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    db::meta_set(&conn, "exclude_code", if on { "1" } else { "0" }).map_err(|e| e.to_string())?;
    // A running scan takes it up before the next folder it enters.
    crate::exclude::changed();
    if on {
        (|| {
            let tx = db::write_tx(&conn)?;
            for &v in volumes {
                db::remove_code(&tx, v)?;
            }
            tx.commit()
        })()
        .map_err(|e| e.to_string())?;
        finish(&conn, volumes.iter().copied());
    }
    Ok(Outcome { changed: true, ..Default::default() })
}

/// After a pattern was removed: the excluded folders of `volume_id` that no
/// pattern matches any more become folders again, to be scanned (now when
/// `attached`, else at the next scan of the disk).
pub fn include_unmatched(cat: &CatalogDir, volume_id: i64, attached: bool) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut out = Outcome::default();
    let r: rusqlite::Result<()> = (|| {
        let ex = excluder(&conn, volume_id)?;
        let mut st = conn.prepare("SELECT id, name, path FROM entries WHERE volume_id = ?1 AND kind = ?2")?;
        let found: Vec<(i64, String, String)> =
            st.query_map(rusqlite::params![volume_id, KIND_EXCLUDED], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, _, rel) in found.into_iter().filter(|(_, n, r)| !ex.is_excluded(n, r)) {
            conn.execute("UPDATE entries SET kind = ?2 WHERE id = ?1", rusqlite::params![id, KIND_DIR])?;
            out.changed = true;
            if attached {
                out.rescan.push((volume_id, rel));
            }
        }
        Ok(())
    })();
    r.map_err(|e| e.to_string())?;
    Ok(out)
}

/// Removes `patterns` from a disk's own excludes and indexes the excluded
/// folders `rels` again, those no other pattern still matches: scanned
/// afterwards when the disk is attached, else at its next scan.
pub fn include_folders(cat: &CatalogDir, volume_id: i64, rels: &[String], patterns: &[String], attached: bool) -> Result<Outcome, String> {
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut out = Outcome { changed: true, ..Default::default() };
    let r: rusqlite::Result<()> = (|| {
        let tx = db::write_tx(&conn)?;
        for (id, p) in db::excludes(&tx, Some(volume_id))? {
            if patterns.contains(&p) {
                db::remove_exclude(&tx, id)?;
            }
        }
        let ex = excluder(&tx, volume_id)?;
        for rel in rels {
            let Some(e) = db::entry_by_path(&tx, volume_id, rel)? else { continue };
            if e.kind != KIND_EXCLUDED || ex.is_excluded(&e.name, rel) {
                continue;
            }
            tx.execute("UPDATE entries SET kind = ?2 WHERE id = ?1", rusqlite::params![e.id, KIND_DIR])?;
            if attached {
                out.rescan.push((volume_id, rel.clone()));
            }
        }
        tx.commit()
    })();
    r.map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::{self, ScanJob};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn setup() -> (tempfile::TempDir, CatalogDir, PathBuf, i64) {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("A/sub")).unwrap();
        fs::create_dir_all(disk.join("B")).unwrap();
        fs::write(disk.join("A/sub/f.txt"), "12345").unwrap();
        fs::write(disk.join("A/g.txt"), "123").unwrap();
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
        scanner::run(
            &ScanJob {
                catalog: cat.clone(),
                volume_id: v,
                root: disk.clone(),
                sub: String::new(),
                cancel: Arc::new(AtomicBool::new(false)),
                dupes: None,
            },
            &tx,
        )
        .unwrap();
        (tmp, cat, disk, v)
    }

    fn size_of(cat: &CatalogDir, v: i64, rel: &str) -> Option<i64> {
        let c = db::open(&cat.db_path()).unwrap();
        db::entry_by_path(&c, v, rel).unwrap().map(|e| e.size)
    }

    #[test]
    fn rename_move_copy_trash() {
        let (_t, cat, disk, v) = setup();
        assert_eq!(size_of(&cat, v, ""), Some(8));

        create_folder(&cat, v, &disk, "", "New").unwrap();
        assert_eq!(size_of(&cat, v, "New"), Some(0));

        rename(&cat, v, &disk, "A", "Alpha").unwrap();
        assert!(disk.join("Alpha/sub/f.txt").is_file());
        assert_eq!(size_of(&cat, v, "Alpha/sub/f.txt"), Some(5));
        assert_eq!(size_of(&cat, v, "A"), None);

        // Renaming into an exclude pattern forgets the contents.
        rename(&cat, v, &disk, "Alpha/sub", "x.roost").unwrap();
        let c = db::open(&cat.db_path()).unwrap();
        assert_eq!(db::entry_by_path(&c, v, "Alpha/x.roost").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert_eq!(size_of(&cat, v, "Alpha/x.roost/f.txt"), None);
        assert_eq!(size_of(&cat, v, ""), Some(3));

        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        // Move within the disk.
        let o = paste(&cat, &[item("Alpha/g.txt")], &item("B"), true, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(size_of(&cat, v, "B/g.txt"), Some(3));
        assert_eq!(size_of(&cat, v, "B"), Some(3));
        assert_eq!(size_of(&cat, v, "Alpha"), Some(0));
        // Copy twice: the second gets a free name.
        paste(&cat, &[item("B/g.txt")], &item("B"), false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert_eq!(size_of(&cat, v, "B/g (2).txt"), Some(3));
        assert_eq!(size_of(&cat, v, ""), Some(6));
        // A folder copied into itself is refused.
        let o = paste(&cat, &[item("B")], &item("B"), false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert_eq!(o.errors.len(), 1);
        // A copied folder is indexed at once and keeps the tags of what is inside.
        let c = db::open(&cat.db_path()).unwrap();
        let g = db::entry_by_path(&c, v, "B/g.txt").unwrap().unwrap();
        let tag = db::create_tag(&c, "t", "blue").unwrap();
        db::set_tag(&c, &[g.id], tag, true).unwrap();
        // ... and the hashes, so the copies need no reading.
        db::set_content_hash(&c, g.id, b"hash-of-g", 1).unwrap();
        let o = paste(&cat, &[item("B")], &item("New"), false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.rescan.is_empty(), "{:?}", o.rescan);
        let g2 = db::entry_by_path(&c, v, "New/B/g.txt").unwrap().unwrap();
        assert_eq!(db::tags_of(&c, &[g2.id]).unwrap()[&g2.id], vec![tag]);
        let hash: Option<Vec<u8>> = c.query_row("SELECT content_hash FROM entries WHERE id = ?1", [g2.id], |r| r.get(0)).unwrap();
        assert_eq!(hash.as_deref(), Some(&b"hash-of-g"[..]));

        let o = trash(&cat, v, &disk, &["B/g (2).txt".into()], true);
        assert!(o.errors.is_empty());
        assert_eq!(size_of(&cat, v, "B"), Some(3));
        assert!(!disk.join("B/g (2).txt").exists());
    }

    #[test]
    fn create_file_never_replaces() {
        let (_t, cat, disk, v) = setup();
        let o = create_file(&cat, v, &disk, "A", "note.txt").unwrap();
        assert!(o.changed);
        assert_eq!(fs::read(disk.join("A/note.txt")).unwrap(), b"");
        assert_eq!(size_of(&cat, v, "A/note.txt"), Some(0));
        let e = create_file(&cat, v, &disk, "A", "g.txt").unwrap_err();
        assert!(e.contains("already exists"), "{e}");
        assert_eq!(fs::read(disk.join("A/g.txt")).unwrap(), b"123", "the file there is untouched");
        assert!(create_file(&cat, v, &disk, "A", "a/b").is_err());
        assert!(create_file(&cat, v, &disk, "A", "  ").is_err());
    }

    #[test]
    fn paste_from_outside() {
        let (t, cat, disk, v) = setup();
        let outside = t.path().join("outside");
        fs::create_dir_all(outside.join("Folder")).unwrap();
        fs::write(outside.join("one.txt"), "1234").unwrap();
        fs::write(outside.join("Folder/two.txt"), "22").unwrap();
        let dest = Item { volume_id: v, root: disk.clone(), rel: "B".into() };
        let o = paste_external(&cat, &[outside.join("one.txt"), outside.join("Folder")], &dest, false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(size_of(&cat, v, "B/one.txt"), Some(4));
        assert_eq!(o.rescan, vec![(v, "B/Folder".to_string())], "a folder is scanned afterwards");
        assert!(outside.join("one.txt").exists(), "a copy leaves the original");
        let o = paste_external(&cat, &[outside.join("one.txt")], &dest, true, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty());
        assert!(!outside.join("one.txt").exists(), "a move takes it away");
        assert_eq!(size_of(&cat, v, "B/one (2).txt"), Some(4));
    }

    #[test]
    fn sync_picks_up_outside_changes() {
        let (_t, cat, disk, v) = setup();
        fs::write(disk.join("A/new.txt"), "1234567").unwrap();
        fs::remove_file(disk.join("A/g.txt")).unwrap();
        fs::create_dir(disk.join("A/fresh")).unwrap();
        let o = sync_folder(&cat, v, &disk, "A").unwrap();
        assert!(o.changed);
        assert!(o.rescan.contains(&(v, "A/fresh".to_string())));
        assert_eq!(size_of(&cat, v, "A/new.txt"), Some(7));
        assert_eq!(size_of(&cat, v, "A/g.txt"), None);
        assert_eq!(size_of(&cat, v, "A"), Some(12));
        assert_eq!(size_of(&cat, v, ""), Some(12));
        // Nothing changed: nothing to do.
        let o = sync_folder(&cat, v, &disk, "A").unwrap();
        assert!(!o.changed);
    }

    #[test]
    fn sync_follows_outside_renames() {
        let (_t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        let f = db::entry_by_path(&c, v, "A/sub/f.txt").unwrap().unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        db::set_tag(&c, &[f.id], tag, true).unwrap();
        fs::rename(disk.join("A/sub"), disk.join("A/renamed")).unwrap();
        let o = sync_folder(&cat, v, &disk, "A").unwrap();
        assert!(o.changed);
        let moved = db::entry_by_path(&c, v, "A/renamed/f.txt").unwrap().unwrap();
        assert_eq!(moved.id, f.id, "the folder's contents keep their ids");
        assert_eq!(db::tags_of(&c, &[f.id]).unwrap()[&f.id], vec![tag]);
        assert_eq!(size_of(&cat, v, "A"), Some(8));
        assert_eq!(size_of(&cat, v, ""), Some(8));
    }

    #[test]
    fn errors_summed_up() {
        let errs: Vec<String> = (0..8).map(|i| format!("f{i}.bin: not supported")).chain(["x: gone".to_string()]).collect();
        assert_eq!(summarize(&errs), "f0.bin, f1.bin, f2.bin, f3.bin, f4.bin and 3 more: not supported\nx: gone");
    }

    #[test]
    fn delete_reports_and_stops() {
        let (_t, cat, disk, v) = setup();
        for i in 0..300 {
            fs::write(disk.join(format!("B/f{i}")), "x").unwrap();
        }
        let (tx, _rx) = async_channel::unbounded();
        scanner::run(&ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: "B".into(), cancel: Arc::new(AtomicBool::new(false)), dupes: None }, &tx).unwrap();
        // Stopped after 100 files: what was deleted is gone, the rest looked at again.
        let cancel = AtomicBool::new(false);
        let mut last = (0, 0);
        let o = trash_with(&cat, v, &disk, &["B".into()], true, &mut |d, t, _| {
            last = (d, t);
            if d >= 100 {
                cancel.store(true, Ordering::Relaxed);
            }
        }, &cancel);
        assert!(o.stopped && o.rescan.contains(&(v, "B".to_string())));
        assert_eq!(last.1, 301, "every file and the folder, from the catalog");
        let left = fs::read_dir(disk.join("B")).unwrap().count();
        assert!(left > 0 && left < 300, "{left}");
        // To the end.
        let o = trash_with(&cat, v, &disk, &["A".into()], true, &mut |_, _, _| {}, &AtomicBool::new(false));
        assert!(!o.stopped && !disk.join("A").exists());
    }

    #[test]
    fn locate_compares_a_folder() {
        let (t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        // The same files elsewhere (a disk formatted again and filled back).
        let copy = t.path().join("copy");
        fs::create_dir_all(copy.join("A/sub")).unwrap();
        fs::create_dir_all(copy.join("B")).unwrap();
        fs::write(copy.join("A/sub/f.txt"), "12345").unwrap();
        fs::write(copy.join("A/g.txt"), "123").unwrap();
        let l = likeness(&c, v, &copy).unwrap();
        assert_eq!((l.top_found, l.top_total, l.sample_found, l.sample_total), (2, 2, 2, 2));
        assert!(l.good());
        let other = t.path().join("other");
        fs::create_dir_all(&other).unwrap();
        assert!(!likeness(&c, v, &other).unwrap().good());
        // Then the disk is found there, its entries untouched.
        let f = db::entry_by_path(&c, v, "A/sub/f.txt").unwrap().unwrap();
        let nv = db::NewVolume { name: "D".into(), fs_uuid: None, fs_label: None, fs_type: None, capacity: 0, root_rel: "/".into(), last_path: copy.to_string_lossy().into() };
        db::set_volume_identity(&c, v, &nv).unwrap();
        assert_eq!(db::volume(&c, v).unwrap().unwrap().last_path, copy.to_string_lossy());
        assert_eq!(db::entry_by_path(&c, v, "A/sub/f.txt").unwrap().unwrap().id, f.id);
        drop(disk);
    }

    #[test]
    fn writes_wait_for_a_scan_commit() {
        // A scan holds a write transaction and commits a moment later; an
        // exclude meanwhile waits for it instead of failing as locked.
        let (_t, cat, _disk, v) = setup();
        let scan = db::open(&cat.db_path()).unwrap();
        scan.execute_batch("BEGIN IMMEDIATE; UPDATE volumes SET scan_gen = scan_gen + 1;").unwrap();
        let other = db::open(&cat.db_path()).unwrap();
        // A snapshot older than the scan's commit, as a reader would hold.
        let _: i64 = other.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            scan.execute_batch("COMMIT").unwrap();
        });
        exclude_folders(&cat, v, &["A".into()]).unwrap();
        t.join().unwrap();
        assert_eq!(db::entry_by_path(&other, v, "A").unwrap().unwrap().kind, KIND_EXCLUDED);
    }

    #[test]
    fn exclude_during_a_scan() {
        // However the two interleave, the folder ends excluded and empty.
        let (_t, cat, disk, v) = setup();
        for d in 0..40 {
            let dir = disk.join(format!("A/big/d{d}"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..100 {
                fs::write(dir.join(format!("f{f}")), "x").unwrap();
            }
        }
        let (tx, _rx) = async_channel::unbounded();
        let job = ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: String::new(), cancel: Arc::new(AtomicBool::new(false)), dupes: None };
        let scan = std::thread::spawn(move || scanner::run(&job, &tx).map(|s| s.files));
        std::thread::sleep(std::time::Duration::from_millis(20));
        exclude_folders(&cat, v, &["A/big".into()]).unwrap();
        scan.join().unwrap().unwrap();
        let c = db::open(&cat.db_path()).unwrap();
        assert_eq!(db::entry_by_path(&c, v, "A/big").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert_eq!(db::count_below(&c, v, "A/big").unwrap(), 0);
        assert_eq!(size_of(&cat, v, "A"), Some(8), "sizes left right");
        assert_eq!(size_of(&cat, v, ""), Some(8));
    }

    #[test]
    fn exclude_and_include_folders() {
        let (_t, cat, disk, v) = setup();
        fs::create_dir_all(disk.join("B/sub")).unwrap();
        fs::write(disk.join("B/sub/h.txt"), "1").unwrap();
        let (tx, _rx) = async_channel::unbounded();
        let job = |sub: &str| ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: sub.into(), cancel: Arc::new(AtomicBool::new(false)), dupes: None };
        scanner::run(&job("B"), &tx).unwrap();
        let c = db::open(&cat.db_path()).unwrap();
        let a = db::entry_by_path(&c, v, "A").unwrap().unwrap();
        let f = db::entry_by_path(&c, v, "A/sub/f.txt").unwrap().unwrap();
        let tag = db::create_tag(&c, "t", "blue").unwrap();
        db::set_tag(&c, &[a.id, f.id], tag, true).unwrap();
        db::set_note(&c, &[a.id], "the A folder").unwrap();
        assert_eq!(size_of(&cat, v, ""), Some(9));

        // Only this folder: a path pattern.
        let p = vec![crate::exclude::escape("A")];
        let pre = exclude_preview(&c, v, &p).unwrap();
        assert_eq!(pre, ExcludePreview { folders: vec!["A".into()], items: 3, marked: 1 });
        exclude_folders(&cat, v, &p).unwrap();
        let a2 = db::entry_by_path(&c, v, "A").unwrap().unwrap();
        assert_eq!((a2.id, a2.kind, a2.size), (a.id, KIND_EXCLUDED, 0), "the folder stays, excluded");
        assert_eq!(db::tags_of(&c, &[a.id]).unwrap()[&a.id], vec![tag], "with its own tags");
        assert_eq!(db::notes_of(&c, &[a.id]).unwrap()[&a.id], "the A folder");
        assert_eq!(size_of(&cat, v, "A/sub/f.txt"), None);
        assert_eq!(size_of(&cat, v, ""), Some(1));
        assert!(db::excludes(&c, Some(v)).unwrap().iter().any(|(_, x)| x == "A"));

        // Every folder of a name: the topmost ones only.
        let pre = exclude_preview(&c, v, &["sub".into()]).unwrap();
        assert_eq!(pre.folders, vec!["B/sub".to_string()], "A/sub is gone already");

        // Include again: the pattern goes and the folder is scanned.
        let o = include_folders(&cat, v, &["A".into()], &p, true).unwrap();
        assert_eq!(o.rescan, vec![(v, "A".to_string())]);
        assert_eq!(db::entry_by_path(&c, v, "A").unwrap().unwrap().kind, KIND_DIR);
        assert!(db::excludes(&c, Some(v)).unwrap().iter().all(|(_, x)| x != "A"));
        scanner::run(&job("A"), &tx).unwrap();
        assert_eq!(size_of(&cat, v, "A/sub/f.txt"), Some(5));
        assert_eq!(size_of(&cat, v, ""), Some(9));
        let f2 = db::entry_by_path(&c, v, "A/sub/f.txt").unwrap().unwrap();
        assert_eq!(tags(&c, f2.id), vec![tag], "what was inside gets its tags back");

        // A pattern removed elsewhere (the settings): unmatched folders come back.
        exclude_folders(&cat, v, &["sub".into()]).unwrap();
        for (id, p) in db::excludes(&c, Some(v)).unwrap() {
            if p == "sub" {
                db::remove_exclude(&c, id).unwrap();
            }
        }
        let o = include_unmatched(&cat, v, true).unwrap();
        assert!(o.rescan.contains(&(v, "A/sub".to_string())) && o.rescan.contains(&(v, "B/sub".to_string())), "{:?}", o.rescan);
        assert_eq!(db::entry_by_path(&c, v, "A/sub").unwrap().unwrap().kind, KIND_DIR);
        // Every disk: added once, applied to the disks given.
        add_excludes(&cat, None, &["sub".into()], &[v]).unwrap();
        assert_eq!(db::entry_by_path(&c, v, "B/sub").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert!(db::excludes(&c, None).unwrap().iter().any(|(_, p)| p == "sub"));
        for (id, p) in db::excludes(&c, None).unwrap() {
            if p == "sub" {
                db::remove_exclude(&c, id).unwrap();
            }
        }
        include_unmatched(&cat, v, false).unwrap();
        scanner::run(&job("A"), &tx).unwrap();
        scanner::run(&job("B"), &tx).unwrap();

        // Exclude Hidden Folders: on in a new catalog, no pattern stored,
        // applied at once either way.
        fs::create_dir_all(disk.join("A/.git/objects")).unwrap();
        fs::write(disk.join("A/.git/objects/x"), "12").unwrap();
        scanner::run(&job("A"), &tx).unwrap();
        assert!(db::exclude_hidden(&c));
        assert_eq!(db::entry_by_path(&c, v, "A/.git").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert!(db::excludes(&c, None).unwrap().iter().all(|(_, p)| p != ".*"));
        let o = set_exclude_hidden(&cat, false, &[(v, true)]).unwrap();
        assert!(o.rescan.contains(&(v, "A/.git".to_string())));
        scanner::run(&job("A/.git"), &tx).unwrap();
        assert_eq!(size_of(&cat, v, "A/.git/objects/x"), Some(2));
        set_exclude_hidden(&cat, true, &[(v, true)]).unwrap();
        assert_eq!(db::entry_by_path(&c, v, "A/.git").unwrap().unwrap().kind, KIND_EXCLUDED);
        assert_eq!(size_of(&cat, v, "A/.git/objects/x"), None);
        scanner::run(&job("A"), &tx).unwrap();
        assert_eq!(size_of(&cat, v, "A/.git/objects/x"), None, "scans follow it");

        // A folder another pattern still matches stays excluded.
        exclude_folders(&cat, v, &["sub".into()]).unwrap();
        let o = include_folders(&cat, v, &["A/sub".into()], &[], true).unwrap();
        assert!(o.rescan.is_empty());
        assert_eq!(db::entry_by_path(&c, v, "A/sub").unwrap().unwrap().kind, KIND_EXCLUDED);
    }

    #[test]
    fn sources_read_and_copied() {
        let (_t, cat, disk, v) = setup();
        let g = disk.join("A/g.txt");
        if let Err(e) = crate::sources::set(&g, crate::sources::ORIGIN, b"https://cdn.example.com/g.txt") {
            eprintln!("skipped: no user attributes here ({e})");
            return;
        }
        let c = db::open(&cat.db_path()).unwrap();
        let id = |rel: &str| db::entry_by_path(&c, v, rel).unwrap().unwrap().id;
        let src = |rel: &str| db::sources_of(&c, &[id(rel)]).unwrap().remove(&id(rel)).map(|s| (s.url, s.from_file));
        // A scan reads it (unchanged files too).
        let (tx, _rx) = async_channel::unbounded();
        let job = ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: String::new(), cancel: Default::default(), dupes: None };
        scanner::run(&job, &tx).unwrap();
        assert_eq!(src("A/g.txt"), Some(("https://cdn.example.com/g.txt".into(), true)));
        // A file new to a folder synced on open.
        fs::write(disk.join("B/h.txt"), "x").unwrap();
        crate::sources::set(&disk.join("B/h.txt"), crate::sources::REFERRER, b"https://example.com/page").unwrap();
        sync_folder(&cat, v, &disk, "B").unwrap();
        assert_eq!(src("B/h.txt"), Some(("https://example.com/page".into(), true)));
        // A copy: the file keeps its attribute, the catalog the original's
        // source (typed here).
        db::set_source(&c, &[id("A/g.txt")], "Budi's phone").unwrap();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        paste(&cat, &[item("A")], &item("B"), false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert_eq!(crate::sources::read(&disk.join("B/A/g.txt")), Ok(Some("https://cdn.example.com/g.txt".into())));
        assert_eq!(src("B/A/g.txt"), Some(("Budi's phone".into(), false)));
        // From outside the catalog: the attribute is read on the way in.
        let out = _t.path().join("outside.txt");
        fs::write(&out, "y").unwrap();
        crate::sources::set(&out, crate::sources::ORIGIN, b"https://example.net/o").unwrap();
        paste_external(&cat, &[out], &item("B"), false, OnClash::KeepBoth, &mut |_, _| {}, &AtomicBool::new(false));
        assert_eq!(src("B/outside.txt"), Some(("https://example.net/o".into(), true)));
    }

    /// Tags `rel` and gives it a note, a rating, a hash and a thumbnail file.
    fn mark(c: &Connection, cat: &CatalogDir, v: i64, rel: &str, tag: i64) -> i64 {
        let e = db::entry_by_path(c, v, rel).unwrap().unwrap();
        db::set_tag(c, &[e.id], tag, true).unwrap();
        db::set_note(c, &[e.id], &format!("note of {rel}")).unwrap();
        db::set_rating(c, &[e.id], Some(4)).unwrap();
        c.execute("UPDATE entries SET content_hash = x'abcd' WHERE id = ?1", [e.id]).unwrap();
        let t = cat.thumb_path(v, e.id, crate::catalog::THUMB_JPEG).unwrap();
        fs::create_dir_all(t.parent().unwrap()).unwrap();
        fs::write(&t, rel).unwrap();
        db::set_thumb(c, e.id, crate::catalog::THUMB_JPEG).unwrap();
        e.id
    }

    /// What `mark` gave is on the entry at `rel` (under a new id or not).
    fn marked_again(c: &Connection, cat: &CatalogDir, v: i64, rel: &str, tag: i64) {
        let e = db::entry_by_path(c, v, rel).unwrap().unwrap_or_else(|| panic!("{rel} is back"));
        assert_eq!(tags(c, e.id), vec![tag], "{rel}: tags");
        assert_eq!(db::notes_of(c, &[e.id]).unwrap().get(&e.id).cloned(), Some(format!("note of {rel}")));
        assert_eq!(db::ratings_of(c, &[e.id]).unwrap().get(&e.id), Some(&4));
        let hash: Option<Vec<u8>> = c.query_row("SELECT content_hash FROM entries WHERE id = ?1", [e.id], |r| r.get(0)).unwrap();
        assert_eq!(hash, Some(vec![0xab, 0xcd]), "{rel}: hashes");
        assert_eq!(e.has_thumb, crate::catalog::THUMB_JPEG, "{rel}: thumbnail");
        let t = cat.thumb_path(v, e.id, e.has_thumb).unwrap();
        assert_eq!(fs::read_to_string(t).unwrap(), rel, "{rel}: its own thumbnail file");
    }

    /// Moves `rel` into a Trash of the disk as Files does, with its
    /// `.trashinfo` (the real Trash is not touched by tests).
    fn fake_trash(disk: &Path, rel: &str) {
        let trash = disk.join(format!(".Trash-{}", unsafe { libc::getuid() }));
        fs::create_dir_all(trash.join("files")).unwrap();
        fs::create_dir_all(trash.join("info")).unwrap();
        let name = rel.rsplit('/').next().unwrap();
        fs::rename(disk.join(rel), trash.join("files").join(name)).unwrap();
        let date = gtk::glib::DateTime::now_local().unwrap().format("%Y-%m-%dT%H:%M:%S").unwrap();
        let path = gtk::glib::Uri::escape_string(rel, Some("/"), false);
        fs::write(trash.join("info").join(format!("{name}.trashinfo")), format!("[Trash Info]\nPath={path}\nDeletionDate={date}\n")).unwrap();
    }

    #[test]
    fn trashed_items_come_back_with_their_marks() {
        let (_t, cat, disk, v) = setup();
        fs::rename(disk.join("A/sub/f.txt"), disk.join("A/sub/f 1%.txt")).unwrap();
        scan(&cat, v, &disk, "");
        let c = db::open(&cat.db_path()).unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        let a = mark(&c, &cat, v, "A", tag);
        mark(&c, &cat, v, "A/sub/f 1%.txt", tag);
        let since = trash_stamp();
        // Move to Trash: out of the catalog, parked, the files stay.
        fake_trash(&disk, "A");
        assert!(forget_parked(&c, v, "A").unwrap());
        assert_eq!(size_of(&cat, v, "A"), None);
        assert_eq!(db::gone_count(&c).unwrap(), 2, "only what carries something");
        assert!(cat.thumb_path(v, a, 1).unwrap().exists());
        // Undo: back from the Trash, the folder synced and then scanned.
        let o = untrash(&cat, v, &disk, &["A".into()], &since);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(disk.join("A/sub/f 1%.txt").exists());
        assert_eq!(o.restored, 1);
        for (v, rel) in &o.rescan {
            scan(&cat, *v, &disk, rel);
        }
        marked_again(&c, &cat, v, "A", tag);
        marked_again(&c, &cat, v, "A/sub/f 1%.txt", tag);
        assert_eq!(db::gone_count(&c).unwrap(), 0);
        sizes_match_a_scan(&cat, v, &disk, &["", "A"]);
        // Undo once more: nothing in the Trash now.
        let o = untrash(&cat, v, &disk, &["A".into()], &since);
        assert_eq!(o.errors.len(), 1);
        // A name taken meanwhile: the item stays in the Trash.
        fake_trash(&disk, "A/g.txt");
        forget_parked(&c, v, "A/g.txt").unwrap();
        fs::write(disk.join("A/g.txt"), "other").unwrap();
        let o = untrash(&cat, v, &disk, &["A/g.txt".into()], &since);
        assert!(o.errors[0].contains("stays in the Trash"), "{:?}", o.errors);
        assert_eq!(fs::read_to_string(disk.join("A/g.txt")).unwrap(), "other");
    }

    #[test]
    fn items_gone_outside_come_back_with_their_marks() {
        let (_t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        mark(&c, &cat, v, "A/g.txt", tag);
        let away = disk.parent().unwrap().join("away.txt");
        // Taken away outside Catalogger, then put back (the same file).
        fs::rename(disk.join("A/g.txt"), &away).unwrap();
        sync_folder(&cat, v, &disk, "A").unwrap();
        assert_eq!(size_of(&cat, v, "A/g.txt"), None);
        assert_eq!(db::gone_count(&c).unwrap(), 1);
        fs::rename(&away, disk.join("A/g.txt")).unwrap();
        let o = sync_folder(&cat, v, &disk, "A").unwrap();
        assert_eq!(o.restored, 1);
        marked_again(&c, &cat, v, "A/g.txt", tag);
        // Moved outside to another folder, seen by a later sync: the one
        // parked file of that name, size and mtime.
        fs::rename(disk.join("A/g.txt"), disk.join("B/g.txt")).unwrap();
        sync_folder(&cat, v, &disk, "A").unwrap();
        sync_folder(&cat, v, &disk, "B").unwrap();
        let e = db::entry_by_path(&c, v, "B/g.txt").unwrap().unwrap();
        assert_eq!(tags(&c, e.id), vec![tag]);
        // Through a scan too.
        fs::rename(disk.join("B/g.txt"), &away).unwrap();
        scan(&cat, v, &disk, "");
        fs::rename(&away, disk.join("A/g.txt")).unwrap();
        scan(&cat, v, &disk, "");
        let e = db::entry_by_path(&c, v, "A/g.txt").unwrap().unwrap();
        assert_eq!(tags(&c, e.id), vec![tag]);
        assert_eq!(db::gone_count(&c).unwrap(), 0);
        // Another file at that path (another size) gets nothing.
        fs::remove_file(disk.join("A/g.txt")).unwrap();
        sync_folder(&cat, v, &disk, "A").unwrap();
        fs::write(disk.join("A/g.txt"), "a longer one").unwrap();
        let o = sync_folder(&cat, v, &disk, "A").unwrap();
        assert_eq!(o.restored, 0);
        let e = db::entry_by_path(&c, v, "A/g.txt").unwrap().unwrap();
        assert!(tags(&c, e.id).is_empty());
        assert_eq!(db::gone_count(&c).unwrap(), 1, "still parked");
        // Clean Up forgets it, and the thumbnail no entry uses.
        let out = cat.clean_up(&|_| {}).unwrap();
        assert_eq!(out.forgotten, 1);
        assert_eq!(out.thumbs_removed, 1);
        let c = db::open(&cat.db_path()).unwrap();
        assert_eq!(db::gone_count(&c).unwrap(), 0);
    }

    #[test]
    fn delete_permanently_and_remove_disk_park_nothing() {
        let (_t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        mark(&c, &cat, v, "A/g.txt", tag);
        let o = trash(&cat, v, &disk, &["A/g.txt".into()], true);
        assert!(o.errors.is_empty() && !disk.join("A/g.txt").exists());
        assert_eq!(db::gone_count(&c).unwrap(), 0);
        mark(&c, &cat, v, "A/sub/f.txt", tag);
        forget_parked(&c, v, "A/sub").unwrap();
        assert_eq!(db::gone_count(&c).unwrap(), 1);
        db::remove_volume(&c, v).unwrap();
        assert_eq!(db::gone_count(&c).unwrap(), 0);
    }

    #[test]
    fn a_reused_id_keeps_its_own_thumbnail() {
        let (_t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        let old = mark(&c, &cat, v, "A/g.txt", tag);
        let away = disk.parent().unwrap().join("away.txt");
        fs::rename(disk.join("A/g.txt"), &away).unwrap();
        sync_folder(&cat, v, &disk, "A").unwrap();
        // Another entry takes the old id meanwhile, with its own thumbnail.
        fs::write(disk.join("B/other.txt"), "x").unwrap();
        sync_folder(&cat, v, &disk, "B").unwrap();
        let other = db::entry_by_path(&c, v, "B/other.txt").unwrap().unwrap();
        c.execute("UPDATE entries SET id = ?2 WHERE id = ?1", [other.id, old]).unwrap();
        fs::write(cat.thumb_path(v, old, 1).unwrap(), "other's").unwrap();
        db::set_thumb(&c, old, 1).unwrap();
        fs::rename(&away, disk.join("A/g.txt")).unwrap();
        sync_folder(&cat, v, &disk, "A").unwrap();
        let e = db::entry_by_path(&c, v, "A/g.txt").unwrap().unwrap();
        assert_eq!(tags(&c, e.id), vec![tag], "the marks come back");
        assert_eq!(e.has_thumb, 0, "not the thumbnail: a new one is made");
        assert_eq!(fs::read_to_string(cat.thumb_path(v, old, 1).unwrap()).unwrap(), "other's");
    }

    fn scan(cat: &CatalogDir, v: i64, root: &Path, sub: &str) {
        let (tx, _rx) = async_channel::unbounded();
        let job = ScanJob { catalog: cat.clone(), volume_id: v, root: root.to_path_buf(), sub: sub.into(), cancel: Default::default(), dupes: None };
        scanner::run(&job, &tx).unwrap();
    }

    /// Another cataloged disk, scanned.
    fn add_disk(cat: &CatalogDir, root: &Path) -> i64 {
        let conn = db::open(&cat.db_path()).unwrap();
        let nv = db::NewVolume {
            name: "E".into(),
            fs_uuid: None,
            fs_label: None,
            fs_type: None,
            capacity: 0,
            root_rel: "/".into(),
            last_path: root.to_string_lossy().into(),
        };
        let v = db::add_volume(&conn, &nv).unwrap();
        scan(cat, v, root, "");
        v
    }

    /// The catalog's sizes after an operation are those a fresh scan finds.
    fn sizes_match_a_scan(cat: &CatalogDir, v: i64, root: &Path, rels: &[&str]) {
        let before: Vec<_> = rels.iter().map(|r| size_of(cat, v, r)).collect();
        scan(cat, v, root, "");
        let after: Vec<_> = rels.iter().map(|r| size_of(cat, v, r)).collect();
        assert_eq!(before, after, "sizes of {rels:?}");
    }

    fn tags(c: &Connection, id: i64) -> Vec<i64> {
        let mut t = db::tags_of(c, &[id]).unwrap().remove(&id).unwrap_or_default();
        t.sort();
        t
    }

    #[test]
    fn a_move_goes_back_and_again() {
        let (_t, cat, disk, v) = setup();
        let c = db::open(&cat.db_path()).unwrap();
        let tag = db::create_tag(&c, "keep", "blue").unwrap();
        let id = db::entry_by_path(&c, v, "A/g.txt").unwrap().unwrap().id;
        db::set_tag(&c, &[id], tag, true).unwrap();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let roots = [(v, disk.clone())];
        let stop = AtomicBool::new(false);
        let o = paste(&cat, &[item("A/g.txt"), item("A/sub")], &item("B"), true, OnClash::KeepBoth, &mut |_, _| {}, &stop);
        assert!(o.errors.is_empty() && !o.lossy, "{:?}", o.errors);
        assert_eq!(o.done.len(), 2);
        assert_eq!((o.done[0].from.clone(), o.done[0].to.clone()), (disk.join("A/g.txt"), disk.join("B/g.txt")));
        assert_eq!(o.done[0].ident, ident(&disk.join("B/g.txt")));
        // Undo: back, the same entry with its tag.
        let back = move_back(&cat, &roots, &o.done, &mut |_, _| {}, &stop);
        assert!(back.errors.is_empty(), "{:?}", back.errors);
        assert!(disk.join("A/g.txt").is_file() && disk.join("A/sub/f.txt").is_file());
        assert!(!disk.join("B/g.txt").exists());
        assert_eq!(db::entry_by_path(&c, v, "A/g.txt").unwrap().unwrap().id, id);
        assert_eq!(size_of(&cat, v, "A"), Some(8));
        assert_eq!(size_of(&cat, v, "B"), Some(0));
        // Redo: the undo's own record, the other way.
        let again = move_back(&cat, &roots, &back.done, &mut |_, _| {}, &stop);
        assert!(again.errors.is_empty(), "{:?}", again.errors);
        assert!(disk.join("B/g.txt").is_file() && disk.join("B/sub/f.txt").is_file());
        assert_eq!(db::entry_by_path(&c, v, "B/g.txt").unwrap().unwrap().id, id);
    }

    #[test]
    fn undo_leaves_changed_items_alone() {
        let (_t, cat, disk, v) = setup();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let roots = [(v, disk.clone())];
        let stop = AtomicBool::new(false);
        let o = paste(&cat, &[item("A/g.txt"), item("A/sub")], &item("B"), true, OnClash::KeepBoth, &mut |_, _| {}, &stop);
        // g.txt replaced by another file since; A/sub's place taken.
        fs::remove_file(disk.join("B/g.txt")).unwrap();
        fs::write(disk.join("B/g.txt"), "other").unwrap();
        fs::create_dir(disk.join("A/sub")).unwrap();
        let back = move_back(&cat, &roots, &o.done, &mut |_, _| {}, &stop);
        assert_eq!(back.errors.len(), 2, "{:?}", back.errors);
        assert!(back.done.is_empty());
        assert_eq!(fs::read_to_string(disk.join("B/g.txt")).unwrap(), "other");
        assert!(disk.join("B/sub/f.txt").is_file());
        // Copies made, then changed: not trashed.
        let made = [(disk.join("B/g.txt"), o.done[0].ident)];
        let t = trash_made(&cat, &roots, &made, &mut |_, _, _| {}, &stop);
        assert_eq!(t.errors.len(), 1);
        assert!(disk.join("B/g.txt").exists());
    }

    #[test]
    fn a_file_from_outside_goes_back_out() {
        let (t, cat, disk, v) = setup();
        let outside = t.path().join("elsewhere");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("in.txt"), "xy").unwrap();
        let dest = Item { volume_id: v, root: disk.clone(), rel: "B".into() };
        let stop = AtomicBool::new(false);
        let o = paste_external(&cat, &[outside.join("in.txt")], &dest, true, OnClash::KeepBoth, &mut |_, _| {}, &stop);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(size_of(&cat, v, "B/in.txt"), Some(2));
        let back = move_back(&cat, &[(v, disk.clone())], &o.done, &mut |_, _| {}, &stop);
        assert!(back.errors.is_empty(), "{:?}", back.errors);
        assert!(outside.join("in.txt").is_file() && !disk.join("B/in.txt").exists());
        assert_eq!(size_of(&cat, v, "B/in.txt"), None);
        assert_eq!(size_of(&cat, v, "B"), Some(0));
    }

    #[test]
    fn copies_are_made_and_merges_are_lossy() {
        let (_t, cat, disk, v) = setup_clash();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let stop = AtomicBool::new(false);
        let o = paste(&cat, &[item("A/g.txt")], &item("B"), false, OnClash::KeepBoth, &mut |_, _| {}, &stop);
        assert!(!o.lossy);
        assert_eq!(o.done.iter().map(|d| d.to.clone()).collect::<Vec<_>>(), [disk.join("B/g.txt")]);
        let o = paste(&cat, &[item("A")], &item("B"), false, OnClash::Merge(FileRule::Rename), &mut |_, _| {}, &stop);
        assert!(o.lossy, "merged into: no undo");
        assert_eq!(item_of(&[(v, disk.clone()), (9, disk.join("B"))], &disk.join("B/x")).map(|i| (i.volume_id, i.rel)), Some((9, "x".into())));
    }

    /// `B/A/g.txt` (“old!!”) beside the setup's `A/g.txt` (“123”).
    fn setup_clash() -> (tempfile::TempDir, CatalogDir, PathBuf, i64) {
        let (t, cat, disk, v) = setup();
        fs::create_dir_all(disk.join("B/A")).unwrap();
        fs::write(disk.join("B/A/g.txt"), "old!!").unwrap();
        scan(&cat, v, &disk, "B");
        (t, cat, disk, v)
    }

    #[test]
    fn merge_copy_renames_and_keeps_marks() {
        let (_t, cat, disk, v) = setup_clash();
        fs::write(disk.join("B/A/own.txt"), "o").unwrap();
        scan(&cat, v, &disk, "B");
        let c = db::open(&cat.db_path()).unwrap();
        let id = |rel: &str| db::entry_by_path(&c, v, rel).unwrap().unwrap().id;
        let tag = db::create_tag(&c, "t", "blue").unwrap();
        db::set_tag(&c, &[id("A/g.txt"), id("A")], tag, true).unwrap();
        db::set_note(&c, &[id("A")], "from A").unwrap();
        db::set_rating(&c, &[id("A/sub/f.txt")], Some(4)).unwrap();
        db::set_source(&c, &[id("A/sub/f.txt")], "camera").unwrap();
        let folder = id("B/A");
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let cl = clashes(&[disk.join("A"), disk.join("A/g.txt"), disk.join("B/A")], &disk.join("B"));
        assert_eq!(cl.len(), 1, "only A: g.txt is free there, B/A is already there");
        assert_eq!(cl[0].kind, ClashKind::Folders);

        let o = paste(&cat, &[item("A")], &item("B"), false, OnClash::Merge(FileRule::Rename), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!disk.join("B/A (2)").exists(), "merged, not kept both");
        assert_eq!(fs::read_to_string(disk.join("B/A/g.txt")).unwrap(), "old!!");
        assert_eq!(fs::read_to_string(disk.join("B/A/g (2).txt")).unwrap(), "123");
        assert_eq!(fs::read_to_string(disk.join("B/A/sub/f.txt")).unwrap(), "12345");
        assert!(disk.join("A/g.txt").exists(), "a copy leaves the original");
        // The folder there keeps its entry and takes the incoming one's marks.
        assert_eq!(id("B/A"), folder);
        assert_eq!(tags(&c, folder), vec![tag]);
        assert_eq!(db::notes_of(&c, &[folder]).unwrap()[&folder], "from A");
        assert_eq!(tags(&c, id("B/A/g (2).txt")), vec![tag]);
        assert!(tags(&c, id("B/A/g.txt")).is_empty());
        let f = id("B/A/sub/f.txt");
        assert_eq!(db::ratings_of(&c, &[f]).unwrap()[&f], 4);
        assert_eq!(db::sources_of(&c, &[f]).unwrap()[&f].url, "camera");
        assert_eq!(size_of(&cat, v, "B/A"), Some(5 + 1 + 3 + 5));
        sizes_match_a_scan(&cat, v, &disk, &["", "A", "B", "B/A", "B/A/sub"]);
    }

    #[test]
    fn merge_move_replaces_and_keeps_ids() {
        let (_t, cat, disk, v) = setup_clash();
        let c = db::open(&cat.db_path()).unwrap();
        let id = |rel: &str| db::entry_by_path(&c, v, rel).unwrap().unwrap().id;
        let (t_old, t_new) = (db::create_tag(&c, "old", "blue").unwrap(), db::create_tag(&c, "new", "red").unwrap());
        db::set_tag(&c, &[id("B/A/g.txt")], t_old, true).unwrap();
        db::set_note(&c, &[id("B/A/g.txt")], "old note").unwrap();
        db::set_tag(&c, &[id("A/g.txt")], t_new, true).unwrap();
        let (g, f, folder) = (id("A/g.txt"), id("A/sub/f.txt"), id("B/A"));
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };

        let o = paste(&cat, &[item("A")], &item("B"), true, OnClash::Merge(FileRule::Replace), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!disk.join("A").exists(), "the emptied folder is removed");
        assert_eq!(size_of(&cat, v, "A"), None);
        assert_eq!(fs::read_to_string(disk.join("B/A/g.txt")).unwrap(), "123");
        // The moved entries keep their ids; the replaced file's marks join.
        assert_eq!((id("B/A/g.txt"), id("B/A/sub/f.txt"), id("B/A")), (g, f, folder));
        let mut both = vec![t_old, t_new];
        both.sort();
        assert_eq!(tags(&c, g), both);
        assert_eq!(db::notes_of(&c, &[g]).unwrap()[&g], "old note");
        assert_eq!(size_of(&cat, v, "B/A"), Some(8));
        sizes_match_a_scan(&cat, v, &disk, &["", "B", "B/A", "B/A/sub"]);
    }

    #[test]
    fn merge_skip_keeps_the_source() {
        let (_t, cat, disk, v) = setup_clash();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let o = paste(&cat, &[item("A")], &item("B"), true, OnClash::Merge(FileRule::Skip), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(o.skipped, 1);
        assert_eq!(fs::read_to_string(disk.join("A/g.txt")).unwrap(), "123", "a skipped file stays where it was");
        assert_eq!(fs::read_to_string(disk.join("B/A/g.txt")).unwrap(), "old!!");
        assert!(!disk.join("A/sub").exists() && disk.join("B/A/sub/f.txt").exists());
        assert_eq!(size_of(&cat, v, "A"), Some(3));
        sizes_match_a_scan(&cat, v, &disk, &["", "A", "B", "B/A"]);
    }

    #[test]
    fn merge_from_outside_and_another_disk() {
        let (t, cat, disk, v) = setup_clash();
        let c = db::open(&cat.db_path()).unwrap();
        let id = |rel: &str| db::entry_by_path(&c, v, rel).unwrap().unwrap().id;
        let g = id("B/A/g.txt");
        db::set_content_hash(&c, g, b"stale", 1).unwrap();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        // From another app, moved, replacing: the entry there takes the new file.
        let outside = t.path().join("outside/A");
        fs::create_dir_all(outside.join("new")).unwrap();
        fs::write(outside.join("g.txt"), "12").unwrap();
        fs::write(outside.join("new/n.txt"), "n").unwrap();
        let o = paste_external(&cat, std::slice::from_ref(&outside), &item("B"), true, OnClash::Merge(FileRule::Replace), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!outside.exists(), "moved: the emptied folder is removed");
        assert_eq!(fs::read_to_string(disk.join("B/A/g.txt")).unwrap(), "12");
        assert_eq!(id("B/A/g.txt"), g);
        assert_eq!(size_of(&cat, v, "B/A/g.txt"), Some(2));
        let hash: Option<Vec<u8>> = c.query_row("SELECT content_hash FROM entries WHERE id = ?1", [g], |r| r.get(0)).unwrap();
        assert_eq!(hash, None, "the old file's hash is gone");
        assert_eq!(o.rescan, vec![(v, "B/A/new".to_string())]);
        scan(&cat, v, &disk, "B/A/new");
        sizes_match_a_scan(&cat, v, &disk, &["", "B", "B/A"]);

        // Another cataloged disk, moved: its entries leave it, marks go along.
        let other = t.path().join("other");
        fs::create_dir_all(other.join("A")).unwrap();
        fs::write(other.join("A/g.txt"), "xyz").unwrap();
        let v2 = add_disk(&cat, &other);
        let x = db::entry_by_path(&c, v2, "A/g.txt").unwrap().unwrap().id;
        let tag = db::create_tag(&c, "t", "blue").unwrap();
        db::set_tag(&c, &[x], tag, true).unwrap();
        let from = Item { volume_id: v2, root: other.clone(), rel: "A".into() };
        let o = paste(&cat, &[from], &item("B"), true, OnClash::Merge(FileRule::Rename), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!other.join("A").exists());
        assert!(db::entry_by_path(&c, v2, "A").unwrap().is_none());
        assert_eq!(fs::read_to_string(disk.join("B/A/g (2).txt")).unwrap(), "xyz");
        assert_eq!(tags(&c, id("B/A/g (2).txt")), vec![tag]);
        sizes_match_a_scan(&cat, v, &disk, &["", "B", "B/A"]);
    }

    #[test]
    fn replace_stopped_leaves_the_old_file() {
        let (_t, cat, disk, v) = setup_clash();
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let cancel = AtomicBool::new(false);
        let o = paste(&cat, &[item("A")], &item("B"), false, OnClash::Merge(FileRule::Replace), &mut |_, _| cancel.store(true, Ordering::Relaxed), &cancel);
        assert!(o.stopped);
        assert_eq!(fs::read_to_string(disk.join("B/A/g.txt")).unwrap(), "old!!");
        let names: Vec<_> = fs::read_dir(disk.join("B/A")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("g.txt")], "no part file left");
        assert_eq!(size_of(&cat, v, "B/A/g.txt"), Some(5));
    }

    #[test]
    fn catalog_folders_and_files_are_not_merged_with_folders() {
        let (_t, cat, disk, v) = setup();
        let other = CatalogDir::create(&disk.join("B/A")).unwrap();
        db::open(&other.db_path()).unwrap();
        fs::write(disk.join("B/sub"), "a file").unwrap();
        let cl = clashes(&[disk.join("A"), disk.join("A/sub")], &disk.join("B"));
        assert_eq!(cl.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![ClashKind::Other, ClashKind::Other]);
        let item = |rel: &str| Item { volume_id: v, root: disk.clone(), rel: rel.into() };
        let o = paste(&cat, &[item("A"), item("A/sub")], &item("B"), false, OnClash::Merge(FileRule::Replace), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(disk.join("B/A (2)/g.txt").exists() && !disk.join("B/A/g.txt").exists());
        assert!(disk.join("B/sub (2)/f.txt").exists());
        assert_eq!(fs::read_to_string(disk.join("B/sub")).unwrap(), "a file");
    }
}
