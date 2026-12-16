//! roost-props (temporary): Import File Properties, reading what Roost
//! Electron's "Export file properties…" writes (`roost-properties.json` and
//! the subtitle files beside it; `docs/ARCHITECTURE.md`, “Temporary: file properties from Roost”).
//!
//! The files of the export found under the folder chosen get their
//! properties; the others are skipped and listed (nothing changes when none is
//! found). Subtitles are written beside their files, then tags, sources and
//! notes (with Roost's timeline under the note) in one transaction. To remove the feature: delete this file, `ui/roostprops.rs`
//! and the lines marked `roost-props`.

use crate::catalog::CatalogDir;
use crate::db::{self, KIND_DIR, KIND_FILE};
use crate::{dupes, ops};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const FILE_NAME: &str = "roost-properties.json";
const FORMAT: &str = "roost-file-properties";
const VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
pub struct Export {
    format: String,
    version: u32,
    pub files: Vec<FileProps>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileProps {
    /// Relative to the folder's own directory, `/`-separated.
    pub path: String,
    pub size: i64,
    /// BLAKE3 of the whole file, hexadecimal, when Roost had it.
    #[serde(default)]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub timeline: Vec<Comment>,
    /// Subtitle files in the export's directory, relative to it.
    #[serde(default)]
    pub subtitles: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Comment {
    /// A moment in the file; `None`: about the whole file.
    pub at_ms: Option<i64>,
    pub text: String,
}

/// Reads an export: the JSON file, or a directory holding it. Gives the
/// export and the directory its subtitle paths are relative to.
pub fn read(path: &Path) -> Result<(Export, PathBuf), String> {
    let file = if path.is_dir() { path.join(FILE_NAME) } else { path.to_path_buf() };
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let text = fs::read_to_string(&file).map_err(|e| format!("Could not read “{}”: {e}", file.display()))?;
    let export: Export = serde_json::from_str(&text).map_err(|e| format!("“{}” is not a file properties export from Roost: {e}", file.display()))?;
    if export.format != FORMAT {
        return Err(format!("“{}” is not a file properties export from Roost", file.display()));
    }
    if export.version != VERSION {
        return Err(format!("This export is of version {}; Catalogger reads version {VERSION}", export.version));
    }
    for f in &export.files {
        for p in std::iter::once(&f.path).chain(&f.subtitles) {
            if !safe_rel(p) {
                return Err(format!("The export names a path Catalogger will not use: “{p}”"));
            }
        }
    }
    Ok((export, dir))
}

/// A relative path that stays inside the folder.
fn safe_rel(p: &str) -> bool {
    !p.is_empty() && !p.starts_with('/') && !p.contains('\0') && p.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

// ---- the note --------------------------------------------------------------

/// A moment as Roost writes it: `1:31.5`, `1:02:03.4`.
pub fn timecode(ms: i64) -> String {
    let ms = ms.max(0);
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    let tenths = (ms % 1000) / 100;
    if h > 0 { format!("{h}:{m:02}:{s:02}.{tenths}") } else { format!("{m}:{s:02}.{tenths}") }
}

/// A comment's text, its later lines indented by two spaces.
fn indented(text: &str) -> String {
    text.trim_end().lines().collect::<Vec<_>>().join("\n  ")
}

/// What Roost's note and timeline become as one note; `None` when both are
/// empty.
pub fn note_text(f: &FileProps) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = f.note.as_deref().map(str::trim_end).filter(|n| !n.trim().is_empty()) {
        parts.push(n.to_string());
    }
    let mut timed: Vec<&Comment> = f.timeline.iter().filter(|c| c.at_ms.is_some() && !c.text.trim().is_empty()).collect();
    timed.sort_by_key(|c| c.at_ms); // stable: equal moments keep their order
    if !timed.is_empty() {
        let lines: Vec<String> = timed.iter().map(|c| format!("{}  {}", timecode(c.at_ms.unwrap_or(0)), indented(&c.text))).collect();
        parts.push(format!("Timeline\n{}", lines.join("\n")));
    }
    let untimed: Vec<String> = f.timeline.iter().filter(|c| c.at_ms.is_none() && !c.text.trim().is_empty()).map(|c| indented(&c.text)).collect();
    if !untimed.is_empty() {
        parts.push(format!("Comments\n{}", untimed.join("\n")));
    }
    if parts.is_empty() { None } else { Some(parts.join("\n\n")) }
}

/// The note after importing `incoming` over `existing`: `None` when it stays
/// as it is (already holds the text). Nothing typed here is lost: a
/// different note keeps its text, with Roost's below.
pub fn combined_note(existing: Option<&str>, incoming: &str) -> Option<String> {
    match existing.filter(|e| !e.trim().is_empty()) {
        None => Some(incoming.to_string()),
        Some(e) if e.contains(incoming.trim()) => None,
        Some(e) => Some(format!("{}\n\n{incoming}", e.trim_end())),
    }
}

// ---- checking ---------------------------------------------------------------

/// A file of the export skipped (not found), or a subtitle not written, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub why: String,
    /// A subtitle; its file's properties were imported.
    pub subtitle: bool,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub files: usize,
    pub subtitles: usize,
    pub tagged: usize,
    pub notes: usize,
    pub sources: usize,
    /// Files in the export.
    pub total: usize,
    /// Files not found and subtitles not written.
    pub skipped: Vec<Problem>,
    /// Subtitles not written because the disk is away.
    pub waiting: usize,
}

#[derive(Debug)]
pub enum Done {
    /// The files found got their properties (`Summary::skipped`: the rest).
    Imported(Summary),
    /// No file of the export was found: nothing was changed.
    NothingFound { problems: Vec<Problem>, total: usize },
    /// The Stop button, before anything was changed.
    Cancelled,
}

struct Subtitle {
    from: PathBuf,
    /// Where it goes, relative to the disk's root.
    rel: String,
    /// False: the same bytes are there already.
    write: bool,
}

/// Imports an export (`read`) into the folder `folder_rel` of disk
/// `volume_id` (`root`: where it is attached, if it is). Checks every file
/// first, then imports those found; the others are skipped and listed.
#[allow(clippy::too_many_arguments)]
pub fn import(
    cat: &CatalogDir,
    volume_id: i64,
    root: Option<&Path>,
    folder_rel: &str,
    export: &Export,
    dir: &Path,
    report: &(dyn Fn(u64, u64, &str) + Sync),
    cancel: &AtomicBool,
) -> Result<Done, String> {
    let total = export.files.len();
    if let Some(root) = root {
        report(0, 0, "Reading the folders…");
        sync_folders(cat, volume_id, root, folder_rel, export);
    }
    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    let mut matched: Vec<(usize, i64, String)> = Vec::new();
    let mut used = HashSet::new();
    let mut subtitles: Vec<Subtitle> = Vec::new();
    let mut waiting: HashSet<String> = HashSet::new();
    for (i, f) in export.files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Done::Cancelled);
        }
        report(i as u64, total as u64, &f.path);
        let found = find(&conn, volume_id, root, folder_rel, f, &used, cancel).map_err(|e| e.to_string())?;
        let (id, rel) = match found {
            Found::At(id, rel) => (id, rel),
            Found::Missing(why) => {
                problems.push(Problem { path: f.path.clone(), why, subtitle: false });
                continue;
            }
        };
        used.insert(id);
        for s in &f.subtitles {
            let from = dir.join(s);
            if !from.is_file() {
                problems.push(Problem { path: s.clone(), why: "subtitle missing from the export".into(), subtitle: true });
                continue;
            }
            let target = subtitle_rel(&f.path, s, &rel);
            if subtitles.iter().any(|t| t.rel == target) {
                continue;
            }
            let Some(root) = root else {
                waiting.insert(target);
                continue;
            };
            let abs = ops::abs_path(root, &target);
            let write = match abs.symlink_metadata() {
                Err(_) => true,
                Ok(_) if dupes::same_bytes_with(&from, &abs, &mut |_| {}, cancel).ok().flatten() == Some(true) => false,
                Ok(_) => {
                    problems.push(Problem { path: s.clone(), why: format!("a different “{}” is already there", file_name(&target)), subtitle: true });
                    continue;
                }
            };
            subtitles.push(Subtitle { from, rel: target, write });
        }
        matched.push((i, id, rel));
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Done::Cancelled);
    }
    if matched.is_empty() && !problems.is_empty() {
        return Ok(Done::NothingFound { problems, total });
    }

    // The files found: subtitles first (all or none), then the marks.
    report(total as u64, total as u64, "Writing…");
    let mut summary = Summary { files: matched.len(), total, skipped: problems, waiting: waiting.len(), ..Summary::default() };
    if let Some(root) = root {
        summary.subtitles = write_subtitles(root, &subtitles)?;
        let mut dirs: Vec<&str> = subtitles.iter().filter(|s| s.write).map(|s| ops::parent_rel(&s.rel)).collect();
        dirs.sort_unstable();
        dirs.dedup();
        for d in dirs {
            ops::sync_folder(cat, volume_id, root, d)?;
        }
    }
    write_marks(&conn, export, &matched, &mut summary).map_err(|e| format!("Could not write the properties: {e}"))?;
    Ok(Done::Imported(summary))
}

