//! The window. `App` holds the widgets and the state; its methods are spread
//! over the modules here by area.

mod actions;
mod backup;
mod browser;
mod cleanup;
mod clipboard;
mod columns;
mod covers;
mod customthumbs;
mod dblclick;
mod dialogs;
mod divider;
mod diskscope;
mod dnd;
mod find;
mod subfolders;
mod indexing;
mod inspector;
mod jobs;
mod loader;
mod merge;
mod opbox;
mod locate;
mod openwith;
mod paging;
mod protect;
mod ratings;
mod review;
mod roostprops; // roost-props (temporary)
mod sidebar;
mod sources;
mod tabs;
mod suggest;
mod tagfield;
mod tagpick;
mod tagspage;
mod tags;
mod test_hook;
mod undo;
mod welcome;
mod windows;
mod zoom;

use crate::catalog::CatalogDir;
use crate::config::Config;
use crate::db;
use crate::filetype::TypeFilter;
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
    /// The Identical Files page (`review.rs`) instead of files.
    Dupes,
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
    /// The Identical Files page (one set's, with `hash`), opened from `at`.
    Dupes { hash: Option<Vec<u8>>, at: Location },
}

#[derive(Clone, Debug)]
pub struct Place {
    pub kind: PlaceKind,
    /// Show Subfolder Contents and the type filter, as they were there.
    pub subfolders: bool,
    pub filter: TypeFilter,
    /// The rating filter (0: any), as it was there.
    pub min_stars: u8,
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

/// The Identical Files page while it is shown (`review.rs`).
pub struct ReviewWindow {
    /// One set's page (Show Identical Copies), or every set's.
    pub hash: Option<Vec<u8>>,
    /// Lists the sets again, in place.
    pub refill: Rc<dyn Fn()>,
    /// A refill is waiting for the next idle.
    pub pending: bool,
    /// The latest reading of the sets: an older one finishing late, or
    /// groups still being built for it, give way.
    pub seq: u64,
    /// The scroll position to go back to (Back to the page) once every
    /// set's group is built.
    pub restore: Option<f64>,
    /// The sets listed, by hash: their group and what a Keep needs.
    pub groups: HashMap<Vec<u8>, ReviewGroup>,
}

/// One set on the Identical Files page.
pub struct ReviewGroup {
    pub widget: adw::PreferencesGroup,
    /// Its Keep Selected button, which takes the focus of a set gone above.
    pub keep_button: gtk::Button,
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
    /// The window is closing after "Stop and Close" (`windows.rs`).
    pub closing: bool,
    pub thumbs: HashMap<i64, gdk::Texture>,
    /// The order thumbnails were cached in, oldest first.
    pub thumb_order: VecDeque<i64>,
    /// Thumbnails being decoded for the file views.
    pub thumbs_loading: std::collections::HashSet<i64>,
    /// Folder covers read for what is listed: folder id → (entry id,
    /// `has_thumb`) of up to four pictures (`covers.rs`).
    pub covers: HashMap<i64, Vec<(i64, i64)>>,
    /// Folders drawn whose cover is to be read (volume, id, path).
    pub covers_pending: Vec<(i64, i64, String)>,
    /// Where each catalog row sits in the list store, by entry id.
    pub positions: HashMap<i64, u32>,
    /// The latest list load (`loader.rs`), and whether it is still running.
    pub load_seq: u64,
    pub loading: bool,
    /// The disk a list is read from, while it loads (`Listing::Live`).
    pub loading_from: Option<String>,
    /// When the spinner of the load showed (`loader.rs`: kept 300 ms).
    pub loading_shown: Option<std::time::Instant>,
    /// The subtitle before "Loading…" replaced it.
    pub subtitle_before: Option<String>,
    /// Thumbnails decoded just now: their cells fade them in once.
    pub thumbs_fresh: std::collections::HashSet<i64>,
    /// What waits for the list being loaded (selecting an item in it).
    pub after_load: Vec<AfterLoad>,
    /// What the rows on screen are of (`loader::App::load_rows`'s `place`).
    pub shown_place: String,
    /// The plain words of the search on screen, lower case: marked in
    /// names and locations (`rank::marked_words`).
    pub search_words: Vec<String>,
    /// The search's subtitle from the catalog; the disk's part follows
    /// (`diskscope::set_search_subtitle`).
    pub search_base: String,
    /// This Folder, Including Not Indexed: its walk of the disk.
    pub disk_search: Option<diskscope::DiskSearch>,
    /// That search lets words match folders above the items.
    pub search_folders: bool,
    /// Which view `apply_view` set up last (true: the list).
    pub list_shown: Option<bool>,
    /// While `fit_columns` sets widths: not a width dragged by hand.
    pub fitting_columns: bool,
    /// A save of dragged column widths is waiting.
    pub widths_save_pending: bool,
    /// The paged list on screen (`paging.rs`), if it is one.
    pub paging: Option<paging::Paging>,
    pub review: Option<ReviewWindow>,
    /// The copy chosen to keep in each set of Identical Files (set hash →
    /// entry id), so that leaving the page and coming back keeps it. In
    /// memory only; forgotten with the catalog.
    pub dupe_keeps: HashMap<Vec<u8>, i64>,
    /// The desktop notifications this window sent and has not withdrawn.
    pub notifications: Vec<String>,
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
    /// Show Subfolder Contents: a folder lists the files in its subfolders
    /// too, after its own.
    pub subfolders: bool,
    /// How many files the subfolders hold, once counted (the band).
    pub beneath_total: Option<i64>,
    /// The row the band is drawn over (the first file from a subfolder).
    pub band_id: Option<i64>,
    /// Tiles in a row of the grid, as Catalogger set them (0: not yet).
    pub grid_cols: u32,
    /// Where the grid's divider is: the band row's position in the store,
    /// and how many divider items sit before it in the grid.
    pub grid_band: Option<(u32, u32)>,
    /// The list's and the grid's selections are being made equal.
    pub syncing_selection: bool,
    pub filter: TypeFilter,
    /// The filter's rating part: files with this many stars or more (0: any).
    pub min_stars: u8,
    /// A file operation is running.
    pub busy: bool,
    /// Set while the sidebar is rebuilt, so its selection signal is ignored.
    pub rebuilding: bool,
    /// The Tags page hid the inspector: its switch is not saved meanwhile.
    pub inspector_away: bool,
    /// What each row of the search field's suggestions puts in (`suggest.rs`).
    pub suggest_inserts: Vec<String>,
}

impl State {
    /// Whether the files show as a list: search results have a view of
    /// their own (`Config::search_view`).
    pub fn shows_list(&self) -> bool {
        let view = if self.mode == Mode::Search { self.config.search_view() } else { self.config.view.as_str() };
        view == "list"
    }

