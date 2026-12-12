//! Lists read off the UI thread: a folder, flat view, search results and
//! excluded folders read from the disk are built on a worker with the
//! catalog's second connection (`Reader`), then shown. A newer load
//! interrupts the one running, and an old answer is dropped. A load that
//! takes longer than 150 ms shows a spinner; until then the old list stays,
//! so quick ones do not flicker.

use super::App;
use crate::catalog::CatalogDir;
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use rusqlite::{Connection, InterruptHandle};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a load may take before the spinner shows.
const SPINNER_AFTER: Duration = Duration::from_millis(150);

/// The catalog's reading connection, used by one load at a time.
pub struct Reader {
    pub(super) conn: Arc<Mutex<Connection>>,
    interrupt: InterruptHandle,
}

impl Reader {
    pub fn open(dir: &CatalogDir) -> rusqlite::Result<Self> {
        let conn = db::open(&dir.db_path())?;
        conn.execute_batch("PRAGMA query_only = ON;")?;
        let interrupt = conn.get_interrupt_handle();
        Ok(Self { conn: Arc::new(Mutex::new(conn)), interrupt })
    }
}

/// What the spinner covers: the same place (the old rows stay, dimmed) or
/// a new one (a spinner page instead of another place's files).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    SamePlace,
    NewPlace,
}

impl App {
    /// Builds rows with `work` on a worker, then calls `show` with them,
    /// unless another load started meanwhile. `place` names what is loaded
    /// (`shown_place` once shown), to tell a reload from a new place.
    pub(super) fn load_rows<T: Send + 'static>(
        self: &Rc<Self>,
        place: String,
        work: impl FnOnce(&Connection) -> T + Send + 'static,
        show: impl FnOnce(&Rc<App>, T) + 'static,
    ) {
        let (conn, seq, wait) = {
            let mut st = self.state.borrow_mut();
            let wait = if st.shown_place == place { Wait::SamePlace } else { Wait::NewPlace };
            let Some(cat) = &st.catalog else { return };
            // The load before this one is of no use any more.
            cat.reader.interrupt.interrupt();
            let conn = cat.reader.conn.clone();
            st.load_seq += 1;
            st.loading = true;
            (conn, st.load_seq, wait)
        };
        // The rows on screen belong to the place being left: not clicked meanwhile.
        self.br.stack.set_can_target(false);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SPINNER_AFTER, move || {
            if let Some(app) = weak.upgrade()
                && app.state.borrow().loading
                && app.state.borrow().load_seq == seq
            {
                app.show_loading(wait);
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let out = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                work(&conn)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            if app.state.borrow().load_seq != seq {
                return;
            }
            app.state.borrow_mut().loading = false;
            app.hide_loading();
            if let Ok(rows) = out {
                show(&app, rows);
                app.state.borrow_mut().shown_place = place;
            }
            let after = std::mem::take(&mut app.state.borrow_mut().after_load);
            for f in after {
                f(&app);
            }
        });
    }

    /// Runs `f` once the list being loaded is shown (at once if none is).
    pub(super) fn after_load(self: &Rc<Self>, f: impl FnOnce(&Rc<App>) + 'static) {
        if self.state.borrow().loading {
            self.state.borrow_mut().after_load.push(Box::new(f));
        } else {
            f(self);
        }
    }

    /// Forgets a load on its way: its answer is not shown.
    pub(super) fn cancel_load(&self) {
        let mut st = self.state.borrow_mut();
        if st.loading {
            if let Some(cat) = &st.catalog {
                cat.reader.interrupt.interrupt();
            }
            st.load_seq += 1;
            st.loading = false;
            st.after_load.clear();
        }
        // Pages of the list before are of no use any more.
        if st.paging.take().is_some_and(|p| p.busy)
            && let Some(cat) = &st.catalog
        {
            cat.reader.interrupt.interrupt();
        }
        drop(st);
        self.hide_loading();
    }

    fn show_loading(&self, wait: Wait) {
        let search = self.state.borrow().mode == super::Mode::Search;
        if search {
            self.br.search_spinner.set_visible(true);
        } else {
            self.br.spinner.set_visible(true);
        }
        match wait {
            Wait::SamePlace => self.br.stack.add_css_class("loading"),
            Wait::NewPlace => {
                self.br.title.set_subtitle("Loading…");
                self.br.status.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&self.br.status))));
                self.br.status.set_title("Loading…");
                self.br.status.set_description(None);
                self.br.status.set_child(None::<&gtk::Widget>);
                self.br.stack.set_visible_child_name("status");
            }
        }
    }

    fn hide_loading(&self) {
        self.br.spinner.set_visible(false);
        self.br.search_spinner.set_visible(false);
        self.br.stack.remove_css_class("loading");
        self.br.stack.set_can_target(true);
        if self.br.status.paintable().is_some() {
            self.br.status.set_paintable(None::<&gtk::gdk::Paintable>);
        }
    }
}
