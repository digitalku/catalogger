//! The window. `App` holds the widgets and the state; its methods are spread
//! over the modules here by area.

mod actions;
mod browser;
mod dialogs;
mod jobs;
mod sidebar;
mod test_hook;
mod welcome;

use crate::catalog::CatalogDir;
use crate::config::Config;
use crate::db;
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub const APP_ID: &str = "com.digitalku.catalogger";

pub struct Catalog {
    pub dir: CatalogDir,
    pub conn: rusqlite::Connection,
}

#[derive(Clone, Debug)]
pub struct VolumeState {
    pub vol: db::Volume,
    /// Where it is mounted now; `None` when it is not attached.
    pub root: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Location {
    Nothing,
    Folder { volume_id: i64, rel: String },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Browse,
    Search,
}

/// How the folder on screen is listed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Listing {
    /// From the catalog.
    Catalog,
    /// From the disk itself: an excluded folder of an attached disk.
    Live,
    /// Nothing to list (a status page is shown).
    None,
}

pub struct ActiveScan {
    pub volume_id: i64,
    pub sub: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueuedScan {
    pub volume_id: i64,
    pub sub: Option<String>,
}

pub struct State {
    pub config: Config,
    pub catalog: Option<Catalog>,
    pub volumes: Vec<VolumeState>,
    pub location: Location,
    pub listing: Listing,
    pub mode: Mode,
    pub mountinfo: String,
    pub scan: Option<ActiveScan>,
    pub queue: VecDeque<QueuedScan>,
    pub clipboard: Option<(Vec<ops::Item>, bool)>,
    pub thumbs: HashMap<i64, gdk::Texture>,
    pub busy: bool,
    /// Set while the sidebar is rebuilt, so its selection signal is ignored.
    pub rebuilding: bool,
}

pub struct App {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub top: gtk::Stack,
    pub welcome: welcome::Widgets,
    pub side: sidebar::Widgets,
    pub br: browser::Widgets,
    pub split: adw::NavigationSplitView,
    pub state: RefCell<State>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<App>>> = const { RefCell::new(Vec::new()) };
}

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        let Some(display) = gdk::Display::default() else { return };
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        if cfg!(debug_assertions) {
            // The working tree's icons go first, ahead of an installed copy's.
            let theme = gtk::IconTheme::for_display(&display);
            let mut paths = theme.search_path();
            paths.insert(0, concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons").into());
            theme.set_search_path(&paths.iter().map(|p| p.as_path()).collect::<Vec<_>>());
        }
        gtk::Window::set_default_icon_name(APP_ID);
    });
    app.connect_activate(|app| {
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        let ui = App::new(app);
        ui.window.present();
        // Every handler holds the app weakly; this is the one strong
        // reference, kept until the window is gone.
        WINDOWS.with(|w| w.borrow_mut().push(ui.clone()));
        ui.window.connect_destroy(|win| {
            // At exit the list itself may already be gone.
            let _ = WINDOWS.try_with(|w| {
                if let Ok(mut w) = w.try_borrow_mut() {
                    w.retain(|a| a.window.upcast_ref::<gtk::Widget>() != win.upcast_ref::<gtk::Widget>());
                }
            });
        });
    });
    app.run()
}

impl App {
    fn new(app: &adw::Application) -> Rc<Self> {
        let config = Config::load();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Catalogger")
            .default_width(config.width)
            .default_height(config.height)
            .width_request(360)
            .height_request(320)
            .build();
        let toasts = adw::ToastOverlay::new();
        let top = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        toasts.set_child(Some(&top));
        window.set_content(Some(&toasts));

        let welcome = welcome::build();
        top.add_named(&welcome.root, Some("welcome"));

        let side = sidebar::build();
        let br = browser::build(&config);
        let split = adw::NavigationSplitView::builder()
            .min_sidebar_width(240.0)
            .max_sidebar_width(320.0)
            .sidebar(&adw::NavigationPage::new(&side.root, "Disks"))
            .content(&adw::NavigationPage::new(&br.root, "Files"))
            .build();
        top.add_named(&split, Some("catalog"));

        let app = Rc::new(Self {
            window,
            toasts,
            top,
            welcome,
            side,
            br,
            split,
            state: RefCell::new(State {
                config,
                catalog: None,
                volumes: Vec::new(),
                location: Location::Nothing,
                listing: Listing::None,
                mode: Mode::Browse,
                mountinfo: String::new(),
                scan: None,
                queue: VecDeque::new(),
                clipboard: None,
                thumbs: HashMap::new(),
                busy: false,
                rebuilding: false,
            }),
        });
        app.setup_actions();
        app.setup_welcome();
        app.setup_sidebar();
        app.setup_browser();
        app.start_mount_watch();

        let weak = Rc::downgrade(&app);
        app.window.connect_close_request(move |w| {
            if let Some(app) = weak.upgrade() {
                app.cancel_scans();
                let mut st = app.state.borrow_mut();
                st.config.width = w.default_width();
                st.config.height = w.default_height();
                st.config.save();
            }
            glib::Propagation::Proceed
        });
        app.show_welcome();
        test_hook::start(&app);
        app
    }

