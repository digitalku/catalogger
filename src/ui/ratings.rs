//! Star ratings, 1 to 5 or none, as Roost has them: kept in the catalog on
//! the entry's id (`db::set_rating`), so they work with the disk away. Set
//! in the inspector, with the keys 0–5 on the file list, or from the item
//! menu; found from the sidebar's Ratings group (a search for `rating:N`
//! over every disk) and narrowed with the filter button's Rating part.

use super::App;
use super::browser::Row;
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

/// "★★★".
pub fn stars(n: u8) -> String {
    "★".repeat(n.min(5) as usize)
}

/// The rating filter's words: "★★★★ and up" (five stars is only five).
pub fn and_up(n: u8) -> String {
    if n >= 5 { stars(5) } else { format!("{} and up", stars(n)) }
}

/// A rating as five stars, the unlit ones faint (Pango markup); nothing
/// when unrated.
pub fn stars_markup(n: Option<u8>) -> String {
    match n {
        Some(n) => format!("{}<span alpha=\"30%\">{}</span>", stars(n), "★".repeat(5 - n.min(5) as usize)),
        None => String::new(),
    }
}

/// A rated item's words for a screen reader and a tooltip.
pub fn stars_words(n: u8) -> String {
    if n == 1 { "1 star".into() } else { format!("{n} stars") }
}

