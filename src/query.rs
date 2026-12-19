//! The search language, after Roost's RQL for what Catalogger has.
//!
//! Terms side by side must all match; `OR` (upper case) and parentheses are
//! explicit; a leading `-` negates. Precedence, loosest first: `OR`, AND,
//! `-`, term. Terms:
//!
//! - a word: a name, note or tag name holding it (`*` and `?` make it a
//!   pattern of the whole name); quotes keep words together;
//! - `tag:NAME` (`tag:"two words"`): has that tag;
//! - `note:TEXT`: a note holding it;
//! - `rating:4`, `rating:>=4`, `rating:<=2`: star ratings (1 to 5);
//! - `source:TEXT`: a source (where an item came from) holding it; plain
//!   words do not look in sources (nearly every address holds `com`);
//! - `is:tagged`, `is:untagged`, `is:noted`, `is:rated`, `is:unrated`,
//!   `is:sourced`, `is:unsourced`;
//! - `is:code`: source code, build output and project files
//!   (`filetype::Category::Code`, `filetype::CODE_FOLDERS`).
//!
//! Inside quotes `""` is a quote. A word with a colon that is not a field
//! is an error unless quoted (`"re:play"`), so a mistyped field never
//! searches silently for something else. `db::search` compiles the tree to
//! SQL with bound parameters only.

/// The fields a term can name, for errors and suggestions.
pub const FIELDS: &[&str] = &["tag", "note", "rating", "source", "is"];
/// What `is:` takes.
pub const FLAGS: &[&str] = &["tagged", "untagged", "noted", "rated", "unrated", "sourced", "unsourced", "code"];

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    And(Vec<Node>),
    Or(Vec<Node>),
    Not(Box<Node>),
    Term(Term),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    /// A plain word; `pattern` when it has `*` or `?` outside quotes.
    Word { text: String, pattern: bool },
    Tag(String),
    Note(String),
    /// Where it came from: a source holding the text.
    Source(String),
    /// A star rating compared with 1 to 5.
    Rating(Cmp, u8),
    Is(Flag),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmp {
    Eq,
    Ge,
    Le,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flag {
    Tagged,
    Untagged,
    Noted,
    Rated,
    Unrated,
    Sourced,
    Unsourced,
    Code,
}

/// What is wrong with a query, and where (a character offset).
#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub at: usize,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Open,
    Close,
    Or,
    Neg,
    Word { field: Option<String>, value: String, quoted: bool },
}

fn err(at: usize, message: impl Into<String>) -> ParseError {
    ParseError { at, message: message.into() }
}

