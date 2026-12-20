//! This Folder, Including Not Indexed (`SCOPE_DISK`): after This Folder's
//! results from the catalog, a walk of the disk (`diskfind.rs`, on a thread
//! of its own) adds the not-indexed items whose names match, dimmed as code
//! files are when browsing. They arrive in batches and are put among the
//! results where they rank; the subtitle says how many and that the disk is
//! being searched, and the stop button in the search bar ends the walk.
//! Any new list (`cancel_load`) stops it.

use super::App;
use super::browser::{CODE_REASON, Row};
use crate::diskfind::{Hit, Walk, Why};
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// At most this many not-indexed results are listed (all are counted).
const DISK_LIMIT: usize = 2000;
/// Why an item inside an excluded folder is not in the catalog.
pub const EXCLUDED_REASON: &str = "Not indexed: inside an excluded folder";

/// The walk under way, or the last one's count.
pub struct DiskSearch {
    pub cancel: Arc<AtomicBool>,
    /// The list load it belongs to (`State::load_seq`).
    pub seq: u64,
    pub found: usize,
    pub shown: usize,
    pub running: bool,
}

/// What the catalog side reads for a walk: the excluded folders below the
/// searched folder, and whether code files are left out.
pub struct DiskPrep {
    pub excluded: Vec<String>,
    pub code: bool,
}

enum Msg {
    Hits(Vec<Hit>),
    Done(usize),
}

impl DiskPrep {
    /// Read on the catalog's worker with the search.
    pub fn read(conn: &rusqlite::Connection, volume_id: i64, folder: &str) -> Self {
        let mut excluded: Vec<String> = crate::db::excluded_below(conn, volume_id, folder).unwrap_or_default();
        excluded.sort();
        Self { excluded, code: crate::db::exclude_code(conn) }
    }
}

