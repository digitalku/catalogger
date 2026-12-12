//! The window. `App` holds the widgets and the state; its methods are spread
//! over the modules here by area.

mod actions;
mod backup;
mod browser;
mod dialogs;
mod dnd;
mod flat;
mod indexing;
mod inspector;
mod jobs;
mod loader;
mod opbox;
mod locate;
mod openwith;
mod paging;
mod protect;
mod review;
mod sidebar;
mod tabs;
mod suggest;
mod tagpick;
mod tagspage;
mod tags;
mod test_hook;
mod welcome;
mod zoom;

use crate::catalog::CatalogDir;
use crate::config::Config;
use crate::db;
use crate::filetype::TypeFilter;
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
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
    /// A second connection, for lists built off the UI thread.
    pub reader: loader::Reader,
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
    /// The Tags page (`tagspage.rs`) instead of files.
    Tags,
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
    pub sub: String,
    pub cancel: Arc<AtomicBool>,
    /// The folder being walked now (from the scan's progress).
    pub current: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueuedScan {
    pub volume_id: i64,
    /// The folder to scan; `""` is the whole disk.
    pub sub: String,
}

/// A place in the Back/Forward history.
#[derive(Clone, Debug, PartialEq)]
pub enum PlaceKind {
    Folder(Location),
    /// A search: its text, scope (0 every disk, 1 this disk, 2 this folder)
    /// and the folder it was made in (which "this disk" and "this folder" mean).
    Search { query: String, scope: u32, at: Location },
    /// The Tags page, opened from the folder `at`.
    Tags { at: Location },
}

#[derive(Clone, Debug)]
pub struct Place {
    pub kind: PlaceKind,
    /// Flat view and the type filter, as they were there.
    pub flat: bool,
    pub filter: TypeFilter,
    /// Saved when the place is left: scroll position and selected items.
    pub scroll: f64,
    pub selected: Vec<(i64, String)>,
}

/// Make All Thumbnails for one disk.
pub struct DiskThumbs {
    pub volume_id: i64,
    pub cancel: Arc<AtomicBool>,
    /// Set while the folder on screen gets its thumbnails first.
    pub pause: Arc<AtomicBool>,
}

/// The Identical Files window while it is open (`review.rs`).
pub struct ReviewWindow {
    pub dialog: glib::WeakRef<adw::Dialog>,
    pub toasts: glib::WeakRef<adw::ToastOverlay>,
    /// Lists the sets again.
    pub refill: Rc<dyn Fn()>,
    /// A refill is waiting for the next idle.
    pub pending: bool,
    /// The sets listed, by hash: their group and what a Keep needs.
    pub groups: HashMap<Vec<u8>, ReviewGroup>,
    /// The all-sets button's place: the button, and the bar shown instead
    /// while it runs.
    pub all_button: Option<gtk::Button>,
    pub all_bar: Option<gtk::ProgressBar>,
}

/// One set in the Identical Files window.
pub struct ReviewGroup {
    /// Its buttons and choices, off while it is being handled.
    pub buttons: Vec<gtk::Widget>,
    pub set: db::DupeSet,
    /// The copy chosen to keep.
    pub keep: Rc<std::cell::RefCell<usize>>,
    /// Where it stands while it is handled, in its header.
    pub status: gtk::Label,
    pub spinner: adw::Spinner,
}

/// Told of an operation's progress: done, total, what is in hand.
pub type OpListener = Rc<dyn Fn(u64, u64, &str)>;

