//! Tags: coloured labels on files and folders, kept in the catalog. The
//! Tags… dialog sets them on the selection; the sidebar lists them, and a
//! click lists what carries one (a `tag:` search).

use super::browser::{Row, row_of};
use super::{App, Mode};
use crate::db::{self, TAG_COLORS};
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

/// Coloured dots for a row's tags, filled into `dots`.
pub fn fill_dots(app: &App, dots: &gtk::Box, row: &Row) {
    while let Some(c) = dots.first_child() {
        dots.remove(&c);
    }
    let st = app.state.borrow();
    let mut names = Vec::new();
    for id in row.tags.iter().take(6) {
        if let Some(t) = st.tag_list.iter().find(|t| t.id == *id) {
            dots.append(&dot(&t.color));
            names.push(t.name.clone());
        }
    }
    if row.dupes {
        dots.append(&gtk::Image::builder().icon_name("edit-copy-symbolic").pixel_size(12).css_classes(["dim-label"]).build());
        names.push("Has identical copies".into());
    }
    dots.set_visible(!names.is_empty());
    dots.set_tooltip_text(Some(&names.join(", ")));
}

pub fn dot(color: &str) -> gtk::Widget {
    gtk::Box::builder().css_classes(["tag-dot", &format!("tag-{color}")]).valign(gtk::Align::Center).build().upcast()
}

/// Quotes a tag name for a search when it has spaces.
pub fn tag_term(name: &str) -> String {
    if name.contains(char::is_whitespace) { format!("tag:\"{name}\"") } else { format!("tag:{name}") }
}

