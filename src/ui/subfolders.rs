//! Show Subfolder Contents (a folder lists the files in its subfolders too,
//! after its own) and the file type filter, with their chips beside the path
//! bar. Long lists (subfolder contents, search results) get thumbnails for
//! the rows in view.

use super::browser::{Row, row_of};
use super::paging::Below;
use super::{App, Listing, Location, Mode};
use crate::db;
use crate::filetype::TypeFilter;
use crate::ops;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Rows past those in view that get thumbnails too.
const THUMBS_AHEAD: u32 = 200;

fn chip(label: &str, action: &str, target: Option<&str>) -> gtk::Button {
    let b = gtk::Box::builder().spacing(4).build();
    b.append(&gtk::Label::new(Some(label)));
    b.append(&gtk::Image::builder().icon_name("window-close-symbolic").pixel_size(12).build());
    let button = gtk::Button::builder().child(&b).action_name(action).css_classes(["chip"]).tooltip_text("Turn Off").build();
    if let Some(t) = target {
        button.set_action_target_value(Some(&t.to_variant()));
    }
    button
}

impl App {
    pub(super) fn setup_subfolders(self: &Rc<Self>) {
        let sub = gio::SimpleAction::new_stateful("subfolders", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        sub.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                let on = !app.state.borrow().subfolders;
                app.set_subfolders(on);
            }
        });
        self.window.add_action(&sub);
        let filter = gio::SimpleAction::new_stateful("filter", Some(glib::VariantTy::STRING), &"all".to_variant());
        let weak = Rc::downgrade(self);
        filter.connect_activate(move |_, p| {
            if let (Some(app), Some(id)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                app.set_filter(TypeFilter::from_id(&id));
            }
        });
        self.window.add_action(&filter);
        let rating = gio::SimpleAction::new_stateful("rating-filter", Some(glib::VariantTy::STRING), &"0".to_variant());
        let weak = Rc::downgrade(self);
        rating.connect_activate(move |_, p| {
            if let (Some(app), Some(n)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                app.set_min_stars(n.parse().unwrap_or(0));
            }
        });
        self.window.add_action(&rating);
        let all = gio::SimpleAction::new("filter-all", None);
        let weak = Rc::downgrade(self);
        all.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().min_stars = 0;
                app.set_filter(TypeFilter::All);
            }
        });
        self.window.add_action(&all);
        let weak = Rc::downgrade(self);
        self.br.filter_entry.connect_activate(move |e| {
            if let Some(app) = weak.upgrade() {
                app.set_filter(TypeFilter::extensions(&e.text()));
            }
        });

        // Thumbnails follow the scrolling of long lists, once it stops.
        let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        for scroller in [&self.br.grid_scroller, &self.br.list_scroller] {
            let weak = Rc::downgrade(self);
            let pending = pending.clone();
            let sc = scroller.downgrade();
            let weak2 = Rc::downgrade(self);
            // Near the end of a paged list: its next page (`paging.rs`).
            scroller.vadjustment().connect_changed(move |_| {
                if let Some(app) = weak2.upgrade() {
                    app.check_more();
                }
            });
            let weak2 = Rc::downgrade(self);
            scroller.vadjustment().connect_value_changed(move |_| {
                if let Some(app) = weak2.upgrade() {
                    app.check_more();
                }
                if let Some(id) = pending.borrow_mut().take() {
                    id.remove();
                }
                let (weak, p2, sc) = (weak.clone(), pending.clone(), sc.clone());
                let id = glib::timeout_add_local_once(Duration::from_millis(300), move || {
                    p2.borrow_mut().take();
                    if let (Some(app), Some(sc)) = (weak.upgrade(), sc.upgrade()) {
                        app.thumbs_in_view(&sc);
                    }
                });
                *pending.borrow_mut() = Some(id);
            });
        }
    }

    /// Subfolder contents or search results: lists that may be long.
    pub(super) fn long_list(&self) -> bool {
        let st = self.state.borrow();
        st.mode == Mode::Search || (st.subfolders && st.listing == Listing::Catalog)
    }

    fn thumbs_in_view(self: &Rc<Self>, sc: &gtk::ScrolledWindow) {
        let n = self.br.store.n_items();
        let adj = sc.vadjustment();
        if !(self.long_list() || self.paged_long()) || !sc.is_mapped() || n == 0 || adj.upper() <= 0.0 {
            return;
        }
        // Items are laid out evenly, so the scrolled fraction gives the index.
        let first = ((adj.value() / adj.upper()) * n as f64).floor() as u32;
        let shown = ((adj.page_size() / adj.upper()) * n as f64).ceil() as u32;
        let end = first.saturating_add(shown).saturating_add(THUMBS_AHEAD).min(n);
        let rows: Vec<Row> = (first.min(n)..end).filter_map(|i| self.br.store.item(i).as_ref().and_then(row_of)).collect();
        self.start_folder_thumbs(&rows, usize::MAX);
    }

    pub fn set_subfolders(self: &Rc<Self>, on: bool) {
        self.state.borrow_mut().subfolders = on;
        self.update_current_place();
        self.sync_view_actions();
        if self.state.borrow().mode == Mode::Browse {
            self.load_location(false);
        }
    }

    pub fn set_min_stars(self: &Rc<Self>, n: u8) {
        self.state.borrow_mut().min_stars = n.min(5);
        let f = self.state.borrow().filter.clone();
        self.set_filter(f);
    }

    pub fn set_filter(self: &Rc<Self>, f: TypeFilter) {
        self.state.borrow_mut().filter = f;
        self.update_current_place();
        self.sync_view_actions();
        if let Some(p) = self.br.filter_button.popover() {
            p.popdown();
        }
        self.reload_view();
    }

    /// The history place on screen keeps Show Subfolder Contents and the
    /// filter as they are.
    fn update_current_place(&self) {
        let mut st = self.state.borrow_mut();
        let (subfolders, filter, min_stars, pos) = (st.subfolders, st.filter.clone(), st.min_stars, st.history_pos);
        if let Some(p) = st.history.get_mut(pos) {
            p.subfolders = subfolders;
            p.filter = filter;
            p.min_stars = min_stars;
        }
    }

    /// Brings the toggle, the filter's radio list, its field and the chips in
    /// line with the state.
    pub fn sync_view_actions(&self) {
        let (subfolders, filter, min_stars) = {
            let st = self.state.borrow();
            (st.subfolders, st.filter.clone(), st.min_stars)
        };
        if let Some(a) = self.window.lookup_action("subfolders").and_downcast::<gio::SimpleAction>() {
            a.set_state(&subfolders.to_variant());
        }
        if let Some(a) = self.window.lookup_action("rating-filter").and_downcast::<gio::SimpleAction>() {
            a.set_state(&min_stars.to_string().to_variant());
        }
        if let Some(a) = self.window.lookup_action("filter").and_downcast::<gio::SimpleAction>() {
            a.set_state(&filter.id().to_variant());
        }
        let text = match &filter {
            TypeFilter::Extensions(e) => e.join(", "),
            _ => String::new(),
        };
        if self.br.filter_entry.text() != text {
            self.br.filter_entry.set_text(&text);
        }
        let mut on = Vec::new();
        if !filter.is_all() {
            on.push(filter.label());
        }
        if min_stars > 0 {
            on.push(super::ratings::and_up(min_stars));
        }
        if on.is_empty() {
            self.br.filter_button.remove_css_class("filter-on");
            self.br.filter_button.set_tooltip_text(Some("Show Only a Kind of File or a Rating"));
        } else {
            self.br.filter_button.add_css_class("filter-on");
            self.br.filter_button.set_tooltip_text(Some(&format!("Showing {}", on.join(", "))));
        }
        self.refresh_chips();
    }

    /// The chips of Show Subfolder Contents and the filter; the row of the path bar shows
    /// while there is a path or a chip in it.
    pub fn refresh_chips(&self) {
        let chips = &self.br.chips;
        while let Some(c) = chips.first_child() {
            chips.remove(&c);
        }
        let (subfolders, filter, min_stars, mode) = {
            let st = self.state.borrow();
            (st.subfolders, st.filter.clone(), st.min_stars, st.mode)
        };
        if subfolders && mode == Mode::Browse {
            chips.append(&chip("Subfolder Contents", "win.subfolders", None));
        }
        if !filter.is_all() {
            chips.append(&chip(&filter.label(), "win.filter", Some("all")));
        }
        if min_stars > 0 {
            chips.append(&chip(&super::ratings::and_up(min_stars), "win.rating-filter", Some("0")));
        }
        // At the end of the row, also when the path bar is hidden (search).
        // Its own setting: `is_visible` is false while the row holding it is hidden.
        let path = self.br.path_scroller.get_visible();
        chips.set_hexpand(!path);
        chips.set_halign(gtk::Align::End);
        self.br.path_row.set_visible(path || chips.first_child().is_some());
    }

    /// Where a row of a long list is: the subfolder of the folder on screen
    /// for a file listed with its subfolder contents (nothing for the
    /// folder's own rows), from its disk in search results.
    pub(super) fn row_place_text(&self, row: &Row) -> String {
        let parent = ops::parent_rel(&row.rel);
        let st = self.state.borrow();
        if st.mode == Mode::Browse
            && let Location::Folder { rel, .. } = &st.location
        {
            if !row.beneath {
                return String::new();
            }
            let below = if rel.is_empty() { parent } else { parent.strip_prefix(rel.as_str()).map_or(parent, |p| p.trim_start_matches('/')) };
            return below.replace('/', " › ");
        }
        let vname = st.volumes.iter().find(|v| v.vol.id == row.volume_id).map(|v| v.vol.name.clone()).unwrap_or_default();
        if parent.is_empty() { vname } else { format!("{vname} › {}", parent.replace('/', " › ")) }
    }

    /// With Show Subfolder Contents on, what follows the folder `parent_id`
    /// at `rel`: the files below it passing the type filter and (unless
    /// hidden files are shown) not hidden, leaving out its own files.
    pub(super) fn below_part(&self, rel: &str, parent_id: i64) -> Option<Below> {
        let st = self.state.borrow();
        if !st.subfolders {
            return None;
        }
        let mut cond = vec![db::not_directly_in(parent_id)];
        cond.extend(st.files_cond());
        if !st.config.show_hidden {
            cond.push(db::not_hidden_below(rel));
        }
        Some(Below { rel: rel.to_string(), cond: cond.join(" AND ") })
    }

    /// Marks the first file from a subfolder among rows about to be listed
    /// (the list draws the band over it), unless one came before. Search
    /// results come with theirs marked (the first after the exact matches).
    pub(super) fn mark_band(&self, rows: &mut [Row]) {
        if self.state.borrow().band_id.is_some() {
            return;
        }
        if let Some(r) = rows.iter_mut().find(|r| r.beneath || r.band) {
            r.band = true;
            self.state.borrow_mut().band_id = r.id;
        }
    }

    /// The band over the files from subfolders: "In Subfolders · 412".
    pub(super) fn band_text(&self) -> String {
        let st = self.state.borrow();
        if st.mode == Mode::Search {
            // Search: every row is listed, the band's to the end.
            let from = st.band_id.and_then(|id| st.positions.get(&id).copied());
            return match from {
                Some(p) => format!("Other Matches · {}", super::sidebar::group_digits(self.br.store.n_items().saturating_sub(p) as i64)),
                None => "Other Matches".to_string(),
            };
        }
        match st.beneath_total {
            Some(n) => format!("In Subfolders · {}", super::sidebar::group_digits(n)),
            None => "In Subfolders".to_string(),
        }
    }
}