    /// The SQL condition (on `entries e`) a listed file must meet: its kind
    /// (the filter) and its rating.
    pub fn files_cond(&self) -> Option<String> {
        let parts: Vec<String> = self.filter.sql("e.ext").into_iter().chain((self.min_stars > 0).then(|| db::rated_at_least(self.min_stars))).collect();
        (!parts.is_empty()).then(|| parts.join(" AND "))
    }

    /// What the filter lets through, for messages ("Pictures, ★★★★ and up").
    pub fn filter_label(&self) -> Option<String> {
        let mut v = Vec::new();
        if !self.filter.is_all() {
            v.push(self.filter.label());
        }
        if self.min_stars > 0 {
            v.push(ratings::and_up(self.min_stars));
        }
        (!v.is_empty()).then(|| v.join(", "))
    }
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
    /// Undo and Redo of file operations (`undo.rs`).
    pub history: RefCell<undo::History>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<App>>> = const { RefCell::new(Vec::new()) };
}

/// Shows a context menu at a click (`x`, `y` in `parent`), gone once closed.
/// Beside the click, its top there (`Right`, `Start`): GTK then slides it
/// up or down to fit the screen (it only flips or shrinks one opened below,
/// with a scroll bar). Shown one main-loop turn later: shown at once, a new
/// popover is 26 px short of its contents and scrolls.
pub fn popup_at(pop: &impl IsA<gtk::Popover>, parent: &impl IsA<gtk::Widget>, x: f64, y: f64) {
    let pop = pop.upcast_ref::<gtk::Popover>().clone();
    pop.set_parent(parent);
    pop.set_has_arrow(false);
    pop.set_position(gtk::PositionType::Right);
    pop.set_valign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    glib::idle_add_local_once(move || pop.popup());
}

/// Shows a popover hanging from a button (`parent`), as above but below it.
pub fn popup_below(pop: &impl IsA<gtk::Popover>, parent: &impl IsA<gtk::Widget>) {
    let pop = pop.upcast_ref::<gtk::Popover>().clone();
    pop.set_parent(parent);
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    glib::idle_add_local_once(move || pop.popup());
}

pub fn run() -> glib::ExitCode {
    // `--new-window` (the desktop icon's New Window) is read in `command_line`.
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    crate::config::on_save(windows::share_config);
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
    // From the desktop notification about identical files: the window of
    // the catalog it names.
    let review = gtk::gio::SimpleAction::new("review-dupes", Some(glib::VariantTy::STRING));
    review.connect_activate(|_, p| {
        let path = p.and_then(|p| p.get::<String>()).unwrap_or_default();
        if let Some(ui) = windows::window_for(&path) {
            ui.window.present();
            ui.show_review(None);
        }
    });
    app.add_action(&review);
    let new_window = gtk::gio::SimpleAction::new("new-window", None);
    let weak_app = app.downgrade();
    new_window.connect_activate(move |_, _| {
        if let Some(app) = weak_app.upgrade() {
            windows::new_window(&app);
        }
    });
    app.add_action(&new_window);
    app.set_accels_for_action("app.new-window", &["<Control>n"]);
    app.connect_activate(|app| {
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        windows::new_window(app);
    });
    app.connect_command_line(|app, cl| {
        let new = cl.arguments().iter().skip(1).any(|a| a.to_str() == Some("--new-window"));
        if new && app.active_window().is_some() {
            windows::new_window(app);
        } else {
            app.activate();
        }
        glib::ExitCode::SUCCESS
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
            .sidebar(&adw::NavigationPage::new(&side.root, "Locations"))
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
            history: RefCell::default(),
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
                closing: false,
                thumbs: HashMap::new(),
                thumb_order: VecDeque::new(),
                thumbs_loading: std::collections::HashSet::new(),
                covers: HashMap::new(),
                covers_pending: Vec::new(),
                positions: HashMap::new(),
                load_seq: 0,
                loading: false,
                loading_from: None,
                loading_shown: None,
                subtitle_before: None,
                thumbs_fresh: std::collections::HashSet::new(),
                after_load: Vec::new(),
                shown_place: String::new(),
                search_words: Vec::new(),
                search_base: String::new(),
                disk_search: None,
                search_folders: false,
                list_shown: None,
                fitting_columns: false,
                widths_save_pending: false,
                paging: None,
                review: None,
                dupe_keeps: HashMap::new(),
                notifications: Vec::new(),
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
                subfolders: false,
                beneath_total: None,
                band_id: None,
                grid_cols: 0,
                grid_band: None,
                syncing_selection: false,
                filter: TypeFilter::All,
                min_stars: 0,
                busy: false,
                rebuilding: false,
                inspector_away: false,
                suggest_inserts: Vec::new(),
            }),
        });
        app.setup_subfolders();
        app.setup_ratings();
        app.setup_custom_thumbs();
        app.setup_roost_props(); // roost-props (temporary)
        app.setup_clean_up();
        app.setup_inspector();
        app.setup_tags_page();
        app.setup_review_page();
        app.setup_suggestions();
        app.setup_find();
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
        app.setup_columns();
        app.setup_zoom();
        app.setup_dnd();
        app.watch_clipboard();
        app.setup_tags();
        app.start_mount_watch();

        let weak = Rc::downgrade(&app);
        app.window.connect_is_active_notify(move |w| {
            if w.is_active()
                && let Some(app) = weak.upgrade()
            {
                app.withdraw_notifications();
            }
        });
        let weak = Rc::downgrade(&app);
        app.window.connect_close_request(move |w| {
            if let Some(app) = weak.upgrade() {
                // A file operation running here: asked first.
                if app.confirm_close() == glib::Propagation::Stop {
                    return glib::Propagation::Stop;
                }
                app.withdraw_notifications();
                app.drop_note();
                app.drop_source();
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

    /// Sends a desktop notification of `kind` ("dupes", "operation"). Its id
    /// names this window's catalog, so another catalog's window leaves it
    /// alone, and a newer one of the same kind replaces it.
    pub(super) fn notify_desktop(&self, kind: &str, n: &gio::Notification) {
        let Some(app) = self.window.application() else { return };
        let path = self.catalog_dir().map(|d| d.root.to_string_lossy().into_owned()).unwrap_or_default();
        let id = format!("{kind}:{path}");
        app.send_notification(Some(&id), n);
        test_hook::note(&format!("notification sent {id}"));
        let mut st = self.state.borrow_mut();
        if !st.notifications.contains(&id) {
            st.notifications.push(id);
        }
    }

    /// Withdraws the desktop notifications this window sent: seen once it
    /// is active again or Identical Files is open, and leading nowhere once
    /// its catalog or the window closes. Their badge on the dock goes too.
    pub(super) fn withdraw_notifications(&self) {
        let ids = std::mem::take(&mut self.state.borrow_mut().notifications);
        if ids.is_empty() {
            return;
        }
        if let Some(app) = self.window.application() {
            for id in &ids {
                app.withdraw_notification(id);
                test_hook::note(&format!("notification withdrawn {id}"));
            }
        }
    }

    /// A toast where it can be seen: in Preferences when they are open over
    /// the main window, else in the main window.
    pub fn toast(&self, text: &str) {
        let t = adw::Toast::new(text);
        t.set_timeout(4);
        if let Some(p) = self.window.visible_dialog().and_downcast::<adw::PreferencesDialog>() {
            p.add_toast(t);
            return;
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
        // One catalog, one window: two would each show stale tags and scans.
        if let Some(other) = windows::window_with_catalog(&path) {
            other.window.present();
            if !Rc::ptr_eq(&other, self) {
                other.toast("This catalog is open in this window");
            }
            return;
        }
        if !CatalogDir::is_catalog(&path) {
            self.error(
                "Not a Catalog",
                &format!("“{}” has no catalog in it. Choose the folder that holds catalogger.db.", path.display()),
            );
            return;
        }
        // A note being typed goes into the catalog it was typed in.
        self.drop_note();
        self.drop_source();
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
        self.withdraw_notifications();
        self.cancel_load();
        self.cancel_scans();
        self.stop_all_thumbs();
        self.save_tabs(true);
        self.reset_tabs();
        {
            let mut st = self.state.borrow_mut();
            // How this catalog is shown: from its own folder, or (the first
            // time) as this window shows things now.
            // Another catalog's locations have other ids.
            st.config.location_order.clear();
            st.config.recent_tags.clear();
            if let Some(s) = crate::catalog_settings::CatalogSettings::load(&dir.root) {
                s.apply_to(&mut st.config, &dir.root);
            }
            st.config.catalog = Some(dir.root.clone());
            st.catalog = Some(Catalog { dir, conn, reader });
            st.config.add_recent(&path);
            st.location = Location::Nothing;
            st.mode = Mode::Browse;
            st.dupe_keeps.clear();
            st.thumbs.clear();
            st.thumb_order.clear();
            st.mountinfo.clear();
            st.history.clear();
            st.history_pos = 0;
            st.subfolders = false;
            st.filter = TypeFilter::All;
            st.min_stars = 0;
        }
        self.clear_history();
        self.sync_view_actions();
        self.apply_catalog_settings();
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

    /// Shows the files as the catalog just opened says (`Config`, filled
    /// from its `settings.json`): views, zoom, columns, inspector, hidden
    /// files. Covers, Search In and the Tags rule are read when used.
    fn apply_catalog_settings(self: &Rc<Self>) {
        let (inspector, hidden, columns) = {
            let st = self.state.borrow();
            (st.config.inspector, st.config.show_hidden, st.config.columns.clone())
        };
        for title in columns::OPTIONAL {
            if let Some(a) = self.window.lookup_action(&columns::action_name(title)).and_downcast::<gio::SimpleAction>() {
                let on = columns.iter().any(|c| c == title);
                a.set_state(&on.to_variant());
            }
        }
        self.apply_column_visibility();
        self.fit_columns();
        if let Some(a) = self.window.lookup_action("show-hidden").and_downcast::<gio::SimpleAction>() {
            a.set_state(&hidden.to_variant());
        }
        if self.br.inspector_split.shows_sidebar() != inspector {
            self.br.inspector_split.set_show_sidebar(inspector);
        }
        self.apply_view();
        self.apply_zoom();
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
        self.withdraw_notifications();
        self.drop_note();
        self.drop_source();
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
            st.config.catalog = None;
            st.catalog = None;
            st.volumes.clear();
            st.location = Location::Nothing;
            st.dupe_keeps.clear();
            st.thumbs.clear();
            st.thumb_order.clear();
            st.history.clear();
            st.history_pos = 0;
            st.subfolders = false;
            st.filter = TypeFilter::All;
            st.min_stars = 0;
        }
        self.clear_history();
        self.sync_view_actions();
        self.br.store.remove_all();
        self.state.borrow_mut().band_id = None;
        self.update_grid_divider(false);
        self.refresh_tags();
        self.refresh_dupe_count();
        self.window.set_title(Some("Catalogger"));
        self.show_welcome();
    }
}
