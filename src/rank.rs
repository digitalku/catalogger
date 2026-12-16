//! How well an item matches the plain words of a search, for the order of
//! search results (`db::search`): best first.
//!
//! | Rank | What | `pajak kos` finds |
//! | --- | --- | --- |
//! | 1 | A folder named exactly the words | `Pajak Kos/` |
//! | 2 | A file named exactly the words (extension or not) | `pajak kos.pdf` |
//! | 3 | Named exactly the words left, the others whole words of folders above | `Pajak/Kos/`, `Pajak/kos.pdf` |
//! | 4 | The name starts with the words | `Pajak Kos 2024/`, `pajak_kos_01.jpg` |
//! | 5 | Every word as a whole word in the name | `bukti-pajak-kos.jpg` |
//! | 6 | The words inside other words | `pajakkos.txt` |
//! | 7 | Other matches with words in folders above | `Pajak/Kos/bukti kos.jpg` |
//! | 8 | Not in the name (a tag or a note matched) | |
//!
//! Names are split into words at anything not a letter or digit, between
//! letters and digits and where case turns upper (`MyWallpaper`,
//! `HDWallpaper`); case is ignored. A word with `s` or `es` after it counts
//! as the word for ranks 3 to 5. Several words: ranks 1 and 2 need them in
//! that order, rank 5 in any order. A word may be in a folder above the
//! item (its path on the disk, not the disk's name): ranks 3 and 7. `OR`
//! takes its best side, words beside each other the worst. Patterns
//! (`*.jpg`), fields and `-` words do not rank; a query with nothing to
//! rank by has no `Ranker`.

use crate::query::{Node, Term};

/// The best rank: what is listed before the divider.
pub const BEST: u8 = 3;
/// Named exactly the words left, the others in folders above.
const IN_FOLDER: u8 = 3;
/// Some words only in folders above, otherwise.
const ABOVE: u8 = 7;
/// Not in the name at all.
pub const NOT_IN_NAME: u8 = 8;

#[derive(Debug)]
enum Part {
    /// Words beside each other: their words, and their texts as typed
    /// (lower case) for rank 5.
    Words { words: Vec<String>, texts: Vec<String> },
    /// All of them must match: the worst rank counts.
    All(Vec<Part>),
    /// Any of them (`OR`): the best rank counts.
    Any(Vec<Part>),
}

#[derive(Debug)]
pub struct Ranker(Part);

impl Ranker {
    /// The ranker of a query tree; `None` when it has no plain words.
    pub fn new(node: &Node) -> Option<Ranker> {
        part(node).map(Ranker)
    }

    /// Every word is one character: ranking every match would read most
    /// of the catalog (0.7 s for `a` on 1.8 million names).
    pub fn single_letters(&self) -> bool {
        fn short(p: &Part) -> bool {
            match p {
                Part::Words { texts, .. } => texts.iter().all(|t| t.chars().count() < 2),
                Part::All(v) | Part::Any(v) => v.iter().all(short),
            }
        }
        short(&self.0)
    }

    /// The rank (1 to 8) of an item; `folder` for folders (rank 1 rather
    /// than 2, and no extension); `path` its path on the disk, for the
    /// folders above it. Called for every match of a search, so it
    /// allocates only the list of the name's words.
    pub fn rank(&self, name: &str, folder: bool, path: &str) -> u8 {
        let mut full: Vec<(usize, &str)> = Vec::with_capacity(8);
        split(name, |at, w| full.push((at, w)));
        // A file's words before its extension's dot (not a leading one).
        let stem = match name.rfind('.') {
            Some(dot) if !folder && dot > 0 => Some(full.iter().take_while(|(at, _)| *at < dot).count()),
            _ => None,
        };
        let full: Vec<&str> = full.into_iter().map(|(_, w)| w).collect();
        let dirs = path.rfind('/').map_or("", |i| &path[..i]);
        rank_part(&self.0, &Name { full: &full, stem: stem.map(|n| &full[..n]), name, folder, dirs })
    }
}

