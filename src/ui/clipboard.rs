//! Copy, Cut and Paste with the desktop clipboard, so files go both ways
//! between Catalogger and Files (or any app that copies files).
//!
//! Copy/Cut keep the paths in Catalogger's own clipboard
//! (`windows::CLIPBOARD`) and put the files on the desktop clipboard too: a
//! file list (`text/uri-list`) and `x-special/gnome-copied-files`, which
//! tells Files a Cut from a Copy. The latest copy anywhere wins: while the
//! desktop clipboard is Catalogger's own, Paste takes `CLIPBOARD`;
//! otherwise it takes the files another app put there.

use super::App;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::PathBuf;
use std::rc::Rc;

const GNOME_COPIED: &str = "x-special/gnome-copied-files";
const KDE_CUT: &str = "application/x-kde-cutselection";

/// Whether `x-special/gnome-copied-files` (`cut` or `copy`, then URIs, one
/// a line) says Cut.
pub(super) fn gnome_says_cut(text: &str) -> bool {
    text.lines().next().is_some_and(|l| l.trim_matches(['\0', ' ', '\r']) == "cut")
}

/// What `x-special/gnome-copied-files` holds for `paths`.
fn gnome_copied(paths: &[PathBuf], cut: bool) -> String {
    let mut s = String::from(if cut { "cut" } else { "copy" });
    for p in paths {
        s.push('\n');
        s.push_str(&gio::File::for_path(p).uri());
    }
    s
}

/// The first bytes of the clipboard's `mime`, as text.
async fn read_start(clip: &gdk::Clipboard, mime: &str) -> Option<String> {
    let (stream, _) = clip.read_future(&[mime], glib::Priority::DEFAULT).await.ok()?;
    let bytes = stream.read_bytes_future(256, glib::Priority::DEFAULT).await.ok()?;
    let _ = stream.close_future(glib::Priority::DEFAULT).await;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl App {
    /// The desktop clipboard follows (and is) the display's.
    fn desktop_clipboard(&self) -> gdk::Clipboard {
        self.window.clipboard()
    }

    /// Paste has something: Catalogger's own files while the desktop
    /// clipboard is its own, else files another app copied.
    pub(super) fn clipboard_has_files(&self) -> bool {
        let clip = self.desktop_clipboard();
        if clip.is_local() {
            return super::windows::clipboard().is_some() && clip.formats().contains_type(gdk::FileList::static_type());
        }
        clip.formats().contains_type(gdk::FileList::static_type())
    }

    /// Puts files on the desktop clipboard, for Files and other apps.
    pub(super) fn files_to_desktop(&self, paths: &[PathBuf], cut: bool) {
        let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
        let list = gdk::FileList::from_array(&files);
        let union = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&list.to_value()),
            gdk::ContentProvider::for_bytes(GNOME_COPIED, &glib::Bytes::from_owned(gnome_copied(paths, cut).into_bytes())),
        ]);
        if let Err(e) = self.desktop_clipboard().set_content(Some(&union)) {
            eprintln!("catalogger: clipboard: {e}");
        }
    }

    /// After Catalogger's own Cut was pasted, nothing is left to paste (as
    /// in Files); what another app copied since stays.
    pub(super) fn clear_desktop_files(&self) {
        let clip = self.desktop_clipboard();
        if clip.is_local() {
            let _ = clip.set_content(None::<&gdk::ContentProvider>);
        }
    }

    /// Paste into the folder on screen.
    pub(super) fn paste_clipboard(self: &Rc<Self>, dest: crate::ops::Item) {
        let clip = self.desktop_clipboard();
        if clip.is_local() {
            if let Some((paths, cut)) = super::windows::clipboard() {
                self.drop_paths(paths, dest, cut);
            }
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let formats = clip.formats();
            let Ok(value) = clip.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await else { return };
            let Ok(list) = value.get::<gdk::FileList>() else { return };
            let files = list.files();
            let paths: Vec<PathBuf> = files.iter().filter_map(|f| f.path()).collect();
            let cut = if formats.contain_mime_type(GNOME_COPIED) {
                read_start(&clip, GNOME_COPIED).await.is_some_and(|t| gnome_says_cut(&t))
            } else if formats.contain_mime_type(KDE_CUT) {
                read_start(&clip, KDE_CUT).await.is_some_and(|t| t.starts_with('1'))
            } else {
                false
            };
            let Some(app) = weak.upgrade() else { return };
            if paths.len() < files.len() {
                app.toast("Only files on this computer can be pasted");
            }
            if paths.is_empty() {
                return;
            }
            if cut {
                // Moved: the old places are gone, so nothing is left to paste.
                let _ = clip.set_content(None::<&gdk::ContentProvider>);
            }
            app.drop_paths(paths, dest, cut);
        });
    }

    /// Paste follows the desktop clipboard.
    pub(super) fn watch_clipboard(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.desktop_clipboard().connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.update_actions();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_copied_files() {
        assert!(gnome_says_cut("cut\nfile:///a\nfile:///b"));
        assert!(gnome_says_cut("cut\r\nfile:///a\0"));
        assert!(!gnome_says_cut("copy\nfile:///a"));
        assert!(!gnome_says_cut(""));
        let paths = [PathBuf::from("/tmp/a b.txt")];
        let s = gnome_copied(&paths, true);
        assert!(gnome_says_cut(&s));
        assert_eq!(s.lines().nth(1), Some("file:///tmp/a%20b.txt"));
        assert!(!gnome_says_cut(&gnome_copied(&paths, false)));
    }
}