/// Brings the folders the export names up to date with the disk first, so
/// files put there by other apps and not scanned yet are found.
fn sync_folders(cat: &CatalogDir, volume_id: i64, root: &Path, folder_rel: &str, export: &Export) {
    let mut dirs: Vec<String> = vec![folder_rel.to_string()];
    for f in &export.files {
        let mut rel = ops::parent_rel(&f.path);
        while !rel.is_empty() {
            dirs.push(ops::join_rel(folder_rel, rel));
            rel = ops::parent_rel(rel);
        }
    }
    dirs.sort_by_key(|d| (d.matches('/').count() + usize::from(!d.is_empty()), d.clone()));
    dirs.dedup();
    for d in dirs {
        if ops::abs_path(root, &d).is_dir() {
            let _ = ops::sync_folder(cat, volume_id, root, &d);
        }
    }
}

enum Found {
    /// The entry, and its path on the disk.
    At(i64, String),
    Missing(String),
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn size_text(n: i64) -> String {
    gtk::glib::format_size(n.max(0) as u64).to_string()
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// A file's catalog entry: at its path with the same size (and not another
/// hash), else, when the export has a hash, a file of that size and hash
/// anywhere under the folder.
fn find(
    conn: &rusqlite::Connection,
    volume_id: i64,
    root: Option<&Path>,
    folder_rel: &str,
    f: &FileProps,
    used: &HashSet<i64>,
    cancel: &AtomicBool,
) -> rusqlite::Result<Found> {
    let want = f.content_hash.as_deref().map(str::to_ascii_lowercase);
    let rel = ops::join_rel(folder_rel, &f.path);
    let mut why = "not found".to_string();
    if let Some(e) = db::entry_by_path(conn, volume_id, &rel)? {
        if e.kind != KIND_FILE {
            why = if e.kind == KIND_DIR { "a folder, not a file".into() } else { "not a file".into() };
        } else if e.size != f.size {
            why = format!("different size ({} here, {} in the export)", size_text(e.size), size_text(f.size));
        } else {
            let have: Option<Vec<u8>> = conn.query_row("SELECT content_hash FROM entries WHERE id = ?1", [e.id], |r| r.get(0))?;
            match (&want, have) {
                (Some(w), Some(h)) if *w != hex(&h) => why = "different contents (hash)".into(),
                _ => return Ok(Found::At(e.id, rel)),
            }
        }
    }
    // Renamed or moved since: the same bytes elsewhere under the folder.
    let Some(want) = want else { return Ok(Found::Missing(why)) };
    let mut st = conn.prepare_cached(
        "SELECT id, path, content_hash FROM entries
         WHERE volume_id = ?1 AND kind = 0 AND size = ?2
           AND (?3 = '' OR substr(path, 1, length(?3) + 1) = ?3 || '/')
         ORDER BY path",
    )?;
    let candidates: Vec<(i64, String, Option<Vec<u8>>)> =
        st.query_map(params![volume_id, f.size, folder_rel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, path, hash) in candidates {
        if used.contains(&id) || path == rel {
            continue;
        }
        let h = match hash {
            Some(h) => Some(hex(&h)),
            None => root.and_then(|root| dupes::full_hash(&ops::abs_path(root, &path), cancel).ok().flatten()).map(|(h, _)| hex(&h)),
        };
        if h.as_deref() == Some(want.as_str()) {
            return Ok(Found::At(id, path));
        }
    }
    Ok(Found::Missing(why))
}

/// Where a subtitle goes: beside the file found, named after it
/// (`film.id.srt` for `film.mp4` found as `movie.mp4` → `movie.id.srt`).
fn subtitle_rel(export_path: &str, subtitle: &str, found_rel: &str) -> String {
    let stem = |name: &str| match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name.to_string(),
    };
    let sub_name = file_name(subtitle);
    let (old_stem, new_stem) = (stem(file_name(export_path)), stem(file_name(found_rel)));
    let name = match sub_name.strip_prefix(old_stem.as_str()) {
        Some(rest) if rest.starts_with('.') => format!("{new_stem}{rest}"),
        _ => sub_name.to_string(),
    };
    ops::join_rel(ops::parent_rel(found_rel), &name)
}

/// Copies the subtitles in, never over a file: each to a hidden temporary
/// name, then linked to its own (which fails if one appeared meanwhile). On
/// any failure, those written by this run are removed again.
fn write_subtitles(root: &Path, subtitles: &[Subtitle]) -> Result<usize, String> {
    let mut written: Vec<PathBuf> = Vec::new();
    let undo = |written: &[PathBuf]| {
        for p in written {
            let _ = fs::remove_file(p);
        }
    };
    for s in subtitles.iter().filter(|s| s.write) {
        let target = ops::abs_path(root, &s.rel);
        let tmp = target.with_file_name(format!(".{}.catalogger-tmp", file_name(&s.rel)));
        let r = fs::copy(&s.from, &tmp).and_then(|_| fs::hard_link(&tmp, &target));
        let _ = fs::remove_file(&tmp);
        if let Err(e) = r {
            undo(&written);
            return Err(format!("Could not write “{}”: {e}. Nothing was changed.", s.rel));
        }
        written.push(target);
    }
    Ok(written.len())
}

/// Tags, sources and notes, in one transaction.
fn write_marks(conn: &rusqlite::Connection, export: &Export, matched: &[(usize, i64, String)], summary: &mut Summary) -> rusqlite::Result<()> {
    let tx = db::write_tx(conn)?;
    for (i, id, _) in matched {
        let f = &export.files[*i];
        let mut tagged = false;
        for name in f.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            let tag = match db::tag_named(&tx, name, -1)? {
                Some(t) => t,
                None => {
                    let n: i64 = tx.query_row("SELECT count(*) FROM tags", [], |r| r.get(0))?;
                    db::create_tag(&tx, name, db::TAG_COLORS[n as usize % db::TAG_COLORS.len()])?
                }
            };
            tagged |= tx.execute("INSERT OR IGNORE INTO entry_tags (entry_id, tag_id) VALUES (?1, ?2)", params![id, tag])? > 0;
        }
        summary.tagged += usize::from(tagged);
        if let Some(s) = f.source.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let before: Option<String> = tx.query_row("SELECT url FROM sources WHERE entry_id = ?1", [id], |r| r.get(0)).optional()?;
            if before.as_deref() != Some(s) {
                db::set_source(&tx, &[*id], s)?;
                summary.sources += 1;
            }
        }
        if let Some(text) = note_text(f) {
            let existing = db::notes_of(&tx, &[*id])?.remove(id);
            if let Some(note) = combined_note(existing.as_deref(), &text) {
                db::set_note(&tx, &[*id], &note)?;
                summary.notes += 1;
            }
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::{self, ScanJob};
    use std::sync::Arc;

    fn setup() -> (tempfile::TempDir, CatalogDir, PathBuf, i64) {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(disk.join("Bali/Day 1")).unwrap();
        fs::write(disk.join("Bali/Day 1/film.mp4"), "film bytes").unwrap();
        fs::write(disk.join("Bali/beach.jpg"), "jpg").unwrap();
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
        scanner::run(
            &ScanJob { catalog: cat.clone(), volume_id: v, root: disk.clone(), sub: String::new(), cancel: Arc::new(AtomicBool::new(false)), dupes: None },
            &tx,
        )
        .unwrap();
        (tmp, cat, disk, v)
    }

    /// An export directory with `json` and a subtitle `Day 1/film.srt`.
    fn export_dir(tmp: &Path, files: serde_json::Value) -> PathBuf {
        let dir = tmp.join("Bali properties");
        fs::create_dir_all(dir.join("Day 1")).unwrap();
        fs::write(dir.join("Day 1/film.srt"), "1\n00:00:01,000 --> 00:00:02,000\nHalo\n").unwrap();
        let json = serde_json::json!({ "format": FORMAT, "version": 1, "exported": "2026-12-13T10:00:00+07:00", "folder": "Bali", "files": files });
        fs::write(dir.join(FILE_NAME), json.to_string()).unwrap();
        dir
    }

    fn files() -> serde_json::Value {
        serde_json::json!([
            {
                "path": "Day 1/film.mp4", "size": 10, "content_hash": blake3::hash(b"film bytes").to_hex().to_string(),
                "tags": ["holiday", "Beach"], "source": "https://example.com/post/1", "note": "Shot from the boat.",
                "timeline": [
                    { "at_ms": 91500, "text": "the cut lands early" },
                    { "at_ms": null, "text": "ask for the raw file" },
                    { "at_ms": 3723400, "text": "credits\nroll" },
                    { "at_ms": 12000, "text": "wide shot starts" }
                ],
                "subtitles": ["Day 1/film.srt"]
            },
            { "path": "beach.jpg", "size": 3, "content_hash": null, "tags": [], "source": null, "note": null, "timeline": [], "subtitles": [] }
        ])
    }

    fn run(cat: &CatalogDir, v: i64, root: Option<&Path>, dir: &Path) -> Done {
        let (export, d) = read(dir).unwrap();
        assert_eq!(d, dir);
        import(cat, v, root, "Bali", &export, &d, &|_, _, _| {}, &AtomicBool::new(false)).unwrap()
    }

    fn id(cat: &CatalogDir, v: i64, rel: &str) -> i64 {
        db::entry_by_path(&db::open(&cat.db_path()).unwrap(), v, rel).unwrap().unwrap().id
    }

    fn marks(cat: &CatalogDir, id: i64) -> (Vec<String>, Option<String>, Option<String>) {
        let c = db::open(&cat.db_path()).unwrap();
        let mut tags: Vec<String> =
            c.prepare("SELECT t.name FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = ?1").unwrap().query_map([id], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        tags.sort();
        let note = db::notes_of(&c, &[id]).unwrap().remove(&id);
        let source = db::sources_of(&c, &[id]).unwrap().remove(&id).map(|s| s.url);
        (tags, note, source)
    }

    const NOTE: &str = "Shot from the boat.\n\nTimeline\n0:12.0  wide shot starts\n1:31.5  the cut lands early\n1:02:03.4  credits\n  roll\n\nComments\nask for the raw file";

    #[test]
    fn imports_everything_and_twice_changes_nothing() {
        let (tmp, cat, disk, v) = setup();
        let dir = export_dir(tmp.path(), files());
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!((s.files, s.subtitles, s.tagged, s.notes, s.sources), (2, 1, 1, 1, 1));
        let film = id(&cat, v, "Bali/Day 1/film.mp4");
        assert_eq!(marks(&cat, film), (vec!["Beach".into(), "holiday".into()], Some(NOTE.into()), Some("https://example.com/post/1".into())));
        assert_eq!(fs::read_to_string(disk.join("Bali/Day 1/film.srt")).unwrap(), fs::read_to_string(dir.join("Day 1/film.srt")).unwrap());
        assert!(db::entry_by_path(&db::open(&cat.db_path()).unwrap(), v, "Bali/Day 1/film.srt").unwrap().is_some(), "the subtitle is cataloged");
        assert!(!disk.join("Bali/Day 1/.film.srt.catalogger-tmp").exists());

        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!((s.subtitles, s.tagged, s.notes, s.sources), (0, 0, 0, 0));
        assert_eq!(marks(&cat, film).1.as_deref(), Some(NOTE));
    }

    #[test]
    fn missing_or_different_files_are_skipped() {
        let (tmp, cat, disk, v) = setup();
        let mut f = files();
        f[1]["size"] = serde_json::json!(4);
        f.as_array_mut().unwrap().push(serde_json::json!({ "path": "Day 2/clip.mov", "size": 1, "tags": ["x"] }));
        let dir = export_dir(tmp.path(), f);
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!((s.files, s.total, s.subtitles, s.waiting), (1, 3, 1, 0));
        assert_eq!(s.skipped.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["beach.jpg", "Day 2/clip.mov"]);
        assert!(s.skipped[0].why.starts_with("different size") && !s.skipped[0].subtitle);
        assert_eq!(s.skipped[1].why, "not found");
        assert_eq!(marks(&cat, id(&cat, v, "Bali/Day 1/film.mp4")).2.as_deref(), Some("https://example.com/post/1"));
        assert!(disk.join("Bali/Day 1/film.srt").is_file());
        let c = db::open(&cat.db_path()).unwrap();
        assert!(db::tag_named(&c, "x", -1).unwrap().is_none(), "nothing made for a file skipped");

        // Once the file is back, importing again fills in only what was skipped.
        fs::write(disk.join("Bali/beach.jpg"), "jpeg").unwrap();
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!((s.files, s.subtitles, s.tagged, s.notes, s.sources, s.skipped.len()), (2, 0, 0, 0, 0, 1));
        assert_eq!(marks(&cat, id(&cat, v, "Bali/Day 1/film.mp4")).1.as_deref(), Some(NOTE));
    }

    #[test]
    fn nothing_found_changes_nothing() {
        let (tmp, cat, disk, v) = setup();
        let dir = export_dir(tmp.path(), serde_json::json!([{ "path": "Day 2/clip.mov", "size": 1, "tags": ["x"], "subtitles": ["Day 1/film.srt"] }]));
        let Done::NothingFound { problems, total } = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!(total, 1);
        assert_eq!(problems, [Problem { path: "Day 2/clip.mov".into(), why: "not found".into(), subtitle: false }]);
        assert!(db::tag_named(&db::open(&cat.db_path()).unwrap(), "x", -1).unwrap().is_none());
        assert!(!disk.join("Bali/Day 2").exists() && !disk.join("Bali/Day 1/film.srt").exists());
    }

    #[test]
    fn found_by_hash_after_a_rename() {
        let (tmp, cat, disk, v) = setup();
        fs::rename(disk.join("Bali/Day 1/film.mp4"), disk.join("Bali/movie.mp4")).unwrap();
        let dir = export_dir(tmp.path(), files());
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!(s.subtitles, 1);
        assert!(disk.join("Bali/movie.srt").is_file(), "named after the file found");
        assert_eq!(marks(&cat, id(&cat, v, "Bali/movie.mp4")).2.as_deref(), Some("https://example.com/post/1"));
    }

    #[test]
    fn a_different_subtitle_is_skipped() {
        let (tmp, cat, disk, v) = setup();
        let dir = export_dir(tmp.path(), files());
        fs::write(disk.join("Bali/Day 1/film.srt"), "mine").unwrap();
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!(s.skipped, [Problem { path: "Day 1/film.srt".into(), why: "a different “film.srt” is already there".into(), subtitle: true }]);
        assert_eq!((s.files, s.subtitles, s.notes), (2, 0, 1), "its file's properties still imported");
        assert_eq!(fs::read_to_string(disk.join("Bali/Day 1/film.srt")).unwrap(), "mine");
        assert_eq!(marks(&cat, id(&cat, v, "Bali/Day 1/film.mp4")).1.as_deref(), Some(NOTE));
    }

    #[test]
    fn the_disk_away_imports_the_marks_and_subtitles_wait() {
        let (tmp, cat, disk, v) = setup();
        let dir = export_dir(tmp.path(), files());
        let Done::Imported(s) = run(&cat, v, None, &dir) else { panic!() };
        assert_eq!((s.files, s.subtitles, s.waiting, s.notes, s.skipped.len()), (2, 0, 1, 1, 0));
        assert!(!disk.join("Bali/Day 1/film.srt").exists());

        // Attached again: the subtitle is written, the marks stay as they are.
        let Done::Imported(s) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        assert_eq!((s.subtitles, s.waiting, s.notes, s.tagged), (1, 0, 0, 0));
        assert!(disk.join("Bali/Day 1/film.srt").is_file());
    }

    #[test]
    fn notes_tags_and_sources_already_there() {
        let (tmp, cat, disk, v) = setup();
        let film = id(&cat, v, "Bali/Day 1/film.mp4");
        {
            let c = db::open(&cat.db_path()).unwrap();
            db::set_note(&c, &[film], "Mine.").unwrap();
            let t = db::create_tag(&c, "HOLIDAY", "red").unwrap();
            db::set_tag(&c, &[film], t, true).unwrap();
            db::set_source(&c, &[film], "typed here").unwrap();
        }
        let dir = export_dir(tmp.path(), files());
        let Done::Imported(_) = run(&cat, v, Some(&disk), &dir) else { panic!() };
        let (tags, note, source) = marks(&cat, film);
        assert_eq!(tags, ["Beach", "HOLIDAY"], "joined, matched case-insensitively");
        assert_eq!(note.unwrap(), format!("Mine.\n\n{NOTE}"));
        assert_eq!(source.as_deref(), Some("https://example.com/post/1"));
    }

    #[test]
    fn a_failed_subtitle_write_takes_back_the_others() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, cat, disk, v) = setup();
        fs::create_dir_all(disk.join("Bali/Locked")).unwrap();
        fs::write(disk.join("Bali/Locked/b.mp4"), "b").unwrap();
        let mut f = files();
        f.as_array_mut().unwrap().push(serde_json::json!({ "path": "Locked/b.mp4", "size": 1, "subtitles": ["Locked/b.srt"] }));
        let dir = export_dir(tmp.path(), f);
        fs::create_dir_all(dir.join("Locked")).unwrap();
        fs::write(dir.join("Locked/b.srt"), "b").unwrap();
        fs::set_permissions(disk.join("Bali/Locked"), fs::Permissions::from_mode(0o555)).unwrap();
        let (export, d) = read(&dir).unwrap();
        let r = import(&cat, v, Some(&disk), "Bali", &export, &d, &|_, _, _| {}, &AtomicBool::new(false));
        fs::set_permissions(disk.join("Bali/Locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.unwrap_err().contains("Nothing was changed"));
        assert!(!disk.join("Bali/Day 1/film.srt").exists(), "the one written first is taken back");
        assert_eq!(marks(&cat, id(&cat, v, "Bali/Day 1/film.mp4")), (vec![], None, None));
    }

    #[test]
    fn reading_refuses_other_files_and_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("x.json");
        fs::write(&p, r#"{"format":"other","version":1,"files":[]}"#).unwrap();
        assert!(read(&p).is_err());
        fs::write(&p, r#"{"format":"roost-file-properties","version":2,"files":[]}"#).unwrap();
        assert!(read(&p).unwrap_err().contains("version 2"));
        fs::write(&p, r#"{"format":"roost-file-properties","version":1,"files":[{"path":"../x","size":1}]}"#).unwrap();
        assert!(read(&p).is_err());
    }

    #[test]
    fn timeline_text() {
        assert_eq!(timecode(91_500), "1:31.5");
        assert_eq!(timecode(3_723_400), "1:02:03.4");
        assert_eq!(timecode(5), "0:00.0");
        let f = FileProps {
            path: "a".into(),
            size: 0,
            content_hash: None,
            tags: vec![],
            source: None,
            note: None,
            timeline: vec![Comment { at_ms: Some(1000), text: "x".into() }],
            subtitles: vec![],
        };
        assert_eq!(note_text(&f).unwrap(), "Timeline\n0:01.0  x");
        assert_eq!(combined_note(Some("a\n\nTimeline\n0:01.0  x"), "Timeline\n0:01.0  x"), None);
        assert_eq!(subtitle_rel("D/film.mp4", "D/film.id.srt", "E/movie.mp4"), "E/movie.id.srt");
        assert_eq!(subtitle_rel("film.mp4", "other.srt", "film.mp4"), "other.srt");
    }
}