fn part(node: &Node) -> Option<Part> {
    match node {
        Node::Term(Term::Word { text, pattern: false }) => Some(Part::Words { words: words(text), texts: vec![text.to_lowercase()] }),
        Node::Term(_) | Node::Not(_) => None,
        Node::Or(v) => {
            let parts: Vec<Part> = v.iter().filter_map(part).collect();
            // A side with nothing to rank by matches by other means: the
            // ranks of the others say nothing about those items.
            if parts.is_empty() || parts.len() < v.len() { None } else { Some(Part::Any(parts)) }
        }
        Node::And(v) => {
            // Words side by side make one phrase, in their order.
            let (mut words_, mut texts) = (Vec::new(), Vec::new());
            let mut parts = Vec::new();
            for n in v {
                match n {
                    Node::Term(Term::Word { text, pattern: false }) => {
                        words_.extend(words(text));
                        texts.push(text.to_lowercase());
                    }
                    n => parts.extend(part(n)),
                }
            }
            if !texts.is_empty() {
                parts.insert(0, Part::Words { words: words_, texts });
            }
            match parts.len() {
                0 => None,
                1 => parts.pop(),
                _ => Some(Part::All(parts)),
            }
        }
    }
}

struct Name<'a> {
    /// The words of the whole name, as in the name.
    full: &'a [&'a str],
    /// The words of a file's name before its extension.
    stem: Option<&'a [&'a str]>,
    name: &'a str,
    folder: bool,
    /// The folders above it (`Dokumen/Pajak`), empty at the top of a disk.
    dirs: &'a str,
}

fn rank_part(p: &Part, n: &Name) -> u8 {
    match p {
        Part::All(v) => v.iter().map(|p| rank_part(p, n)).max().unwrap_or(NOT_IN_NAME),
        Part::Any(v) => v.iter().map(|p| rank_part(p, n)).min().unwrap_or(NOT_IN_NAME),
        Part::Words { words, texts } => {
            if let Some(r) = in_name(words, texts, n) {
                return r;
            }
            // Some words not in the name: in the folders above?
            let (inside, above): (Vec<&String>, Vec<&String>) = texts.iter().partition(|t| contains_lower(n.name, t));
            if inside.is_empty() || !above.iter().all(|t| contains_lower(n.dirs, t)) {
                return NOT_IN_NAME;
            }
            let rest: Vec<String> = inside.iter().flat_map(|t| self::words(t)).collect();
            let dir_words = self::words(n.dirs);
            let whole = above.iter().all(|t| self::words(t).iter().all(|w| dir_words.iter().any(|d| same_word(d, w))));
            if whole && !rest.is_empty() && (exact(n.full, &rest) || n.stem.is_some_and(|s| exact(s, &rest))) { IN_FOLDER } else { ABOVE }
        }
    }
}

/// `ws` are the words `words`, in that order.
fn exact(ws: &[&str], words: &[String]) -> bool {
    ws.len() == words.len() && ws.iter().zip(words).all(|(a, w)| eq_lower(a, w))
}

/// The rank of a name holding every typed word (1, 2, 4, 5 or 6).
fn in_name(words: &[String], texts: &[String], n: &Name) -> Option<u8> {
    if !words.is_empty() {
        if exact(n.full, words) || n.stem.is_some_and(|s| exact(s, words)) {
            return Some(if n.folder { 1 } else { 2 });
        }
        if n.full.len() >= words.len() && n.full.iter().zip(words).all(|(a, w)| same_word(a, w)) {
            return Some(4);
        }
        if words.iter().all(|w| n.full.iter().any(|a| same_word(a, w))) {
            return Some(5);
        }
    }
    texts.iter().all(|t| contains_lower(n.name, t)).then_some(6)
}

/// The plain words of a query not under `-`, lower case, as typed: what
/// search results mark in names and locations.
pub fn marked_words(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(n: &Node, out: &mut Vec<String>) {
        match n {
            Node::Term(Term::Word { text, pattern: false }) => out.push(text.to_lowercase()),
            Node::Term(_) | Node::Not(_) => {}
            Node::And(v) | Node::Or(v) => v.iter().for_each(|n| walk(n, out)),
        }
    }
    walk(node, &mut out);
    out
}

