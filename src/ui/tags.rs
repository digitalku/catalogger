//! Tags: coloured labels on files and folders, kept in the catalog. The
//! inspector sets them (`inspector.rs`); the sidebar lists them, and a
//! click lists what carries one (a `tag:` search).

use super::browser::{Row, row_of};
use super::{App, Mode};
use crate::db;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

/// Coloured dots for a row's tags, filled into `dots`.
/// Tag dots drawn in a row before "+N".
const MAX_DOTS: usize = 5;

pub fn fill_dots(app: &App, dots: &gtk::Box, row: &Row) {
    while let Some(c) = dots.first_child() {
        dots.remove(&c);
    }
    let st = app.state.borrow();
    // Five dots at most, then "+N"; the tooltip names every tag.
    let mut names = Vec::new();
    let known: Vec<&db::Tag> = row.tags.iter().filter_map(|id| st.tag_list.iter().find(|t| t.id == *id)).collect();
    for t in known.iter().take(MAX_DOTS) {
        dots.append(&dot(&t.color));
    }
    if known.len() > MAX_DOTS {
        dots.append(&gtk::Label::builder().label(format!("+{}", known.len() - MAX_DOTS)).css_classes(["dim-label", "caption"]).build());
    }
    names.extend(known.iter().map(|t| t.name.clone()));
    if row.dupes {
        dots.append(&gtk::Image::builder().icon_name("edit-copy-symbolic").pixel_size(12).css_classes(["dim-label"]).build());
        names.push("Has identical copies".into());
    }
    if let Some(n) = &row.note {
        dots.append(&gtk::Image::builder().icon_name("document-edit-symbolic").pixel_size(12).css_classes(["dim-label"]).build());
        names.push(format!("Note: {}", super::browser::first_line(n)));
    }
    dots.set_visible(!names.is_empty());
    dots.set_tooltip_text(Some(&names.join(", ")));
}

pub fn dot(color: &str) -> gtk::Widget {
    gtk::Box::builder().css_classes(["tag-dot", &format!("tag-{color}")]).valign(gtk::Align::Center).build().upcast()
}

pub use crate::query::tag_term;

impl App {
    /// Re-reads the tags: the sidebar's Tags row counts them, and the Tags
    /// page lists them when it is shown.
    pub fn refresh_tags(self: &Rc<Self>) {
        let tags = {
            let st = self.state.borrow();
            match &st.catalog {
                Some(c) => db::tags(&c.conn).unwrap_or_default(),
                None => Vec::new(),
            }
        };
        self.side.tags_count.set_text(&if tags.is_empty() { String::new() } else { super::sidebar::group_digits(tags.len() as i64) });
        self.state.borrow_mut().tag_list = tags;
        if self.state.borrow().mode == Mode::Tags {
            self.fill_tags_page();
        }
        self.refresh_ratings();
        // A renamed, recoloured or deleted tag shows there too.
        self.refresh_inspector();
        self.update_tag_button();
        if self.br.tag_pick.popover.is_visible() {
            self.fill_tag_pick();
        }
    }

