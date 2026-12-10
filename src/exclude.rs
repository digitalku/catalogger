//! Excluded folders. A pattern without `/` is matched against a folder's name
//! (`*.roost`, `node_modules`, `.cache`); one with `/` against its path from
//! the disk's root (`Videos/raw`, `*/build`). A matching folder is still
//! listed, but nothing inside it is indexed.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

pub struct Excluder {
    names: GlobSet,
    paths: GlobSet,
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
        }
    }

    /// `rel` is the folder's path from the disk's root, `a/b/name`.
    pub fn is_excluded(&self, name: &str, rel: &str) -> bool {
        self.names.is_match(name) || self.paths.is_match(rel)
    }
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
}