impl App {
    pub(super) fn setup_ratings(self: &Rc<Self>) {
        let rate = gio::SimpleAction::new("rate", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        rate.connect_activate(move |_, p| {
            if let (Some(app), Some(n)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                let rows = app.selected_rows();
                app.rate_rows(&rows, n.parse().unwrap_or(0));
            }
        });
        self.window.add_action(&rate);

        // 1–5 rate the selection and 0 clears it, while the files have the focus.
        for view in [self.br.grid.upcast_ref::<gtk::Widget>(), self.br.list.upcast_ref()] {
            let keys = gtk::ShortcutController::new();
            for n in 0..=5 {
                for key in [n.to_string(), format!("KP_{n}")] {
                    let Some(trigger) = gtk::ShortcutTrigger::parse_string(&key) else { continue };
                    let s = gtk::Shortcut::builder().trigger(&trigger).action(&gtk::NamedAction::new("win.rate")).arguments(&n.to_string().to_variant()).build();
                    keys.add_shortcut(s);
                }
            }
            view.add_controller(keys);
        }

        let weak = Rc::downgrade(self);
        self.side.ratings_list.connect_row_activated(move |l, row| {
            let Some(app) = weak.upgrade() else { return };
            let n: u8 = row.widget_name().parse().unwrap_or(0);
            if n == 0 {
                return;
            }
            app.side.list.unselect_all();
            app.br.search_scope.set_selected(0);
            app.search_for(&format!("rating:{n}"));
            l.select_row(Some(row));
        });
        // Changing that search leaves the row.
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_changed(move |e| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(row) = app.side.ratings_list.selected_row()
                && e.text() != format!("rating:{}", row.widget_name())
            {
                app.side.ratings_list.unselect_all();
            }
        });

        for (i, b) in self.insp.star_buttons.iter().enumerate() {
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                let n = i as u8 + 1;
                let ids = app.insp.rating_ids.borrow().clone();
                // The rating they all have, clicked again, clears it.
                let clear = app.insp.rating_now.get() == Some(n);
                app.rate_ids(&ids, if clear { 0 } else { n });
            });
        }
    }

    /// Rates rows (0: unrated). Only catalog entries can have a rating.
    pub(super) fn rate_rows(self: &Rc<Self>, rows: &[Row], n: u8) {
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
        if ids.is_empty() {
            if !rows.is_empty() {
                self.toast("Only items in the catalog can be rated");
            }
            return;
        }
        self.rate_ids(&ids, n);
    }

    pub(super) fn rate_ids(self: &Rc<Self>, ids: &[i64], n: u8) {
        if ids.is_empty() {
            return;
        }
        let stars = (n > 0).then_some(n.min(5));
        let r = self.state.borrow().catalog.as_ref().map(|c| db::set_rating(&c.conn, ids, stars));
        let before = match r {
            Some(Ok(b)) => b,
            Some(Err(e)) => {
                self.toast(&format!("Could not save the rating: {e}"));
                return;
            }
            None => return,
        };
        self.after_rating(ids);
        if ids.len() > 1 {
            let count = super::sidebar::group_digits(ids.len() as i64);
            let title = match stars {
                Some(n) => format!("Rated {count} items {}", self::stars(n)),
                None => format!("Rating removed from {count} items"),
            };
            let t = adw::Toast::builder().title(title).button_label("Undo").priority(adw::ToastPriority::High).timeout(8).build();
            let weak = Rc::downgrade(self);
            let ids = ids.to_vec();
            t.connect_button_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                let r = app.state.borrow().catalog.as_ref().map(|c| db::restore_ratings(&c.conn, &before));
                if let Some(Err(e)) = r {
                    app.toast(&format!("Could not put the ratings back: {e}"));
                }
                app.after_rating(&ids);
            });
            self.toasts.add_toast(t);
        }
    }

    fn after_rating(self: &Rc<Self>, ids: &[i64]) {
        self.redraw_rows(ids);
        self.refresh_ratings();
        self.fill_inspector();
    }

    /// The sidebar's Ratings group: a row for each rating that items have.
    pub fn refresh_ratings(&self) {
        let counts = {
            let st = self.state.borrow();
            match &st.catalog {
                Some(c) => db::rating_counts(&c.conn).unwrap_or_default(),
                None => [0; 5],
            }
        };
        let list = &self.side.ratings_list;
        let chosen = list.selected_row().map(|r| r.widget_name().to_string());
        while let Some(c) = list.first_child() {
            list.remove(&c);
        }
        for n in (1..=5u8).rev() {
            let count = counts[n as usize - 1];
            if count == 0 {
                continue;
            }
            let b = gtk::Box::builder().spacing(10).css_classes(["volume-row"]).build();
            b.append(&gtk::Label::builder().label(stars(n)).xalign(0.0).hexpand(true).css_classes(["rating-stars"]).build());
            b.append(&gtk::Label::builder().label(super::sidebar::group_digits(count)).css_classes(["dim-label", "caption"]).build());
            let row = gtk::ListBoxRow::builder().child(&b).name(n.to_string()).tooltip_text(format!("Items with {} (every location)", stars_words(n))).build();
            row.update_property(&[gtk::accessible::Property::Label(&format!("{}, {count}", stars_words(n)))]);
            list.append(&row);
            if chosen.as_deref() == Some(n.to_string().as_str()) {
                list.select_row(Some(&row));
            }
        }
        let any = counts.iter().any(|&c| c > 0);
        list.set_visible(any);
        self.side.ratings_heading.set_visible(any);
    }

    /// The inspector's stars for what it shows (catalog entries only).
    pub(super) fn inspect_rating(&self, rows: &[Row]) {
        let w = &self.insp;
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
        w.rating_box.set_visible(!ids.is_empty() && ids.len() == rows.len());
        let map = self.state.borrow().catalog.as_ref().and_then(|c| db::ratings_of(&c.conn, &ids).ok()).unwrap_or_default();
        let first = ids.first().and_then(|id| map.get(id).copied());
        let same = ids.iter().all(|id| map.get(id).copied() == first);
        let shown = if same { first } else { None };
        w.rating_now.set(if same { first } else { None });
        for (i, b) in w.star_buttons.iter().enumerate() {
            let lit = shown.is_some_and(|n| i < n as usize);
            b.set_icon_name(if lit { "starred-symbolic" } else { "non-starred-symbolic" });
            if lit { b.add_css_class("star-lit") } else { b.remove_css_class("star-lit") }
            let n = i as u8 + 1;
            b.set_tooltip_text(Some(&if shown == Some(n) { "No Rating".to_string() } else { format!("Rate {}", stars_words(n)) }));
        }
        w.rating_mixed.set_visible(!same);
        *w.rating_ids.borrow_mut() = ids;
    }
}
