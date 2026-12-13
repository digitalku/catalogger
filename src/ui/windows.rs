//! Several windows, one catalog each. Every window is an `App` of its own
//! (catalog, tabs, scans, operations); `WINDOWS` holds them. Shared between
//! them: the settings (`share_config`, run on every save), the file
//! clipboard (`CLIPBOARD`, paths), and a word after a file operation, so a
//! window showing a folder of an attached disk compares it with the disk.

use super::{App, Listing, WINDOWS};
use crate::config::Config;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

thread_local! {
    /// Copy or Cut: the paths, and whether it was Cut. The app's, not a
    /// window's: pasted in a window of another catalog, they are files from
    /// outside it (as dropped from Files).
    static CLIPBOARD: RefCell<Option<(Vec<PathBuf>, bool)>> = const { RefCell::new(None) };
}

pub(super) fn clipboard() -> Option<(Vec<PathBuf>, bool)> {
    CLIPBOARD.with(|c| c.borrow().clone())
}

/// Sets (or, `None`, empties) the file clipboard; every window's Paste follows.
pub(super) fn set_clipboard(c: Option<(Vec<PathBuf>, bool)>) {
    CLIPBOARD.with(|cb| *cb.borrow_mut() = c);
    for w in windows() {
        w.update_actions();
    }
}

pub(super) fn windows() -> Vec<Rc<App>> {
    WINDOWS.with(|w| w.try_borrow().map(|w| w.clone()).unwrap_or_default())
}

/// Opens another window, on the welcome page.
pub(super) fn new_window(app: &adw::Application) -> Rc<App> {
    let ui = App::new(app);
    ui.window.present();
    // Every handler holds the app weakly; this is the one strong
    // reference, kept until the window is gone.
    WINDOWS.with(|w| w.borrow_mut().push(ui.clone()));
    // Runs only when the window's own close handler let it close (`App::new`).
    // The App holds its window, so "destroy" would not come while it is listed.
    ui.window.connect_close_request(|win| {
        let win = win.clone();
        glib::idle_add_local_once(move || forget_window(&win));
        glib::Propagation::Proceed
    });
    ui.window.connect_destroy(forget_window);
    ui
}

fn forget_window(win: &adw::ApplicationWindow) {
    // At exit the list itself may already be gone.
    let _ = WINDOWS.try_with(|w| {
        if let Ok(mut w) = w.try_borrow_mut() {
            w.retain(|a| &a.window != win);
        }
    });
}

/// The window with the catalog at `path` open, if any.
pub(super) fn window_with_catalog(path: &Path) -> Option<Rc<App>> {
    let want = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    windows().into_iter().find(|w| {
        w.catalog_dir().is_some_and(|d| std::fs::canonicalize(&d.root).unwrap_or(d.root) == want)
    })
}

/// The window to act on for something about the catalog at `path` (a
/// notification), else the first.
pub(super) fn window_for(path: &str) -> Option<Rc<App>> {
    if !path.is_empty()
        && let Some(w) = window_with_catalog(Path::new(path))
    {
        return Some(w);
    }
    windows().into_iter().next()
}

/// Run after every save of the settings: the other windows take what is
/// shared (`Config::adopt`). The window saving has its state borrowed and is
/// left as it is.
pub(super) fn share_config(cfg: &Config) {
    for w in windows() {
        if let Ok(mut st) = w.state.try_borrow_mut() {
            st.config.adopt(cfg);
        }
    }
}

impl App {
    /// After a file operation in this window: the other windows look at the
    /// folder they show again, if it is on an attached disk.
    pub(super) fn tell_other_windows(self: &Rc<Self>) {
        for w in windows() {
            if Rc::ptr_eq(&w, self) {
                continue;
            }
            let w2 = w.clone();
            glib::idle_add_local_once(move || w2.files_changed_elsewhere());
        }
    }

    fn files_changed_elsewhere(self: &Rc<Self>) {
        let Some(item) = self.current_target() else { return };
        match self.state.borrow().listing {
            Listing::Catalog => {}
            Listing::Live => {
                let app = self.clone();
                glib::idle_add_local_once(move || app.reload_view());
                return;
            }
            Listing::None => return,
        }
        self.sync_folder(item.volume_id, item.root, item.rel);
    }

    /// Closing a window while its file operation runs asks first.
    pub(super) fn confirm_close(self: &Rc<Self>) -> glib::Propagation {
        let running = self.state.borrow().op_cancel.is_some();
        if !running || self.state.borrow().closing {
            return glib::Propagation::Proceed;
        }
        let d = adw::AlertDialog::new(
            Some("Stop the File Operation?"),
            Some("A copy, move or removal is running in this window. Closing the window stops it; what is done stays done."),
        );
        d.add_responses(&[("cancel", "Keep Window"), ("close", "Stop and Close")]);
        d.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, r| {
            let Some(app) = weak.upgrade() else { return };
            if r == "close" {
                if let Some(c) = &app.state.borrow().op_cancel {
                    c.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                app.state.borrow_mut().closing = true;
                app.window.close();
            }
        });
        d.present(Some(&self.window));
        glib::Propagation::Stop
    }
}