/// The header's subtitle with Show Subfolder Contents: `own` rows in the
/// folder, `below` (files, excluded folders) once counted, of `size`.
pub(super) fn subtitle(held: usize, own: i64, below: Option<(i64, i64)>, size: i64) -> String {
    let digits = super::sidebar::group_digits;
    let mut parts = Vec::new();
    match below {
        Some((files, _)) if (held as i64) < own + files => {
            parts.push(format!("{} of {} items", digits(held as i64), digits(own + files)));
            parts.push(format!("{} in subfolders", digits(files)));
        }
        Some((0, _)) => parts.push(if own == 1 { "1 item".into() } else { format!("{} items", digits(own)) }),
        Some((files, _)) => {
            parts.push(format!("{} here", digits(own)));
            parts.push(format!("{} in subfolders", digits(files)));
        }
        // The files below not counted yet.
        None if (held as i64) < own => parts.push(format!("{} of {} items here", digits(held as i64), digits(own))),
        None => parts.push(format!("{} here", digits(own))),
    }
    if size > 0 {
        parts.push(glib::format_size(size as u64).to_string());
    }
    match below.map_or(0, |b| b.1) {
        0 => {}
        1 => parts.push("1 folder not indexed".into()),
        n => parts.push(format!("{} folders not indexed", digits(n))),
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::subtitle;

    #[test]
    fn subtitles() {
        assert_eq!(subtitle(1000, 3005, None, 0), "1,000 of 3,005 items here");
        assert_eq!(subtitle(3005, 3005, None, 0), "3,005 here");
        assert_eq!(subtitle(5000, 3005, Some((5626, 0)), 0), "5,000 of 8,631 items · 5,626 in subfolders");
        assert_eq!(subtitle(8631, 3005, Some((5626, 2)), 0), "3,005 here · 5,626 in subfolders · 2 folders not indexed");
        assert_eq!(subtitle(3, 3, Some((0, 0)), 0), "3 items");
    }
}
