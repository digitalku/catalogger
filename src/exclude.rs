//! Excluded folders. A pattern without `/` is matched against a folder's name
//! (`*.roost`, `node_modules`, `.cache`); one with `/` against its path from
//! the disk's root (`Videos/raw`, `*/build`). A matching folder is still
//! listed, but nothing inside it is indexed. With Exclude Code Files from
//! Index, code files (`filetype::Category::Code`, by extension) are not
//! indexed either (`Excluder::skips_file`).

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::sync::atomic::{AtomicU64, Ordering};

/// Bumped whenever exclude patterns change (added, removed, Exclude Hidden
/// Folders switched), after the change is committed: a running scan reloads
/// them before the next folder it enters.
static CHANGES: AtomicU64 = AtomicU64::new(0);

pub fn changed() {
    CHANGES.fetch_add(1, Ordering::SeqCst);
}

pub fn changes() -> u64 {
    CHANGES.load(Ordering::SeqCst)
}

pub struct Excluder {
    names: GlobSet,
    paths: GlobSet,
    /// Exclude Code Files from Index (`db::exclude_code`).
    code_files: bool,
}

impl Excluder {
    pub fn new<S: AsRef<str>>(patterns: &[S]) -> Self {
        let mut names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        for p in patterns {
            let p = p.as_ref().trim().trim_matches('/');
            if p.is_empty() {
                continue;
            }
            let Ok(glob) = GlobBuilder::new(p).literal_separator(true).backslash_escape(true).build() else {
                continue;
            };
            if p.contains('/') {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }
        Self {
            names: names.build().unwrap_or_else(|_| GlobSet::empty()),
            paths: paths.build().unwrap_or_else(|_| GlobSet::empty()),
            code_files: false,
        }
    }

    /// Leaves code files out too (Exclude Code Files from Index).
    pub fn with_code_files(mut self, on: bool) -> Self {
        self.code_files = on;
        self
    }

    /// Whether a file (or link) of this name stays out of the index: a code
    /// file while Exclude Code Files is on. The extension is read as the
    /// `ext` column has it: lower case, after the last dot.
    pub fn skips_file(&self, name: &str) -> bool {
        self.code_files && is_code_name(name)
    }

    /// `rel` is the folder's path from the disk's root, `a/b/name`.
    pub fn is_excluded(&self, name: &str, rel: &str) -> bool {
        self.names.is_match(name) || self.paths.is_match(rel)
    }
}

/// Whether a file of this name is a code file (`filetype::Category::Code`),
/// its extension read as the `ext` column has it: lower case, after the
/// last dot.
pub fn is_code_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| crate::filetype::is_code_ext(&e.to_ascii_lowercase()))
}

/// Checks a pattern typed by the user. Returns an error message when invalid.
pub fn validate(pattern: &str) -> Result<String, String> {
    let p = pattern.trim().trim_matches('/');
    if p.is_empty() {
        return Err("The pattern is empty".into());
    }
    GlobBuilder::new(p)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .map(|_| p.to_string())
        .map_err(|e| format!("“{p}” is not a valid pattern: {}", e.kind()))
}

/// A pattern that matches `text` only: glob characters escaped.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths() {
        let ex = Excluder::new(&["*.roost", "node_modules", "Videos/raw", ".Trash-*"]);
        assert!(ex.is_excluded("Library.roost", "Pictures/Library.roost"));
        assert!(!ex.is_excluded("roost", "roost"));
        assert!(ex.is_excluded("node_modules", "code/app/node_modules"));
        assert!(ex.is_excluded("raw", "Videos/raw"));
        assert!(!ex.is_excluded("raw", "Photos/raw"));
        assert!(ex.is_excluded(".Trash-1000", ".Trash-1000"));
        assert!(validate("[").is_err());
        assert_eq!(validate(" /*.roost/ ").unwrap(), "*.roost");
    }

    #[test]
    fn escaped_patterns_match_only_their_text() {
        let odd = "Photos [2024]/a*b{c,d}?\\x";
        let ex = Excluder::new(&[escape(odd)]);
        assert!(ex.is_excluded("a*b{c,d}?\\x", odd));
        assert!(!ex.is_excluded("aXb", "Photos [2024]/aXbc?\\x"));
        assert!(!ex.is_excluded("x", "Photos 2/a*bc?\\x"));
        assert!(validate(&escape(odd)).is_ok());
        let name = Excluder::new(&[escape("raw [1]")]);
        assert!(name.is_excluded("raw [1]", "x/raw [1]"));
        assert!(!name.is_excluded("raw 1", "x/raw 1"));
    }

    #[test]
    fn code_files() {
        let ex = Excluder::new(&["node_modules"]);
        assert!(!ex.skips_file("app.js"), "off by default");
        let ex = ex.with_code_files(true);
        assert!(ex.skips_file("app.JS") && ex.skips_file("a.tar.json") && ex.skips_file(".editorconfig"));
        assert!(!ex.skips_file("README") && !ex.skips_file("readme.md") && !ex.skips_file("ends.") && !ex.skips_file("page.html"));
        assert!(ex.is_excluded("node_modules", "node_modules"), "patterns still apply");
    }
}
