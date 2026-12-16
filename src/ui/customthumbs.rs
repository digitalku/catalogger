//! Custom thumbnails, as Roost has them: a picture somebody gives items
//! (from the clipboard or a file) becomes their thumbnail, kept in the
//! catalog's `thumbs/` like any other and marked (`entries.thumb_custom`),
//! so nothing draws over it. Works with the disk away; nothing is written to
//! the disk itself. Folders can have one too.

use super::App;
use super::browser::{Row, row_of};
use crate::db;
use crate::thumbs::{self, Thumb};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::rc::Rc;

impl App {
    pub(super) fn setup_custom_thumbs(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<App>)| {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    f(&app);
                }
            });
            self.window.add_action(&a);
        };
        add("thumb-from-clipboard", |app| app.thumb_from_clipboard());
        add("thumb-from-file", |app| app.thumb_from_file());
        add("thumb-remove", |app| app.remove_custom_thumbs());
    }

    /// Whether the clipboard holds a picture or files (read only when used).
    pub(super) fn clipboard_may_hold_picture(&self) -> bool {
        let f = self.window.clipboard().formats();
        f.contains_type(gdk::Texture::static_type()) || f.contains_type(gdk::FileList::static_type())
    }

    /// The selected catalog entries (a picture is kept on an entry's id).
    fn thumb_targets(&self) -> Vec<Row> {
        let rows: Vec<Row> = self.selected_rows().into_iter().filter(|r| r.id.is_some() && !r.is_catalog()).collect();
        if rows.is_empty() {
            self.toast("Only items in the catalog can have a custom thumbnail");
        }
        rows
    }

    fn thumb_from_clipboard(self: &Rc<Self>) {
        let rows = self.thumb_targets();
        if rows.is_empty() {
            return;
        }
        let clip = self.window.clipboard();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            // A picture copied in a browser or an editor.
            if clip.formats().contains_type(gdk::Texture::static_type())
                && let Ok(Some(tex)) = clip.read_texture_future().await
            {
                let png = tex.save_to_png_bytes();
                let size = app.thumb_size();
                app.set_custom_thumb(rows, move || thumbs::from_bytes(&png, size));
                return;
            }
            // A picture file copied in Files.
            let path = clip
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await
                .ok()
                .and_then(|v| v.get::<gdk::FileList>().ok())
                .and_then(|l| l.files().first().and_then(|f| f.path()));
            let size = app.thumb_size();
            match path {
                Some(p) => app.set_custom_thumb(rows, move || thumbs::from_picture_file(&p, size)),
                None => app.toast("Nothing on the clipboard can be a thumbnail: copy a picture"),
            }
        });
    }

    fn thumb_from_file(self: &Rc<Self>) {
        let rows = self.thumb_targets();
        if rows.is_empty() {
            return;
        }
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Pictures"));
        filter.add_mime_type("image/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder().title("Choose a Picture").accept_label("Set Thumbnail").filters(&filters).default_filter(&filter).modal(true).build();
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let Ok(file) = dialog.open_future(Some(&window)).await else { return };
            let (Some(app), Some(path)) = (weak.upgrade(), file.path()) else { return };
            let size = app.thumb_size();
            app.set_custom_thumb(rows, move || thumbs::from_picture_file(&path, size));
        });
    }

    /// Draws the picture `make` gives on a worker, then makes it the
    /// thumbnail of `rows`.
    pub(super) fn set_custom_thumb(self: &Rc<Self>, rows: Vec<Row>, make: impl FnOnce() -> Option<Thumb> + Send + 'static) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let thumb = gio::spawn_blocking(make).await.ok().flatten();
            let Some(app) = weak.upgrade() else { return };
            let Some(thumb) = thumb else {
                app.toast("That is not a picture Catalogger can read");
                return;
            };
            let Some(dir) = app.catalog_dir() else { return };
            let mut done = Vec::new();
            let mut failed = None;
            {
                let st = app.state.borrow();
                let Some(cat) = &st.catalog else { return };
                for r in &rows {
                    let Some(id) = r.id else { continue };
                    let r = dir.write_thumb(r.volume_id, id, thumb.png, &thumb.data).map_err(|e| e.to_string()).and_then(|kind| {
                        db::set_custom_thumb(&cat.conn, id, Some(kind)).map_err(|e| e.to_string())?;
                        Ok(kind)
                    });
                    match r {
                        Ok(kind) => done.push((id, kind)),
                        Err(e) => failed = Some(e),
                    }
                }
            }
            if let Some(e) = failed {
                app.toast(&format!("Could not set the thumbnail: {e}"));
            }
            app.show_new_thumbs(&done, true);
            if done.len() > 1 {
                app.toast(&format!("Thumbnail set on {} items", super::sidebar::group_digits(done.len() as i64)));
            }
        });
    }

    /// Takes the custom thumbnail off the selected items; their own is made
    /// again (now if their disk is attached).
    fn remove_custom_thumbs(self: &Rc<Self>) {
        let rows: Vec<Row> = self.selected_rows().into_iter().filter(|r| r.custom_thumb && r.id.is_some()).collect();
        let Some(dir) = self.catalog_dir() else { return };
        let mut done = Vec::new();
        {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            for r in &rows {
                let Some(id) = r.id else { continue };
                dir.remove_thumb(r.volume_id, id);
                if db::set_custom_thumb(&cat.conn, id, None).is_ok() {
                    done.push((id, 0));
                }
            }
        }
        self.show_new_thumbs(&done, false);
        let fresh: Vec<Row> = rows
            .into_iter()
            .map(|mut r| {
                r.has_thumb = 0;
                r.custom_thumb = false;
                r
            })
            .collect();
        self.start_folder_thumbs(&fresh, usize::MAX);
    }

    /// Redraws the listed rows of entries whose thumbnail changed (`kind`:
    /// the new `has_thumb`), and the inspector.
    fn show_new_thumbs(self: &Rc<Self>, changed: &[(i64, i64)], custom: bool) {
        {
            let mut st = self.state.borrow_mut();
            for (id, _) in changed {
                st.thumbs.remove(id);
                st.thumbs_loading.remove(id);
            }
        }
        for &(id, kind) in changed {
            let Some(pos) = self.state.borrow().positions.get(&id).copied() else { continue };
            let Some(mut row) = self.br.store.item(pos).as_ref().and_then(row_of) else { continue };
            if row.id != Some(id) {
                continue;
            }
            row.has_thumb = kind;
            row.custom_thumb = custom;
            let selected = self.br.selection.is_selected(pos);
            self.br.store.splice(pos, 1, &[glib::BoxedAnyObject::new(row)]);
            if selected {
                self.br.selection.select_item(pos, false);
            }
        }
        let ids: Vec<i64> = changed.iter().map(|(id, _)| *id).collect();
        self.covers_with(&ids);
        self.refresh_inspector();
    }
}