/// Something to do once a list is shown (`loader.rs`).
pub type AfterLoad = Box<dyn FnOnce(&Rc<App>)>;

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
    /// The order thumbnails were cached in, oldest first.
    pub thumb_order: VecDeque<i64>,
    /// Thumbnails being decoded for the file views.
    pub thumbs_loading: std::collections::HashSet<i64>,
    /// Where each catalog row sits in the list store, by entry id.
    pub positions: HashMap<i64, u32>,
    /// The latest list load (`loader.rs`), and whether it is still running.
    pub load_seq: u64,
    pub loading: bool,
    /// What waits for the list being loaded (selecting an item in it).
    pub after_load: Vec<AfterLoad>,
    /// What the rows on screen are of (`loader::App::load_rows`'s `place`).
    pub shown_place: String,
    /// The paged list on screen (`paging.rs`), if it is one.
    pub paging: Option<paging::Paging>,
    pub review: Option<ReviewWindow>,
    /// The Stop flag of the operation in the operations box.
    pub op_cancel: Option<Arc<AtomicBool>>,
    /// Also told of the running operation's progress (Identical Files' groups).
    pub op_listener: Option<OpListener>,
    /// Operations waiting for the one running now.
    pub op_queue: VecDeque<opbox::QueuedOp>,
    /// The thumbnail job of the folder or search results on screen.
    pub folder_thumbs: Option<Arc<AtomicBool>>,
    pub disk_thumbs: Option<DiskThumbs>,
    /// Where the pattern excluding the folder on screen is set: `Some(None)`
    /// in Preferences, `Some(Some(disk))` in that disk's properties.
    pub exclude_settings: Option<Option<i64>>,
    pub tag_list: Vec<db::Tag>,
    /// The Back/Forward history of the tab on screen.
    pub history: Vec<Place>,
    pub history_pos: usize,
    /// Every tab, in no particular order (the tab view has the order); the
    /// one on screen (`tab`) keeps its history in `history` instead.
    pub tabs: Vec<tabs::Tab>,
    pub tab: u64,
    pub next_tab: u64,
    /// Closed tabs, the last one last, for Ctrl+Shift+T.
    pub closed_tabs: Vec<tabs::Tab>,
    /// Set while tabs are closed without being remembered.
    pub tabs_resetting: bool,
    /// Flat view: every file below the folder, in one list.
    pub flat: bool,
    pub filter: TypeFilter,
    /// The most rows flat view lists.
    pub busy: bool,
    /// Set while the sidebar is rebuilt, so its selection signal is ignored.
    pub rebuilding: bool,
    /// The Tags page hid the inspector: its switch is not saved meanwhile.
    pub inspector_away: bool,
    /// What each row of the search field's suggestions puts in (`suggest.rs`).
    pub suggest_inserts: Vec<String>,
}

