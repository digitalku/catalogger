//! Long lists load by pages as one scrolls (as Roost does): a folder or flat
//! view shows its first page, and the next one is read when the view comes
//! near the end of what is held. Keyset paging (`db::children_page`,
//! `db::subtree_page`): each page starts after the last row held, so page
//! 9,000 costs what page 1 does. One page in flight at a time; a new place
//! drops the pages (`State::paging` is cleared by `set_rows` and
//! `cancel_load`, and an answer for an older load is ignored).

use super::browser::{ExcludeRules, Row, reasoned};
use super::{AfterLoad, App};
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use rusqlite::Connection;
use std::rc::Rc;

/// The first page, and each one after it.
pub const FIRST_PAGE: usize = 1000;
pub const PAGE: usize = 2000;
/// A list longer than this asks before Select All loads all of it.
const ASK_ABOVE: i64 = 50_000;
/// Show in Folder pages towards an item this far at most.
const PICK_LIMIT: u32 = 50_000;

/// Where the pages come from, and where the next one starts.
#[derive(Clone, Debug)]
pub enum Source {
    Folder { volume_id: i64, parent_id: i64, filter: db::ListFilter, after: Option<db::FolderKey> },
    Flat { volume_id: i64, rel: String, ext: Option<String>, after: Option<String> },
}

impl Source {
    /// Reads the next page (on a worker) and moves past it: rows with their
    /// exclude reasons, tags, notes and identical-copy marks.
    pub fn read(&mut self, conn: &Connection, limit: usize) -> Vec<Row> {
        let mut rows: Vec<Row> = match self {
            Source::Folder { volume_id, parent_id, filter, after } => {
                let entries = db::children_page(conn, *volume_id, *parent_id, filter, after.as_ref(), limit).unwrap_or_default();
                if let Some(last) = entries.last() {
                    *after = Some(db::FolderKey::of(last));
                }
                let rules = entries.iter().any(|e| e.kind == db::KIND_EXCLUDED).then(|| ExcludeRules::load(conn, *volume_id));
                entries
                    .into_iter()
                    .filter_map(|e| match &rules {
                        Some(r) => reasoned(Row::from_entry(e), true, r),
                        None => Some(Row::from_entry(e)),
                    })
                    .collect()
            }
            Source::Flat { volume_id, rel, ext, after } => {
                let entries = db::subtree_page(conn, *volume_id, rel, ext.as_deref(), after.as_deref(), limit).unwrap_or_default();
                if let Some(last) = entries.last() {
                    *after = Some(last.path.clone());
                }
                entries.into_iter().map(Row::from_entry).collect()
            }
        };
        super::tags::fill_marks(conn, &mut rows);
        rows
    }
}

/// The paged list on screen.
pub struct Paging {
    /// The load it belongs to (`State::load_seq`).
    pub seq: u64,
    pub source: Source,
    /// Rows in the whole list.
    pub total: i64,
    pub done: bool,
    /// A page is being read.
    pub busy: bool,
    /// Keep reading pages until the end (Select All).
    pub want_all: bool,
    /// The header's subtitle for so many rows held of `total`.
    pub subtitle: Rc<dyn Fn(usize, i64) -> String>,
    /// Run after the next page arrives (each one re-registers if it must wait more).
    pub on_page: Vec<AfterLoad>,
}

