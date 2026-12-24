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
use std::collections::VecDeque;
use std::rc::Rc;

/// The first page, and each one after it.
pub const FIRST_PAGE: usize = 1000;
pub const PAGE: usize = 2000;
/// A list longer than this asks before Select All loads all of it.
const ASK_ABOVE: i64 = 50_000;
/// Show in Folder pages towards an item this far at most.
pub(super) const PICK_LIMIT: u32 = 50_000;

/// Where the pages come from, and where the next one starts.
#[derive(Clone, Debug)]
pub enum Source {
    /// A folder's rows; with `below` (Show Subfolder Contents), the files
    /// in its subfolders follow once they run out, in the same page. `live`:
    /// its code files read from the disk (Exclude Code Files from Index),
    /// in `list_key` order, each put among the rows where it sorts.
    Folder {
        volume_id: i64,
        parent_id: i64,
        filter: db::ListFilter,
        after: Option<db::FolderKey>,
        below: Option<Below>,
        live: VecDeque<Row>,
    },
    /// Files and links below `rel`, in path order, passing `cond`.
    Subtree { volume_id: i64, rel: String, cond: Option<String>, after: Option<String> },
}

/// The second part of Show Subfolder Contents: the folder's path and the
/// condition for the files below it (type filter, hidden files, and not the
/// folder's own files, which the first part listed).
#[derive(Clone, Debug)]
pub struct Below {
    pub rel: String,
    pub cond: String,
}

impl Source {
    /// Reads the next page (on a worker) and moves past it: rows with their
    /// exclude reasons, tags, notes and identical-copy marks.
    pub fn read(&mut self, conn: &Connection, limit: usize) -> Vec<Row> {
        let mut rows: Vec<Row> = match self {
            Source::Folder { volume_id, parent_id, filter, after, below, live } => {
                let entries = db::children_page(conn, *volume_id, *parent_id, filter, after.as_ref(), limit).unwrap_or_default();
                let ran_out = entries.len() < limit;
                if let Some(last) = entries.last() {
                    *after = Some(db::FolderKey::of(last));
                }
                let rules = entries.iter().any(|e| e.kind == db::KIND_EXCLUDED).then(|| ExcludeRules::load(conn, *volume_id));
                let rows: Vec<Row> = entries
                    .into_iter()
                    .filter_map(|e| match &rules {
                        Some(r) => reasoned(Row::from_entry(e), true, r),
                        None => Some(Row::from_entry(e)),
                    })
                    .collect();
                let mut rows = merge_live(rows, live, ran_out);
                // The folder ran out: on into the files below it, in this page.
                if ran_out && let Some(b) = below.take() {
                    let mut next = Source::Subtree { volume_id: *volume_id, rel: b.rel, cond: Some(b.cond), after: None };
                    let more = next.read_entries(conn, limit.saturating_sub(rows.len()));
                    rows.extend(more);
                    *self = next;
                }
                rows
            }
            Source::Subtree { .. } => self.read_entries(conn, limit),
        };
        super::tags::fill_marks(conn, &mut rows);
        rows
    }

    /// A page below a folder (`Subtree`), its rows marked as such.
    fn read_entries(&mut self, conn: &Connection, limit: usize) -> Vec<Row> {
        let Source::Subtree { volume_id, rel, cond, after } = self else { return Vec::new() };
        let entries = db::subtree_page(conn, *volume_id, rel, cond.as_deref(), after.as_deref(), limit).unwrap_or_default();
        if let Some(last) = entries.last() {
            *after = Some(last.path.clone());
        }
        entries
            .into_iter()
            .map(|e| {
                let mut r = Row::from_entry(e);
                r.beneath = true;
                r
            })
            .collect()
    }
}

/// Where a row of a folder sorts: folders first, then by name as SQLite's
/// `NOCASE` compares (ASCII letters folded), as `db::children_page` orders.
pub fn list_key(r: &Row) -> (bool, String) {
    (!r.is_folder_like(), r.name.to_ascii_lowercase())
}

