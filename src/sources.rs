//! Where a file came from: read from its own extended attributes, which
//! browsers and downloaders write (`user.xdg.origin.url`, the file's own
//! address; `user.xdg.referrer.url`, the page it was linked from; Windows'
//! `Zone.Identifier` stream, seen as `user.Zone.Identifier` on NTFS through
//! ntfs-3g), and how a source is shown (`is_link`, `site_of`).

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub const ORIGIN: &str = "user.xdg.origin.url";
pub const REFERRER: &str = "user.xdg.referrer.url";
pub const ZONE: &str = "user.Zone.Identifier";
/// Longer values are cut (an address is rarely past a few hundred).
pub const MAX_LEN: usize = 2048;

/// The filesystem keeps no extended attributes (FAT, exFAT, most network
/// mounts): no need to ask it about other files.
#[derive(Debug, PartialEq, Eq)]
pub struct Unsupported;

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

/// One attribute of `path` (not following a link); `None` when it is not set.
pub fn get(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    let p = c_path(path)?;
    let n = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut buf = vec![0u8; 1024];
    loop {
        // SAFETY: both strings are NUL-terminated, the buffer is as long as said.
        let r = unsafe { libc::lgetxattr(p.as_ptr(), n.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        if r >= 0 {
            buf.truncate(r as usize);
            return Ok(Some(buf));
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::ENODATA) => return Ok(None),
            Some(libc::ERANGE) if buf.len() < 1 << 16 => buf.resize(buf.len() * 8, 0),
            _ => return Err(e),
        }
    }
}

/// The names of `path`'s attributes, each ended by a NUL (not following a
/// link).
fn list(path: &Path) -> io::Result<Vec<u8>> {
    let p = c_path(path)?;
    let mut buf = vec![0u8; 256];
    loop {
        // SAFETY: the path is NUL-terminated, the buffer is as long as said.
        let r = unsafe { libc::llistxattr(p.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        if r >= 0 {
            buf.truncate(r as usize);
            return Ok(buf);
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::ERANGE) if buf.len() < 1 << 20 => buf.resize(buf.len() * 8, 0),
            _ => return Err(e),
        }
    }
}

/// Sets one attribute of `path` (not following a link).
pub fn set(path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
    let p = c_path(path)?;
    let n = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: both strings are NUL-terminated, the value is as long as said.
    let r = unsafe { libc::lsetxattr(p.as_ptr(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

fn unsupported(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::ENOTSUP))
}

/// What a file says it came from: its origin, else the page it was linked
/// from, else Windows' `HostUrl` / `ReferrerUrl`. Only links count.
/// `Err(Unsupported)` when its filesystem keeps no attributes; other errors
/// (the file gone, no permission) read as nothing.
pub fn read(path: &Path) -> Result<Option<String>, Unsupported> {
    // One question first: most files have no attributes at all.
    let names = match list(path) {
        Ok(n) => n,
        Err(e) if unsupported(&e) => return Err(Unsupported),
        Err(_) => return Ok(None),
    };
    let has = |name: &str| names.split(|b| *b == 0).any(|n| n == name.as_bytes());
    if ![ORIGIN, REFERRER, ZONE].iter().any(|n| has(n)) {
        return Ok(None);
    }
    for name in [ORIGIN, REFERRER] {
        match get(path, name) {
            Ok(Some(v)) => {
                if let Some(url) = take(&String::from_utf8_lossy(&v)) {
                    return Ok(Some(url));
                }
            }
            Ok(None) => {}
            Err(e) if unsupported(&e) => return Err(Unsupported),
            Err(_) => return Ok(None),
        }
    }
    Ok(match get(path, ZONE) {
        Ok(Some(v)) => zone_identifier(&String::from_utf8_lossy(&v)),
        _ => None,
    })
}

/// The address in a `Zone.Identifier` stream: `HostUrl=`, else `ReferrerUrl=`.
pub fn zone_identifier(text: &str) -> Option<String> {
    let field = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim().eq_ignore_ascii_case(key)).then(|| take(v)).flatten()
        })
    };
    field("HostUrl").or_else(|| field("ReferrerUrl"))
}

/// A value from an attribute as a source: trimmed, a link, cut at `MAX_LEN`.
fn take(v: &str) -> Option<String> {
    let v = v.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    is_link(v).then(|| v.chars().take(MAX_LEN).collect())
}

/// Copies the attributes that say where a file came from, where the target
/// keeps them (best effort: nothing is said when it cannot).
pub fn copy_attrs(from: &Path, to: &Path) {
    for name in [ORIGIN, REFERRER] {
        if let Ok(Some(v)) = get(from, name) {
            let _ = set(to, name, &v);
        }
    }
}

