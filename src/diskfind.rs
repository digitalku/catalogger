//! This Folder, Including Not Indexed: the part of a search the catalog
//! cannot answer, read from the disk. It walks only where the catalog holds
//! nothing: the inside of excluded folders, and (with Exclude Code Files
//! from Index on) the code files of every folder. The catalog's own part is
//! `db::search_ranked`, as for This Folder.
//!
//! Matching is `name_matches`: the query language as far as a name answers
//! it. Plain words and `*`/`?` patterns test the name (with several terms
//! the folders above too, as `db::in_folders`); `is:code` the extension. A
//! not-indexed item has no tags, notes, ratings or sources, so `tag:`,
//! `note:`, `rating:`, `source:` and `is:tagged`/`noted`/`rated`/`sourced`
//! never match one, and their opposites always do.

use crate::db::{KIND_DIR, KIND_FILE, KIND_LINK};
use crate::query::{Flag, Node, Term};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Why a found item is not in the catalog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// A code file or link (Exclude Code Files from Index).
    Code,
    /// Inside an excluded folder.
    Excluded,
}

/// A not-indexed item whose name matches.
#[derive(Clone, Debug)]
pub struct Hit {
    pub rel: String,
    pub name: String,
    pub kind: i64,
    pub size: i64,
    pub mtime: Option<i64>,
    pub why: Why,
}

/// One walk: the folder `folder` of the location mounted at `root`.
pub struct Walk {
    pub root: PathBuf,
    pub folder: String,
    pub node: Node,
    /// Several positive terms: words may match folders above.
    pub folders: bool,
    pub filter: crate::filetype::TypeFilter,
    pub hide_hidden: bool,
    /// Exclude Code Files from Index is on.
    pub code: bool,
    /// The excluded folders at or below `folder` (catalog paths), sorted.
    pub excluded: Vec<String>,
    pub cancel: Arc<AtomicBool>,
}

impl Walk {
    /// Whether there is anything the catalog does not hold below the folder.
    pub fn needed(&self) -> bool {
        self.code || !self.excluded.is_empty()
    }

    /// Walks, handing each match to `found`; stops when it returns false or
    /// the walk is cancelled. Names only: an item is looked at (`stat`) once
    /// its name matches; folders once, for their device.
    pub fn run(&self, mut found: impl FnMut(Hit) -> bool) {
        let start = crate::ops::abs_path(&self.root, &self.folder);
        let Ok(md) = std::fs::metadata(&start) else { return };
        let dev = md.dev();
        let inside_start = self.is_excluded(&self.folder);
        let mut stack = vec![(start, self.folder.clone(), inside_start)];
        while let Some((dir, rel, inside)) = stack.pop() {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if self.hide_hidden && name.starts_with('.') {
                    continue;
                }
                let Ok(ft) = e.file_type() else { continue };
                let child = crate::ops::join_rel(&rel, &name);
                let (kind, why) = if ft.is_dir() {
                    let child_inside = inside || self.is_excluded(&child);
                    if (child_inside || self.code || self.above_excluded(&child))
                        && !crate::catalog::CatalogDir::is_catalog(&e.path())
                        && std::fs::metadata(e.path()).is_ok_and(|m| m.dev() == dev)
                    {
                        stack.push((e.path(), child.clone(), child_inside));
                    }
                    (KIND_DIR, inside.then_some(Why::Excluded))
                } else {
                    let kind = if ft.is_symlink() { KIND_LINK } else { KIND_FILE };
                    let why = if inside {
                        Some(Why::Excluded)
                    } else if self.code && crate::exclude::is_code_name(&name) {
                        Some(Why::Code)
                    } else {
                        None
                    };
                    (kind, why)
                };
                let Some(why) = why else { continue };
                if !self.filter.is_all() && (kind == KIND_DIR || !self.filter.matches(&name)) {
                    continue;
                }
                if !name_matches(&self.node, &name, &child, kind == KIND_DIR, self.folders) {
                    continue;
                }
                let md = e.metadata().ok();
                let hit = Hit {
                    size: if kind == KIND_FILE { md.as_ref().map(|m| m.len() as i64).unwrap_or(0) } else { 0 },
                    mtime: md.as_ref().map(|m| m.mtime()),
                    rel: child,
                    name,
                    kind,
                    why,
                };
                if !found(hit) {
                    return;
                }
            }
        }
    }

    fn is_excluded(&self, rel: &str) -> bool {
        self.excluded.binary_search_by(|p| p.as_str().cmp(rel)).is_ok()
    }

    /// An excluded folder lies below `rel`: the walk must go through it.
    fn above_excluded(&self, rel: &str) -> bool {
        let lo = format!("{rel}/");
        let i = self.excluded.partition_point(|p| p.as_str() < lo.as_str());
        self.excluded.get(i).is_some_and(|p| p.starts_with(&lo))
    }
}