/// A page of a folder's rows with the live ones that sort among them put in
/// place; once the folder ran out (`all`), the rest of them at its end.
fn merge_live(rows: Vec<Row>, live: &mut VecDeque<Row>, all: bool) -> Vec<Row> {
    if live.is_empty() {
        return rows;
    }
    let mut out = Vec::with_capacity(rows.len() + live.len());
    for r in rows {
        let key = list_key(&r);
        while live.front().is_some_and(|l| list_key(l) < key) {
            out.extend(live.pop_front());
        }
        out.push(r);
    }
    if all {
        out.extend(live.drain(..));
    }
    out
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
        let sc = if self.state.borrow().shows_list() { &self.br.list_scroller } else { &self.br.grid_scroller };
        let adj = sc.vadjustment();
        // Within about two screens of the last row (or nothing to scroll yet).
        if adj.value() + adj.page_size() * 3.0 >= adj.upper() {
            self.more_rows();
        }
        // At the last row held while the next page is still read: say so.
        let busy = self.state.borrow().paging.as_ref().is_some_and(|p| p.busy);
        if busy && adj.upper() > adj.page_size() && adj.value() + adj.page_size() >= adj.upper() - 8.0 {
            self.br.more_pill.set_visible(true);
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
                super::loader::test_slowness();
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                let rows = source.read(&conn, PAGE);
                (rows, source)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            app.br.spinner.set_visible(false);
            app.br.more_pill.set_visible(false);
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
            app.find_again(true);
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
            self.focus_item(pos);
            // A dialog still closing (New Folder's name) gives the focus back
            // to what had it before: the item's again after that.
            if let Some(d) = self.window.visible_dialog() {
                let weak = Rc::downgrade(self);
                d.connect_closed(move |_| {
                    let weak = weak.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(app) = weak.upgrade()
                            && let Some(pos) = app.state.borrow().positions.get(&id).copied()
                            && app.br.selection.is_selected(pos)
                        {
                            app.focus_item(pos);
                        }
                    });
                });
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{KIND_DIR, KIND_FILE, upsert_entry};

    /// Pages of a folder with Show Subfolder Contents: its own rows, then the
    /// files below, with no row lost or repeated where a page crosses over.
    #[test]
    fn folder_then_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let c = db::open(&dir.path().join("catalogger.db")).unwrap();
        let v = db::add_volume(
            &c,
            &db::NewVolume {
                name: "Disk".into(),
                fs_uuid: Some("u1".into()),
                fs_label: None,
                fs_type: None,
                capacity: 0,
                root_rel: "/".into(),
                last_path: "/media/disk".into(),
            },
        )
        .unwrap();
        let root = upsert_entry(&c, v, None, "", "", KIND_DIR, 0, None, 1).unwrap();
        let p = upsert_entry(&c, v, Some(root), "P", "P", KIND_DIR, 0, None, 1).unwrap();
        let a = upsert_entry(&c, v, Some(p), "A", "P/A", KIND_DIR, 0, None, 1).unwrap();
        let b = upsert_entry(&c, v, Some(a), "B", "P/A/B", KIND_DIR, 0, None, 1).unwrap();
        upsert_entry(&c, v, Some(p), "x.jpg", "P/x.jpg", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(p), "y.jpg", "P/y.jpg", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(a), "a1.jpg", "P/A/a1.jpg", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(b), "b1.jpg", "P/A/B/b1.jpg", KIND_FILE, 1, None, 1).unwrap();
        upsert_entry(&c, v, Some(root), "z.jpg", "z.jpg", KIND_FILE, 1, None, 1).unwrap();

        let below = Some(Below { rel: "P".into(), cond: db::not_directly_in(p) });
        // Code files read from the disk, put among the folder's own files.
        let md = std::fs::metadata(dir.path()).unwrap();
        let live: VecDeque<Row> =
            ["m.js", "zz.py"].iter().map(|n| Row::from_live(v, "P", n.to_string(), db::KIND_FILE, &md)).collect();
        let filter = db::ListFilter { ext: None, hide_excluded: false, hide_hidden: false };
        let whole = |page: usize| {
            let mut s = Source::Folder { volume_id: v, parent_id: p, filter: filter.clone(), after: None, below: below.clone(), live: live.clone() };
            let mut out = Vec::new();
            loop {
                let rows = s.read(&c, page);
                let n = rows.len();
                out.extend(rows.into_iter().map(|r| (r.rel, r.beneath)));
                if n < page {
                    return out;
                }
            }
        };
        let want: Vec<(String, bool)> = [
            ("P/A", false),
            ("P/m.js", false),
            ("P/x.jpg", false),
            ("P/y.jpg", false),
            ("P/zz.py", false),
            ("P/A/B/b1.jpg", true),
            ("P/A/a1.jpg", true),
        ]
            .iter()
            .map(|(p, b)| (p.to_string(), *b))
            .collect();
        for page in 1..=6 {
            assert_eq!(whole(page), want, "pages of {page}");
        }
    }
}
