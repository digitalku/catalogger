//! The file type filter: categories of extensions, or extensions typed in.
//! Used on listings read from the catalog (as SQL) and from the disk.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Pictures,
    Videos,
    Audio,
    Documents,
    Archives,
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
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Documents => "Documents",
            Self::Archives => "Archives",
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
        }
    }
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

    /// The condition on `col` (a file name column), or `None` for every file.
    /// Extensions only hold `[a-z0-9_+-]`, so they are safe as literals.
    pub fn sql(&self, col: &str) -> Option<String> {
        if self.is_all() {
            return None;
        }
        let terms: Vec<String> =
            self.exts().iter().map(|e| format!("lower({col}) LIKE '%.{}' ESCAPE '\\'", e.replace('_', "\\_"))).collect();
        Some(format!("({})", terms.join(" OR ")))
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
        assert_eq!(TypeFilter::extensions("a_b").sql("n").unwrap(), "(lower(n) LIKE '%.a\\_b' ESCAPE '\\')");
        assert!(TypeFilter::All.sql("n").is_none());
    }
}