/// Where `words` (lower case) are in `text`, case ignored: byte ranges in
/// `text`, in order, joined where they touch.
pub fn mark_ranges(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    // Lower case char by char; each byte of it knows its char in `text`.
    let mut low = String::with_capacity(text.len());
    let mut from: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            from.extend(std::iter::repeat_n((i, i + c.len_utf8()), l.len_utf8()));
            low.push(l);
        }
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    for w in words.iter().filter(|w| !w.is_empty()) {
        let mut start = 0;
        while let Some(p) = low[start..].find(w.as_str()) {
            let (a, b) = (start + p, start + p + w.len());
            out.push((from[a].0, from[b - 1].1));
            start = b;
        }
    }
    out.sort();
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match joined.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    joined
}

/// `word` in lower case is `w` (lower case already).
fn eq_lower(word: &str, w: &str) -> bool {
    word.chars().flat_map(char::to_lowercase).eq(w.chars())
}

/// `word` in lower case is `w`, or `w` with `s` or `es` after it.
fn same_word(word: &str, w: &str) -> bool {
    let mut it = word.chars().flat_map(char::to_lowercase);
    if !w.chars().all(|c| it.next() == Some(c)) {
        return false;
    }
    matches!((it.next(), it.next(), it.next()), (None, _, _) | (Some('s'), None, _) | (Some('e'), Some('s'), None))
}

/// `name` in lower case holds `t` (lower case already).
fn contains_lower(name: &str, t: &str) -> bool {
    if name.is_ascii() && t.is_ascii() {
        let t = t.as_bytes();
        t.is_empty() || name.as_bytes().windows(t.len()).any(|w| w.eq_ignore_ascii_case(t))
    } else {
        name.to_lowercase().contains(t)
    }
}

/// Calls `f` with each word of `s` and where it starts (bytes), as in `s`.
fn split<'a>(s: &'a str, mut f: impl FnMut(usize, &'a str)) {
    let mut start: Option<usize> = None;
    let mut prev = ' ';
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !c.is_alphanumeric() {
            if let Some(st) = start.take() {
                f(st, &s[st..i]);
            }
        } else if let Some(st) = start {
            let next_lower = chars.peek().is_some_and(|(_, n)| n.is_lowercase());
            let turn = (prev.is_alphabetic() && c.is_numeric())
                || (prev.is_numeric() && c.is_alphabetic())
                || (prev.is_lowercase() && c.is_uppercase())
                || (prev.is_uppercase() && c.is_uppercase() && next_lower);
            if turn {
                f(st, &s[st..i]);
                start = Some(i);
            }
        } else {
            start = Some(i);
        }
        prev = c;
    }
    if let Some(st) = start {
        f(st, &s[st..]);
    }
}

