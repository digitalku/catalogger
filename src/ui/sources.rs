//! Where an item came from: the inspector's Source group (typed, or read
//! from the file by scans: `crate::sources`), saved when left as notes are,
//! with Undo for several items; Open Source and Copy Source Address in the
//! item menu.

use super::App;
use super::browser::Row;
use crate::db;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Widgets {
    pub group: adw::PreferencesGroup,
    pub entry: adw::EntryRow,
    open: gtk::Button,
    hint: gtk::Label,
    differ: gtk::Box,
    differ_label: gtk::Label,
    focus: gtk::EventControllerFocus,
    /// The entries the source being edited belongs to, and its text as last
    /// loaded or saved.
    ids: RefCell<Vec<i64>>,
    saved: RefCell<String>,
    loading: Cell<bool>,
}

pub fn build() -> Widgets {
    let group = adw::PreferencesGroup::builder().title("Source").build();
    let entry = adw::EntryRow::builder().title("Where it came from").build();
    let open = gtk::Button::builder()
        .icon_name("web-browser-symbolic")
        .tooltip_text("Open in Browser")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .visible(false)
        .build();
    entry.add_suffix(&open);
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    list.append(&entry);
    let differ_label = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    let differ = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
    differ.append(&differ_label);
    differ.append(&gtk::Button::builder().label("Replace for All…").action_name("win.source-replace-all").halign(gtk::Align::Start).build());
    let hint = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build();
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
    b.append(&list);
    b.append(&differ);
    b.append(&hint);
    group.add(&b);
    let focus = gtk::EventControllerFocus::new();
    entry.add_controller(focus.clone());
    Widgets {
        group,
        entry,
        open,
        hint,
        differ,
        differ_label,
        focus,
        ids: RefCell::new(Vec::new()),
        saved: RefCell::new(String::new()),
        loading: Cell::new(false),
    }
}