/// Whether a not-indexed item matches the query, by its name, its path (for
/// words in folders above) and whether it is a folder; as `db::query_sql`
/// and `own_sql` for an item with no tags, notes, ratings or sources.
pub fn name_matches(node: &Node, name: &str, path: &str, folder: bool, folders: bool) -> bool {
    eval(node, name, path, folder, folders) && (!folders || own(node, name, folder).unwrap_or(true))
}

fn eval(node: &Node, name: &str, path: &str, folder: bool, folders: bool) -> bool {
    match node {
        Node::And(v) => v.iter().all(|n| eval(n, name, path, folder, folders)),
        Node::Or(v) => v.iter().any(|n| eval(n, name, path, folder, folders)),
        Node::Not(n) => !eval(n, name, path, folder, true),
        Node::Term(Term::Word { text, pattern: false }) => {
            contains(name, text) || (folders && crate::db::in_folders(path, &text.to_lowercase()))
        }
        Node::Term(t) => term(t, name, folder),
    }
}

/// At least one term matches the item itself (`db::own_sql`); `None` when
/// no term can (all under `-`).
fn own(node: &Node, name: &str, folder: bool) -> Option<bool> {
    match node {
        Node::And(v) | Node::Or(v) => {
            let parts: Vec<bool> = v.iter().filter_map(|n| own(n, name, folder)).collect();
            (!parts.is_empty()).then(|| parts.into_iter().any(|b| b))
        }
        Node::Not(_) => None,
        Node::Term(Term::Word { text, pattern: false }) => Some(contains(name, text)),
        Node::Term(t) => Some(term(t, name, folder)),
    }
}

fn term(t: &Term, name: &str, folder: bool) -> bool {
    match t {
        Term::Word { text, pattern: true } => like(name, text),
        Term::Word { text, .. } => contains(name, text),
        Term::Is(Flag::Code) => !folder && crate::exclude::is_code_name(name),
        Term::Is(Flag::Untagged | Flag::Unrated | Flag::Unsourced) => true,
        Term::Is(_) | Term::Tag(_) | Term::Note(_) | Term::Source(_) | Term::Rating(..) => false,
    }
}

fn contains(name: &str, word: &str) -> bool {
    name.to_lowercase().contains(&word.to_lowercase())
}