impl App {
    /// Starts paging the list just shown (its first page, `held` rows).
    pub(super) fn start_paging(self: &Rc<Self>, source: Source, total: i64, held: usize, subtitle: Rc<dyn Fn(usize, i64) -> String>) {
        let done = held as i64 >= total || held < FIRST_PAGE;
        self.br.title.set_subtitle(&subtitle(held, total));
        let seq = self.state.borrow().load_seq;
        self.state.borrow_mut().paging =
            Some(Paging { seq, source, total, done, busy: false, want_all: false, subtitle, on_page: Vec::new() });
        // A tall window may show the whole first page: then the next is needed now.
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || {
            if let Some(app) = weak.upgrade() {
                app.check_more();
            }
        });
    }

    /// Counts something about the paged list on screen on a worker (its total),
    /// then `done` on the UI thread unless the list changed meanwhile.
    pub(super) fn count_paged<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce(&Connection) -> T + Send + 'static,
        done: impl FnOnce(&Rc<App>, T) + 'static,
    ) {
        let (conn, seq) = {
            let st = self.state.borrow();
            let (Some(c), Some(p)) = (st.catalog.as_ref(), st.paging.as_ref()) else { return };
            (c.reader.conn.clone(), p.seq)
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let out = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                work(&conn)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            let current = app.state.borrow().paging.as_ref().is_some_and(|p| p.seq == seq);
            if let (true, Ok(v)) = (current, out) {
                done(&app, v);
            }
        });
    }

    /// The paged list's total, once known; the header follows.
    pub(super) fn set_paged_total(&self, total: i64) {
        let held = self.br.store.n_items() as usize;
        let subtitle = {
            let mut st = self.state.borrow_mut();
            let Some(p) = st.paging.as_mut() else { return };
            p.total = total;
            p.done = p.done || held as i64 >= total;
            p.subtitle.clone()
        };
        self.br.title.set_subtitle(&subtitle(held, total));
    }

    /// Whether more rows are coming for the list on screen.
    pub(super) fn paging_more(&self) -> bool {
        self.state.borrow().paging.as_ref().is_some_and(|p| !p.done)
    }

    /// A long paged list (thumbnails then follow the rows in view).
    pub(super) fn paged_long(&self) -> bool {
        self.state.borrow().paging.as_ref().is_some_and(|p| p.total > FIRST_PAGE as i64)
    }

    /// Reads the next page if the view is near the end of what is held.
    pub(super) fn check_more(self: &Rc<Self>) {
        if !self.paging_more() {
            return;
        }
        let sc = if self.state.borrow().config.view == "list" { &self.br.list_scroller } else { &self.br.grid_scroller };
        let adj = sc.vadjustment();
        // Within about two screens of the last row (or nothing to scroll yet).
        if adj.value() + adj.page_size() * 3.0 >= adj.upper() {
            self.more_rows();
        }
    }

    /// Reads the next page on a worker and appends it.
    pub(super) fn more_rows(self: &Rc<Self>) {
        let (conn, mut source, seq) = {
            let mut st = self.state.borrow_mut();
            let Some(conn) = st.catalog.as_ref().map(|c| c.reader.conn.clone()) else { return };
            let Some(p) = st.paging.as_mut() else { return };
            if p.done || p.busy {
                return;
            }
            p.busy = true;
            (conn, p.source.clone(), p.seq)
        };
        self.br.spinner.set_visible(true);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let out = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                let rows = source.read(&conn, PAGE);
                (rows, source)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            app.br.spinner.set_visible(false);
            let current = app.state.borrow().paging.as_ref().is_some_and(|p| p.seq == seq) && app.state.borrow().load_seq == seq;
            let Ok((rows, source)) = out else { return };
            if !current {
                return;
            }
            let n = rows.len();
            app.append_rows(rows);
            let held = app.br.store.n_items() as usize;
            let (subtitle, total, want_all, waiting) = {
                let mut st = app.state.borrow_mut();
                let p = st.paging.as_mut().unwrap();
                p.busy = false;
                p.source = source;
                p.done = n < PAGE || held as i64 >= p.total;
                (p.subtitle.clone(), p.total, p.want_all && !p.done, std::mem::take(&mut p.on_page))
            };
            app.br.title.set_subtitle(&subtitle(held, total));
            for f in waiting {
                f(&app);
            }
            if want_all {
                app.more_rows();
            } else {
                app.check_more();
            }
        });
    }

    /// Selects the row of entry `id` and scrolls to it; in a paged list it
    /// pages towards it first, as far as `PICK_LIMIT`.
    pub(super) fn select_entry(self: &Rc<Self>, id: i64) {
        let pos = self.state.borrow().positions.get(&id).copied();
        if let Some(pos) = pos {
            self.br.selection.select_item(pos, true);
            self.scroll_view_to(pos, gtk::ListScrollFlags::FOCUS);
            return;
        }
        if self.paging_more() && self.br.store.n_items() < PICK_LIMIT {
            if let Some(p) = self.state.borrow_mut().paging.as_mut() {
                p.on_page.push(Box::new(move |app| app.select_entry(id)));
            }
            self.more_rows();
        }
    }

    /// Select All: every row of the place, loading the rest first; a very
    /// long list asks before.
    pub(super) fn select_all_rows(self: &Rc<Self>) {
        let total = self.state.borrow().paging.as_ref().filter(|p| !p.done).map(|p| p.total);
        let Some(total) = total else {
            self.br.selection.select_all();
            return;
        };
        let load = |app: &Rc<App>| {
            if let Some(p) = app.state.borrow_mut().paging.as_mut() {
                p.want_all = true;
                p.on_page.push(Box::new(select_when_done));
            }
            app.more_rows();
        };
        if total > ASK_ABOVE {
            // Not counted yet (flat view counts after its first page): no number.
            let n = if total == i64::MAX { String::new() } else { format!("{} ", super::sidebar::group_digits(total)) };
            self.confirm_plain(
                &format!("Select All {n}Items?"),
                "Every row is loaded first, which takes a moment for a list this long.",
                "Select All",
                load,
            );
        } else {
            load(self);
        }
    }
}

/// Re-registered after each page until the list is whole, then selects it.
fn select_when_done(app: &Rc<App>) {
    if app.paging_more() {
        if let Some(p) = app.state.borrow_mut().paging.as_mut() {
            p.on_page.push(Box::new(select_when_done));
        }
    } else {
        app.br.selection.select_all();
    }
}
