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

/// What the UI should do after an operation.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Folders to scan again, per volume, because their contents are new.
    pub rescan: Vec<(i64, String)>,
    /// Whether anything in the catalog changed.
    pub changed: bool,
    /// Items that failed, with why.
    pub errors: Vec<String>,
}

impl Outcome {
    pub fn merge(&mut self, o: Outcome) {
        self.rescan.extend(o.rescan);
        self.changed |= o.changed;
        self.errors.extend(o.errors);
    }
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
        db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, KIND_LINK, 0, mtime_of(&md), generation)?;
    } else if ft.is_dir() {
        let kind = folder_kind(&abs_path(root, rel), name, rel, excluder);
        db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, kind, 0, mtime_of(&md), generation)?;
        if kind == KIND_DIR {
            out.rescan.push((volume_id, rel.to_string()));
        }
    } else {
        let size = md.len() as i64;
        db::upsert_entry(conn, volume_id, Some(parent_entry.id), name, rel, KIND_FILE, size, mtime_of(&md), generation)?;
        db::adjust_ancestors(conn, volume_id, rel, size)?;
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
    db::copy_hashes(conn, (src.volume_id, &src.rel), (dest.volume_id, new_rel)).map_err(|e| e.to_string())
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

fn excluder(conn: &Connection, volume_id: i64) -> rusqlite::Result<Excluder> {
    Ok(Excluder::new(&db::patterns_for(conn, volume_id)?))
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
        if db::is_dir_kind(e.kind) {
            let ex = excluder(&conn, volume_id)?;
            let now_excluded = ex.is_excluded(new_name, &new_rel);
            if now_excluded && e.kind == KIND_DIR {
                forget(&conn, cat, volume_id, &new_rel)?;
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
    let mut out = Outcome::default();
    let conn = match db::open(&cat.db_path()) {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.to_string());
            return out;
        }
    };
    for rel in rels {
        let abs = abs_path(root, rel);
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let res = if permanently {
            match fs::symlink_metadata(&abs) {
                Ok(md) if md.is_dir() => fs::remove_dir_all(&abs).map_err(|e| e.to_string()),
                Ok(_) => fs::remove_file(&abs).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            }
        } else {
            gio::File::for_path(&abs).trash(None::<&gio::Cancellable>).map_err(|e| e.message().to_string())
        };
        match res {
            Ok(()) => match forget(&conn, cat, volume_id, rel) {
                Ok(c) => out.changed |= c,
                Err(e) => out.errors.push(format!("{name}: {e}")),
            },
            Err(e) => out.errors.push(format!("{name}: {e}")),
        }
    }
    finish(&conn, [volume_id]);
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

fn copy_tree(src: &Path, dst: &Path, progress: &mut dyn FnMut(u64)) -> std::io::Result<()> {
    let md = fs::symlink_metadata(src)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)?;
    } else if ft.is_dir() {
        fs::create_dir(dst)?;
        for ent in fs::read_dir(src)? {
            let ent = ent?;
            copy_tree(&ent.path(), &dst.join(ent.file_name()), progress)?;
        }
        if let Ok(m) = md.modified() {
            let _ = fs::File::open(dst).and_then(|f| f.set_modified(m));
        }
    } else {
        let n = fs::copy(src, dst)?;
        if let Ok(m) = md.modified() {
            let _ = fs::OpenOptions::new().write(true).open(dst).and_then(|f| f.set_modified(m));
        }
        progress(n);
    }
    Ok(())
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

/// Copies (or, with `cut`, moves) items into a folder of an attached disk.
pub fn paste(
    cat: &CatalogDir,
    items: &[Item],
    dest: &Item,
    cut: bool,
    progress: &mut dyn FnMut(&str, u64),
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
    for item in items {
        let src = abs_path(&item.root, &item.rel);
        let name = item.rel.rsplit('/').next().unwrap_or(&item.rel).to_string();
        if dest_dir.starts_with(&src) {
            out.errors.push(format!("{name}: cannot be put inside itself"));
            continue;
        }
        if cut && src.parent() == Some(dest_dir.as_path()) {
            continue; // already here
        }
        let new_name = free_name(&dest_dir, &name);
        let new_rel = join_rel(&dest.rel, &new_name);
        let dst = dest_dir.join(&new_name);
        volumes.push(item.volume_id);
        let r: Result<Outcome, String> = (|| {
            let mut o = Outcome { changed: true, ..Default::default() };
            if cut && fs::rename(&src, &dst).is_ok() {
                if item.volume_id == dest.volume_id {
                    // One disk: the entries move with their ids and thumbnails.
                    let e = db::entry_by_path(&conn, item.volume_id, &item.rel).map_err(|e| e.to_string())?;
                    let parent = db::entry_by_path(&conn, dest.volume_id, &dest.rel).map_err(|e| e.to_string())?;
                    match (e, parent) {
                        (Some(e), Some(p)) if p.kind == KIND_DIR => {
                            db::adjust_ancestors(&conn, item.volume_id, &item.rel, -e.size).map_err(|e| e.to_string())?;
                            db::move_subtree(&conn, item.volume_id, &item.rel, &new_rel, p.id).map_err(|e| e.to_string())?;
                            db::adjust_ancestors(&conn, dest.volume_id, &new_rel, e.size).map_err(|e| e.to_string())?;
                            let ex = excluder(&conn, dest.volume_id).map_err(|e| e.to_string())?;
                            if e.kind == KIND_DIR && ex.is_excluded(&new_name, &new_rel) {
                                forget(&conn, cat, dest.volume_id, &new_rel).map_err(|e| e.to_string())?;
                                record_new(&conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(|e| e.to_string())?;
                            } else if e.kind == KIND_EXCLUDED && !ex.is_excluded(&new_name, &new_rel) {
                                conn.execute("UPDATE entries SET kind = 1 WHERE volume_id = ?1 AND path = ?2", rusqlite::params![dest.volume_id, new_rel]).map_err(|e| e.to_string())?;
                                o.rescan.push((dest.volume_id, new_rel.clone()));
                            }
                        }
                        (_, _) => {
                            forget(&conn, cat, item.volume_id, &item.rel).map_err(|e| e.to_string())?;
                            let ex = excluder(&conn, dest.volume_id).map_err(|e| e.to_string())?;
                            record_new(&conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(|e| e.to_string())?;
                        }
                    }
                } else {
                    let ex = excluder(&conn, dest.volume_id).map_err(|e| e.to_string())?;
                    record_copy(&conn, cat, item, dest, &new_rel, &ex, &mut o)?;
                    forget(&conn, cat, item.volume_id, &item.rel).map_err(|e| e.to_string())?;
                }
                return Ok(o);
            }
            // Copy, then for a move across disks remove the original.
            copy_tree(&src, &dst, &mut |n| progress(&name, n)).map_err(|e| {
                let _ = remove_tree(&dst);
                e.to_string()
            })?;
            let ex = excluder(&conn, dest.volume_id).map_err(|e| e.to_string())?;
            record_copy(&conn, cat, item, dest, &new_rel, &ex, &mut o)?;
            if cut {
                remove_tree(&src).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
                forget(&conn, cat, item.volume_id, &item.rel).map_err(|e| e.to_string())?;
            }
            Ok(o)
        })();
        match r {
            Ok(o) => out.merge(o),
            Err(e) => out.errors.push(format!("{name}: {e}")),
        }
    }
    finish(&conn, volumes);
    out
}

/// Copies (or, with `cut`, moves) files from outside the catalog, dropped
/// in from another app, into a folder of an attached disk, and records them.
pub fn paste_external(
    cat: &CatalogDir,
    paths: &[PathBuf],
    dest: &Item,
    cut: bool,
    progress: &mut dyn FnMut(&str, u64),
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
    for src in paths {
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        if dest_dir.starts_with(src) {
            out.errors.push(format!("{name}: cannot be put inside itself"));
            continue;
        }
        if cut && src.parent() == Some(dest_dir.as_path()) {
            continue;
        }
        let new_name = free_name(&dest_dir, &name);
        let new_rel = join_rel(&dest.rel, &new_name);
        let dst = dest_dir.join(&new_name);
        let r: Result<Outcome, String> = (|| {
            let mut o = Outcome { changed: true, ..Default::default() };
            if !(cut && fs::rename(src, &dst).is_ok()) {
                copy_tree(src, &dst, &mut |n| progress(&name, n)).map_err(|e| {
                    let _ = remove_tree(&dst);
                    e.to_string()
                })?;
            }
            let ex = excluder(&conn, dest.volume_id).map_err(|e| e.to_string())?;
            record_new(&conn, dest.volume_id, &dest.root, &new_rel, &ex, &mut o).map_err(|e| e.to_string())?;
            if cut && src.exists() {
                remove_tree(src).map_err(|e| format!("copied, but the original could not be removed: {e}"))?;
            }
            Ok(o)
        })();
        match r {
            Ok(o) => out.merge(o),
            Err(e) => out.errors.push(format!("{name}: {e}")),
        }
    }
    finish(&conn, [dest.volume_id]);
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
    let tx = conn.unchecked_transaction()?;
    let max_before = db::max_entry_id(&tx)?;
    let mut delta = 0i64;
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
        let mtime = mtime_of(&md);
        let old = known.remove(&name);
        match old {
            Some(e) if e.kind == kind => match kind {
                KIND_FILE if e.size != md.len() as i64 || e.mtime != mtime => {
                    let size = md.len() as i64;
                    db::upsert_entry(&tx, volume_id, Some(dir.id), &name, &child_rel, kind, size, mtime, generation)?;
                    delta += size - e.size;
                    out.changed = true;
                }
                KIND_DIR if e.mtime != mtime => {
                    out.rescan.push((volume_id, child_rel));
                }
                _ => {}
            },
            other => {
                if let Some(e) = other {
                    // Its kind changed: a file became a folder, or an exclude applies now.
                    for id in db::delete_subtree(&tx, volume_id, &child_rel)? {
                        cat.remove_thumb(volume_id, id);
                    }
                    delta -= e.size;
                }
                let size = if kind == KIND_FILE { md.len() as i64 } else { 0 };
                db::upsert_entry(&tx, volume_id, Some(dir.id), &name, &child_rel, kind, size, mtime, generation)?;
                delta += size;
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
            delta -= n.size;
        } else {
            for id in db::delete_subtree(&tx, volume_id, &e.path)? {
                cat.remove_thumb(volume_id, id);
            }
            delta -= e.size;
        }
        out.changed = true;
    }
    if delta != 0 {
        db::set_size(&tx, dir.id, dir.size + delta)?;
        db::adjust_ancestors(&tx, volume_id, rel, delta)?;
    }
    tx.execute("UPDATE entries SET mtime = ?2 WHERE id = ?1", rusqlite::params![dir.id, fs::metadata(abs_path(root, rel)).ok().and_then(|m| mtime_of(&m))])?;
    if out.changed {
        db::refresh_volume_stats(&tx, volume_id)?;
    }
    tx.commit()?;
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
        let o = paste(&cat, &[item("Alpha/g.txt")], &item("B"), true, &mut |_, _| {});
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(size_of(&cat, v, "B/g.txt"), Some(3));
        assert_eq!(size_of(&cat, v, "B"), Some(3));
        assert_eq!(size_of(&cat, v, "Alpha"), Some(0));
        // Copy twice: the second gets a free name.
        paste(&cat, &[item("B/g.txt")], &item("B"), false, &mut |_, _| {});
        assert_eq!(size_of(&cat, v, "B/g (2).txt"), Some(3));
        assert_eq!(size_of(&cat, v, ""), Some(6));
        // A folder copied into itself is refused.
        let o = paste(&cat, &[item("B")], &item("B"), false, &mut |_, _| {});
        assert_eq!(o.errors.len(), 1);
        // A copied folder is indexed at once and keeps the tags of what is inside.
        let c = db::open(&cat.db_path()).unwrap();
        let g = db::entry_by_path(&c, v, "B/g.txt").unwrap().unwrap();
        let tag = db::create_tag(&c, "t", "blue").unwrap();
        db::set_tag(&c, &[g.id], tag, true).unwrap();
        // ... and the hashes, so the copies need no reading.
        db::set_content_hash(&c, g.id, b"hash-of-g", 1).unwrap();
        let o = paste(&cat, &[item("B")], &item("New"), false, &mut |_, _| {});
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
    fn paste_from_outside() {
        let (t, cat, disk, v) = setup();
        let outside = t.path().join("outside");
        fs::create_dir_all(outside.join("Folder")).unwrap();
        fs::write(outside.join("one.txt"), "1234").unwrap();
        fs::write(outside.join("Folder/two.txt"), "22").unwrap();
        let dest = Item { volume_id: v, root: disk.clone(), rel: "B".into() };
        let o = paste_external(&cat, &[outside.join("one.txt"), outside.join("Folder")], &dest, false, &mut |_, _| {});
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(size_of(&cat, v, "B/one.txt"), Some(4));
        assert_eq!(o.rescan, vec![(v, "B/Folder".to_string())], "a folder is scanned afterwards");
        assert!(outside.join("one.txt").exists(), "a copy leaves the original");
        let o = paste_external(&cat, &[outside.join("one.txt")], &dest, true, &mut |_, _| {});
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
}