pub struct App {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub top: gtk::Stack,
    pub welcome: welcome::Widgets,
    pub side: sidebar::Widgets,
    pub br: browser::Widgets,
    pub insp: inspector::Widgets,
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
    // From the desktop notification about identical files.
    let review = gtk::gio::SimpleAction::new("review-dupes", None);
    review.connect_activate(|_, _| {
        let ui = WINDOWS.with(|w| w.borrow().first().cloned());
        if let Some(ui) = ui {
            ui.window.present();
            ui.show_review(None);
        }
    });
    app.add_action(&review);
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
        let insp = inspector::build();
        br.inspector_split.set_sidebar(Some(&insp.root));
        // A narrow window shows the inspector over the files.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 900sp").expect("breakpoint"));
        narrow.add_setter(&br.inspector_split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);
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
            insp,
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
                thumb_order: VecDeque::new(),
                thumbs_loading: std::collections::HashSet::new(),
                positions: HashMap::new(),
                load_seq: 0,
                loading: false,
                after_load: Vec::new(),
                shown_place: String::new(),
                paging: None,
                review: None,
                op_cancel: None,
                op_listener: None,
                op_queue: VecDeque::new(),
                folder_thumbs: None,
                disk_thumbs: None,
                exclude_settings: None,
                tag_list: Vec::new(),
                history: Vec::new(),
                history_pos: 0,
                tabs: Vec::new(),
                tab: 0,
                next_tab: 1,
                closed_tabs: Vec::new(),
                tabs_resetting: false,
                flat: false,
                filter: TypeFilter::All,
                busy: false,
                rebuilding: false,
                inspector_away: false,
                suggest_inserts: Vec::new(),
            }),
        });
        app.setup_flat();
        app.setup_inspector();
        app.setup_tags_page();
        app.setup_suggestions();
        app.setup_tag_pick();
        app.setup_protect();
        app.setup_backup();
        app.setup_opbox();
        app.setup_locate();
        app.setup_open_with();
        app.setup_tabs();
        app.setup_actions();
        app.setup_welcome();
        app.setup_sidebar();
        app.setup_browser();
        app.setup_zoom();
        app.setup_dnd();
        app.setup_tags();
        app.start_mount_watch();

        let weak = Rc::downgrade(&app);
        app.window.connect_close_request(move |w| {
            if let Some(app) = weak.upgrade() {
                app.drop_note();
                app.cancel_scans();
                app.stop_all_thumbs();
                if let Some(c) = &app.state.borrow().catalog {
                    db::checkpoint(&c.conn);
                }
                app.save_tabs(false);
                let mut st = app.state.borrow_mut();
                st.config.width = w.default_width();
                st.config.height = w.default_height();
                st.config.save();
            }
            glib::Propagation::Proceed
        });
        app.show_welcome();
        test_hook::watch_stalls();
        test_hook::start(&app);
        app
    }

    /// A toast where it can be seen: in the Preferences or Identical Files
    /// window when one is open over the main window, else in the main window.
    pub fn toast(&self, text: &str) {
        let t = adw::Toast::new(text);
        t.set_timeout(4);
        if let Some(d) = self.window.visible_dialog() {
            if let Some(p) = d.downcast_ref::<adw::PreferencesDialog>() {
                p.add_toast(t);
                return;
            }
            let review = self.state.borrow().review.as_ref().and_then(|r| Some((r.dialog.upgrade()?, r.toasts.upgrade()?)));
            if let Some((rd, overlay)) = review
                && rd == d
            {
                overlay.add_toast(t);
                return;
            }
        }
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
                &format!("“{}” has no catalog in it. Choose the folder that holds catalogger.db.", path.display()),
            );
            return;
        }
        // A note being typed goes into the catalog it was typed in.
        self.drop_note();
        let dir = CatalogDir::new(&path);
        // An old catalog's catalog.db becomes catalogger.db; read-only
        // media keep the old name, which still opens.
        if let Err(e) = dir.upgrade_name() {
            eprintln!("catalogger: kept catalog.db in {}: {e}", path.display());
        }
        // An older catalog's format is brought up to date first, which can
        // take seconds on a big one: on a worker, with a dialog meanwhile.
        if db::needs_migration(&dir.db_path()) {
            let d = adw::AlertDialog::new(
                Some("Updating Catalog…"),
                Some("This catalog was made by an earlier Catalogger. Its format is brought up to date once; it then opens."),
            );
            d.set_extra_child(Some(&adw::Spinner::builder().height_request(32).build()));
            d.set_can_close(false);
            d.present(Some(&self.window));
            self.state.borrow_mut().loading = true;
            let db_path = dir.db_path();
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                let r = gio::spawn_blocking(move || db::open(&db_path).map(|_| ()).map_err(|e| e.to_string())).await;
                let Some(app) = weak.upgrade() else { return };
                d.force_close();
                app.state.borrow_mut().loading = false;
                match r {
                    Ok(Ok(())) => app.open_catalog(path),
                    Ok(Err(e)) => app.error("Could Not Open the Catalog", &e),
                    Err(_) => app.error("Could Not Open the Catalog", "Updating its format stopped unexpectedly."),
                }
            });
            return;
        }
        let (conn, reader) = match db::open(&dir.db_path()).and_then(|c| Ok((c, loader::Reader::open(&dir)?))) {
            Ok(c) => c,
            Err(e) => {
                self.error("Could Not Open the Catalog", &e.to_string());
                return;
            }
        };
        self.cancel_load();
        self.cancel_scans();
        self.stop_all_thumbs();
        self.save_tabs(true);
        self.reset_tabs();
        {
            let mut st = self.state.borrow_mut();
            st.catalog = Some(Catalog { dir, conn, reader });
            st.config.add_recent(&path);
            st.location = Location::Nothing;
            st.mode = Mode::Browse;
            st.thumbs.clear();
            st.thumb_order.clear();
            st.clipboard = None;
            st.mountinfo.clear();
            st.history.clear();
            st.history_pos = 0;
            st.flat = false;
            st.filter = TypeFilter::All;
        }
        self.sync_view_actions();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.window.set_title(Some(&format!("{name} — Catalogger")));
        self.side.title.set_subtitle(&name);
        self.side.title.set_tooltip_text(Some(&path.to_string_lossy()));
        self.br.search_bar.set_search_mode(false);
        self.top.set_visible_child_name("catalog");
        self.refresh_volumes();
        self.refresh_tags();
        self.refresh_dupe_count();
        if !self.restore_tabs() {
            let first = self.state.borrow().volumes.first().map(|v| v.vol.id);
            match first {
                Some(id) => self.navigate(Location::Folder { volume_id: id, rel: String::new() }),
                None => self.navigate(Location::Nothing),
            }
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
        self.drop_note();
        self.cancel_load();
        self.cancel_scans();
        self.stop_all_thumbs();
        if let Some(c) = &self.state.borrow().catalog {
            db::checkpoint(&c.conn);
        }
        self.save_tabs(true);
        self.reset_tabs();
        {
            let mut st = self.state.borrow_mut();
            st.catalog = None;
            st.volumes.clear();
            st.location = Location::Nothing;
            st.thumbs.clear();
            st.thumb_order.clear();
            st.clipboard = None;
            st.history.clear();
            st.history_pos = 0;
            st.flat = false;
            st.filter = TypeFilter::All;
        }
        self.sync_view_actions();
        self.br.store.remove_all();
        self.refresh_tags();
        self.refresh_dupe_count();
        self.window.set_title(Some("Catalogger"));
        self.show_welcome();
    }
}