/// A whole-name pattern as SQLite's `LIKE` reads it: `*` any run, `?` one
/// character, ASCII letters' case ignored.
fn like(name: &str, pattern: &str) -> bool {
    let n: Vec<char> = name.chars().map(|c| c.to_ascii_lowercase()).collect();
    let p: Vec<char> = pattern.chars().map(|c| c.to_ascii_lowercase()).collect();
    let (mut i, mut j) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while i < n.len() {
        if j < p.len() && (p[j] == '?' || p[j] == n[i]) {
            i += 1;
            j += 1;
        } else if j < p.len() && p[j] == '*' {
            star = Some(j);
            mark = i;
            j += 1;
        } else if let Some(s) = star {
            j = s + 1;
            mark += 1;
            i = mark;
        } else {
            return false;
        }
    }
    while j < p.len() && p[j] == '*' {
        j += 1;
    }
    j == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn q(s: &str) -> Node {
        crate::query::parse(s).unwrap().unwrap()
    }

    fn m(query: &str, path: &str, folder: bool) -> bool {
        let node = q(query);
        let name = path.rsplit('/').next().unwrap();
        name_matches(&node, name, path, folder, crate::db::positive_terms(&node) > 1)
    }

    #[test]
    fn matching() {
        assert!(m("invoice", "web/Invoice.js", false));
        assert!(!m("invoice", "web/bill.js", false));
        // Several words: a folder above counts, but one must be in the name.
        assert!(m("web bill", "web/bill.js", false));
        assert!(!m("web proj", "web/proj/bill.js", false));
        assert!(m("*.JS", "a/x.js", false) && !m("*.js", "a/x.jsx", false) && m("x?.js", "a/xy.js", false));
        assert!(m("is:code", "a/x.py", false) && !m("is:code", "a/x.py", true) && !m("is:code", "a/x.pdf", false));
        // No tags, notes or ratings: never found by them, always without.
        assert!(!m("tag:work", "a/x.py", false) && m("-tag:work", "a/x.py", false));
        assert!(!m("rating:>=1", "a/x.py", false) && m("is:unrated x", "a/x.py", false));
        assert!(m("x OR y", "a/y.py", false) && !m("x -py", "a/x.py", false));
        assert!(like("abc", "a*c") && like("ac", "a*c") && !like("abd", "a*c") && like("abc", "*") && like("a.b.c", "*.c"));
    }

    #[test]
    fn walks_only_what_is_not_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for d in ["proj/src", "proj/node_modules/x", "other/deep"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        for f in ["proj/app.js", "proj/app.txt", "proj/src/app.rs", "proj/node_modules/x/app.md", "other/deep/app.txt", "proj/.app.js"] {
            fs::write(root.join(f), "x").unwrap();
        }
        let walk = |query: &str, code: bool, excluded: &[&str]| {
            let node = q(query);
            let w = Walk {
                root: root.to_path_buf(),
                folder: String::new(),
                folders: crate::db::positive_terms(&node) > 1,
                node,
                filter: crate::filetype::TypeFilter::All,
                hide_hidden: true,
                code,
                excluded: excluded.iter().map(|s| s.to_string()).collect(),
                cancel: Arc::default(),
            };
            let mut out = Vec::new();
            if w.needed() {
                w.run(|h| {
                    out.push((h.rel, h.why));
                    true
                });
            }
            out.sort_by(|a, b| a.0.cmp(&b.0));
            out
        };
        // Neither: nothing to walk.
        assert!(walk("app", false, &[]).is_empty());
        // Code files everywhere; the .txt and .md are in the catalog.
        assert_eq!(walk("app", true, &[]), [("proj/app.js".to_string(), Why::Code), ("proj/src/app.rs".to_string(), Why::Code)]);
        // An excluded folder: all of it, whatever the extension.
        assert_eq!(walk("app", false, &["proj/node_modules"]), [("proj/node_modules/x/app.md".to_string(), Why::Excluded)]);
        // Its subfolders match by name too; the excluded folder itself is the catalog's.
        assert_eq!(walk("x", false, &["proj/node_modules"]), [("proj/node_modules/x".to_string(), Why::Excluded)]);
        // A stop after the first.
        let node = q("app");
        let w = Walk {
            root: root.to_path_buf(),
            folder: "proj".into(),
            folders: false,
            node,
            filter: crate::filetype::TypeFilter::All,
            hide_hidden: false,
            code: true,
            excluded: Vec::new(),
            cancel: Arc::default(),
        };
        let mut n = 0;
        w.run(|_| {
            n += 1;
            false
        });
        assert_eq!(n, 1);
    }
}