impl App {
    /// Starts the walk for the search just shown, if there is anything the
    /// catalog does not hold there.
    pub(super) fn start_disk_search(self: &Rc<Self>, volume_id: i64, folder: String, query: &str, prep: DiskPrep) {
        self.stop_disk_search();
        let Some(root) = self.volume(volume_id).and_then(|v| v.root) else { return };
        let Ok(Some(node)) = crate::query::parse(query) else { return };
        let (filter, min_stars, hide_hidden, seq) = {
            let st = self.state.borrow();
            (st.filter.clone(), st.min_stars, !st.config.show_hidden, st.load_seq)
        };
        let walk = Walk {
            root,
            folder,
            folders: crate::db::positive_terms(&node) > 1,
            node: node.clone(),
            filter,
            hide_hidden,
            code: prep.code,
            excluded: prep.excluded,
            cancel: Arc::default(),
        };
        // Nothing to walk, or a rating asked for (nothing on the disk has one).
        if !walk.needed() || min_stars > 0 {
            return;
        }
        let cancel = walk.cancel.clone();
        self.state.borrow_mut().disk_search = Some(DiskSearch { cancel: cancel.clone(), seq, found: 0, shown: 0, running: true });
        self.br.disk_stop.set_visible(true);
        self.set_search_subtitle();
        let (tx, rx) = async_channel::unbounded::<Msg>();
        std::thread::spawn(move || {
            let mut batch = Vec::new();
            let mut last = Instant::now();
            let mut found = 0;
            walk.run(|hit| {
                found += 1;
                if found <= DISK_LIMIT {
                    batch.push(hit);
                }
                if !batch.is_empty() && (batch.len() >= 200 || last.elapsed() > Duration::from_millis(100)) {
                    last = Instant::now();
                    if tx.send_blocking(Msg::Hits(std::mem::take(&mut batch))).is_err() {
                        return false;
                    }
                }
                true
            });
            if !batch.is_empty() {
                let _ = tx.send_blocking(Msg::Hits(batch));
            }
            let _ = tx.send_blocking(Msg::Done(found));
        });
        let ranker = crate::rank::Ranker::new(&node);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(app) = weak.upgrade() else { return };
                let current = app.state.borrow().disk_search.as_ref().is_some_and(|d| d.seq == seq && !d.cancel.load(Ordering::Relaxed));
                if !current {
                    return;
                }
                match msg {
                    Msg::Hits(hits) => {
                        let n = hits.len();
                        let rows: Vec<Row> = hits.into_iter().map(|h| row_of(volume_id, h)).collect();
                        app.insert_ranked(rows, |r| key(ranker.as_ref(), r));
                        if let Some(d) = app.state.borrow_mut().disk_search.as_mut() {
                            d.shown += n;
                            d.found = d.found.max(d.shown);
                        }
                    }
                    Msg::Done(found) => {
                        if let Some(d) = app.state.borrow_mut().disk_search.as_mut() {
                            d.found = found;
                            d.running = false;
                        }
                        app.br.disk_stop.set_visible(false);
                    }
                }
                app.set_search_subtitle();
            }
        });
    }

    /// Ends the walk under way, keeping what it found.
    pub(super) fn stop_disk_search(&self) {
        let mut st = self.state.borrow_mut();
        if let Some(d) = st.disk_search.as_mut().filter(|d| d.running) {
            d.cancel.store(true, Ordering::Relaxed);
            d.running = false;
        }
        drop(st);
        self.br.disk_stop.set_visible(false);
    }

    /// The search's subtitle: the catalog's count (`State::search_base`),
    /// then the disk's.
    pub(super) fn set_search_subtitle(&self) {
        let st = self.state.borrow();
        let digits = super::sidebar::group_digits;
        let mut s = st.search_base.clone();
        if let Some(d) = st.disk_search.as_ref().filter(|d| d.seq == st.load_seq) {
            let stopped = !d.running && d.cancel.load(Ordering::Relaxed);
            let part = match (d.running, d.found) {
                (true, 0) => "searching the disk…".to_string(),
                (true, n) => format!("{} not indexed, searching the disk…", digits(n as i64)),
                (false, n) if stopped => format!("{} not indexed, the disk's search stopped", digits(n as i64)),
                (false, 0) => String::new(),
                (false, n) if n > d.shown => format!("first {} of {} not indexed", digits(d.shown as i64), digits(n as i64)),
                (false, n) => format!("{} not indexed", digits(n as i64)),
            };
            // Nothing in the catalog: the disk's count alone.
            if d.found > 0 && s == "No results" {
                s.clear();
            }
            s = match (s.is_empty(), part.is_empty()) {
                (_, true) => s,
                (true, false) => part,
                (false, false) => format!("{s} · {part}"),
            };
        }
        drop(st);
        self.br.title.set_subtitle(&s);
    }

    /// Puts rows among those listed, where `key` sorts them (the list is in
    /// that order), and shows the list if it was empty.
    fn insert_ranked(self: &Rc<Self>, mut rows: Vec<Row>, key: impl Fn(&Row) -> (u8, bool, String)) {
        let store = &self.br.store;
        let was_empty = store.n_items() == 0;
        let keys: Vec<(u8, bool, String)> = (0..store.n_items())
            .filter_map(|i| store.item(i).and_downcast::<glib::BoxedAnyObject>().map(|o| key(&o.borrow::<Row>())))
            .collect();
        rows.sort_by_cached_key(&key);
        let at: Vec<u32> = rows.iter().map(|r| keys.partition_point(|k| k <= &key(r)) as u32).collect();
        for (p, r) in at.into_iter().zip(rows).rev() {
            store.insert(p, &glib::BoxedAnyObject::new(r));
        }
        let positions = (0..store.n_items())
            .filter_map(|i| {
                let o = store.item(i).and_downcast::<glib::BoxedAnyObject>()?;
                let id = o.borrow::<Row>().id?;
                Some((id, i))
            })
            .collect();
        self.state.borrow_mut().positions = positions;
        self.update_grid_divider(false);
        if was_empty && store.n_items() > 0 {
            let list = self.state.borrow().shows_list();
            self.br.stack.set_visible_child_name(if list { "list" } else { "grid" });
        }
    }
}

/// Where a result sorts, as `db::search_ranked` orders: by rank, folders
/// first, then by name; by name alone when the query has nothing to rank by.
fn key(ranker: Option<&crate::rank::Ranker>, r: &Row) -> (u8, bool, String) {
    match ranker {
        Some(k) => (k.rank(&r.name, r.is_folder_like(), &r.rel), !r.is_folder_like(), r.name.to_ascii_lowercase()),
        None => (0, false, r.name.to_ascii_lowercase()),
    }
}

fn row_of(volume_id: i64, h: Hit) -> Row {
    let mut r = Row::not_in_catalog(volume_id, h.rel, h.name, h.kind, h.size, h.mtime);
    r.exclude_reason = Some(match h.why {
        Why::Code => CODE_REASON.into(),
        Why::Excluded => EXCLUDED_REASON.into(),
    });
    r
}