/// Splits a query into tokens, each with the character offset it starts at.
fn lex(q: &str) -> Result<Vec<(usize, Tok)>, ParseError> {
    let chars: Vec<char> = q.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            out.push((i, Tok::Open));
            i += 1;
            continue;
        }
        if c == ')' {
            out.push((i, Tok::Close));
            i += 1;
            continue;
        }
        // A `-` in front of a term (not one standing alone).
        if c == '-' && chars.get(i + 1).is_some_and(|n| !n.is_whitespace() && *n != ')') {
            out.push((i, Tok::Neg));
            i += 1;
            continue;
        }
        // A word: up to a space or parenthesis outside quotes.
        let start = i;
        let mut raw = String::new();
        let mut value = String::new();
        let mut quoted = false;
        let mut any_quote = false;
        let mut field: Option<String> = None;
        while i < chars.len() {
            let c = chars[i];
            if quoted {
                if c == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        value.push('"');
                        i += 2;
                        continue;
                    }
                    quoted = false;
                } else {
                    value.push(c);
                }
                i += 1;
                continue;
            }
            if c.is_whitespace() || c == '(' || c == ')' {
                break;
            }
            if c == '"' {
                quoted = true;
                any_quote = true;
                i += 1;
                continue;
            }
            // `name:` before any quote, made of letters: a field.
            if c == ':' && field.is_none() && !any_quote && !raw.is_empty() && raw.chars().all(|c| c.is_ascii_alphabetic()) {
                let name = raw.to_ascii_lowercase();
                if !FIELDS.contains(&name.as_str()) {
                    return Err(err(start, format!("Unknown field “{raw}”. Known: {}. Put a word with a colon in quotes", FIELDS.join(", "))));
                }
                field = Some(name);
                value.clear();
                i += 1;
                continue;
            }
            raw.push(c);
            value.push(c);
            i += 1;
        }
        if quoted {
            return Err(err(start, "A quote is not closed"));
        }
        if field.is_none() && !any_quote && value == "OR" {
            out.push((start, Tok::Or));
            continue;
        }
        out.push((start, Tok::Word { field, value, quoted: any_quote }));
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    pos: usize,
    end: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|(_, t)| t)
    }

    fn at(&self) -> usize {
        self.toks.get(self.pos).map_or(self.end, |(a, _)| *a)
    }

    fn or(&mut self) -> Result<Node, ParseError> {
        let mut parts = vec![self.and()?];
        while self.peek() == Some(&Tok::Or) {
            self.pos += 1;
            if matches!(self.peek(), None | Some(Tok::Close | Tok::Or)) {
                return Err(err(self.at(), "“OR” needs something on both sides"));
            }
            parts.push(self.and()?);
        }
        Ok(if parts.len() == 1 { parts.pop().unwrap() } else { Node::Or(parts) })
    }

    fn and(&mut self) -> Result<Node, ParseError> {
        let mut parts = Vec::new();
        while let Some(t) = self.peek() {
            match t {
                Tok::Or if parts.is_empty() => return Err(err(self.at(), "“OR” needs something on both sides")),
                Tok::Or | Tok::Close => break,
                _ => parts.push(self.unary()?),
            }
        }
        match parts.len() {
            0 => Err(err(self.at(), "Something to search for is missing here")),
            1 => Ok(parts.pop().unwrap()),
            _ => Ok(Node::And(parts)),
        }
    }

    fn unary(&mut self) -> Result<Node, ParseError> {
        if self.peek() == Some(&Tok::Neg) {
            self.pos += 1;
            return Ok(Node::Not(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Node, ParseError> {
        let at = self.at();
        match self.toks.get(self.pos).map(|(_, t)| t.clone()) {
            Some(Tok::Open) => {
                self.pos += 1;
                let inner = self.or()?;
                if self.peek() != Some(&Tok::Close) {
                    return Err(err(at, "A “(” is not closed"));
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(Tok::Close) => Err(err(at, "A “)” without its “(”")),
            Some(Tok::Word { field, value, quoted }) => {
                self.pos += 1;
                term(at, field.as_deref(), value, quoted).map(Node::Term)
            }
            _ => Err(err(at, "Something to search for is missing here")),
        }
    }
}

fn term(at: usize, field: Option<&str>, value: String, quoted: bool) -> Result<Term, ParseError> {
    let empty = value.trim().is_empty();
    match field {
        None => Ok(Term::Word { pattern: !quoted && value.contains(['*', '?']), text: value }),
        Some(f) if empty => Err(err(at, format!("Type what to look for after “{f}:”"))),
        Some("tag") => Ok(Term::Tag(value)),
        Some("note") => Ok(Term::Note(value)),
        Some("source") => Ok(Term::Source(value.trim().to_string())),
        Some("rating") => {
            let v = value.trim();
            let (cmp, n) = if let Some(n) = v.strip_prefix(">=") {
                (Cmp::Ge, n)
            } else if let Some(n) = v.strip_prefix("<=") {
                (Cmp::Le, n)
            } else {
                (Cmp::Eq, v.strip_prefix('=').unwrap_or(v))
            };
            match n.trim().parse::<u8>() {
                Ok(n @ 1..=5) => Ok(Term::Rating(cmp, n)),
                _ => Err(err(at, "“rating:” takes 1 to 5, as rating:4, rating:>=4 or rating:<=2")),
            }
        }
        Some(_) => match value.to_ascii_lowercase().as_str() {
            "tagged" => Ok(Term::Is(Flag::Tagged)),
            "untagged" => Ok(Term::Is(Flag::Untagged)),
            "noted" => Ok(Term::Is(Flag::Noted)),
            "rated" => Ok(Term::Is(Flag::Rated)),
            "unrated" => Ok(Term::Is(Flag::Unrated)),
            "sourced" => Ok(Term::Is(Flag::Sourced)),
            "unsourced" => Ok(Term::Is(Flag::Unsourced)),
            "code" => Ok(Term::Is(Flag::Code)),
            _ => Err(err(at, format!("“is:” takes {}", FLAGS.join(", ")))),
        },
    }
}

/// Whether a query asks for code files, so Hide Code Files steps aside:
/// `is:code` not under `-`, or a name pattern ending in a code extension
/// (`*.py`; `setup.*` does not count).
pub fn asks_for_code(node: &Node) -> bool {
    match node {
        Node::And(v) | Node::Or(v) => v.iter().any(asks_for_code),
        Node::Not(_) => false,
        Node::Term(Term::Is(Flag::Code)) => true,
        Node::Term(Term::Word { text, pattern: true }) => text
            .rsplit_once('.')
            .is_some_and(|(_, ext)| !ext.contains(['*', '?']) && crate::filetype::is_code_ext(&ext.to_ascii_lowercase())),
        Node::Term(_) => false,
    }
}

/// The tree of a query; `None` for an empty one.
pub fn parse(q: &str) -> Result<Option<Node>, ParseError> {
    let toks = lex(q)?;
    if toks.is_empty() {
        return Ok(None);
    }
    let mut p = Parser { toks, pos: 0, end: q.chars().count() };
    let node = p.or()?;
    if p.pos < p.toks.len() {
        return Err(err(p.at(), "A “)” without its “(”"));
    }
    Ok(Some(node))
}

/// The words a note may be matched by (plain words and `note:` texts that
/// are not negated), for the snippet shown under a result.
pub fn note_words(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(n: &Node, out: &mut Vec<String>) {
        match n {
            Node::And(v) | Node::Or(v) => v.iter().for_each(|c| walk(c, out)),
            Node::Not(_) => {}
            Node::Term(Term::Word { text, pattern: false }) | Node::Term(Term::Note(text)) => out.push(text.clone()),
            Node::Term(_) => {}
        }
    }
    walk(node, &mut out);
    out
}

/// The word being typed at the end of `q` (its offset in characters and
/// its text), for suggestions: what follows the last space or `(`.
pub fn last_word(q: &str) -> (usize, String) {
    let chars: Vec<char> = q.chars().collect();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in chars.iter().enumerate() {
        match c {
            '"' => quoted = !quoted,
            c if !quoted && (c.is_whitespace() || *c == '(' || *c == ')') => start = i + 1,
            _ => {}
        }
    }
    (start, chars[start..].iter().collect())
}

/// `tag:NAME` for a search, quoted when the name has spaces, quotes or
/// parentheses (`""` for a quote inside).
pub fn tag_term(name: &str) -> String {
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '(' | ')')) {
        format!("tag:\"{}\"", name.replace('"', "\"\""))
    } else {
        format!("tag:{name}")
    }
}

/// How the tags ticked in the search bar's Tags menu are joined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// `tag:a tag:b`: items with every tag.
    All,
    /// `(tag:a OR tag:b)`: items with any of them.
    Any,
}

/// The tag part of a query, as the Tags menu shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TagView {
    /// The tags asked for, in the order written.
    pub tags: Vec<String>,
    /// How they are joined, when two or more say it.
    pub rule: Option<Rule>,
    /// False when the tags are in a shape the menu cannot show or rewrite
    /// (`tag:a OR *.jpg`, two groups, a query with a mistake).
    pub editable: bool,
}

/// The top-level pieces of a query, as written: words, groups in
/// parentheses, each with its `-` in front; `OR` is a piece of its own.
fn pieces(q: &str) -> Vec<String> {
    let chars: Vec<char> = q.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == '-' {
            i += 1;
        }
        let (mut depth, mut quoted) = (0i32, false);
        while i < chars.len() {
            let c = chars[i];
            if quoted {
                quoted = c != '"';
            } else if c == '"' {
                quoted = true;
            } else if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
                if depth <= 0 {
                    i += 1;
                    break;
                }
            } else if c.is_whitespace() && depth == 0 {
                break;
            }
            i += 1;
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

/// What a piece is to the Tags menu.
enum Piece {
    Tag(String),
    /// `(tag:a OR tag:b)`.
    AnyGroup(Vec<String>),
    Other,
}

fn piece_kind(p: &str) -> Piece {
    match parse(p) {
        Ok(Some(Node::Term(Term::Tag(t)))) => Piece::Tag(t),
        Ok(Some(Node::Or(v))) if p.starts_with('(') => {
            let tags: Vec<String> = v
                .iter()
                .map_while(|n| match n {
                    Node::Term(Term::Tag(t)) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            if tags.len() == v.len() { Piece::AnyGroup(tags) } else { Piece::Other }
        }
        _ => Piece::Other,
    }
}

/// The tags a query asks for and how they are joined.
pub fn tag_view(q: &str) -> TagView {
    let none = |editable| TagView { tags: Vec::new(), rule: None, editable };
    if parse(q).is_err() {
        return none(false);
    }
    let ps = pieces(q);
    if ps.iter().any(|p| p == "OR") {
        // Only `tag:a OR tag:b` (no parentheses) can be shown.
        return match parse(q) {
            Ok(Some(Node::Or(v))) if v.iter().all(|n| matches!(n, Node::Term(Term::Tag(_)))) => TagView {
                tags: v
                    .iter()
                    .filter_map(|n| match n {
                        Node::Term(Term::Tag(t)) => Some(t.clone()),
                        _ => None,
                    })
                    .collect(),
                rule: Some(Rule::Any),
                editable: true,
            },
            _ => none(false),
        };
    }
    let mut loose = Vec::new();
    let mut groups = Vec::new();
    for p in &ps {
        match piece_kind(p) {
            Piece::Tag(t) => loose.push(t),
            Piece::AnyGroup(g) => groups.push(g),
            Piece::Other => {}
        }
    }
    match (loose.is_empty(), groups.len()) {
        (_, 0) => TagView { rule: (loose.len() > 1).then_some(Rule::All), tags: loose, editable: true },
        (true, 1) => {
            let tags = groups.pop().unwrap_or_default();
            TagView { rule: Some(Rule::Any), tags, editable: true }
        }
        _ => none(false),
    }
}

/// `q` with its tag part (as `tag_view` reads it) replaced by `tags`
/// joined by `rule`; the other pieces stay as written, the tags where the
/// first of them was (else at the end).
pub fn with_tags(q: &str, tags: &[String], rule: Rule) -> String {
    let term = |t: &String| tag_term(t);
    let part = match (tags.len(), rule) {
        (0, _) => String::new(),
        (1, _) => term(&tags[0]),
        (_, Rule::All) => tags.iter().map(term).collect::<Vec<_>>().join(" "),
        (_, Rule::Any) => format!("({})", tags.iter().map(term).collect::<Vec<_>>().join(" OR ")),
    };
    let ps = pieces(q);
    let whole_or = ps.iter().any(|p| p == "OR");
    let mut out: Vec<String> = Vec::new();
    let mut placed = false;
    for p in ps {
        let tagged = whole_or || !matches!(piece_kind(&p), Piece::Other);
        if tagged {
            if !placed && !part.is_empty() {
                out.push(part.clone());
            }
            placed = true;
        } else {
            out.push(p);
        }
    }
    if !placed && !part.is_empty() {
        out.push(part);
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str) -> Node {
        Node::Term(Term::Word { text: t.into(), pattern: false })
    }
    fn tag(t: &str) -> Node {
        Node::Term(Term::Tag(t.into()))
    }

    #[test]
    fn grammar() {
        assert_eq!(parse("").unwrap(), None);
        assert_eq!(parse("  bali ").unwrap(), Some(w("bali")));
        assert_eq!(parse("tag:bali tag:\"summer 2024\"").unwrap(), Some(Node::And(vec![tag("bali"), tag("summer 2024")])));
        assert_eq!(parse("TAG:bali").unwrap(), Some(tag("bali")));
        assert_eq!(parse("tag:bali OR tag:lombok").unwrap(), Some(Node::Or(vec![tag("bali"), tag("lombok")])));
        // OR is looser than AND.
        assert_eq!(parse("a b OR c").unwrap(), Some(Node::Or(vec![Node::And(vec![w("a"), w("b")]), w("c")])));
        assert_eq!(
            parse("(tag:bali OR tag:lombok) tag:2024 -tag:wip").unwrap(),
            Some(Node::And(vec![Node::Or(vec![tag("bali"), tag("lombok")]), tag("2024"), Node::Not(Box::new(tag("wip")))]))
        );
        assert_eq!(parse("-(a OR b)").unwrap(), Some(Node::Not(Box::new(Node::Or(vec![w("a"), w("b")])))));
        assert_eq!(parse("is:untagged -is:noted").unwrap(), Some(Node::And(vec![Node::Term(Term::Is(Flag::Untagged)), Node::Not(Box::new(Node::Term(Term::Is(Flag::Noted))))])));
        // Lower-case "or", a lone "-", digits before a colon and quoted colons are words.
        assert_eq!(parse("rock or roll").unwrap(), Some(Node::And(vec![w("rock"), w("or"), w("roll")])));
        assert_eq!(parse("a - b").unwrap(), Some(Node::And(vec![w("a"), w("-"), w("b")])));
        assert_eq!(parse("12:30").unwrap(), Some(w("12:30")));
        assert_eq!(parse("\"re:play\"").unwrap(), Some(w("re:play")));
        assert_eq!(parse("\"say \"\"hi\"\"\"").unwrap(), Some(w("say \"hi\"")));
        assert_eq!(parse("*.mkv").unwrap(), Some(Node::Term(Term::Word { text: "*.mkv".into(), pattern: true })));
        assert_eq!(parse("\"OR\"").unwrap(), Some(w("OR")));
    }

    #[test]
    fn errors() {
        let e = |q: &str| parse(q).unwrap_err();
        assert!(e("tga:bali").message.starts_with("Unknown field “tga”"));
        assert_eq!(e("tga:bali").at, 0);
        assert_eq!(e("a \"open").message, "A quote is not closed");
        assert_eq!(e("a \"open").at, 2);
        assert_eq!(e("(a b").message, "A “(” is not closed");
        assert_eq!(e("a)").message, "A “)” without its “(”");
        assert_eq!(e("a OR").message, "“OR” needs something on both sides");
        assert_eq!(e("OR a").message, "“OR” needs something on both sides");
        assert_eq!(e("tag:").message, "Type what to look for after “tag:”");
        assert_eq!(e("is:big").message, "“is:” takes tagged, untagged, noted, rated, unrated, sourced, unsourced, code");
        assert_eq!(parse("source:https://a.example/b").unwrap(), Some(Node::Term(Term::Source("https://a.example/b".into()))));
        assert!(e("rating:6").message.starts_with("“rating:” takes 1 to 5"));
        assert!(e("rating:>x").message.starts_with("“rating:” takes 1 to 5"));
        assert_eq!(parse("rating:>=4").unwrap(), Some(Node::Term(Term::Rating(Cmp::Ge, 4))));
        assert_eq!(parse("rating:2").unwrap(), Some(Node::Term(Term::Rating(Cmp::Eq, 2))));
        assert_eq!(e("()").message, "Something to search for is missing here");
    }

    #[test]
    fn helpers() {
        let n = parse("bali -sunset note:trip tag:x *.jpg").unwrap().unwrap();
        assert_eq!(note_words(&n), vec!["bali", "trip"]);
        assert_eq!(last_word("tag:bali OR tag:lo"), (12, "tag:lo".into()));
        assert_eq!(last_word("(tag:ba"), (1, "tag:ba".into()));
        assert_eq!(last_word("tag:\"summer 20"), (0, "tag:\"summer 20".into()));
        assert_eq!(last_word("a "), (2, String::new()));
    }

    #[test]
    fn tag_part() {
        let v = |q: &str| tag_view(q);
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(v(""), TagView { tags: vec![], rule: None, editable: true });
        assert_eq!(v("*.jpg tag:a"), TagView { tags: s(&["a"]), rule: None, editable: true });
        assert_eq!(v("tag:a tag:\"b c\" note:x"), TagView { tags: s(&["a", "b c"]), rule: Some(Rule::All), editable: true });
        assert_eq!(v("(tag:a OR tag:b) -tag:wip"), TagView { tags: s(&["a", "b"]), rule: Some(Rule::Any), editable: true });
        assert_eq!(v("tag:a OR tag:b"), TagView { tags: s(&["a", "b"]), rule: Some(Rule::Any), editable: true });
        assert!(!v("tag:a OR *.jpg").editable);
        assert!(!v("(tag:a OR tag:b) tag:c").editable);
        assert!(!v("tag:\"open").editable);
        // -tag: and other groups are not the menu's.
        assert_eq!(v("-tag:a (x OR y)").tags, Vec::<String>::new());

        let w = |q: &str, t: &[&str], r| with_tags(q, &s(t), r);
        assert_eq!(w("", &["a"], Rule::All), "tag:a");
        assert_eq!(w("*.jpg", &["a", "b"], Rule::All), "*.jpg tag:a tag:b");
        assert_eq!(w("*.jpg tag:a -tag:wip", &["a", "b c"], Rule::Any), "*.jpg (tag:a OR tag:\"b c\") -tag:wip");
        assert_eq!(w("(tag:a OR tag:b) x", &["a", "b"], Rule::All), "tag:a tag:b x");
        assert_eq!(w("tag:a OR tag:b", &["b"], Rule::Any), "tag:b");
        assert_eq!(w("x tag:a", &[], Rule::All), "x");
        assert_eq!(w("tag:a", &[], Rule::All), "");
        assert_eq!(parse(&tag_term("say \"hi\" (x)")).unwrap(), Some(tag("say \"hi\" (x)")));
        // What is written back reads the same.
        assert_eq!(tag_view(&w("x", &["a", "b"], Rule::Any)).rule, Some(Rule::Any));
    }

    #[test]
    fn asks_for_code() {
        let a = |q: &str| super::asks_for_code(&parse(q).unwrap().unwrap());
        assert!(a("is:code") && a("x is:CODE") && a("*.py") && a("a OR *.RS"));
        assert!(!a("-is:code") && !a("setup.*") && !a("*.pdf") && !a("main.rs") && !a("*.p?"));
    }
}