impl App {
    /// Re-reads the tags and rebuilds the sidebar's Tags section.
    pub fn refresh_tags(self: &Rc<Self>) {
        let tags = {
            let st = self.state.borrow();
            match &st.catalog {
                Some(c) => db::tags(&c.conn).unwrap_or_default(),
                None => Vec::new(),
            }
        };
        self.state.borrow_mut().tag_list = tags.clone();
        let list = &self.side.tag_list;
        while let Some(c) = list.first_child() {
            list.remove(&c);
        }
        self.side.tag_header.set_visible(!tags.is_empty());
        for t in &tags {
            let name = gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
            let count = gtk::Label::builder().label(super::sidebar::group_digits(t.count)).css_classes(["dim-label", "caption"]).build();
            let menu = gtk::gio::Menu::new();
            let item = |label: &str, action: &str, target: glib::Variant| {
                let i = gtk::gio::MenuItem::new(Some(label), None);
                i.set_action_and_target_value(Some(action), Some(&target));
                i
            };
            let s1 = gtk::gio::Menu::new();
            s1.append_item(&item("Rename…", "win.tag-rename", t.id.to_variant()));
            let colors = gtk::gio::Menu::new();
            for c in TAG_COLORS {
                let mut label = c.to_string();
                label[..1].make_ascii_uppercase();
                colors.append_item(&item(&label, "win.tag-color", format!("{}:{c}", t.id).to_variant()));
            }
            s1.append_submenu(Some("Colour"), &colors);
            menu.append_section(None, &s1);
            let s2 = gtk::gio::Menu::new();
            s2.append_item(&item("Delete Tag…", "win.tag-delete", t.id.to_variant()));
            menu.append_section(None, &s2);
            let more = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .menu_model(&menu)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "circular"])
                .tooltip_text("Tag Menu")
                .build();
            let b = gtk::Box::builder().spacing(10).css_classes(["volume-row"]).build();
            b.append(&dot(&t.color));
            b.append(&name);
            b.append(&count);
            b.append(&more);
            let row = gtk::ListBoxRow::builder().child(&b).build();
            row.set_tooltip_text(Some(&format!("Everything tagged “{}”", t.name)));
            list.append(&row);
        }
    }

    pub(super) fn setup_tags(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.side.tag_list.connect_row_activated(move |_, row| {
            let Some(app) = weak.upgrade() else { return };
            let Some(t) = app.state.borrow().tag_list.get(row.index() as usize).cloned() else { return };
            app.show_tag(&t.name);
            app.split.set_show_content(true);
        });
    }

    /// Lists everything with a tag, on every disk.
    pub fn show_tag(self: &Rc<Self>, name: &str) {
        self.br.search_scope.set_selected(0);
        self.br.search_bar.set_search_mode(true);
        self.br.search_entry.set_text(&tag_term(name));
        self.run_search();
    }

    /// The tags of the rows just listed, one query for all of them, and
    /// whether they have identical copies.
    pub fn fill_row_tags(&self, rows: &mut [Row]) {
        let st = self.state.borrow();
        let Some(cat) = &st.catalog else { return };
        let any_dupes: bool = cat.conn.query_row("SELECT EXISTS (SELECT 1 FROM dupe_sets)", [], |r| r.get(0)).unwrap_or(false);
        if any_dupes {
            let ids: Vec<i64> = rows.iter().filter(|r| r.kind == db::KIND_FILE).filter_map(|r| r.id).collect();
            let with = db::with_copies(&cat.conn, &ids).unwrap_or_default();
            for r in rows.iter_mut() {
                r.dupes = r.id.is_some_and(|id| with.contains(&id));
            }
        }
        if st.tag_list.iter().all(|t| t.count == 0) {
            return;
        }
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
        let mut map = db::tags_of(&cat.conn, &ids).unwrap_or_default();
        for r in rows.iter_mut() {
            if let Some(id) = r.id {
                r.tags = map.remove(&id).unwrap_or_default();
            }
        }
    }

    /// Redraws the selected rows after their tags changed, keeping the selection.
    fn redraw_selected_tags(&self) {
        let bs = self.br.selection.selection();
        let positions: Vec<u32> = (0..bs.size()).map(|i| bs.nth(i as u32)).collect();
        let mut rows: Vec<(u32, Row)> = positions.iter().filter_map(|&p| Some((p, self.br.store.item(p).as_ref().and_then(row_of)?))).collect();
        let mut only: Vec<Row> = rows.iter().map(|(_, r)| r.clone()).collect();
        self.fill_row_tags(&mut only);
        for ((_, r), fresh) in rows.iter_mut().zip(only) {
            r.tags = fresh.tags;
        }
        for (p, r) in rows {
            self.br.store.splice(p, 1, &[glib::BoxedAnyObject::new(r)]);
            self.br.selection.select_item(p, false);
        }
    }

    /// Tags…: a check per tag for the selected items, and a row to make one.
    pub fn show_tags_dialog(self: &Rc<Self>) {
        let ids: Vec<i64> = self.selected_rows().iter().filter_map(|r| r.id).collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let d = adw::AlertDialog::new(
            Some("Tags"),
            Some(&if n == 1 { "Tags of the selected item".to_string() } else { format!("Tags of the {n} selected items") }),
        );
        let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        let new_row = adw::EntryRow::builder().title("New tag").show_apply_button(true).build();
        let boxed = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(360)
            .child(&list)
            .build();
        boxed.append(&scroller);
        let new_list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        new_list.append(&new_row);
        boxed.append(&new_list);
        d.set_extra_child(Some(&boxed));
        d.add_response("done", "Done");
        d.set_default_response(Some("done"));
        d.set_close_response("done");

        let ids = Rc::new(ids);
        let fill: Rc<dyn Fn()> = Rc::new({
            let weak = Rc::downgrade(self);
            let list = list.downgrade();
            let ids = ids.clone();
            move || {
                let (Some(app), Some(list)) = (weak.upgrade(), list.upgrade()) else { return };
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                let (tags, have) = {
                    let st = app.state.borrow();
                    let Some(cat) = &st.catalog else { return };
                    (st.tag_list.clone(), db::tags_of(&cat.conn, &ids).unwrap_or_default())
                };
                list.set_visible(!tags.is_empty());
                for t in tags {
                    let with = ids.iter().filter(|id| have.get(id).is_some_and(|v| v.contains(&t.id))).count();
                    let check = gtk::CheckButton::builder().active(with == ids.len()).inconsistent(with > 0 && with < ids.len()).valign(gtk::Align::Center).build();
                    let row = adw::ActionRow::builder().title(glib::markup_escape_text(&t.name)).activatable_widget(&check).build();
                    row.add_prefix(&check);
                    row.add_suffix(&dot(&t.color));
                    let weak = Rc::downgrade(&app);
                    let ids = ids.clone();
                    check.connect_toggled(move |c| {
                        let Some(app) = weak.upgrade() else { return };
                        c.set_inconsistent(false);
                        if let Some(cat) = &app.state.borrow().catalog {
                            let _ = db::set_tag(&cat.conn, &ids, t.id, c.is_active());
                        }
                        app.refresh_tags();
                        app.redraw_selected_tags();
                    });
                    list.append(&row);
                }
            }
        });
        fill();

        let weak = Rc::downgrade(self);
        let fill2 = fill.clone();
        new_row.connect_apply(move |entry| {
            let Some(app) = weak.upgrade() else { return };
            let name = entry.text().trim().to_string();
            if name.is_empty() {
                return;
            }
            let r = {
                let st = app.state.borrow();
                let Some(cat) = &st.catalog else { return };
                let color = TAG_COLORS[st.tag_list.len() % TAG_COLORS.len()];
                db::create_tag(&cat.conn, &name, color).and_then(|t| db::set_tag(&cat.conn, &ids, t, true))
            };
            if let Err(e) = r {
                app.toast(&format!("Could not make the tag: {e}"));
                return;
            }
            entry.set_text("");
            app.refresh_tags();
            app.redraw_selected_tags();
            fill2();
        });
        d.present(Some(&self.window));
    }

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
        let weak = Rc::downgrade(self);
        d.connect_response(Some("rename"), move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            let name = entry.text().trim().to_string();
            if name.is_empty() || name == t.name {
                return;
            }
            let r = app.state.borrow().catalog.as_ref().map(|c| db::rename_tag(&c.conn, id, &name));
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
    fn tags_changed(self: &Rc<Self>) {
        self.refresh_tags();
        if self.state.borrow().mode == Mode::Search {
            // A `tag:` search for a renamed or deleted tag finds nothing now.
            self.run_search();
        } else {
            self.load_location(false);
        }
    }
}