    pub(super) fn setup_tags(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.side.tags_row_list.connect_row_activated(move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            if app.state.borrow().mode != Mode::Tags {
                app.open_tags_page();
            }
            app.split.set_show_content(true);
        });
    }

    pub fn show_tag(self: &Rc<Self>, name: &str) {
        self.br.search_bar.set_search_mode(true);
        self.br.search_scope.set_selected(0);
        self.br.search_entry.set_text(&tag_term(name));
        self.run_search();
    }

    /// The tags, notes and identical-copy marks of rows (see `fill_marks`).
    pub fn fill_row_tags(&self, rows: &mut [Row]) {
        let st = self.state.borrow();
        let Some(cat) = &st.catalog else { return };
        fill_marks(&cat.conn, rows);
    }

    /// Redraws the selected rows after their tags changed, keeping the selection.
    /// Redraws the rows of these entries that are listed (their note or
    /// tags changed), keeping each one's selection.
    pub(super) fn redraw_rows(&self, ids: &[i64]) {
        let positions: Vec<u32> = {
            let st = self.state.borrow();
            ids.iter().filter_map(|id| st.positions.get(id).copied()).collect()
        };
        let mut rows: Vec<(u32, Row)> = positions.iter().filter_map(|&p| Some((p, self.br.store.item(p).as_ref().and_then(row_of)?))).collect();
        let mut fresh: Vec<Row> = rows.iter().map(|(_, r)| r.clone()).collect();
        self.fill_row_tags(&mut fresh);
        for ((p, r), f) in rows.iter_mut().zip(fresh) {
            r.tags = f.tags;
            r.note = f.note;
            r.rating = f.rating;
            r.source = f.source;
            r.source_from_file = f.source_from_file;
            let selected = self.br.selection.is_selected(*p);
            self.br.store.splice(*p, 1, &[glib::BoxedAnyObject::new(r.clone())]);
            if selected {
                self.br.selection.select_item(*p, false);
            }
        }
    }

    pub(super) fn redraw_selected_tags(&self) {
        let bs = self.br.selection.selection();
        let positions: Vec<u32> = (0..bs.size()).map(|i| bs.nth(i as u32)).collect();
        let mut rows: Vec<(u32, Row)> = positions.iter().filter_map(|&p| Some((p, self.br.store.item(p).as_ref().and_then(row_of)?))).collect();
        let mut only: Vec<Row> = rows.iter().map(|(_, r)| r.clone()).collect();
        self.fill_row_tags(&mut only);
        for ((_, r), fresh) in rows.iter_mut().zip(only) {
            r.tags = fresh.tags;
            r.note = fresh.note;
        }
        for (p, r) in rows {
            self.br.store.splice(p, 1, &[glib::BoxedAnyObject::new(r)]);
            self.br.selection.select_item(p, false);
        }
    }

    /// Rename…: a name another tag has (case ignored) merges into that tag,
    /// and the dialog says so before.
    pub fn rename_tag(self: &Rc<Self>, id: i64) {
        let Some(t) = self.state.borrow().tag_list.iter().find(|t| t.id == id).cloned() else { return };
        let d = adw::AlertDialog::new(Some("Rename Tag"), None);
        let entry = adw::EntryRow::builder().title("Name").text(&t.name).build();
        let lb = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        lb.append(&entry);
        d.set_extra_child(Some(&lb));
        d.add_responses(&[("cancel", "Cancel"), ("rename", "Rename")]);
        d.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("rename"));
        d.set_close_response("cancel");
        // The tag the typed name belongs to, if another one.
        let other = {
            let weak = Rc::downgrade(self);
            move |name: &str| -> Option<db::Tag> {
                let app = weak.upgrade()?;
                let st = app.state.borrow();
                st.tag_list.iter().find(|o| o.id != id && o.name.to_lowercase() == name.trim().to_lowercase()).cloned()
            }
        };
        {
            let (d, other, name) = (d.clone(), other.clone(), t.name.clone());
            let count = t.count;
            entry.connect_changed(move |e| match other(&e.text()) {
                Some(o) => {
                    d.set_response_label("rename", "Merge");
                    d.set_body(&format!(
                        "“{}” already exists. Merge: the {} of “{name}” get “{}”, and “{name}” goes.",
                        o.name,
                        if count == 1 { "1 item".to_string() } else { format!("{} items", super::sidebar::group_digits(count)) },
                        o.name
                    ));
                }
                None => {
                    d.set_response_label("rename", "Rename");
                    d.set_body("");
                }
            });
        }
        let weak = Rc::downgrade(self);
        d.connect_response(Some("rename"), move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            let name = entry.text().trim().to_string();
            if name.is_empty() || name == t.name {
                return;
            }
            let r = app.state.borrow().catalog.as_ref().map(|c| match db::tag_named(&c.conn, &name, id)? {
                Some(into) => db::merge_tags(&c.conn, id, into),
                None => db::rename_tag(&c.conn, id, &name),
            });
            if let Some(Err(e)) = r {
                app.toast(&format!("Could not rename the tag: {e}"));
                return;
            }
            app.tags_changed();
        });
        d.present(Some(&self.window));
    }

    pub fn set_tag_color(self: &Rc<Self>, id: i64, color: &str) {
        if let Some(c) = &self.state.borrow().catalog {
            let _ = db::set_tag_color(&c.conn, id, color);
        }
        self.tags_changed();
    }

    pub fn confirm_delete_tag(self: &Rc<Self>, id: i64) {
        let Some(t) = self.state.borrow().tag_list.iter().find(|t| t.id == id).cloned() else { return };
        let d = adw::AlertDialog::new(
            Some(&format!("Delete “{}”?", t.name)),
            Some(&format!("The tag is taken off {} items. The files themselves stay as they are.", super::sidebar::group_digits(t.count))),
        );
        d.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
        d.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(Some("delete"), move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(c) = &app.state.borrow().catalog {
                let _ = db::delete_tag(&c.conn, id);
            }
            app.tags_changed();
        });
        d.present(Some(&self.window));
    }

    /// After a tag was renamed, recoloured or deleted.
    pub(super) fn tags_changed(self: &Rc<Self>) {
        self.refresh_tags();
        let mode = self.state.borrow().mode;
        if mode == Mode::Tags {
            // Listed again by refresh_tags.
        } else if mode == Mode::Search {
            // A `tag:` search for a renamed or deleted tag finds nothing now.
            self.run_search();
        } else if mode == Mode::Browse {
            self.load_location(false);
        }
    }
}

/// Fills in the tags, notes and identical-copy marks of rows just listed.
/// Runs on the loader's worker too (any connection to the catalog).
pub fn fill_marks(conn: &rusqlite::Connection, rows: &mut [Row]) {
    let exists = |table: &str| conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {table})"), [], |r| r.get(0)).unwrap_or(false);
    if exists("dupe_sets") {
        let ids: Vec<i64> = rows.iter().filter(|r| r.kind == db::KIND_FILE).filter_map(|r| r.id).collect();
        let with = db::with_copies(conn, &ids).unwrap_or_default();
        for r in rows.iter_mut() {
            r.dupes = r.id.is_some_and(|id| with.contains(&id));
        }
    }
    // An empty table (none left) clears what rows held before (a redraw).
    let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
    let mut notes = if exists("notes") { db::notes_of(conn, &ids).unwrap_or_default() } else { Default::default() };
    let ratings = if exists("ratings") { db::ratings_of(conn, &ids).unwrap_or_default() } else { Default::default() };
    let mut sources = if exists("sources") { db::sources_of(conn, &ids).unwrap_or_default() } else { Default::default() };
    let mut tags = if exists("entry_tags") { db::tags_of(conn, &ids).unwrap_or_default() } else { Default::default() };
    for r in rows.iter_mut() {
        r.note = r.id.and_then(|id| notes.remove(&id));
        r.rating = r.id.and_then(|id| ratings.get(&id).copied());
        let source = r.id.and_then(|id| sources.remove(&id)).filter(|s| !s.url.is_empty());
        r.source_from_file = source.as_ref().is_some_and(|s| s.from_file);
        r.source = source.map(|s| s.url);
        if let Some(id) = r.id {
            r.tags = tags.remove(&id).unwrap_or_default();
        }
    }
}