impl App {
    pub(super) fn setup_sources(self: &Rc<Self>) {
        let w = &self.insp.source;
        // Saved when left (focus elsewhere, Enter, Escape, another
        // selection), never while typing.
        let weak = Rc::downgrade(self);
        // A turn later, once the focus has moved (as the note: saving
        // redraws rows the focus may be moving into).
        w.focus.connect_leave(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.save_source();
                }
            });
        });
        let weak = Rc::downgrade(self);
        w.entry.connect_entry_activated(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save_source();
                app.focus_files();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            app.save_source();
            app.focus_files();
            glib::Propagation::Stop
        });
        w.entry.add_controller(keys);
        let weak = Rc::downgrade(self);
        w.entry.connect_changed(move |e| {
            if let Some(app) = weak.upgrade()
                && !app.insp.source.loading.get()
            {
                app.insp.source.open.set_visible(crate::sources::is_link(e.text().trim()));
            }
        });
        let weak = Rc::downgrade(self);
        w.open.connect_clicked(move |b| {
            if let Some(app) = weak.upgrade() {
                let text = app.insp.source.entry.text().trim().to_string();
                if crate::sources::is_link(&text) {
                    super::columns::open_link(b.upcast_ref(), &text);
                }
            }
        });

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
        add("source-replace-all", |app| app.confirm_replace_sources());
        add("open-source", |app| {
            if let Some(url) = app.selected_link() {
                let w = app.window.clone();
                super::columns::open_link(w.upcast_ref(), &url);
            }
        });
        add("copy-source", |app| {
            if let Some(url) = app.selected_link() {
                app.window.clipboard().set_text(&url);
                app.toast("Source address copied");
            }
        });
    }

    /// The link the one selected item came from, if any.
    pub(super) fn selected_link(&self) -> Option<String> {
        match self.selected_rows().as_slice() {
            [one] => one.source.clone().filter(|s| crate::sources::is_link(s)),
            _ => None,
        }
    }

    fn focus_files(&self) {
        if self.state.borrow().shows_list() {
            self.br.list.grab_focus();
        } else {
            self.br.grid.grab_focus();
        }
    }

    fn load_source(&self, ids: Vec<i64>, text: &str) {
        let w = &self.insp.source;
        w.loading.set(true);
        w.entry.set_text(text);
        w.loading.set(false);
        w.open.set_visible(crate::sources::is_link(text));
        *w.ids.borrow_mut() = ids;
        *w.saved.borrow_mut() = text.to_string();
    }

    pub(super) fn inspect_source(&self, rows: &[Row]) {
        let w = &self.insp.source;
        w.group.set_visible(true);
        let indexed = rows.iter().all(|r| r.id.is_some());
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
        // While typing, the same items keep what is typed.
        if indexed && *w.ids.borrow() == ids && w.focus.contains_focus() {
            return;
        }
        w.entry.set_visible(false);
        w.differ.set_visible(false);
        w.hint.set_visible(false);
        if !indexed {
            w.ids.borrow_mut().clear();
            w.hint.set_visible(true);
            w.hint.set_text("A source needs the item in the catalog, and a folder that is not indexed is not in it.");
            return;
        }
        let first = rows[0].source.as_deref();
        if rows.iter().all(|r| r.source.as_deref() == first) {
            self.load_source(ids, first.unwrap_or_default());
            w.entry.set_visible(true);
            let hint = if rows.len() > 1 {
                Some(if first.is_some() { "The same source is on all of them." } else { "A source written here goes on all of them." })
            } else if rows[0].source_from_file {
                Some("Read from the file: the address it was downloaded from.")
            } else {
                None
            };
            if let Some(h) = hint {
                w.hint.set_visible(true);
                w.hint.set_text(h);
            }
        } else {
            w.ids.borrow_mut().clear();
            let with = rows.iter().filter(|r| r.source.is_some()).count();
            w.differ_label.set_text(&format!("{with} of {} have sources, and they differ.", rows.len()));
            w.differ.set_visible(true);
        }
    }

    /// Several items with different sources: one source for all, once asked.
    fn confirm_replace_sources(self: &Rc<Self>) {
        let ids = self.insp.target.borrow().clone();
        if ids.is_empty() {
            return;
        }
        self.confirm(
            "Replace Their Sources?",
            &format!("The source written next replaces the sources of all {} items. Their sources now differ.", ids.len()),
            "Replace",
            move |app| {
                let w = &app.insp.source;
                // Saved when left; left empty, nothing changes.
                app.load_source(ids.clone(), "");
                w.differ.set_visible(false);
                w.entry.set_visible(true);
                w.entry.grab_focus();
            },
        );
    }

    /// Saves the source being edited, if it changed, on the items it was
    /// written for. On several items a toast offers Undo.
    pub(super) fn save_source(self: &Rc<Self>) {
        let ids = self.insp.source.ids.borrow().clone();
        let text = self.insp.source.entry.text().trim().to_string();
        if ids.is_empty() || text == *self.insp.source.saved.borrow() {
            return;
        }
        let r = self.state.borrow().catalog.as_ref().map(|c| {
            let mut before = db::sources_of(&c.conn, &ids)?;
            let before: Vec<(i64, Option<db::Source>)> = ids.iter().map(|id| (*id, before.remove(id))).collect();
            db::set_source(&c.conn, &ids, &text).map(|_| before)
        });
        let before = match r {
            Some(Ok(b)) => b,
            Some(Err(e)) => {
                self.toast(&format!("Could not save the source: {e}"));
                return;
            }
            None => return,
        };
        *self.insp.source.saved.borrow_mut() = text.clone();
        self.redraw_rows(&ids);
        if ids.len() > 1 {
            let what = if text.is_empty() { "Source removed from" } else { "Source saved on" };
            let t = adw::Toast::builder()
                .title(format!("{what} {} items", super::sidebar::group_digits(ids.len() as i64)))
                .button_label("Undo")
                .priority(adw::ToastPriority::High)
                .timeout(8)
                .build();
            let weak = Rc::downgrade(self);
            t.connect_button_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.undo_source(&before);
                }
            });
            self.toasts.add_toast(t);
        }
    }

    fn undo_source(self: &Rc<Self>, before: &[(i64, Option<db::Source>)]) {
        let r = self.state.borrow().catalog.as_ref().map(|c| db::restore_sources(&c.conn, before));
        if let Some(Err(e)) = r {
            self.toast(&format!("Could not put the sources back: {e}"));
        }
        let ids: Vec<i64> = before.iter().map(|(id, _)| *id).collect();
        self.insp.source.ids.borrow_mut().clear();
        self.redraw_rows(&ids);
        self.fill_inspector();
    }

    /// Forgets the source being edited (after saving it), before the catalog
    /// it belongs to closes.
    pub(super) fn drop_source(self: &Rc<Self>) {
        self.save_source();
        self.insp.source.ids.borrow_mut().clear();
    }

    pub(super) fn hide_source(&self) {
        self.insp.source.group.set_visible(false);
        self.insp.source.ids.borrow_mut().clear();
    }
}