    pub fn toast(&self, text: &str) {
        let t = adw::Toast::new(text);
        t.set_timeout(4);
        self.toasts.add_toast(t);
    }

    pub fn error(&self, heading: &str, body: &str) {
        let d = adw::AlertDialog::new(Some(heading), Some(body));
        d.add_response("ok", "OK");
        d.present(Some(&self.window));
    }

    pub fn catalog_dir(&self) -> Option<CatalogDir> {
        self.state.borrow().catalog.as_ref().map(|c| c.dir.clone())
    }

    pub fn volume(&self, id: i64) -> Option<VolumeState> {
        self.state.borrow().volumes.iter().find(|v| v.vol.id == id).cloned()
    }

    pub fn current_volume(&self) -> Option<VolumeState> {
        match &self.state.borrow().location {
            Location::Folder { volume_id, .. } => {
                self.state.borrow().volumes.iter().find(|v| v.vol.id == *volume_id).cloned()
            }
            Location::Nothing => None,
        }
    }

    // ---- catalogs -------------------------------------------------------

    pub fn open_catalog(self: &Rc<Self>, path: PathBuf) {
        if !CatalogDir::is_catalog(&path) {
            self.error(
                "Not a Catalog",
                &format!("“{}” has no catalog in it. Choose the folder that holds catalog.db.", path.display()),
            );
            return;
        }
        let dir = CatalogDir::new(&path);
        let conn = match db::open(&dir.db_path()) {
            Ok(c) => c,
            Err(e) => {
                self.error("Could Not Open the Catalog", &e.to_string());
                return;
            }
        };
        self.cancel_scans();
        {
            let mut st = self.state.borrow_mut();
            st.catalog = Some(Catalog { dir, conn });
            st.config.add_recent(&path);
            st.location = Location::Nothing;
            st.mode = Mode::Browse;
            st.thumbs.clear();
            st.clipboard = None;
            st.mountinfo.clear();
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.window.set_title(Some(&format!("{name} — Catalogger")));
        self.side.title.set_subtitle(&name);
        self.side.title.set_tooltip_text(Some(&path.to_string_lossy()));
        self.br.search_bar.set_search_mode(false);
        self.top.set_visible_child_name("catalog");
        self.refresh_volumes();
        let first = self.state.borrow().volumes.first().map(|v| v.vol.id);
        match first {
            Some(id) => self.navigate(Location::Folder { volume_id: id, rel: String::new() }),
            None => self.navigate(Location::Nothing),
        }
        self.update_actions();
    }

    pub fn create_catalog(self: &Rc<Self>, path: PathBuf) {
        // A save dialog may leave an empty file at the chosen name.
        if path.metadata().map(|m| m.is_file() && m.len() == 0).unwrap_or(false) {
            let _ = std::fs::remove_file(&path);
        }
        match CatalogDir::create(&path).and_then(|d| db::open(&d.db_path()).map(|_| ()).map_err(|e| e.to_string())) {
            Ok(()) => self.open_catalog(path),
            Err(e) => self.error("Could Not Make the Catalog", &e),
        }
    }

    pub fn close_catalog(self: &Rc<Self>) {
        self.cancel_scans();
        {
            let mut st = self.state.borrow_mut();
            st.catalog = None;
            st.volumes.clear();
            st.location = Location::Nothing;
            st.thumbs.clear();
            st.clipboard = None;
        }
        self.br.store.remove_all();
        self.window.set_title(Some("Catalogger"));
        self.show_welcome();
    }
}
