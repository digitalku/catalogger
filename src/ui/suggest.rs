//! The search field's helpers: the line saying what is wrong with a query,
//! and the popover offering tags and fields for the word being typed
//! (`tag:ba` → the tags holding "ba"; `ba` → tags and fields starting so).
//! Up/Down choose, Enter or Tab completes, Escape closes it first.

use super::App;
use super::tags::{dot, tag_term};
use crate::query::{self, FIELDS, FLAGS, ParseError};
use adw::prelude::*;
use gtk::{gdk, glib};
use std::rc::Rc;

/// Rows offered at most.
const MAX: usize = 8;

/// One offer: what the row shows and what replaces the word being typed.
struct Offer {
    color: Option<String>,
    label: String,
    detail: String,
    insert: String,
}

impl App {
    pub(super) fn setup_suggestions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                // Once the cursor has moved past what was typed.
                let later = Rc::downgrade(&app);
                glib::idle_add_local_once(move || {
                    if let Some(app) = later.upgrade() {
                        app.refresh_suggestions();
                    }
                });
                // A mistake shown before goes once the query reads well.
                if app.br.search_error.is_visible() && query::parse(&app.br.search_entry.text()).is_ok() {
                    app.show_search_error(None);
                }
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            if !app.br.suggest.is_visible() {
                return glib::Propagation::Proceed;
            }
            let list = &app.br.suggest_list;
            let index = list.selected_row().map(|r| r.index());
            match key {
                gdk::Key::Down | gdk::Key::Up => {
                    let n = count_rows(list);
                    let next = match (key, index) {
                        (gdk::Key::Down, None) => 0,
                        (gdk::Key::Down, Some(i)) => (i + 1).min(n - 1),
                        (_, None) | (_, Some(0)) => {
                            list.unselect_all();
                            return glib::Propagation::Stop;
                        }
                        (_, Some(i)) => i - 1,
                    };
                    list.select_row(list.row_at_index(next).as_ref());
                    glib::Propagation::Stop
                }
                gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                    app.take_suggestion(index.unwrap_or(0));
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter if index.is_some() => {
                    app.take_suggestion(index.unwrap_or(0));
                    glib::Propagation::Stop
                }
                gdk::Key::Escape => {
                    app.hide_suggestions();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.br.search_entry.add_controller(keys);
        let weak = Rc::downgrade(self);
        self.br.suggest_list.connect_row_activated(move |_, row| {
            if let Some(app) = weak.upgrade() {
                app.take_suggestion(row.index());
            }
        });
        // Gone with the focus or the search bar.
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(app) = weak.upgrade() {
                // A click on the popover's row first, then closed.
                glib::idle_add_local_once(move || {
                    if !app.typing_in_search() {
                        app.hide_suggestions();
                    }
                });
            }
        });
        self.br.search_entry.add_controller(focus);
        let weak = Rc::downgrade(self);
        self.br.search_bar.connect_search_mode_enabled_notify(move |b| {
            if let Some(app) = weak.upgrade()
                && !b.is_search_mode()
            {
                app.hide_suggestions();
                app.show_search_error(None);
            }
        });
    }

    /// The line under the search field: what is wrong, or nothing.
    pub(super) fn show_search_error(&self, e: Option<&ParseError>) {
        let label = &self.br.search_error;
        match e {
            Some(e) => {
                label.set_text(&e.message);
                label.set_visible(true);
                self.br.search_entry.add_css_class("error");
            }
            None => {
                label.set_visible(false);
                self.br.search_entry.remove_css_class("error");
            }
        }
    }

    /// The focus is in the search field (its text, a child of the entry).
    fn typing_in_search(&self) -> bool {
        let entry = &self.br.search_entry;
        gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|f| f == *entry.upcast_ref::<gtk::Widget>() || f.is_ancestor(entry))
    }

    pub(super) fn hide_suggestions(&self) {
        self.br.suggest.popdown();
    }

    /// What to offer for the word at the end of the query.
    fn offers(&self, text: &str) -> Vec<Offer> {
        let (_, word) = query::last_word(text);
        let (neg, w) = match word.strip_prefix('-') {
            Some(rest) => ("-", rest.to_string()),
            None => ("", word.clone()),
        };
        let lw = w.to_lowercase();
        let tags = self.state.borrow().tag_list.clone();
        let tag_offer = |t: &crate::db::Tag| Offer {
            color: Some(t.color.clone()),
            label: t.name.clone(),
            detail: super::sidebar::group_digits(t.count),
            insert: format!("{neg}{} ", tag_term(&t.name)),
        };
        let mut out = Vec::new();
        if let Some(rest) = lw.strip_prefix("tag:") {
            let rest = rest.trim_start_matches('"');
            let mut found: Vec<&crate::db::Tag> = tags.iter().filter(|t| t.name.to_lowercase().contains(rest)).collect();
            // Those starting with it first.
            found.sort_by_key(|t| !t.name.to_lowercase().starts_with(rest));
            out.extend(found.into_iter().filter(|t| t.name.to_lowercase() != rest).map(tag_offer));
        } else if let Some(rest) = lw.strip_prefix("is:") {
            out.extend(FLAGS.iter().filter(|f| f.starts_with(rest) && **f != rest).map(|f| Offer {
                color: None,
                label: format!("is:{f}"),
                detail: String::new(),
                insert: format!("{neg}is:{f} "),
            }));
        } else if !lw.is_empty() && !lw.contains([':', '"', '*', '?']) {
            out.extend(FIELDS.iter().filter(|f| f.starts_with(lw.as_str())).map(|f| Offer {
                color: None,
                label: format!("{f}:"),
                detail: match *f {
                    "tag" => "has a tag".into(),
                    "note" => "in notes only".into(),
                    _ => "tagged, untagged, noted".into(),
                },
                insert: format!("{neg}{f}:"),
            }));
            out.extend(tags.iter().filter(|t| t.name.to_lowercase().starts_with(&lw)).map(|t| Offer {
                label: format!("Tag “{}”", t.name),
                ..tag_offer(t)
            }));
        }
        out.truncate(MAX);
        out
    }

    fn refresh_suggestions(&self) {
        let entry = &self.br.search_entry;
        // Only while typing at the end of the query.
        if !self.typing_in_search() || entry.position() != entry.text().chars().count() as i32 {
            self.hide_suggestions();
            return;
        }
        let offers = self.offers(&entry.text());
        let list = &self.br.suggest_list;
        list.remove_all();
        if offers.is_empty() {
            self.hide_suggestions();
            return;
        }
        for o in &offers {
            let b = gtk::Box::builder().spacing(10).margin_start(4).margin_end(4).build();
            match &o.color {
                Some(c) => b.append(&dot(c)),
                None => b.append(&gtk::Image::from_icon_name("system-search-symbolic")),
            }
            b.append(&gtk::Label::builder().label(&o.label).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            b.append(&gtk::Label::builder().label(&o.detail).css_classes(["dim-label", "caption"]).build());
            list.append(&gtk::ListBoxRow::builder().child(&b).build());
        }
        self.state.borrow_mut().suggest_inserts = offers.into_iter().map(|o| o.insert).collect();
        list.unselect_all();
        // Under the entry, as wide as it.
        let w = entry.width().max(240);
        self.br.suggest.set_size_request(w, -1);
        self.br.suggest.set_pointing_to(Some(&gdk::Rectangle::new(0, 0, w, entry.height())));
        self.br.suggest.popup();
    }

    /// Replaces the word being typed with offer `index`.
    fn take_suggestion(&self, index: i32) {
        let Some(insert) = usize::try_from(index).ok().and_then(|i| self.state.borrow().suggest_inserts.get(i).cloned()) else { return };
        let entry = &self.br.search_entry;
        let text = entry.text().to_string();
        let (start, _) = query::last_word(&text);
        let head: String = text.chars().take(start).collect();
        self.hide_suggestions();
        entry.set_text(&format!("{head}{insert}"));
        entry.set_position(-1);
        // A field (`tag:`) goes on to its values.
        if insert.ends_with(':') {
            self.refresh_suggestions();
        }
    }
}

fn count_rows(list: &gtk::ListBox) -> i32 {
    let mut n = 0;
    while list.row_at_index(n).is_some() {
        n += 1;
    }
    n
}
