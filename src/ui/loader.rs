//! Lists read off the UI thread: a folder, flat view, search results and
//! excluded folders read from the disk are built on a worker with the
//! catalog's second connection (`Reader`), then shown. A newer load
//! interrupts the one running, and an old answer is dropped. A thin line
//! across the files starts at once (fading in, so a quick load hardly shows
//! it); a load that takes longer than 150 ms shows a spinner, kept at least
//! 300 ms so it does not blink, and after 500 ms the subtitle says what it
//! waits for. Until then the old list stays, so quick ones do not flicker.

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
/// Once shown, the spinner stays at least this long.
const SPINNER_AT_LEAST: Duration = Duration::from_millis(300);
/// How long a load may take before the subtitle says what it waits for.
const SAY_AFTER: Duration = Duration::from_millis(500);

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

/// Headless checks of the waiting signs: `CATALOGGER_SLOW_LOAD=ms` makes
/// every list read (and page) take that much longer.
pub(super) fn test_slowness() {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let ms = *MS.get_or_init(|| std::env::var("CATALOGGER_SLOW_LOAD").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms));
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
        self.start_load_line(seq);
        if wait == Wait::NewPlace {
            self.close_find(false);
        }
        let still = move |app: &App| app.state.borrow().loading && app.state.borrow().load_seq == seq;
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SPINNER_AFTER, move || {
            if let Some(app) = weak.upgrade()
                && still(&app)
            {
                app.show_loading(wait);
            }
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SAY_AFTER, move || {
            if let Some(app) = weak.upgrade()
                && still(&app)
            {
                app.say_loading();
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let out = gio::spawn_blocking(move || {
                test_slowness();
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                work(&conn)
            })
            .await;
            let Some(mut app) = weak.upgrade() else { return };
            if app.state.borrow().load_seq != seq {
                return;
            }
            // A spinner just shown stays a moment, not to blink.
            let shown = app.state.borrow().loading_shown.map(|t| t.elapsed());
            if let Some(d) = shown
                && d < SPINNER_AT_LEAST
            {
                drop(app);
                glib::timeout_future(SPINNER_AT_LEAST - d).await;
                let Some(again) = weak.upgrade() else { return };
                app = again;
                if app.state.borrow().load_seq != seq {
                    return;
                }
            }
            app.state.borrow_mut().loading = false;
            app.hide_loading();
            if let Ok(rows) = out {
                show(&app, rows);
                app.state.borrow_mut().shown_place = place;
            }
            app.find_again(false);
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
        // A walk of the disk belongs to the list it adds to.
        self.stop_disk_search();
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

    /// The line across the files: shown at once, faded in, pulsed while
    /// load `seq` runs. Not with the system's animations off.
    fn start_load_line(self: &Rc<Self>, seq: u64) {
        if !gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
            return;
        }
        let line = &self.br.load_line;
        if line.is_visible() {
            return;
        }
        line.set_fraction(0.0);
        line.set_pulse_step(0.08);
        line.set_visible(true);
        // A frame later, so the fade-in runs.
        let l = line.clone();
        glib::idle_add_local_once(move || l.add_css_class("shown"));
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(100), move || {
            let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
            let busy = {
                let st = app.state.borrow();
                st.load_seq >= seq && (st.loading || st.paging.as_ref().is_some_and(|p| p.busy))
            };
            if !busy || !app.br.load_line.is_visible() {
                return glib::ControlFlow::Break;
            }
            app.br.load_line.pulse();
            glib::ControlFlow::Continue
        });
    }

    /// The subtitle says what a long load waits for: a slow disk explains itself.
    fn say_loading(&self) {
        let text = match self.state.borrow().loading_from.as_deref() {
            Some(disk) => format!("Reading from “{disk}”…"),
            None => "Loading…".to_string(),
        };
        let before = self.br.title.subtitle().to_string();
        if before != text {
            self.state.borrow_mut().subtitle_before.get_or_insert(before);
            self.br.title.set_subtitle(&text);
        }
    }

    fn show_loading(&self, wait: Wait) {
        self.state.borrow_mut().loading_shown = Some(std::time::Instant::now());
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
        let before = {
            let mut st = self.state.borrow_mut();
            st.loading_shown = None;
            st.loading_from = None;
            st.subtitle_before.take()
        };
        // Back to what it said (the list shown sets its own after this).
        if let Some(s) = before {
            let now = self.br.title.subtitle();
            if now.starts_with("Loading") || now.starts_with("Reading from") {
                self.br.title.set_subtitle(&s);
            }
        }
        self.br.load_line.remove_css_class("shown");
        self.br.load_line.set_visible(false);
        self.br.more_pill.set_visible(false);
        self.br.spinner.set_visible(false);
        self.br.search_spinner.set_visible(false);
        self.br.stack.remove_css_class("loading");
        self.br.stack.set_can_target(true);
        if self.br.status.paintable().is_some() {
            self.br.status.set_paintable(None::<&gtk::gdk::Paintable>);
        }
    }
}