/// Opened as a link: `http://` or `https://` (any case) and no spaces, as
/// Roost.
pub fn is_link(s: &str) -> bool {
    let lower = s.get(..8).map(str::to_ascii_lowercase).unwrap_or_default();
    let rest = if lower.starts_with("https://") {
        &s[8..]
    } else if lower.starts_with("http://") {
        &s[7..]
    } else {
        return false;
    };
    !rest.is_empty() && !s.chars().any(char::is_whitespace)
}

/// What a list shows for a source: the site of a link (`example.com`, no
/// `www.`), or the text itself, on one line.
pub fn short(s: &str) -> String {
    if is_link(s)
        && let Some(site) = site_of(s)
    {
        return site;
    }
    s.lines().next().unwrap_or_default().to_string()
}

/// The host of a link, lowercase, without `www.`, a user or a port.
pub fn site_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if host.starts_with('[') { host.split_inclusive(']').next()? } else { host.split(':').next()? };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").map(str::to_string).unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_sites() {
        assert!(is_link("https://example.com/a"));
        assert!(is_link("HTTP://Example.com"));
        assert!(!is_link("https://"));
        assert!(!is_link("example.com/a"));
        assert!(!is_link("ftp://example.com/a"));
        assert!(!is_link("https://example.com/a b"));
        assert!(!is_link("Budi's phone"));
        assert_eq!(site_of("https://www.Pinterest.com/pin/1?x=y").as_deref(), Some("pinterest.com"));
        assert_eq!(site_of("http://user:pw@host.example:8080/a").as_deref(), Some("host.example"));
        assert_eq!(site_of("https://[::1]:80/").as_deref(), Some("[::1]"));
        assert_eq!(short("https://www.youtube.com/watch?v=1"), "youtube.com");
        assert_eq!(short("Bought at the shop\nsecond line"), "Bought at the shop");
    }

    #[test]
    fn zone_identifier_lines() {
        let z = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.com/page\r\nHostUrl=https://cdn.example.com/f.zip\r\n";
        assert_eq!(zone_identifier(z).as_deref(), Some("https://cdn.example.com/f.zip"));
        let z = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\nReferrerUrl=https://example.com/page\r\n";
        assert_eq!(zone_identifier(z).as_deref(), Some("https://example.com/page"));
        assert_eq!(zone_identifier("[ZoneTransfer]\nZoneId=3\n"), None);
    }

    /// A temporary folder whose filesystem keeps user attributes (the build
    /// folder; `/tmp` may be a tmpfs without them), or `None` to skip.
    pub fn xattr_dir() -> Option<tempfile::TempDir> {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&base).ok()?;
        let d = tempfile::tempdir_in(&base).ok()?;
        let f = d.path().join(".probe");
        std::fs::write(&f, b"").ok()?;
        match set(&f, ORIGIN, b"https://example.com/") {
            Ok(()) => Some(d),
            Err(e) => {
                eprintln!("skipped: no user attributes here ({e})");
                None
            }
        }
    }

    #[test]
    fn read_order_and_copy() {
        let Some(d) = xattr_dir() else { return };
        let a = d.path().join("a.jpg");
        std::fs::write(&a, b"x").unwrap();
        assert_eq!(read(&a), Ok(None));
        set(&a, REFERRER, b"https://example.com/page").unwrap();
        assert_eq!(read(&a).unwrap().as_deref(), Some("https://example.com/page"));
        set(&a, ORIGIN, b"https://cdn.example.com/a.jpg\0").unwrap();
        assert_eq!(read(&a).unwrap().as_deref(), Some("https://cdn.example.com/a.jpg"));
        // Not a link: the next one is taken.
        set(&a, ORIGIN, b"blob:https://example.com/1").unwrap();
        assert_eq!(read(&a).unwrap().as_deref(), Some("https://example.com/page"));
        let b = d.path().join("b.jpg");
        std::fs::write(&b, b"x").unwrap();
        copy_attrs(&a, &b);
        assert_eq!(get(&b, REFERRER).unwrap().as_deref(), Some(&b"https://example.com/page"[..]));
        // A long value is cut.
        let long = format!("https://example.com/{}", "a".repeat(3000));
        set(&b, ORIGIN, long.as_bytes()).unwrap();
        assert_eq!(read(&b).unwrap().unwrap().chars().count(), MAX_LEN);
        assert_eq!(read(&d.path().join("gone")), Ok(None));
    }
}