/// The words of a name, lower case.
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    split(s, |_, w| out.push(w.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(q: &str) -> Ranker {
        Ranker::new(&crate::query::parse(q).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn marks() {
        let w = |q: &str| marked_words(&crate::query::parse(q).unwrap().unwrap());
        assert_eq!(w("Pajak kos -arsip tag:x *.pdf"), ["pajak", "kos"]);
        let m = |t: &str, q: &str| mark_ranges(t, &w(q)).into_iter().map(|(a, b)| t[a..b].to_string()).collect::<Vec<_>>();
        assert_eq!(m("Bukti Bayar KOS kos.jpg", "kos"), ["KOS", "kos"]);
        assert_eq!(m("pajakkos.txt", "pajak kos"), ["pajakkos"]);
        assert_eq!(m("Ücretli Öde.txt", "öde"), ["Öde"]);
        assert!(m("holiday", "kos").is_empty());
    }

    #[test]
    fn splitting() {
        assert_eq!(words("Anime_Wallpaper (2).jpg"), ["anime", "wallpaper", "2", "jpg"]);
        assert_eq!(words("MyWallpaper4K"), ["my", "wallpaper", "4", "k"]);
        assert_eq!(words("HDWallpaper"), ["hd", "wallpaper"]);
        assert_eq!(words("hd-wallpaper.png"), ["hd", "wallpaper", "png"]);
        assert!(words("--").is_empty());
    }

    #[test]
    fn one_word() {
        let q = r("wallpaper");
        let k = |n: &str, f: bool| q.rank(n, f, n);
        assert_eq!(k("Wallpaper", true), 1);
        assert_eq!(k("WALLPAPER", true), 1);
        assert_eq!(k("wallpaper.jpg", false), 2);
        assert_eq!(k("Wallpaper", false), 2);
        assert_eq!(k("Wallpapers", true), 4);
        assert_eq!(k("Wallpaper Pack", true), 4);
        assert_eq!(k("wallpaper_01.jpg", false), 4);
        assert_eq!(k("Anime Wallpaper", true), 5);
        assert_eq!(k("hd-wallpaper-4k.png", false), 5);
        assert_eq!(k("HDWallpaper.png", false), 5);
        assert_eq!(k("mywallpaper.jpg", false), 6);
        assert_eq!(k("wallpapered.txt", false), 6);
        assert_eq!(k("holiday.jpg", false), 8);
        // A word only in a folder above, nothing in the name: a tag or note matched.
        assert_eq!(q.rank("holiday.jpg", false, "Wallpaper/holiday.jpg"), 8);
    }

    #[test]
    fn several_words() {
        let q = r("anime wallpaper");
        let k = |n: &str, f: bool| q.rank(n, f, n);
        assert_eq!(k("Anime Wallpaper", true), 1);
        assert_eq!(k("Anime_Wallpaper.jpg", false), 2);
        assert_eq!(k("anime-wallpaper-01.jpg", false), 4);
        assert_eq!(k("Wallpaper Anime", true), 5);
        assert_eq!(k("best animewallpaper.jpg", false), 6);
        assert_eq!(k("anime.jpg", false), 8);
        // Quotes keep them together; the rank is the same.
        assert_eq!(r("\"anime wallpaper\"").rank("Anime Wallpaper", true, "Anime Wallpaper"), 1);
    }

    #[test]
    fn folders_above() {
        let q = r("pajak kos");
        assert_eq!(q.rank("Kos", true, "Dokumen/Pajak/Kos"), 3);
        assert_eq!(q.rank("kos.pdf", false, "Pajak/kos.pdf"), 3);
        // Whole words of a folder, any folder above, either order typed.
        assert_eq!(q.rank("Kos", true, "Pajak 2024/x/Kos"), 3);
        assert_eq!(r("kos pajak").rank("Kos", true, "Pajak/Kos"), 3);
        // The words left not the whole name, or inside a folder's word: 7.
        assert_eq!(q.rank("bukti kos.jpg", false, "Pajak/Kos/bukti kos.jpg"), 7);
        assert_eq!(q.rank("kost.txt", false, "Pajakku/kost.txt"), 7);
        assert_eq!(q.rank("Kos", true, "Pajakku/Kos"), 7);
        // Words in the name still come first.
        assert_eq!(q.rank("pajak kos.pdf", false, "Pajak/pajak kos.pdf"), 2);
        assert_eq!(q.rank("Pajak Kos 2024", true, "Arsip/Pajak Kos 2024"), 4);
        // Not above it: the disk's name is not a folder, nor the item itself.
        assert_eq!(q.rank("Kos", true, "Kos"), 8);
        assert_eq!(q.rank("kos.txt", false, "Arsip/kos.txt"), 8);
    }

    #[test]
    fn other_terms() {
        // Fields and negated words narrow only.
        let q = r("wallpaper tag:keep -old");
        assert_eq!(q.rank("Wallpaper", true, "Wallpaper"), 1);
        // OR: the best side.
        let q = r("cat OR wallpaper");
        assert_eq!(q.rank("wallpaper.png", false, "wallpaper.png"), 2);
        assert_eq!(q.rank("my cat.png", false, "my cat.png"), 5);
        // Nothing to rank by.
        for q in ["tag:keep", "*.jpg", "-wallpaper", "cat OR tag:keep"] {
            assert!(Ranker::new(&crate::query::parse(q).unwrap().unwrap()).is_none(), "{q}");
        }
        // A word in parentheses beside another: the worst of the two.
        let q = r("anime (wallpaper OR background)");
        assert_eq!(q.rank("anime", false, "anime"), 8);
        assert_eq!(q.rank("Anime Background.png", false, "Anime Background.png"), 5);
    }
}
