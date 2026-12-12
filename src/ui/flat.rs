//! Flat view (every file below the folder on screen, in one list) and the
//! file type filter, with their chips beside the path bar. Long lists (flat
//! view, search results) get thumbnails for the rows in view.

use super::browser::{Row, row_of};
use super::paging::{FIRST_PAGE, Source};
use super::{App, Listing, Location, Mode, VolumeState};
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
    pub(super) fn setup_flat(self: &Rc<Self>) {
        let flat = gio::SimpleAction::new_stateful("flat", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        flat.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                let on = !app.state.borrow().flat;
                app.set_flat(on);
            }
        });
        self.window.add_action(&flat);
        let filter = gio::SimpleAction::new_stateful("filter", Some(glib::VariantTy::STRING), &"all".to_variant());
        let weak = Rc::downgrade(self);
        filter.connect_activate(move |_, p| {
            if let (Some(app), Some(id)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                app.set_filter(TypeFilter::from_id(&id));
            }
        });
        self.window.add_action(&filter);
        let all = gio::SimpleAction::new("filter-all", None);
        let weak = Rc::downgrade(self);
        all.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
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

    /// Flat view or search results: lists that may be long.
    pub(super) fn long_list(&self) -> bool {
        let st = self.state.borrow();
        st.mode == Mode::Search || (st.flat && st.listing == Listing::Catalog)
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

    pub fn set_flat(self: &Rc<Self>, on: bool) {
        self.state.borrow_mut().flat = on;
        self.update_current_place();
        self.sync_view_actions();
        if self.state.borrow().mode == Mode::Browse {
            self.load_location(false);
        }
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

    /// The history place on screen keeps flat view and the filter as they are.
    fn update_current_place(&self) {
        let mut st = self.state.borrow_mut();
        let (flat, filter, pos) = (st.flat, st.filter.clone(), st.history_pos);
        if let Some(p) = st.history.get_mut(pos) {
            p.flat = flat;
            p.filter = filter;
        }
    }

    /// Brings the toggle, the filter's radio list, its field and the chips in
    /// line with the state.
    pub fn sync_view_actions(&self) {
        let (flat, filter) = {
            let st = self.state.borrow();
            (st.flat, st.filter.clone())
        };
        if let Some(a) = self.window.lookup_action("flat").and_downcast::<gio::SimpleAction>() {
            a.set_state(&flat.to_variant());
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
        if filter.is_all() {
            self.br.filter_button.remove_css_class("filter-on");
            self.br.filter_button.set_tooltip_text(Some("Show Only a Kind of File"));
        } else {
            self.br.filter_button.add_css_class("filter-on");
            self.br.filter_button.set_tooltip_text(Some(&format!("Showing {}", filter.label())));
        }
        self.refresh_chips();
    }

    /// The chips of flat view and the filter; the row of the path bar shows
    /// while there is a path or a chip in it.
    pub fn refresh_chips(&self) {
        let chips = &self.br.chips;
        while let Some(c) = chips.first_child() {
            chips.remove(&c);
        }
        let (flat, filter, mode) = {
            let st = self.state.borrow();
            (st.flat, st.filter.clone(), st.mode)
        };
        if flat && mode == Mode::Browse {
            chips.append(&chip("Flat View", "win.flat", None));
        }
        if !filter.is_all() {
            chips.append(&chip(&filter.label(), "win.filter", Some("all")));
        }
        // At the end of the row, also when the path bar is hidden (search).
        // Its own setting: `is_visible` is false while the row holding it is hidden.
        let path = self.br.path_scroller.get_visible();
        chips.set_hexpand(!path);
        chips.set_halign(gtk::Align::End);
        self.br.path_row.set_visible(path || chips.first_child().is_some());
    }

    /// Where a row of a long list is: below the folder on screen in flat
    /// view, from its disk in search results.
    pub(super) fn row_place_text(&self, row: &Row) -> String {
        let parent = ops::parent_rel(&row.rel);
        let st = self.state.borrow();
        if st.mode == Mode::Browse
            && st.flat
            && let Location::Folder { rel, .. } = &st.location
        {
            let below = if rel.is_empty() { parent } else { parent.strip_prefix(rel.as_str()).map_or(parent, |p| p.trim_start_matches('/')) };
            return below.replace('/', " › ");
        }
        let vname = st.volumes.iter().find(|v| v.vol.id == row.volume_id).map(|v| v.vol.name.clone()).unwrap_or_default();
        if parent.is_empty() { vname } else { format!("{vname} › {}", parent.replace('/', " › ")) }
    }

    /// Lists every file below `rel` (flat view): the first page now, the rest
    /// as one scrolls (`paging.rs`), however many there are.
    pub(super) fn load_flat(self: &Rc<Self>, vs: &VolumeState, rel: &str, sync: bool) {
        let (sql, filter) = {
            let st = self.state.borrow();
            // The type filter, and hidden files and what is in hidden folders.
            let mut sql = st.filter.sql("e.ext");
            if !st.config.show_hidden {
                let hidden = db::not_hidden_below(rel);
                sql = Some(match sql {
                    Some(s) => format!("{s} AND {hidden}"),
                    None => hidden,
                });
            }
            (sql, st.filter.clone())
        };
        let place = format!("flat:{}:{rel}:{}", vs.vol.id, filter.id());
        let volume_id = vs.vol.id;
        let mut source = Source::Flat { volume_id, rel: rel.to_string(), ext: sql.clone(), after: None };
        let (vs, rel, r) = (vs.clone(), rel.to_string(), rel.to_string());
        let count_sql = sql.clone();
        let count_rel = r.clone();
        // The first page alone, then the totals (a whole disk's count takes
        // longer than its first page): the header says "1,000 files…" until then.
        self.load_rows(
            place,
            move |conn| {
                let rows = source.read(conn, FIRST_PAGE);
                (rows, source)
            },
            move |app, (rows, source)| {
                app.br.location_col.set_title(Some("Folder"));
                app.br.location_col.set_visible(true);
                let held = rows.len();
                app.set_rows(rows);
                if vs.root.is_none() {
                    app.br.banner.set_title("This disk is not attached; files open once it is.");
                    app.br.banner.set_revealed(true);
                }
                if held == 0 {
                    if filter.is_all() {
                        app.show_status("folder-symbolic", "No Files", "There are no files below this folder.", None);
                    } else {
                        app.show_status(
                            "catalogger-filter-symbolic",
                            "No Matching Files",
                            &format!("Nothing below this folder is in “{}”.", filter.label()),
                            Some(("Show All Files", "win.filter-all")),
                        );
                    }
                } else {
                    app.apply_view();
                }
                // Bytes and excluded folders, once counted.
                let counted: Rc<std::cell::Cell<Option<(i64, i64)>>> = Rc::default();
                let known = counted.clone();
                let subtitle: Rc<dyn Fn(usize, i64) -> String> = Rc::new(move |held, total| {
                    let digits = super::sidebar::group_digits;
                    let Some((bytes, excluded)) = known.get() else { return format!("{} files…", digits(held as i64)) };
                    let files = match total {
                        1 => "1 file".to_string(),
                        t if (held as i64) < t => format!("{} of {} files", digits(held as i64), digits(t)),
                        t => format!("{} files", digits(t)),
                    };
                    let mut s = format!("{files} · {}", glib::format_size(bytes.max(0) as u64));
                    match excluded {
                        0 => {}
                        1 => s.push_str(" · 1 folder not indexed"),
                        n => s.push_str(&format!(" · {} folders not indexed", digits(n))),
                    }
                    s
                });
                // Unknown until counted: more pages may come.
                let total = if held < FIRST_PAGE { held as i64 } else { i64::MAX };
                app.start_paging(source, total, held, subtitle);
                app.count_paged(move |conn| db::subtree_count(conn, volume_id, &count_rel, count_sql.as_deref()).ok(), move |app, totals| {
                    let Some((total, bytes, excluded)) = totals else { return };
                    counted.set(Some((bytes, excluded)));
                    app.set_paged_total(total);
                });
                if sync && let Some(root) = &vs.root {
                    app.sync_folder(vs.vol.id, root.clone(), rel.clone());
                }
            },
        );
    }
}
