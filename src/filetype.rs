//! The file type filter: categories of extensions, or extensions typed in.
//! Used on listings read from the catalog (as SQL) and from the disk.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Pictures,
    Videos,
    Audio,
    Documents,
    Archives,
    /// Source code, build output and project data: not one of the filter's
    /// kinds (`CATEGORIES`), only Hide Code Files and `is:code` use it.
    Code,
}

pub const CATEGORIES: [Category; 5] = [Category::Pictures, Category::Videos, Category::Audio, Category::Documents, Category::Archives];

impl Category {
    pub fn id(self) -> &'static str {
        match self {
            Self::Pictures => "pictures",
            Self::Videos => "videos",
            Self::Audio => "audio",
            Self::Documents => "documents",
            Self::Archives => "archives",
            Self::Code => "code",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Documents => "Documents",
            Self::Archives => "Archives",
            Self::Code => "Code Files",
        }
    }

    /// Pictures and videos match what gets thumbnails (`thumbs::kind_for`),
    /// plus camera raw files.
    pub fn exts(self) -> &'static [&'static str] {
        match self {
            Self::Pictures => &[
                "jpg", "jpeg", "jpe", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif", "svg",
                "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf", "psd", "xcf",
            ],
            Self::Videos => &[
                "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "mts", "3gp", "ogv",
                "vob",
            ],
            Self::Audio => &["mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "aac", "wma", "aiff", "aif", "alac", "ape", "mka"],
            Self::Documents => &[
                "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "epub",
                "djvu",
            ],
            Self::Archives => &["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "iso", "dmg"],
            // Left out on purpose, as they are often a user's own documents:
            // html, htm, xml, txt, md, csv, log, svg, jar, exe, apk.
            Self::Code => &[
                // Source.
                "rs", "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "m", "mm", "swift", "java", "kt", "kts", "scala", "groovy",
                "go", "py", "pyi", "rb", "php", "pl", "pm", "lua", "js", "mjs", "cjs", "jsx", "ts", "tsx", "vue", "svelte",
                "dart", "ex", "exs", "erl", "hrl", "hs", "ml", "mli", "clj", "cljs", "fs", "cs", "vb", "sh", "bash", "zsh",
                "fish", "ps1", "psm1", "bat", "cmd", "asm", "s", "sql", "gradle", "cmake", "mk",
                // Build output.
                "o", "obj", "a", "lib", "so", "dylib", "dll", "pdb", "class", "pyc", "pyo", "rlib", "rmeta", "d", "wasm",
                "map",
                // Project and config data.
                "json", "jsonc", "yaml", "yml", "toml", "lock", "ini", "cfg", "editorconfig",
                // Style.
                "css", "scss", "sass", "less",
            ],
        }
    }
}

/// Folders whose contents count as code wherever they are (the folder too).
/// Not here because a user's own folder may have the name: build, dist,
/// target, out, bin, obj, lib. `.git` and other dot folders go with Show
/// Hidden Files.
pub const CODE_FOLDERS: &[&str] = &[
    "node_modules",
    "bower_components",
    "__pycache__",
    ".venv",
    "venv",
    "site-packages",
    "vendor",
    ".gradle",
    ".idea",
    ".vscode",
    "Pods",
    "DerivedData",
    ".next",
    ".nuxt",
    ".cargo",
    ".rustup",
    ".npm",
    ".cache",
];

/// Whether a lower case extension (no dot) is a code file's.
pub fn is_code_ext(ext: &str) -> bool {
    Category::Code.exts().contains(&ext)
}

/// Whether an item at `path` (`/` between names) is in a code folder, or
/// is one itself when `own` (a folder). Names compare without case.
pub fn in_code_folder(path: &str, own: bool) -> bool {
    // Search tests every match: the folders above alone unless `own`, and
    // a name's length before its letters.
    let dirs = if own { path } else { path.rsplit_once('/').map_or("", |(d, _)| d) };
    !dirs.is_empty()
        && dirs.split('/').any(|name| (3..=16).contains(&name.len()) && CODE_FOLDERS.iter().any(|f| f.len() == name.len() && f.eq_ignore_ascii_case(name)))
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum TypeFilter {
    #[default]
    All,
    Category(Category),
    /// Lower case, without the dot.
    Extensions(Vec<String>),
}

impl TypeFilter {
    /// `all`, a category id, or `ext:jpg,png`: the action's state.
    pub fn from_id(id: &str) -> Self {
        if let Some(list) = id.strip_prefix("ext:") {
            return Self::extensions(list);
        }
        CATEGORIES.iter().find(|c| c.id() == id).map_or(Self::All, |c| Self::Category(*c))
    }

    pub fn id(&self) -> String {
        match self {
            Self::All => "all".into(),
            Self::Category(c) => c.id().into(),
            Self::Extensions(e) => format!("ext:{}", e.join(",")),
        }
    }

    /// From typed text such as `.jpg, PNG cr2`; nothing usable gives `All`.
    pub fn extensions(text: &str) -> Self {
        let mut v: Vec<String> = Vec::new();
        for part in text.split([',', ' ', ';']) {
            let e: String = part
                .trim()
                .trim_start_matches("*.")
                .trim_start_matches('.')
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+'))
                .collect::<String>()
                .to_ascii_lowercase();
            if !e.is_empty() && !v.contains(&e) {
                v.push(e);
            }
        }
        if v.is_empty() { Self::All } else { Self::Extensions(v) }
    }

    pub fn is_all(&self) -> bool {
        *self == Self::All
    }

    /// What the chip and the filter button say.
    pub fn label(&self) -> String {
        match self {
            Self::All => "All Files".into(),
            Self::Category(c) => c.label().into(),
            Self::Extensions(e) => e.iter().map(|x| format!(".{x}")).collect::<Vec<_>>().join(" "),
        }
    }

    fn exts(&self) -> Vec<&str> {
        match self {
            Self::All => Vec::new(),
            Self::Category(c) => c.exts().to_vec(),
            Self::Extensions(e) => e.iter().map(String::as_str).collect(),
        }
    }

    /// Whether a file of this name passes.
    pub fn matches(&self, name: &str) -> bool {
        if self.is_all() {
            return true;
        }
        let Some((_, ext)) = name.rsplit_once('.') else { return false };
        let ext = ext.to_ascii_lowercase();
        self.exts().contains(&ext.as_str())
    }

    /// The condition on `col` (the `ext` column of entries: lowercase, after
    /// the last dot), or `None` for every file. Extensions only hold
    /// `[a-z0-9_+-]`, so they are safe as literals.
    pub fn sql(&self, col: &str) -> Option<String> {
        if self.is_all() {
            return None;
        }
        let terms: Vec<String> = self.exts().iter().map(|e| format!("'{e}'")).collect();
        Some(format!("{col} IN ({})", terms.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_match_sql() {
        let f = TypeFilter::extensions(" .JPG, *.png  cr2;; bad'quote ");
        assert_eq!(f, TypeFilter::Extensions(vec!["jpg".into(), "png".into(), "cr2".into(), "badquote".into()]));
        assert_eq!(TypeFilter::from_id(&f.id()), f);
        assert!(f.matches("IMG_1.Jpg") && !f.matches("a.jpeg") && !f.matches("jpg"));
        assert_eq!(TypeFilter::extensions(" , . "), TypeFilter::All);
        assert_eq!(TypeFilter::from_id("pictures"), TypeFilter::Category(Category::Pictures));
        assert_eq!(TypeFilter::from_id("nonsense"), TypeFilter::All);
        assert!(TypeFilter::Category(Category::Videos).matches("a.MKV"));
        assert_eq!(TypeFilter::extensions("a_b, jpg").sql("e.ext").unwrap(), "e.ext IN ('a_b', 'jpg')");
        assert!(TypeFilter::All.sql("n").is_none());
    }

    #[test]
    fn code() {
        assert!(is_code_ext("rs") && is_code_ext("json") && !is_code_ext("pdf") && !is_code_ext("html") && !is_code_ext(""));
        assert!(!CATEGORIES.contains(&Category::Code), "not one of the filter's kinds");
        assert_eq!(TypeFilter::from_id("code"), TypeFilter::All);
        assert!(in_code_folder("web/node_modules/x/readme.pdf", false));
        assert!(in_code_folder("web/NODE_MODULES", true), "the folder itself");
        assert!(!in_code_folder("web/node_modules", false), "a file of that name");
        assert!(!in_code_folder("Photos/build/a.jpg", false));
        assert!(!in_code_folder("", true));
    }
}
