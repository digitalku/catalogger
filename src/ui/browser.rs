//! The files of a disk: a grid of thumbnails or a list, the path above it,
//! and search across every disk of the catalog.

use super::{App, Listing, Location, Mode, Place, PlaceKind, VolumeState};
use super::paging::{FIRST_PAGE, Source};
use crate::config::Config;
use crate::catalog::CatalogDir;
use crate::db::{self, KIND_CATALOG, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK};
use crate::exclude::Excluder;
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

const SEARCH_LIMIT: usize = 2000;
/// The search scopes, as the menu lists them (`config.search_in` keeps the
/// first three; tabs and history all four).
pub const SCOPE_LOCATION: u32 = 1;
pub const SCOPE_FOLDER: u32 = 2;
pub const SCOPE_DISK: u32 = 3;

/// A name cut to `max` characters, with "…".
fn short_name(name: &str, max: usize) -> String {
    if name.chars().count() <= max { name.to_string() } else { format!("{}…", name.chars().take(max - 1).collect::<String>()) }
}
/// A search's query, scope, type filter and hidden rule (`db::search_count`).
type SearchArgs = (String, Option<(i64, String)>, Option<String>, bool);

#[derive(Clone, Debug)]
pub struct Row {
    /// The catalog's id; `None` for what is listed live from the disk.
    pub id: Option<i64>,
    pub volume_id: i64,
    pub name: String,
    pub rel: String,
    pub kind: i64,
    pub size: i64,
    pub mtime: Option<i64>,
    pub has_thumb: i64,
    /// For an excluded folder: which pattern keeps it out of the index.
    pub exclude_reason: Option<String>,
    /// Tag ids, filled in when listed.
    pub tags: Vec<i64>,
    /// Whether identical copies exist in the catalog.
    pub dupes: bool,
    /// Its note, filled in when listed.
    pub note: Option<String>,
    /// In search results found by their note: the matching part, `[match]`.
    pub note_snippet: Option<String>,
    /// Show Subfolder Contents: a file in a subfolder, listed after the
    /// folder's own.
    pub beneath: bool,
    /// The first of those: the list draws the band over it.
    pub band: bool,
    /// Its star rating (1–5), filled in when listed.
    pub rating: Option<u8>,
    /// Where it came from (a link or any text), filled in when listed.
    pub source: Option<String>,
    /// That source was read from the file's own attributes.
    pub source_from_file: bool,
    /// Its thumbnail is one somebody chose.
    pub custom_thumb: bool,
}

/// How Exclude Hidden Folders shows among the rules (it is no stored pattern).
pub const HIDDEN_RULE: &str = "hidden folders";
/// Why a code file listed from the disk is not in the catalog.
pub const CODE_REASON: &str = "Not indexed: a code file (Exclude Code Files from Index, in Preferences)";

/// The exclude patterns that apply to one disk, each with where it is set,
/// to tell which one keeps a folder out of the index.
pub struct ExcludeRules(Vec<(String, bool, Excluder)>);

impl ExcludeRules {
    pub fn load(conn: &rusqlite::Connection, volume_id: i64) -> Self {
        let mut v = Vec::new();
        for (scope, every) in [(None, true), (Some(volume_id), false)] {
            for (_, p) in db::excludes(conn, scope).unwrap_or_default() {
                let ex = Excluder::new(std::slice::from_ref(&p));
                v.push((p, every, ex));
            }
        }
        if db::exclude_hidden(conn) {
            v.push((HIDDEN_RULE.to_string(), true, Excluder::new(&[db::HIDDEN_PATTERN])));
        }
        Self(v)
    }

    /// The first matching pattern, and whether it is set for every disk.
    pub fn matching(&self, name: &str, rel: &str) -> Option<(&str, bool)> {
        self.0.iter().find(|(_, _, ex)| ex.is_excluded(name, rel)).map(|(p, every, _)| (p.as_str(), *every))
    }

    /// Every matching pattern, each with whether it is set for every disk.
    pub fn all_matching(&self, name: &str, rel: &str) -> Vec<(&str, bool)> {
        self.0.iter().filter(|(_, _, ex)| ex.is_excluded(name, rel)).map(|(p, every, _)| (p.as_str(), *every)).collect()
    }

    pub fn reason(&self, name: &str, rel: &str) -> String {
        match self.matching(name, rel) {
            Some((HIDDEN_RULE, _)) => "Not indexed: a hidden folder (Exclude Hidden Folders, in Preferences)".into(),
            Some((p, true)) => format!("Not indexed: matches {p} (every location)"),
            Some((p, false)) => format!("Not indexed: matches {p} (this location)"),
            None => "Not indexed: no pattern matches it any more. Update the folder above to index it.".into(),
        }
    }
}

impl Row {
    pub(super) fn from_entry(e: db::Entry) -> Self {
        Self {
            id: Some(e.id),
            volume_id: e.volume_id,
            name: e.name,
            rel: e.path,
            kind: e.kind,
            size: e.size,
            mtime: e.mtime,
            has_thumb: e.has_thumb,
            custom_thumb: e.thumb_custom,
            exclude_reason: None,
            tags: Vec::new(),
            dupes: false,
            note: None,
            note_snippet: None,
            beneath: false,
            rating: None,
            source: None,
            source_from_file: false,
            band: false,
        }
    }

    /// An item read from the disk now, in folder `rel`; not in the catalog.
    pub(super) fn from_live(volume_id: i64, rel: &str, name: String, kind: i64, md: &std::fs::Metadata) -> Self {
        let size = if kind == KIND_FILE { md.len() as i64 } else { 0 };
        Self::not_in_catalog(volume_id, ops::join_rel(rel, &name), name, kind, size, Some(md.mtime()))
    }

    /// An item read from the disk, at `rel`; not in the catalog.
    pub(super) fn not_in_catalog(volume_id: i64, rel: String, name: String, kind: i64, size: i64, mtime: Option<i64>) -> Self {
        Self {
            id: None,
            volume_id,
            rel,
            name,
            kind,
            size,
            mtime,
            has_thumb: 0,
            exclude_reason: None,
            tags: Vec::new(),
            dupes: false,
            note: None,
            note_snippet: None,
            beneath: false,
            rating: None,
            source: None,
            source_from_file: false,
            custom_thumb: false,
            band: false,
        }
    }

    fn tooltip(&self) -> String {
        if self.is_catalog() {
            return format!("{}\nCatalogger catalog: protected", self.name);
        }
        let mut t = match &self.exclude_reason {
            Some(r) => format!("{}\n{r}", self.name),
            None => self.name.clone(),
        };
        if let Some(s) = &self.note_snippet {
            t.push_str(&format!("\nNote: {s}"));
        } else if let Some(n) = &self.note {
            t.push_str(&format!("\nNote: {}", first_line(n)));
        }
        if let Some(s) = &self.source {
            t.push_str(&format!("\nSource: {}", crate::sources::short(s)));
        }
        t
    }

    pub fn is_dir(&self) -> bool {
        db::is_dir_kind(self.kind)
    }

    /// A Catalogger catalog folder: shown, never opened or changed here.
    pub fn is_catalog(&self) -> bool {
        self.kind == KIND_CATALOG
    }

    /// Listed among the folders.
    pub fn is_folder_like(&self) -> bool {
        self.is_dir() || self.is_catalog()
    }

    /// Listed but not in the catalog: an excluded folder, or a code file
    /// read from the disk (Exclude Code Files from Index). Both are drawn
    /// dimmed; only the folder carries the not-indexed emblem.
    pub fn not_indexed(&self) -> bool {
        self.kind == KIND_EXCLUDED || (self.id.is_none() && self.exclude_reason.is_some())
    }

    pub fn icon(&self) -> gio::Icon {
        match self.kind {
            KIND_DIR | KIND_EXCLUDED => gio::ThemedIcon::from_names(&["folder", "folder-symbolic"]).upcast(),
            KIND_LINK => gio::ThemedIcon::from_names(&["inode-symlink", "emblem-symbolic-link"]).upcast(),
            // One name: with "folder" as a fallback, the theme's own folder would win.
            KIND_CATALOG => gio::ThemedIcon::new(super::APP_ID).upcast(),
            _ => {
                let (ct, _) = gio::content_type_guess(Some(&self.name), None);
                gio::content_type_get_icon(&ct)
            }
        }
    }

    fn size_text(&self) -> String {
        match self.kind {
            KIND_EXCLUDED => "Not indexed".into(),
            KIND_LINK => "Link".into(),
            KIND_CATALOG => "Catalog".into(),
            KIND_DIR if self.id.is_none() => String::new(),
            _ => glib::format_size(self.size.max(0) as u64).to_string(),
        }
    }

    fn date_text(&self) -> String {
        self.mtime
            .and_then(|t| glib::DateTime::from_unix_local(t).ok())
            .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
}

pub fn row_of(obj: &glib::Object) -> Option<Row> {
    obj.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Row>().clone())
}

pub struct Widgets {
    pub root: adw::ToolbarView,
    /// Tabs: each page holds an empty box; `body` (path bar, banner, file
    /// views) moves into the selected one.
    pub tab_view: adw::TabView,
    pub tab_bar: adw::TabBar,
    /// The inspector on the right of the tabs (`ui/inspector.rs` fills it).
    pub inspector_split: adw::OverlaySplitView,
    pub body: gtk::Box,
    pub title: adw::WindowTitle,
    /// Shown in the header while a list takes long to load (`loader.rs`).
    pub spinner: adw::Spinner,
    /// The same for search results, in the search bar.
    pub search_spinner: adw::Spinner,
    /// Grid or list with a click; its arrow opens the zoom controls.
    pub view_button: adw::SplitButton,
    /// The zoom level's name in that menu.
    pub zoom_label: gtk::Label,
    pub back_button: gtk::Button,
    pub forward_button: gtk::Button,
    pub search_bar: gtk::SearchBar,
    pub search_entry: gtk::SearchEntry,
    pub search_scope: gtk::DropDown,
    /// The scope menu's items as shown, the button's (`false`) and the
    /// list's (`true`), to write again when the folder changes.
    pub scope_items: RefCell<Vec<(glib::WeakRef<gtk::ListItem>, bool)>>,
    pub disk_stop: gtk::Button,
    /// The files ("files": path bar, banner, views) or the Tags page ("tags").
    pub pages: gtk::Stack,
    pub tags_page: super::tagspage::Widgets,
    /// The Identical Files page ("dupes").
    pub dupes_page: super::review::Widgets,
    pub search_error: gtk::Label,
    /// What typing in the files opens (`find.rs`).
    pub find: super::find::Widgets,
    /// The Tags button: several tags, Any or All (`tagpick.rs`).
    pub tag_pick: super::tagpick::Widgets,
    pub suggest: gtk::Popover,
    pub suggest_list: gtk::ListBox,
    pub path_bar: gtk::Box,
    pub path_scroller: gtk::ScrolledWindow,
    /// The path bar and, at its end, the chips of Show Subfolder Contents and the filter.
    pub path_row: gtk::Box,
    pub chips: gtk::Box,
    pub subfolders_button: gtk::ToggleButton,
    pub filter_button: gtk::MenuButton,
    pub filter_entry: gtk::Entry,
    pub banner: adw::Banner,
    pub stack: gtk::Stack,
    /// The thin line across the top of the files while a list loads.
    pub load_line: gtk::ProgressBar,
    /// "Loading more…" at the bottom while the next page of a long list is read.
    pub more_pill: gtk::Box,
    pub status: adw::StatusPage,
    pub store: gio::ListStore,
    /// The selection over `store`: the list's, and the one the code reads.
    pub selection: gtk::MultiSelection,
    /// The grid's own selection, over the rows plus the divider items of
    /// Show Subfolder Contents (`subfolders.rs`), kept equal to `selection`.
    pub grid_sel: gtk::MultiSelection,
    /// The grid's model in three parts: the folder's own rows, the divider
    /// items (`gtk::StringObject`s), the rows from subfolders.
    pub grid_own: gtk::SliceListModel,
    pub grid_divider: gio::ListStore,
    pub grid_below: gtk::SliceListModel,
    pub grid: gtk::GridView,
    pub list: gtk::ColumnView,
    pub location_col: gtk::ColumnViewColumn,
    pub grid_scroller: gtk::ScrolledWindow,
    pub list_scroller: gtk::ScrolledWindow,
}

pub fn build(config: &Config) -> Widgets {
    let title = adw::WindowTitle::new("", "");
    let spinner = adw::Spinner::builder().visible(false).tooltip_text("Loading…").build();
    let title_box = gtk::Box::builder().spacing(8).build();
    // The same width on both sides keeps the title centred.
    let balance = gtk::Box::builder().width_request(16).build();
    title_box.append(&balance);
    title_box.append(&title);
    title_box.append(&spinner);
    spinner.connect_visible_notify(move |s| balance.set_visible(s.is_visible()));
    let header = adw::HeaderBar::builder().title_widget(&title_box).build();
    let back_button = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Back (Alt+Left)").action_name("win.go-back").build();
    let forward_button = gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text("Forward (Alt+Right)").action_name("win.go-forward").build();
    let nav = gtk::Box::builder().css_classes(["linked"]).build();
    nav.append(&back_button);
    nav.append(&forward_button);
    header.pack_start(&nav);
    let up_button = gtk::Button::builder().icon_name("go-up-symbolic").tooltip_text("Parent Folder").action_name("win.go-up").build();
    header.pack_start(&up_button);

    let folder_menu = gio::Menu::new();
    let f1 = gio::Menu::new();
    f1.append(Some("New Folder…"), Some("win.new-folder"));
    f1.append(Some("New File…"), Some("win.new-file"));
    f1.append(Some("Paste"), Some("win.paste"));
    folder_menu.append_section(None, &f1);
    let f2 = gio::Menu::new();
    f2.append(Some("Update This Folder"), Some("win.scan-folder"));
    f2.append(Some("Show in Files"), Some("win.show-folder-in-files"));
    f2.append(Some("Copy Path"), Some("win.copy-folder-path"));
    f2.append(Some("Import File Properties…"), Some("win.import-properties")); // roost-props (temporary)
    folder_menu.append_section(None, &f2);
    let f3 = gio::Menu::new();
    f3.append(Some("Show Subfolder Contents"), Some("win.subfolders"));
    f3.append(Some("Show Hidden Files"), Some("win.show-hidden"));
    f3.append_submenu(Some("Columns"), &super::columns::menu());
    folder_menu.append_section(None, &f3);
    let inspector_button = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-right-symbolic")
        .tooltip_text("Inspector: details and tags (Ctrl+I)")
        .action_name("win.inspector")
        .build();
    header.pack_end(&inspector_button);
    let folder_button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&folder_menu).tooltip_text("Folder Menu").build();
    header.pack_end(&folder_button);
    let zoom_label = gtk::Label::builder().width_chars(10).build();
    let zoom_box = gtk::Box::builder().spacing(6).margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
    zoom_box.append(&gtk::Button::builder().icon_name("zoom-out-symbolic").tooltip_text("Zoom Out (Ctrl+−)").action_name("win.zoom-out").css_classes(["circular"]).build());
    zoom_box.append(&zoom_label);
    zoom_box.append(&gtk::Button::builder().icon_name("zoom-in-symbolic").tooltip_text("Zoom In (Ctrl++)").action_name("win.zoom-in").css_classes(["circular"]).build());
    let zoom_popover = gtk::Popover::builder().child(&zoom_box).build();
    let view_button = adw::SplitButton::builder().action_name("win.toggle-view").popover(&zoom_popover).dropdown_tooltip("Zoom").build();
    header.pack_end(&view_button);
    let subfolders_button = gtk::ToggleButton::builder()
        .icon_name("catalogger-subfolders-symbolic")
        .tooltip_text("Show Subfolder Contents (Ctrl+B)")
        .action_name("win.subfolders")
        .build();
    header.pack_end(&subfolders_button);
    let (filter_button, filter_entry) = filter_menu();
    header.pack_end(&filter_button);
    let search_button = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Search (Ctrl+F)").build();
    header.pack_end(&search_button);

    // A search starts a second after the last key (or at once on Enter): one
    // per pause, not one per letter (`search-typing`).
    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Search names, notes and tags")
        .search_delay(1000)
        .hexpand(true)
        .build();
    // Where to search (`SCOPE_*`); the items' texts follow the open folder
    // (`refresh_scope`), the strings are only their keys.
    let search_scope = gtk::DropDown::from_strings(&["all", "location", "folder", "disk"]);
    search_scope.set_tooltip_text(Some("Where to search"));
    let search_spinner = adw::Spinner::builder().visible(false).tooltip_text("Searching…").build();
    // Stops the disk part of This Folder, Including Not Indexed.
    let disk_stop = gtk::Button::builder()
        .icon_name("process-stop-symbolic")
        .tooltip_text("Stop Searching the Disk")
        .css_classes(["flat", "circular"])
        .visible(false)
        .build();
    let sbox = gtk::Box::builder().spacing(6).build();
    sbox.append(&search_entry);
    sbox.append(&search_spinner);
    sbox.append(&disk_stop);
    let tag_pick = super::tagpick::build();
    sbox.append(&tag_pick.button);
    sbox.append(&search_scope);
    // What is wrong with the query, under it (nothing is searched then).
    let search_error = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).css_classes(["error", "caption"]).build();
    // Tags and fields offered for the word being typed (`suggest.rs`).
    let suggest_list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    let suggest = gtk::Popover::builder()
        .child(&gtk::ScrolledWindow::builder().child(&suggest_list).propagate_natural_height(true).max_content_height(320).hscrollbar_policy(gtk::PolicyType::Never).build())
        .autohide(false)
        .has_arrow(false)
        .halign(gtk::Align::Start)
        .position(gtk::PositionType::Bottom)
        .build();
    suggest.set_parent(&sbox);
    let scol = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
    scol.append(&sbox);
    scol.append(&search_error);
    let sclamp = adw::Clamp::builder().maximum_size(720).child(&scol).build();
    let search_bar = gtk::SearchBar::builder().child(&sclamp).build();
    search_bar.connect_entry(&search_entry);
    search_button.bind_property("active", &search_bar, "search-mode-enabled").bidirectional().build();

    let path_bar = gtk::Box::builder().spacing(0).css_classes(["path-bar"]).margin_start(6).margin_end(6).margin_top(4).margin_bottom(4).build();
    let path_scroller = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hscrollbar_policy(gtk::PolicyType::External)
        .child(&path_bar)
        .build();

    let chips = gtk::Box::builder().spacing(6).margin_end(8).valign(gtk::Align::Center).build();
    let path_row = gtk::Box::builder().build();
    path_scroller.set_hexpand(true);
    path_row.append(&path_scroller);
    path_row.append(&chips);

    let banner = adw::Banner::new("");

    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::MultiSelection::new(Some(store.clone()));
    let grid_own = gtk::SliceListModel::new(Some(store.clone()), 0, u32::MAX);
    let grid_divider = gio::ListStore::new::<gtk::StringObject>();
    // Empty until there is a band. (GTK adds offset and size: they must not
    // pass u32::MAX together.)
    let grid_below = gtk::SliceListModel::new(Some(store.clone()), 0, 0);
    let parts = gio::ListStore::new::<glib::Object>();
    parts.append(&grid_own);
    parts.append(&grid_divider);
    parts.append(&grid_below);
    let grid_sel = gtk::MultiSelection::new(Some(gtk::FlattenListModel::new(Some(parts))));
    let grid = gtk::GridView::builder().model(&grid_sel).max_columns(30).min_columns(1).enable_rubberband(true).build();
    let list = gtk::ColumnView::builder().model(&selection).enable_rubberband(true).show_row_separators(false).build();
    list.add_css_class("data-table");
    // Where each item is: "Folder" in search results and subfolder contents
    // (its saved width keeps the key "Location", `columns.rs`).
    let location_col = gtk::ColumnViewColumn::builder().title("Folder").resizable(true).expand(true).visible(false).build();

    let grid_scroller = gtk::ScrolledWindow::builder().child(&grid).vexpand(true).build();
    let list_scroller = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    let status = adw::StatusPage::builder().vexpand(true).build();
    let stack = gtk::Stack::new();
    stack.add_named(&grid_scroller, Some("grid"));
    stack.add_named(&list_scroller, Some("list"));
    stack.add_named(&status, Some("status"));
    // The new list fades in over the old one (`loader.rs`).
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);
    let load_line = gtk::ProgressBar::builder().valign(gtk::Align::Start).css_classes(["osd", "load-line"]).can_target(false).visible(false).build();
    let more_pill = gtk::Box::builder()
        .spacing(8)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::End)
        .margin_bottom(16)
        .css_classes(["osd", "loading-more"])
        .can_target(false)
        .visible(false)
        .build();
    more_pill.append(&adw::Spinner::new());
    more_pill.append(&gtk::Label::new(Some("Loading more…")));
    let files_overlay = gtk::Overlay::builder().child(&stack).vexpand(true).build();
    files_overlay.add_overlay(&load_line);
    files_overlay.add_overlay(&more_pill);
    let find = super::find::build();
    files_overlay.add_overlay(&find.root);

    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let files = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    files.append(&path_row);
    files.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    files.append(&banner);
    files.append(&files_overlay);
    let tags_page = super::tagspage::build();
    let pages = gtk::Stack::builder().vexpand(true).build();
    pages.add_named(&files, Some("files"));
    pages.add_named(&tags_page.root, Some("tags"));
    let dupes_page = super::review::build();
    pages.add_named(&dupes_page.root, Some("dupes"));
    body.append(&pages);

    let tab_view = adw::TabView::new();
    let tab_bar = adw::TabBar::builder().view(&tab_view).autohide(true).build();
    tab_bar.set_end_action_widget(Some(
        &gtk::Button::builder().icon_name("tab-new-symbolic").tooltip_text("New Tab (Ctrl+T)").action_name("win.new-tab").css_classes(["flat"]).build(),
    ));
    let root = adw::ToolbarView::new();
    root.add_top_bar(&header);
    root.add_top_bar(&tab_bar);
    root.add_top_bar(&search_bar);
    let inspector_split = adw::OverlaySplitView::builder()
        .sidebar_position(gtk::PackType::End)
        .content(&tab_view)
        .min_sidebar_width(260.0)
        .max_sidebar_width(340.0)
        .sidebar_width_fraction(0.28)
        .pin_sidebar(true)
        .show_sidebar(config.inspector)
        .build();
    root.set_content(Some(&inspector_split));

    let w = Widgets {
        root,
        tab_view,
        tab_bar,
        inspector_split,
        body,
        title,
        view_button,
        zoom_label,
        back_button,
        forward_button,
        search_bar,
        search_entry,
        search_scope,
        scope_items: RefCell::default(),
        disk_stop,
        pages,
        tags_page,
        dupes_page,
        search_error,
        find,
        tag_pick,
        suggest,
        suggest_list,
        spinner,
        search_spinner,
        path_bar,
        path_scroller,
        path_row,
        chips,
        subfolders_button,
        filter_button,
        filter_entry,
        banner,
        stack,
        load_line,
        more_pill,
        status,
        store,
        selection,
        grid_sel,
        grid_own,
        grid_divider,
        grid_below,
        grid,
        list,
        location_col,
        grid_scroller,
        list_scroller,
    };
    w.set_view_button(&config.view);
    w
}

impl Widgets {
    pub fn set_view_button(&self, view: &str) {
        if view == "list" {
            self.view_button.set_icon_name("view-grid-symbolic");
            self.view_button.set_tooltip_text(Some("Show as Grid"));
        } else {
            self.view_button.set_icon_name("view-list-symbolic");
            self.view_button.set_tooltip_text(Some("Show as List"));
        }
    }
}

/// The filter button: a radio list of the file kinds, and a field for
/// extensions. Both go through the `win.filter` action.
fn filter_menu() -> (gtk::MenuButton, gtk::Entry) {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
    b.append(&gtk::Label::builder().label("Show").xalign(0.0).css_classes(["heading"]).margin_start(6).margin_bottom(4).build());
    let mut leader: Option<gtk::CheckButton> = None;
    let mut kinds: Vec<(&str, &str)> = vec![("all", "All Files")];
    kinds.extend(crate::filetype::CATEGORIES.iter().map(|c| (c.id(), c.label())));
    for (id, label) in kinds {
        let c = gtk::CheckButton::builder().label(label).action_name("win.filter").build();
        c.set_action_target_value(Some(&id.to_variant()));
        match &leader {
            Some(l) => c.set_group(Some(l)),
            None => leader = Some(c.clone()),
        }
        b.append(&c);
    }
    b.append(&gtk::Separator::builder().margin_top(6).margin_bottom(6).build());
    b.append(&gtk::Label::builder().label("Extensions").xalign(0.0).css_classes(["heading"]).margin_start(6).margin_bottom(4).build());
    let entry = gtk::Entry::builder().placeholder_text("jpg, png, cr2").width_chars(18).build();
    b.append(&entry);
    b.append(
        &gtk::Label::builder()
            .label("Press Enter to apply")
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .margin_start(6)
            .margin_top(4)
            .build(),
    );
    b.append(&gtk::Separator::builder().margin_top(6).margin_bottom(6).build());
    b.append(&gtk::Label::builder().label("Rating").xalign(0.0).css_classes(["heading"]).margin_start(6).margin_bottom(4).build());
    let mut leader: Option<gtk::CheckButton> = None;
    for n in 0..=5u8 {
        let label = if n == 0 { "Any".to_string() } else { super::ratings::and_up(n) };
        let c = gtk::CheckButton::builder().label(label).action_name("win.rating-filter").build();
        c.set_action_target_value(Some(&n.to_string().to_variant()));
        match &leader {
            Some(l) => c.set_group(Some(l)),
            None => leader = Some(c.clone()),
        }
        b.append(&c);
    }
    let pop = gtk::Popover::builder().child(&b).build();
    let button = gtk::MenuButton::builder()
        .icon_name("catalogger-filter-symbolic")
        .tooltip_text("Show Only a Kind of File or a Rating")
        .popover(&pop)
        .build();
    (button, entry)
}

/// The "not indexed" mark on an excluded folder's icon.
fn emblem(size: i32) -> gtk::Image {
    gtk::Image::builder()
        .icon_name("action-unavailable-symbolic")
        .pixel_size(size)
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .css_classes(["exclude-emblem"])
        .visible(false)
        .can_target(false)
        .build()
}

/// The first line of a note, cut at 80 characters.
pub fn first_line(note: &str) -> String {
    let line = note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    if line.chars().count() > 80 { format!("{}…", line.chars().take(80).collect::<String>()) } else { line.to_string() }
}

/// The emblem on an item's icon: "not indexed", or the lock of a catalog.
/// The corner mark of an item: not indexed, a catalog folder, or (search
/// results) on a disk that is not attached.
fn set_emblem(emblem: &gtk::Widget, row: &Row, away: bool) {
    let icon = match row.kind {
        KIND_EXCLUDED => "action-unavailable-symbolic",
        KIND_CATALOG => "changes-prevent-symbolic",
        _ if away => "drive-harddisk-symbolic",
        _ => "",
    };
    emblem.set_visible(!icon.is_empty());
    if let Some(img) = emblem.downcast_ref::<gtk::Image>()
        && !icon.is_empty()
    {
        img.set_icon_name(Some(icon));
    }
}

/// A list cell: the band (over the first file from a subfolder, Show
/// Subfolder Contents) above `content`. A row of its own, or GTK's section
/// headers, would do it better, but a band row would be an item to select,
/// and GTK 4.22's column view breaks when its sections change (warnings,
/// then a crash, also with GTK's own sorted sections).
fn banded(content: &gtk::Widget) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    b.append(&gtk::Label::builder().label(" ").xalign(0.0).css_classes(["subfolder-band"]).visible(false).build());
    // Centred in the row as a cell's content is, below the band if any.
    content.set_vexpand(true);
    content.set_valign(gtk::Align::Center);
    b.append(content);
    b
}

/// Shows the band of a list cell or not, its words in the Name column only,
/// and gives the cell's content.
fn bind_band(app: &App, cell: &gtk::Widget, row: &Row, words: bool) -> Option<gtk::Widget> {
    let band = cell.first_child().and_downcast::<gtk::Label>()?;
    band.set_visible(row.band);
    if row.band {
        band.set_text(&if words { app.band_text() } else { " ".to_string() });
    }
    band.next_sibling()
}

fn label(xalign: f32) -> gtk::Label {
    gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// `text` as markup, the parts holding `words` (search) in bold.
fn marked(text: &str, words: &[String]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (a, b) in crate::rank::mark_ranges(text, words) {
        out.push_str(&glib::markup_escape_text(&text[at..a]));
        out.push_str(&format!("<b>{}</b>", glib::markup_escape_text(&text[a..b])));
        at = b;
    }
    out.push_str(&glib::markup_escape_text(&text[at..]));
    out
}

impl App {
    pub(super) fn setup_browser(self: &Rc<Self>) {
        self.br.grid.set_factory(Some(&self.grid_factory()));
        self.add_column("Name", true, |app, row, w| {
            let b = w.downcast_ref::<gtk::Box>().unwrap();
            let overlay = b.first_child().and_downcast::<gtk::Overlay>().unwrap();
            let img = overlay.child().and_downcast::<gtk::Image>().unwrap();
            let emblem = img.next_sibling().unwrap();
            let l = overlay.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let dots = l.next_sibling().and_downcast::<gtk::Box>().unwrap();
            super::tags::fill_dots(app, &dots, row);
            img.set_pixel_size(app.list_icon());
            match app.thumb_in_view(row) {
                Some(t) => {
                    img.set_paintable(Some(&t));
                    fade_if_fresh(app, &img, row);
                }
                None => img.set_from_gicon(&row.icon()),
            }
            if row.not_indexed() { img.add_css_class("excluded") } else { img.remove_css_class("excluded") }
            let away = app.away(row);
            set_emblem(&emblem, row, away);
            match app.marks() {
                Some(w) => l.set_markup(&marked(&row.name, &w)),
                None => l.set_text(&row.name),
            }
            b.set_tooltip_text(Some(&app.search_tooltip(row, row.tooltip(), away)));
        }, || {
            let b = gtk::Box::builder().spacing(8).build();
            let overlay = gtk::Overlay::builder().child(&gtk::Image::builder().pixel_size(24).build()).build();
            overlay.add_overlay(&emblem(10));
            b.append(&overlay);
            b.append(&label(0.0));
            b.append(&gtk::Box::builder().spacing(4).css_classes(["tag-dots"]).build());
            b.upcast()
        });
        self.add_column("Size", false, |_, row, w| {
            let l = w.downcast_ref::<gtk::Label>().unwrap();
            l.set_text(&row.size_text());
            if row.not_indexed() { l.add_css_class("not-indexed") } else { l.remove_css_class("not-indexed") }
            l.set_tooltip_text(row.exclude_reason.as_deref());
        }, || label(1.0).upcast());
        self.add_column("Modified", false, |_, row, w| {
            w.downcast_ref::<gtk::Label>().unwrap().set_text(&row.date_text());
        }, || label(0.0).upcast());
        self.add_column("Rating", false, |_, row, w| {
            let l = w.downcast_ref::<gtk::Label>().unwrap();
            l.set_markup(&super::ratings::stars_markup(row.rating));
            l.set_tooltip_text(row.rating.map(super::ratings::stars_words).as_deref());
        }, || {
            let l = label(0.0);
            l.add_css_class("rating-stars");
            l.upcast()
        });
        self.add_column("Source", false, |_, row, w| {
            super::columns::bind_source(w.downcast_ref::<gtk::Label>().unwrap(), row);
        }, || super::columns::source_label().upcast());
        {
            let weak = Rc::downgrade(self);
            let f = gtk::SignalListItemFactory::new();
            let w2 = weak.clone();
            f.connect_setup(move |_, obj| {
                let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
                let l = label(0.0);
                // Cut at the start: the folder the item is in stays seen.
                l.set_ellipsize(gtk::pango::EllipsizeMode::Start);
                l.add_css_class("dim-label");
                let cell = banded(l.upcast_ref());
                li.set_child(Some(&cell));
                if let Some(app) = w2.upgrade() {
                    app.attach_item_menu(&cell, li);
                    app.attach_dnd(&cell, li);
                }
            });
            f.connect_bind(move |_, obj| {
                let Some(app) = weak.upgrade() else { return };
                let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
                let (Some(row), Some(cell)) = (li.item().as_ref().and_then(row_of), li.child()) else { return };
                let Some(l) = bind_band(&app, &cell, &row, false).and_downcast::<gtk::Label>() else { return };
                let text = app.row_place_text(&row);
                let Some(words) = app.marks() else {
                    l.set_text(&text);
                    l.set_tooltip_text(Some(&text));
                    return;
                };
                // Words found in the folders above in bold; under the place,
                // the matching part of a note, or the tag that matched.
                let mut markup = app.place_markup(&row, &words, true);
                let mut tip = text.clone();
                if let Some(s) = &row.note_snippet {
                    let m = glib::markup_escape_text(s).replace('[', "<b>").replace(']', "</b>");
                    markup.push_str(&format!("\n<small>{m}</small>"));
                    tip.push_str(&format!("\nNote: {}", s.replace(['[', ']'], "")));
                } else if let Some(t) = app.tag_match(&row, &words) {
                    markup.push_str(&format!("\n<small>{}</small>", marked(&t, &words)));
                    tip.push_str(&format!("\n{t}"));
                }
                l.set_markup(&markup);
                l.set_tooltip_text(Some(&tip));
            });
            self.br.location_col.set_factory(Some(&f));
            // Second, after Name (only search and subfolder contents show it).
            self.br.list.insert_column(1, &self.br.location_col);
            self.watch_width(&self.br.location_col);
        }

        let weak = Rc::downgrade(self);
        self.br.grid.connect_activate(move |_, pos| {
            if let Some(app) = weak.upgrade()
                && let Some(pos) = app.grid_to_store(pos)
            {
                app.activate_position(pos);
            }
        });
        let weak = Rc::downgrade(self);
        self.br.list.connect_activate(move |_, pos| {
            if let Some(app) = weak.upgrade() {
                app.activate_position(pos);
            }
        });
        // A double click is counted by the view, not the item (`dblclick.rs`).
        self.attach_double_click(&self.br.grid);
        self.attach_double_click(&self.br.list);
        let weak = Rc::downgrade(self);
        self.br.selection.connect_selection_changed(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                app.selection_to_grid();
                app.update_actions();
                app.refresh_inspector();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.grid_sel.connect_selection_changed(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                app.selection_from_grid();
            }
        });
        // The grid's columns follow its width (the divider needs to know them).
        let weak = Rc::downgrade(self);
        self.br.grid_scroller.hadjustment().connect_page_size_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.fit_grid_columns();
            }
        });
        for scroller in [&self.br.grid_scroller, &self.br.list_scroller] {
            let g = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
            let weak = Rc::downgrade(self);
            g.connect_pressed(move |g, _, x, y| {
                let Some(app) = weak.upgrade() else { return };
                g.set_state(gtk::EventSequenceState::Claimed);
                app.br.selection.unselect_all();
                if let Some(w) = g.widget() {
                    app.popup_menu(&w, x, y, false);
                }
            });
            scroller.add_controller(g);
        }

        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_search_changed(move |e| {
            let Some(app) = weak.upgrade() else { return };
            let text = e.text();
            // Cleared: back to the folder at once. Typing: only past one
            // letter, and only if search while typing is on.
            let typing = !text.trim().is_empty();
            if typing && (!app.state.borrow().config.search_while_typing || !long_enough(&text)) {
                return;
            }
            // A field's value being picked from the offers (`tag:lo`): not
            // searched until it is taken, or Enter.
            if typing && app.br.suggest.is_visible() && crate::query::last_word(&text).1.trim_start_matches('-').contains(':') {
                return;
            }
            if !app.search_is_shown() {
                app.run_search();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_activate(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.hide_suggestions();
            if !app.search_is_shown() {
                app.run_search();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_scope.connect_selected_notify(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.refresh_scope();
            if !app.search_is_shown() {
                app.run_search();
            }
        });
        for list in [false, true] {
            let f = gtk::SignalListItemFactory::new();
            f.connect_setup(|_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().unwrap();
                let b = gtk::Box::builder().spacing(6).build();
                b.append(&gtk::Image::new());
                b.append(&gtk::Label::builder().xalign(0.0).hexpand(true).build());
                b.append(&gtk::Image::from_icon_name("object-select-symbolic"));
                item.set_child(Some(&b));
            });
            let weak = Rc::downgrade(self);
            f.connect_bind(move |_, item| {
                let Some(app) = weak.upgrade() else { return };
                let item = item.downcast_ref::<gtk::ListItem>().unwrap();
                let mut items = app.br.scope_items.borrow_mut();
                items.retain(|(w, _): &(glib::WeakRef<gtk::ListItem>, bool)| w.upgrade().is_some_and(|i| &i != item));
                items.push((item.downgrade(), list));
                drop(items);
                app.fill_scope_item(item, list);
            });
            if list { self.br.search_scope.set_list_factory(Some(&f)) } else { self.br.search_scope.set_factory(Some(&f)) }
        }
        let weak = Rc::downgrade(self);
        self.br.disk_stop.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.stop_disk_search();
                app.set_search_subtitle();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_bar.connect_search_mode_enabled_notify(move |bar| {
            let Some(app) = weak.upgrade() else { return };
            // A new search starts where Preferences says.
            if bar.is_search_mode() && app.state.borrow().mode == Mode::Browse {
                let default = app.state.borrow().config.search_in.min(2);
                app.br.search_scope.set_selected(default);
            }
            if !bar.is_search_mode() && app.state.borrow().mode == Mode::Search {
                app.state.borrow_mut().mode = Mode::Browse;
                app.br.search_entry.set_text("");
                let loc = app.state.borrow().location.clone();
                app.record_place(PlaceKind::Folder(loc));
                app.load_location(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_stop_search(move |_| {
            if let Some(app) = weak.upgrade() {
                app.br.search_bar.set_search_mode(false);
            }
        });
        // Right click or long press on Back/Forward lists the places that way.
        for (button, dir) in [(&self.br.back_button, -1isize), (&self.br.forward_button, 1)] {
            let show = {
                let weak = Rc::downgrade(self);
                let button = button.downgrade();
                move || {
                    let (Some(app), Some(button)) = (weak.upgrade(), button.upgrade()) else { return };
                    if !button.is_sensitive() {
                        return;
                    }
                    super::popup_below(&gtk::PopoverMenu::from_model(Some(&app.history_menu(dir))), &button);
                }
            };
            let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
            let s1 = show.clone();
            click.connect_pressed(move |_, _, _, _| s1());
            button.add_controller(click);
            let long = gtk::GestureLongPress::new();
            long.connect_pressed(move |_, _, _| show());
            button.add_controller(long);
        }
        // The mouse's back and forward side buttons.
        let side = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        let weak = Rc::downgrade(self);
        side.connect_pressed(move |g, _, _, _| {
            let Some(app) = weak.upgrade() else { return };
            let action = match g.current_button() {
                8 => "win.go-back",
                9 => "win.go-forward",
                _ => {
                    g.set_state(gtk::EventSequenceState::Denied);
                    return;
                }
            };
            g.set_state(gtk::EventSequenceState::Claimed);
            let _ = WidgetExt::activate_action(&app.window, action, None);
        });
        self.window.add_controller(side);
        self.apply_view();
    }

    fn add_column(
        self: &Rc<Self>,
        title: &str,
        expand: bool,
        bind: impl Fn(&Rc<App>, &Row, &gtk::Widget) + 'static,
        make: impl Fn() -> gtk::Widget + 'static,
    ) {
        let f = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        f.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let cell = banded(&make());
            li.set_child(Some(&cell));
            if let Some(app) = weak.upgrade() {
                app.attach_item_menu(&cell, li);
                app.attach_dnd(&cell, li);
            }
        });
        let weak = Rc::downgrade(self);
        let words = title == "Name";
        f.connect_bind(move |_, obj| {
            let Some(app) = weak.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(row), Some(cell)) = (li.item().as_ref().and_then(row_of), li.child())
                && let Some(w) = bind_band(&app, &cell, &row, words)
            {
                bind(&app, &row, &w);
            }
        });
        let col = gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).expand(expand).build();
        if !expand {
            col.set_fixed_width(super::columns::default_width(title));
        }
        self.br.list.append_column(&col);
        self.watch_width(&col);
    }

    fn grid_factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        f.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let icon = gtk::Image::builder().pixel_size(72).build();
            // An image, not a picture: it stays within its pixel size (set by
            // the zoom level) however wide the grid makes the cell.
            let pic = gtk::Image::builder().css_classes(["thumb"]).build();
            let media = gtk::Stack::builder().width_request(132).height_request(112).build();
            media.add_named(&icon, Some("icon"));
            media.add_named(&pic, Some("pic"));
            // A folder's cover: its icon with some of its pictures over the
            // folder's front (`covers.rs`).
            let cover_icon = gtk::Image::builder().pixel_size(72).build();
            let cover_pics = gtk::Grid::builder()
                .row_spacing(2)
                .column_spacing(2)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Start)
                .css_classes(["folder-cover"])
                .overflow(gtk::Overflow::Hidden)
                .build();
            let cover = gtk::Overlay::builder().child(&cover_icon).build();
            cover.add_overlay(&cover_pics);
            cover.connect_get_child_position(super::covers::place_cover);
            media.add_named(&cover, Some("cover"));
            let overlay = gtk::Overlay::builder().child(&media).build();
            let em = emblem(16);
            // At the corner of the 72 px icon centred in the cell.
            em.set_margin_end(24);
            em.set_margin_bottom(14);
            overlay.add_overlay(&em);
            let name = gtk::Label::builder()
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .lines(2)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .justify(gtk::Justification::Center)
                .width_chars(15)
                .max_width_chars(15)
                .css_classes(["item-name"])
                .build();
            // Cut at the start: a subfolder file's line keeps its nearest folders.
            let meta = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::Start).css_classes(["dim-label", "caption"]).build();
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["grid-cell"]).build();
            b.append(&overlay);
            b.append(&name);
            b.append(&meta);
            b.append(&gtk::Box::builder().spacing(4).halign(gtk::Align::Center).css_classes(["tag-dots"]).build());
            // A divider item shows only the band, whose text reaches across
            // the grid from the first tile of its row (`divider.rs`).
            let band = gtk::Label::builder().xalign(0.0).valign(gtk::Align::End).css_classes(["subfolder-band", "grid-band"]).visible(false).build();
            let cell = gtk::Overlay::builder().child(&b).build();
            cell.add_overlay(&band);
            cell.connect_get_child_position(|ov, w| {
                let grid = ov.ancestor(gtk::GridView::static_type())?;
                let x = ov.compute_point(&grid, &gtk::graphene::Point::new(0.0, 0.0))?.x() as i32;
                let width = (grid.width() - 2 * x.max(0)).max(1);
                let height = w.measure(gtk::Orientation::Vertical, width).1.max(ov.height());
                Some(gdk::Rectangle::new(0, ov.height() - height, width, height))
            });
            li.set_child(Some(&cell));
            if let Some(app) = weak.upgrade() {
                app.attach_item_menu(&b, li);
                app.attach_dnd(&b, li);
            }
        });
        let weak = Rc::downgrade(self);
        f.connect_bind(move |_, obj| {
            let Some(app) = weak.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(cell) = li.child().and_downcast::<gtk::Overlay>() else { return };
            let b = cell.child().and_downcast::<gtk::Box>().unwrap();
            let band = cell.last_child().and_downcast::<gtk::Label>().unwrap();
            let divider = li.item().and_downcast::<gtk::StringObject>().map(|s| s.string());
            let is_row = divider.is_none();
            b.set_visible(is_row);
            li.set_selectable(is_row);
            li.set_activatable(is_row);
            li.set_focusable(is_row);
            band.set_visible(divider.as_deref() == Some(super::divider::BAND));
            if let Some(kind) = divider {
                cell.set_tooltip_text(None);
                if kind == super::divider::BAND {
                    band.set_text(&app.band_text());
                }
                return;
            }
            let Some(row) = li.item().as_ref().and_then(row_of) else { return };
            let overlay = b.first_child().and_downcast::<gtk::Overlay>().unwrap();
            let media = overlay.child().and_downcast::<gtk::Stack>().unwrap();
            let emblem = media.next_sibling().unwrap();
            let name = overlay.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let meta = name.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let dots = meta.next_sibling().and_downcast::<gtk::Box>().unwrap();
            super::tags::fill_dots(&app, &dots, &row);
            let icon = media.child_by_name("icon").and_downcast::<gtk::Image>().unwrap();
            let pic = media.child_by_name("pic").and_downcast::<gtk::Image>().unwrap();
            // The zoom level (`zoom.rs`).
            let z = app.grid_level();
            media.set_size_request(z.width, z.height);
            icon.set_pixel_size(z.icon);
            pic.set_pixel_size(z.height);
            name.set_lines(z.lines);
            name.set_width_chars(z.chars);
            name.set_max_width_chars(z.chars);
            // No wider than the name: a long subfolder path would widen every
            // cell, and the grid would fit one column.
            meta.set_max_width_chars(z.chars);
            // The emblem at the corner of the icon, centred in the cell.
            emblem.set_margin_end((z.width - z.icon) / 2 - 6);
            emblem.set_margin_bottom((z.height - z.icon) / 2 - 6);
            let cover = media.child_by_name("cover").and_downcast::<gtk::Overlay>().unwrap();
            let cover_pics = cover.last_child().and_downcast::<gtk::Grid>().unwrap();
            while let Some(c) = cover_pics.first_child() {
                cover_pics.remove(&c);
            }
            match app.thumb_in_view(&row) {
                Some(t) => {
                    pic.set_paintable(Some(&t));
                    fade_if_fresh(&app, &pic, &row);
                    media.set_visible_child_name("pic");
                }
                None => {
                    pic.set_paintable(None::<&gdk::Paintable>);
                    match app.cover_of(&row) {
                        Some(pics) => {
                            let cover_icon = cover.child().and_downcast::<gtk::Image>().unwrap();
                            cover_icon.set_from_gicon(&row.icon());
                            cover_icon.set_pixel_size(z.icon);
                            super::covers::fill_cover(&cover_pics, &pics, z);
                            media.set_visible_child_name("cover");
                        }
                        None => {
                            icon.set_from_gicon(&row.icon());
                            media.set_visible_child_name("icon");
                        }
                    }
                }
            }
            if row.not_indexed() { media.add_css_class("excluded") } else { media.remove_css_class("excluded") }
            let away = app.away(&row);
            set_emblem(&emblem, &row, away);
            let place = if app.long_list() { app.row_place_text(&row) } else { String::new() };
            let tip = if place.is_empty() { row.tooltip() } else { format!("{}\n{place}", row.tooltip()) };
            b.set_tooltip_text(Some(&app.search_tooltip(&row, tip, away)));
            if let Some(words) = app.marks() {
                // Search: where it is, under the name, instead of its size.
                name.set_markup(&marked(&row.name, &words));
                meta.set_markup(&app.place_markup(&row, &words, false));
            } else {
                name.set_text(&row.name);
                // A file from a subfolder says which (Show Subfolder Contents).
                if row.beneath && !place.is_empty() {
                    meta.set_text(&place);
                } else {
                    meta.set_text(&row.size_text());
                }
            }
        });
        f
    }

    /// A right click on an item selects it (unless it is already part of
    /// the selection) and opens the item menu.
    fn attach_item_menu(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        super::dblclick::mark_item(widget, li);
        let g = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(self);
        let li = li.downgrade();
        let li2 = li.clone();
        g.connect_pressed(move |g, _, x, y| {
            let (Some(app), Some(li)) = (weak.upgrade(), li2.upgrade()) else { return };
            let Some(pos) = app.item_store_pos(&li) else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            if !app.br.selection.is_selected(pos) {
                app.br.selection.select_item(pos, true);
            }
            if let Some(w) = g.widget() {
                app.popup_menu(&w, x, y, true);
            }
        });
        widget.add_controller(g);
        // A middle click opens a folder in a new tab.
        let g = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
        let weak = Rc::downgrade(self);
        g.connect_pressed(move |g, _, _, _| {
            let (Some(app), Some(li)) = (weak.upgrade(), li.upgrade()) else { return };
            if let Some(row) = li.item().as_ref().and_then(row_of)
                && row.is_dir()
            {
                g.set_state(gtk::EventSequenceState::Claimed);
                app.open_in_new_tab(Location::Folder { volume_id: row.volume_id, rel: row.rel });
            }
        });
        widget.add_controller(g);
    }

    pub fn popup_menu(self: &Rc<Self>, widget: &gtk::Widget, x: f64, y: f64, on_item: bool) {
        self.update_actions();
        let menu = gio::Menu::new();
        if on_item {
            let s = gio::Menu::new();
            s.append(Some("Open"), Some("win.open"));
            s.append(Some("Open in New Tab"), Some("win.open-in-new-tab"));
            s.append(Some("Open With…"), Some("win.open-with"));
            if self.window.lookup_action("reveal").is_some_and(|a| a.is_enabled()) {
                s.append(Some("Show in Folder"), Some("win.reveal"));
            }
            s.append(Some("Show in Files"), Some("win.show-in-files"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Cut"), Some("win.cut"));
            s.append(Some("Copy"), Some("win.copy"));
            s.append(Some("Copy Path"), Some("win.copy-path"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Rename…"), Some("win.rename"));
            s.append(Some("Move to Trash"), Some("win.trash"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Tags…"), Some("win.tags"));
            let rating = gio::Menu::new();
            for n in (1..=5u8).rev() {
                rating.append(Some(&super::ratings::stars(n)), Some(&format!("win.rate::{n}")));
            }
            rating.append(Some("No Rating"), Some("win.rate::0"));
            s.append_submenu(Some("Rating"), &rating);
            if self.selected_link().is_some() {
                s.append(Some("Open Source"), Some("win.open-source"));
                s.append(Some("Copy Source Address"), Some("win.copy-source"));
            }
            let thumb = gio::Menu::new();
            thumb.append(Some("Set Thumbnail from Clipboard"), Some("win.thumb-from-clipboard"));
            thumb.append(Some("Set Thumbnail from File…"), Some("win.thumb-from-file"));
            if self.selected_rows().iter().any(|r| r.custom_thumb) {
                thumb.append(Some("Remove Custom Thumbnail"), Some("win.thumb-remove"));
            }
            menu.append_section(None, &thumb);
            s.append(Some("Show Identical Copies"), Some("win.show-copies"));
            s.append(Some("Update Folder"), Some("win.scan-selected"));
            if super::indexing::can_include(&self.selected_rows()) {
                s.append(Some("Include in Index"), Some("win.include"));
            } else {
                s.append(Some("Exclude from Index…"), Some("win.exclude"));
            }
            if self.props_item_shown() {
                // roost-props (temporary)
                s.append(Some("Import File Properties…"), Some("win.import-properties-selected"));
            }
            menu.append_section(None, &s);
        } else {
            let (undo, redo) = self.undo_labels();
            if undo.is_some() || redo.is_some() {
                let s = gio::Menu::new();
                s.append(Some(undo.as_deref().unwrap_or("Undo")), Some("win.undo"));
                s.append(Some(redo.as_deref().unwrap_or("Redo")), Some("win.redo"));
                menu.append_section(None, &s);
            }
            let s = gio::Menu::new();
            s.append(Some("New Folder…"), Some("win.new-folder"));
            s.append(Some("New File…"), Some("win.new-file"));
            s.append(Some("Paste"), Some("win.paste"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Update This Folder"), Some("win.scan-folder"));
            s.append(Some("Show in Files"), Some("win.show-folder-in-files"));
            s.append(Some("Copy Path"), Some("win.copy-folder-path"));
            s.append(Some("Import File Properties…"), Some("win.import-properties")); // roost-props (temporary)
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Show Hidden Files"), Some("win.show-hidden"));
            menu.append_section(None, &s);
        }
        super::popup_at(&gtk::PopoverMenu::from_model(Some(&menu)), widget, x, y);
    }

    /// The thumbnail of a row, loaded from the catalog folder once (here,
    /// on the UI thread: for single pictures, as in the inspector).
    pub fn thumb_for(&self, row: &Row) -> Option<gdk::Texture> {
        let id = row.id?;
        if row.has_thumb != crate::catalog::THUMB_JPEG && row.has_thumb != crate::catalog::THUMB_PNG {
            return None;
        }
        if let Some(t) = self.cached_thumb(id) {
            return Some(t);
        }
        let path = self.catalog_dir()?.thumb_path(row.volume_id, id, row.has_thumb)?;
        let tex = gdk::Texture::from_filename(path).ok()?;
        self.cache_thumb(id, tex.clone());
        Some(tex)
    }

    /// The thumbnail of a row in the file views: from the cache, or decoded
    /// on a worker, the row then drawn again (its icon meanwhile), so
    /// scrolling through pictures does not wait for them.
    pub fn thumb_in_view(self: &Rc<Self>, row: &Row) -> Option<gdk::Texture> {
        self.thumb_by_id(row.volume_id, row.id?, row.has_thumb, row.id?)
    }

    /// The thumbnail of entry `id` (as `thumb_in_view`), the row `redraw`
    /// drawn again when it is decoded (a folder, for its cover).
    pub(super) fn thumb_by_id(self: &Rc<Self>, volume_id: i64, id: i64, has_thumb: i64, redraw: i64) -> Option<gdk::Texture> {
        if has_thumb != crate::catalog::THUMB_JPEG && has_thumb != crate::catalog::THUMB_PNG {
            return None;
        }
        if let Some(t) = self.cached_thumb(id) {
            return Some(t);
        }
        if !self.state.borrow_mut().thumbs_loading.insert(id) {
            return None;
        }
        let path = self.catalog_dir()?.thumb_path(volume_id, id, has_thumb)?;
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let tex = gio::spawn_blocking(move || gdk::Texture::from_filename(path).ok()).await.ok().flatten();
            let Some(app) = weak.upgrade() else { return };
            app.state.borrow_mut().thumbs_loading.remove(&id);
            if let Some(tex) = tex {
                app.cache_thumb(id, tex);
                if redraw == id {
                    app.state.borrow_mut().thumbs_fresh.insert(id);
                }
                app.redraw_row(redraw);
            }
        });
        None
    }

    pub(super) fn cached_thumb(&self, id: i64) -> Option<gdk::Texture> {
        self.state.borrow().thumbs.get(&id).cloned()
    }

    /// Keeps a decoded thumbnail; past about 1 GB of them (4,000 of 256 px,
    /// fewer when bigger) the oldest go.
    pub(super) fn cache_thumb(&self, id: i64, tex: gdk::Texture) {
        let mut st = self.state.borrow_mut();
        let px = (tex.width().max(1) as i64 * tex.height().max(1) as i64).max(256 * 192);
        if st.thumbs.insert(id, tex).is_none() {
            st.thumb_order.push_back(id);
        }
        let max = (4000 * 256 * 192 / px).clamp(1000, 4000) as usize;
        while st.thumbs.len() > max {
            let Some(old) = st.thumb_order.pop_front() else { break };
            st.thumbs.remove(&old);
        }
    }

    /// Puts `row` in the place of the one at `pos` (it is drawn again),
    /// keeping its selection, the keyboard focus and the scroll position. GTK
    /// gives a replaced row a new widget: the focus on the old one would go
    /// to the first item, and the view with it.
    pub(super) fn replace_row(&self, pos: u32, row: Row) {
        let list = self.state.borrow().shows_list();
        let view: &gtk::Widget = if list { self.br.list.upcast_ref() } else { self.br.grid.upcast_ref() };
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window).filter(|w| w.is_ancestor(view));
        let adj = if list { self.br.list_scroller.vadjustment() } else { self.br.grid_scroller.vadjustment() };
        let scroll = adj.value();
        let selected = self.br.selection.is_selected(pos);
        self.br.store.splice(pos, 1, &[glib::BoxedAnyObject::new(row)]);
        if selected {
            self.br.selection.select_item(pos, false);
        }
        if focus.is_some_and(|w| !w.is_ancestor(view)) {
            self.focus_item(pos);
            // The row may be out of view (scrolled away from): the view stays.
            // It takes its place from a change of the value, so there is one.
            adj.set_value(if scroll >= 1.0 { scroll - 1.0 } else { scroll + 1.0 });
            adj.set_value(scroll);
        }
    }

    /// Draws the listed row of an entry again, keeping its selection.
    pub(super) fn redraw_row(&self, id: i64) {
        let Some(pos) = self.state.borrow().positions.get(&id).copied() else { return };
        let Some(row) = self.br.store.item(pos).as_ref().and_then(row_of) else { return };
        if row.id != Some(id) {
            return;
        }
        self.replace_row(pos, row);
        if self.state.borrow().band_id == Some(id) {
            self.update_grid_divider(true);
        }
    }

    pub fn apply_view(self: &Rc<Self>) {
        let list = self.state.borrow().shows_list();
        self.state.borrow_mut().list_shown = Some(list);
        let view = if list { "list" } else { "grid" };
        self.br.set_view_button(view);
        // Only the view in use follows the rows: the other would build and
        // drop its own rows on every change (most of the time of a list swap).
        if view == "list" {
            self.br.grid.set_model(None::<&gtk::MultiSelection>);
            self.br.list.set_model(Some(&self.br.selection));
        } else {
            self.br.list.set_model(None::<&gtk::MultiSelection>);
            self.br.grid.set_model(Some(&self.br.grid_sel));
            self.refit_grid_soon();
        }
        if self.state.borrow().listing != Listing::None || self.state.borrow().mode == Mode::Search {
            self.br.stack.set_visible_child_name(if view == "list" { "list" } else { "grid" });
        }
    }

    /// Sets up the view the mode wants (folders and search each have
    /// their own), if it is not the one set up.
    pub fn follow_view(self: &Rc<Self>) {
        let want = self.state.borrow().shows_list();
        if self.state.borrow().list_shown != Some(want) {
            self.apply_view();
            self.sync_zoom_actions();
        }
    }

    /// Scrolls the view in use to `pos`.
    pub fn scroll_view_to(&self, pos: u32, flags: gtk::ListScrollFlags) {
        if pos >= self.br.store.n_items() {
            return;
        }
        if self.state.borrow().shows_list() {
            self.br.list.scroll_to(pos, None::<&gtk::ColumnViewColumn>, flags, None);
        } else {
            self.br.grid.scroll_to(self.store_to_grid(pos), flags, None);
        }
    }

    /// Scrolls to the item at `pos` and gives it the keyboard. (The scroll's
    /// FOCUS flag only says which item has the focus once the view does.)
    pub(super) fn focus_item(&self, pos: u32) {
        self.scroll_view_to(pos, gtk::ListScrollFlags::FOCUS);
        if self.state.borrow().shows_list() {
            self.br.list.grab_focus();
        } else {
            self.br.grid.grab_focus();
        }
    }

    /// Switches the view in use: the search results' in a search, the
    /// folders' otherwise.
    pub fn toggle_view(self: &Rc<Self>) {
        {
            let mut st = self.state.borrow_mut();
            let other = if st.shows_list() { "grid" } else { "list" }.to_string();
            if st.mode == Mode::Search {
                st.config.search_view = other;
            } else {
                st.config.view = other;
            }
            st.config.save();
        }
        self.apply_view();
        self.sync_zoom_actions();
    }

    // ---- navigation ---------------------------------------------------------

    /// Goes to a folder, as a new step in the Back/Forward history.
    pub fn navigate(self: &Rc<Self>, loc: Location) {
        self.record_place(PlaceKind::Folder(loc.clone()));
        self.go_to(loc);
    }

    /// Goes to a folder without touching the history.
    fn go_to(self: &Rc<Self>, loc: Location) {
        // A disk known by its path comes and goes without a mount changing.
        if let Location::Folder { volume_id, .. } = &loc
            && let Some(v) = self.volume(*volume_id)
            && v.root.as_ref().is_none_or(|r| !r.is_dir())
        {
            self.refresh_volumes();
        }
        {
            let mut st = self.state.borrow_mut();
            st.location = loc;
            st.mode = Mode::Browse;
        }
        if self.br.search_bar.is_search_mode() {
            self.br.search_bar.set_search_mode(false);
        }
        self.load_location(true);
        self.rebuild_sidebar_selection();
    }

    fn rebuild_sidebar_selection(self: &Rc<Self>) {
        let idx = {
            let st = self.state.borrow();
            match &st.location {
                Location::Folder { volume_id, .. } => st.volumes.iter().position(|v| v.vol.id == *volume_id),
                Location::Nothing => None,
            }
        };
        self.state.borrow_mut().rebuilding = true;
        match idx.and_then(|i| self.side.list.row_at_index(i as i32)) {
            Some(row) => self.side.list.select_row(Some(&row)),
            None => self.side.list.unselect_all(),
        }
        self.state.borrow_mut().rebuilding = false;
    }

    pub fn go_up(self: &Rc<Self>) {
        let loc = self.state.borrow().location.clone();
        if let Location::Folder { volume_id, rel } = loc
            && !rel.is_empty()
        {
            self.navigate(Location::Folder { volume_id, rel: ops::parent_rel(&rel).to_string() });
        }
    }

    /// Adds rows at the end of the list on screen (a paged list's next
    /// page), keeping the selection.
    pub(super) fn append_rows(self: &Rc<Self>, rows: Vec<Row>) {
        let mut rows = rows;
        let start = self.br.store.n_items();
        self.mark_band(&mut rows);
        {
            let mut st = self.state.borrow_mut();
            for (i, r) in rows.iter().enumerate() {
                if let Some(id) = r.id {
                    st.positions.insert(id, start + i as u32);
                }
            }
        }
        let objs: Vec<glib::BoxedAnyObject> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.br.store.splice(start, 0, &objs);
        self.update_grid_divider(false);
    }

    /// Shows rows whose tags and notes are filled in already (`fill_marks`).
    /// A paged list starts paging after this (`start_paging`).
    pub(super) fn set_rows(self: &Rc<Self>, rows: Vec<Row>) {
        {
            let mut st = self.state.borrow_mut();
            st.shown_place.clear();
            st.paging = None;
            st.beneath_total = None;
            st.band_id = None;
            // Read again for what is listed now (`covers.rs`).
            st.covers.clear();
        }
        let mut rows = rows;
        self.mark_band(&mut rows);
        // Long lists get thumbnails for the first few hundred, then for the
        // rows scrolled to (`subfolders::thumbs_in_view`).
        let limit = if self.long_list() { 300 } else { usize::MAX };
        self.start_folder_thumbs(&rows, limit);
        self.state.borrow_mut().positions =
            rows.iter().enumerate().filter_map(|(i, r)| Some((r.id?, i as u32))).collect();
        let objs: Vec<glib::BoxedAnyObject> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.br.store.splice(0, self.br.store.n_items(), &objs);
        self.update_grid_divider(false);
        self.br.selection.unselect_all();
        if self.br.store.n_items() > 0 {
            self.scroll_view_to(0, gtk::ListScrollFlags::NONE);
        }
        self.refresh_inspector();
    }

    pub(super) fn show_status(&self, icon: &str, title: &str, description: &str, button: Option<(&str, &str)>) {
        self.br.status.set_paintable(None::<&gdk::Paintable>);
        self.br.status.set_icon_name(Some(icon));
        self.br.status.set_title(title);
        self.br.status.set_description(Some(description));
        match button {
            Some((label, action)) => {
                let b = gtk::Button::builder()
                    .label(label)
                    .action_name(action)
                    .halign(gtk::Align::Center)
                    .css_classes(["pill", "suggested-action"])
                    .build();
                self.br.status.set_child(Some(&b));
            }
            None => self.br.status.set_child(None::<&gtk::Widget>),
        }
        self.br.stack.set_visible_child_name("status");
    }

    /// Lists the current folder. With `sync`, a folder of an attached disk is
    /// then compared with what is on the disk, and updated.
    pub fn load_location(self: &Rc<Self>, sync: bool) {
        // A list still loading for the place before is not shown.
        self.cancel_load();
        self.follow_view();
        self.leave_page();
        let loc = self.state.borrow().location.clone();
        self.br.location_col.set_visible(false);
        self.fit_columns();
        self.br.banner.set_revealed(false);
        self.br.banner.set_button_label(None);
        // A Locate… button's disk id must not ride along with other actions
        // (the name first: a parameterised action without its target warns).
        self.br.banner.set_action_name(None);
        self.br.banner.set_action_target_value(None::<&glib::Variant>);
        self.state.borrow_mut().exclude_settings = None;
        self.br.path_scroller.set_visible(true);
        self.refresh_chips();
        let Location::Folder { volume_id, rel } = loc else {
            self.state.borrow_mut().listing = Listing::None;
            self.set_rows(Vec::new());
            self.br.title.set_title("");
            self.br.title.set_subtitle("");
            self.rebuild_path_bar(None, "", None);
            let has_catalog = self.state.borrow().catalog.is_some();
            if has_catalog {
                self.show_status(
                    "drive-harddisk-symbolic",
                    "No Locations Yet",
                    "Add a disk, or any folder, to catalog it. Its files stay searchable when it is not attached.",
                    Some(("Add Location…", "win.add-disk")),
                );
            }
            self.update_actions();
            return;
        };
        let Some(vs) = self.volume(volume_id) else {
            self.state.borrow_mut().location = Location::Nothing;
            self.load_location(false);
            return;
        };
        let folder_name = if rel.is_empty() { vs.vol.name.clone() } else { rel.rsplit('/').next().unwrap_or(&rel).to_string() };
        self.br.title.set_title(&folder_name);

        // What the catalog knows of this folder, or of the nearest folder above it.
        let (entry, ancestor, rules, show_excluded) = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            let rules = ExcludeRules::load(&cat.conn, volume_id);
            let show_excluded = db::meta_bool(&cat.conn, "show_excluded", true);
            let entry = db::entry_by_path(&cat.conn, volume_id, &rel).ok().flatten();
            let mut ancestor = None;
            if entry.is_none() {
                let mut p = rel.as_str();
                while !p.is_empty() {
                    p = ops::parent_rel(p);
                    if let Ok(Some(e)) = db::entry_by_path(&cat.conn, volume_id, p) {
                        ancestor = Some(e);
                        break;
                    }
                }
            }
            (entry, ancestor, rules, show_excluded)
        };
        // A catalog folder is never opened: a history place, a saved tab or
        // a path inside one shows the folder holding it.
        let catalog = entry.iter().chain(ancestor.iter()).find(|e| e.kind == KIND_CATALOG).map(|e| e.path.clone()).or_else(|| {
            let root = vs.root.as_ref()?;
            let mut p = String::new();
            for part in rel.split('/').filter(|p| !p.is_empty()) {
                p = ops::join_rel(&p, part);
                if CatalogDir::is_catalog(&ops::abs_path(root, &p)) {
                    return Some(p);
                }
            }
            None
        });
        if let Some(c) = catalog {
            self.state.borrow_mut().location = Location::Folder { volume_id, rel: ops::parent_rel(&c).to_string() };
            self.load_location(sync);
            return;
        }
        // The excluded folder this one is, or is inside.
        let excluded = entry.iter().chain(ancestor.iter()).find(|e| e.kind == KIND_EXCLUDED).cloned();
        let inside_excluded = excluded.is_some();
        self.rebuild_path_bar(Some(&vs), &rel, excluded.as_ref().map(|e| e.path.as_str()));
        let why = excluded.as_ref().map(|e| {
            let m = rules.matching(&e.name, &e.path).map(|(p, every)| (p.to_string(), every));
            self.state.borrow_mut().exclude_settings = Some(match &m {
                Some((_, false)) => Some(volume_id),
                _ => None,
            });
            let name = &e.name;
            match m {
                Some((p, true)) if p == HIDDEN_RULE => format!("“{name}” is not indexed: it is a hidden folder, and Exclude Hidden Folders is on."),
                Some((p, true)) => format!("“{name}” is not indexed: it matches {p}, excluded in every location."),
                Some((p, false)) => format!("“{name}” is not indexed: it matches {p}, excluded in this location."),
                None => format!("“{name}” is not indexed, though no pattern matches it any more."),
            }
        });

        let filter = self.state.borrow().filter.clone();
        if let Some(e) = entry.as_ref().filter(|e| e.kind == KIND_DIR) {
            self.state.borrow_mut().listing = Listing::Catalog;
            let (parent_id, size) = (e.id, e.size);
            // Show Subfolder Contents: the files below follow the folder's own.
            let below = self.below_part(&rel, parent_id);
            let subfolders = below.is_some();
            let min_stars = self.state.borrow().min_stars;
            let place = format!("folder:{volume_id}:{rel}:{}:{min_stars}:{subfolders}", filter.id());
            let hide_hidden = !self.state.borrow().config.show_hidden;
            let list_filter = db::ListFilter { ext: self.state.borrow().files_cond(), hide_excluded: !show_excluded, hide_hidden };
            let count_below = below.clone();
            let mut source = Source::Folder { volume_id, parent_id, filter: list_filter.clone(), after: None, below, live: Default::default() };
            // Code files left out of the catalog are still listed while the
            // location is attached, read from the disk.
            let (live_root, live_rel, live_filter) = (vs.root.clone(), rel.clone(), filter.clone());
            // The first page now; the rest as one scrolls (`paging.rs`).
            self.load_rows(
                place,
                move |conn| {
                    let mut total = db::children_count(conn, volume_id, parent_id, &list_filter).unwrap_or(0);
                    if let (Some(root), true, 0) = (&live_root, db::exclude_code(conn), min_stars) {
                        // Not those the catalog still has (switched on by an
                        // older version, or before they were taken out).
                        let code: std::collections::VecDeque<Row> = live_code_rows(volume_id, root, &live_rel)
                            .into_iter()
                            .filter(|r| !(hide_hidden && r.name.starts_with('.')) && live_filter.matches(&r.name))
                            .filter(|r| db::entry_by_path(conn, volume_id, &r.rel).ok().flatten().is_none())
                            .collect();
                        total += code.len() as i64;
                        if let Source::Folder { live, .. } = &mut source {
                            *live = code;
                        }
                    }
                    let rows = source.read(conn, FIRST_PAGE);
                    (total, rows, source)
                },
                move |app, (own, rows, source)| {
                    let held = rows.len();
                    if subfolders {
                        app.br.location_col.set_title(Some("Folder"));
                        app.br.location_col.set_visible(true);
                    }
                    app.set_rows(rows);
                    app.fit_columns();
                    if vs.root.is_none() {
                        app.br.banner.set_title("This location is not attached. You are browsing the catalog; files open once it is attached.");
                        // Attached but not found (formatted again, moved): Locate.
                        app.br.banner.set_button_label(Some("Locate…"));
                        app.br.banner.set_action_target_value(Some(&volume_id.to_variant()));
                        app.br.banner.set_action_name(Some("win.volume-locate"));
                        app.br.banner.set_revealed(true);
                    }
                    let shown = app.state.borrow().filter_label();
                    if let (0, Some(shown)) = (held, shown) {
                        let place = if subfolders { "this folder or its subfolders" } else { "this folder" };
                        app.show_status(
                            "catalogger-filter-symbolic",
                            "No Matching Files",
                            &format!("Nothing in {place} is in “{shown}”."),
                            Some(("Show All Files", "win.filter-all")),
                        );
                    } else if held == 0 {
                        app.show_status("folder-symbolic", "Empty Folder", "", None);
                    } else {
                        app.apply_view();
                    }
                    let Some(below) = count_below else {
                        let subtitle: Rc<dyn Fn(usize, i64) -> String> = Rc::new(move |held, total| {
                            if (held as i64) < total {
                                let digits = super::sidebar::group_digits;
                                format!("{} of {} items", digits(held as i64), digits(total))
                            } else {
                                folder_subtitle(total.max(0) as usize, size)
                            }
                        });
                        app.start_paging(source, own, held, subtitle);
                        if sync && let Some(root) = &vs.root {
                            app.sync_folder(volume_id, root.clone(), rel.clone());
                        }
                        return;
                    };
                    // The files below are counted after the first page (a
                    // disk's root takes a while); until then more may come.
                    let counted: Rc<std::cell::Cell<Option<(i64, i64)>>> = Rc::default();
                    let known = counted.clone();
                    let subtitle: Rc<dyn Fn(usize, i64) -> String> =
                        Rc::new(move |held, _| super::subfolders::subtitle(held, own, known.get(), size));
                    let total = if held < FIRST_PAGE { held as i64 } else { i64::MAX };
                    app.start_paging(source, total, held, subtitle);
                    app.count_paged(
                        move |conn| db::subtree_count(conn, volume_id, &below.rel, Some(&below.cond)).ok(),
                        move |app, totals| {
                            let Some((files, _bytes, excluded)) = totals else { return };
                            counted.set(Some((files, excluded)));
                            let band = {
                                let mut st = app.state.borrow_mut();
                                st.beneath_total = Some(files);
                                st.band_id
                            };
                            if let Some(id) = band {
                                app.redraw_row(id);
                            }
                            app.set_paged_total(own + files);
                        },
                    );
                    if sync && let Some(root) = &vs.root {
                        app.sync_folder(volume_id, root.clone(), rel.clone());
                    }
                },
            );
        } else if inside_excluded {
            match vs.root.clone() {
                Some(root) => {
                    self.state.borrow_mut().listing = Listing::Live;
                    let min_stars = self.state.borrow().min_stars;
                    let place = format!("live:{volume_id}:{rel}:{}:{min_stars}", filter.id());
                    let (r, f) = (rel.clone(), filter.clone());
                    let hide_hidden = !self.state.borrow().config.show_hidden;
                    // Read from the disk, which may be slow: the subtitle says so.
                    self.state.borrow_mut().loading_from = Some(vs.vol.name.clone());
                    self.load_rows(
                        place,
                        move |_| {
                            live_rows(volume_id, &root, &r)
                                .into_iter()
                                .filter(|r| !(hide_hidden && r.name.starts_with('.')))
                                // Nothing read from the disk has a rating.
                                .filter(|r| r.is_dir() || (min_stars == 0 && f.matches(&r.name)))
                                .collect::<Vec<Row>>()
                        },
                        move |app, rows| {
                            app.br.title.set_subtitle("Not indexed");
                            app.br.banner.set_title(&format!("{} What you see is read from the disk now.", why.clone().unwrap_or_default()));
                            app.br.banner.set_button_label(Some("Exclude Settings"));
                            app.br.banner.set_action_name(Some("win.exclude-settings"));
                            app.br.banner.set_revealed(true);
                            let empty = rows.is_empty();
                            app.set_rows(rows);
                            if empty {
                                app.show_status("folder-symbolic", "Empty Folder", "", None);
                            } else {
                                app.apply_view();
                            }
                        },
                    );
                }
                None => {
                    self.state.borrow_mut().listing = Listing::None;
                    self.set_rows(Vec::new());
                    self.br.title.set_subtitle("Not indexed");
                    self.show_status(
                        "action-unavailable-symbolic",
                        "Not Indexed",
                        &format!("{} Attach “{}” to see what is inside.", why.clone().unwrap_or_default(), vs.vol.name),
                        Some(("Exclude Settings", "win.exclude-settings")),
                    );
                }
            }
        } else if rel.is_empty() {
            self.state.borrow_mut().listing = Listing::None;
            self.set_rows(Vec::new());
            self.br.title.set_subtitle("");
            let scanning = {
                let st = self.state.borrow();
                st.scan.as_ref().is_some_and(|s| s.volume_id == volume_id)
                    || st.queue.iter().any(|q| q.volume_id == volume_id)
            };
            if scanning {
                self.show_status(
                    "folder-saved-search-symbolic",
                    "Scanning…",
                    "The files appear here when the scan is done. Its progress is below the list of locations.",
                    None,
                );
            } else if vs.root.is_some() {
                self.show_status(super::sidebar::location_icon(&vs.vol), "Not Scanned Yet", "Scan it to add its files to the catalog.", Some(("Scan Location", "win.scan-current")));
            } else {
                self.show_status(
                    super::sidebar::location_icon(&vs.vol),
                    "Not Scanned Yet",
                    &format!("Attach “{}” to scan it.", vs.vol.name),
                    None,
                );
            }
        } else {
            // Gone from the catalog: show the nearest folder that is still there.
            let up = ops::parent_rel(&rel).to_string();
            self.state.borrow_mut().location = Location::Folder { volume_id, rel: up };
            self.load_location(sync);
            return;
        }
        self.finish_location();
    }

    fn finish_location(&self) {
        // The history keeps where this ended up (a vanished folder's parent).
        {
            let mut st = self.state.borrow_mut();
            let loc = st.location.clone();
            let pos = st.history_pos;
            if let Some(p) = st.history.get_mut(pos)
                && matches!(p.kind, PlaceKind::Folder(_))
            {
                p.kind = PlaceKind::Folder(loc);
            }
        }
        self.refresh_tab_titles();
        self.update_actions();
    }

    // ---- history ------------------------------------------------------------

    /// Remembers the scroll position and selection of the place on screen.
    pub(super) fn save_place_view(&self) {
        let scroller = if self.br.pages.visible_child_name().as_deref() == Some("dupes") {
            &self.br.dupes_page.scroller
        } else if self.br.stack.visible_child_name().as_deref() == Some("list") {
            &self.br.list_scroller
        } else {
            &self.br.grid_scroller
        };
        let scroll = scroller.vadjustment().value();
        let selected: Vec<(i64, String)> = self.selected_rows().into_iter().map(|r| (r.volume_id, r.rel)).collect();
        let mut st = self.state.borrow_mut();
        let pos = st.history_pos;
        if let Some(p) = st.history.get_mut(pos) {
            p.scroll = scroll;
            p.selected = selected;
        }
    }

    /// Adds a step after the current one, dropping the forward ones.
    pub(super) fn record_place(&self, kind: PlaceKind) {
        if self.state.borrow().history.get(self.state.borrow().history_pos).is_some_and(|p| p.kind == kind) {
            return;
        }
        self.save_place_view();
        let mut st = self.state.borrow_mut();
        if !st.history.is_empty() {
            let keep = st.history_pos + 1;
            st.history.truncate(keep);
        }
        let (subfolders, filter, min_stars) = (st.subfolders, st.filter.clone(), st.min_stars);
        st.history.push(Place { kind, subfolders, filter, min_stars, scroll: 0.0, selected: Vec::new() });
        if st.history.len() > 100 {
            st.history.remove(0);
        }
        st.history_pos = st.history.len() - 1;
    }

    fn place_exists(&self, kind: &PlaceKind) -> bool {
        match kind {
            PlaceKind::Folder(Location::Folder { volume_id, .. }) => self.volume(*volume_id).is_some(),
            _ => true,
        }
    }

    /// Back (`-1`), Forward (`1`), or a jump of several steps; places that
    /// no longer exist are skipped.
    pub fn go_history(self: &Rc<Self>, delta: isize) {
        let target = {
            let st = self.state.borrow();
            let mut i = st.history_pos as isize + delta;
            let step = delta.signum();
            loop {
                let Some(p) = usize::try_from(i).ok().and_then(|u| st.history.get(u)) else { return };
                if self.place_exists(&p.kind) {
                    break i as usize;
                }
                if step == 0 {
                    return;
                }
                i += step;
            }
        };
        self.go_history_to(target);
    }

    pub fn go_history_to(self: &Rc<Self>, index: usize) {
        self.save_place_view();
        self.show_history(index);
    }

    /// Shows step `index` of the history on screen, as it was left.
    pub(super) fn show_history(self: &Rc<Self>, index: usize) {
        let Some(place) = self.state.borrow().history.get(index).cloned() else { return };
        {
            let mut st = self.state.borrow_mut();
            st.history_pos = index;
            st.subfolders = place.subfolders;
            st.filter = place.filter.clone();
            st.min_stars = place.min_stars;
        }
        self.sync_view_actions();
        match place.kind {
            PlaceKind::Folder(loc) => self.go_to(loc),
            PlaceKind::Tags { at } => {
                self.state.borrow_mut().location = at;
                self.enter_tags_page();
            }
            PlaceKind::Dupes { hash, at } => {
                self.state.borrow_mut().location = at;
                self.enter_review_page(hash);
                if let Some(r) = self.state.borrow_mut().review.as_mut() {
                    r.restore = Some(place.scroll);
                }
            }
            PlaceKind::Search { query, scope, at } => {
                {
                    let mut st = self.state.borrow_mut();
                    st.mode = Mode::Search;
                    st.location = at;
                }
                self.br.search_scope.set_selected(scope);
                self.br.search_entry.set_text(&query);
                self.br.search_bar.set_search_mode(true);
                self.run_search();
            }
        }
        let (selected, scroll) = (place.selected.clone(), place.scroll);
        self.after_load(move |app| app.restore_place_view(&selected, scroll));
    }

    fn restore_place_view(self: &Rc<Self>, selected: &[(i64, String)], scroll: f64) {
        let positions: Vec<u32> = (0..self.br.store.n_items())
            .filter(|&i| self.br.store.item(i).as_ref().and_then(row_of).is_some_and(|r| selected.iter().any(|(v, rel)| *v == r.volume_id && *rel == r.rel)))
            .collect();
        for p in positions {
            self.br.selection.select_item(p, false);
        }
        // After the view has been laid out with its new rows.
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
            if let Some(app) = weak.upgrade() {
                for s in [&app.br.grid_scroller, &app.br.list_scroller, &app.br.dupes_page.scroller] {
                    s.vadjustment().set_value(scroll);
                }
            }
        });
    }

    /// The places Back (`-1`) or Forward (`1`) would go through, nearest first.
    pub fn history_menu(&self, dir: isize) -> gio::Menu {
        let menu = gio::Menu::new();
        let st = self.state.borrow();
        let mut i = st.history_pos as isize + dir;
        let mut n = 0;
        while n < 10 {
            let Some(p) = usize::try_from(i).ok().and_then(|u| st.history.get(u)) else { break };
            let label = match &p.kind {
                PlaceKind::Folder(Location::Folder { volume_id, rel }) => {
                    let v = st.volumes.iter().find(|v| v.vol.id == *volume_id).map(|v| v.vol.name.clone()).unwrap_or_else(|| "Removed location".into());
                    if rel.is_empty() { v } else { format!("{v} › {}", rel.replace('/', " › ")) }
                }
                PlaceKind::Folder(Location::Nothing) => "No location".into(),
                PlaceKind::Search { query, .. } => format!("Search “{query}”"),
                PlaceKind::Tags { .. } => "Tags".into(),
                PlaceKind::Dupes { .. } => "Identical Files".into(),
            };
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("win.go-history"), Some(&(i as i64).to_variant()));
            menu.append_item(&item);
            i += dir;
            n += 1;
        }
        menu
    }

    /// The crumbs of `rel`; those at or below `excluded` get the not-indexed mark.
    fn rebuild_path_bar(self: &Rc<Self>, vs: Option<&VolumeState>, rel: &str, excluded: Option<&str>) {
        let bar = &self.br.path_bar;
        while let Some(c) = bar.first_child() {
            bar.remove(&c);
        }
        let Some(vs) = vs else { return };
        let volume_id = vs.vol.id;
        let mut crumbs = vec![(vs.vol.name.clone(), String::new())];
        let mut acc = String::new();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            acc = ops::join_rel(&acc, part);
            crumbs.push((part.to_string(), acc.clone()));
        }
        let last = crumbs.len() - 1;
        for (i, (name, target)) in crumbs.into_iter().enumerate() {
            if i > 0 {
                bar.append(&gtk::Label::builder().label("/").css_classes(["separator-label"]).build());
            }
            let content = gtk::Box::builder().spacing(6).build();
            if i == 0 {
                content.append(&gtk::Image::from_icon_name(if vs.root.is_some() { super::sidebar::location_icon(&vs.vol) } else { "action-unavailable-symbolic" }));
            }
            content.append(&gtk::Label::builder().label(&name).css_classes(if i == last { vec!["heading"] } else { vec![] }).build());
            if let Some(x) = excluded
                && (target == x || target.starts_with(&format!("{x}/")))
            {
                content.append(&gtk::Image::builder().icon_name("action-unavailable-symbolic").pixel_size(12).css_classes(["dim-label"]).tooltip_text("Not indexed").build());
            }
            let b = gtk::Button::builder().child(&content).css_classes(["flat"]).build();
            {
                let t = target.clone();
                let last = i == last;
                self.attach_drop(
                    &b,
                    Rc::new(move |app: &Rc<App>| {
                        let root = app.volume(volume_id)?.root?;
                        let loc = (!last).then(|| Location::Folder { volume_id, rel: t.clone() });
                        Some((ops::Item { volume_id, root, rel: t.clone() }, loc))
                    }),
                );
            }
            let g = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
            let weak = Rc::downgrade(self);
            let t = target.clone();
            g.connect_pressed(move |_, _, _, _| {
                if let Some(app) = weak.upgrade() {
                    app.open_in_new_tab(Location::Folder { volume_id, rel: t.clone() });
                }
            });
            b.add_controller(g);
            // A right click: that folder's menu (any folder above too).
            let g = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
            let weak = Rc::downgrade(self);
            let t = target.clone();
            g.connect_pressed(move |g, _, x, y| {
                let (Some(app), Some(w)) = (weak.upgrade(), g.widget()) else { return };
                g.set_state(gtk::EventSequenceState::Claimed);
                app.crumb_menu(&w, volume_id, &t, x, y);
            });
            b.add_controller(g);
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.navigate(Location::Folder { volume_id, rel: target.clone() });
                }
            });
            bar.append(&b);
        }
        // Keep the end of a long path in view.
        let adj = self.br.path_scroller.hadjustment();
        glib::idle_add_local_once(move || adj.set_value(adj.upper()));
    }

    /// The words to mark while search results are shown.
    fn marks(&self) -> Option<Vec<String>> {
        let st = self.state.borrow();
        (st.mode == Mode::Search && !st.search_words.is_empty()).then(|| st.search_words.clone())
    }

    /// A search result on a disk that is not attached.
    fn away(&self, row: &Row) -> bool {
        self.state.borrow().mode == Mode::Search && self.volume(row.volume_id).is_some_and(|v| v.root.is_none())
    }

    /// Where a search result is, as markup, the search's words in bold in the
    /// folders (not in the disk's name). `disk`: the disk's name first
    /// (Location); otherwise only the folders (`Dokumen › Pajak`), or the
    /// disk's name for an item at its top (the grid's line).
    fn place_markup(&self, row: &Row, words: &[String], disk: bool) -> String {
        let folders = ops::parent_rel(&row.rel).replace('/', " › ");
        // Folders count only for searches of several terms (`db::search_from`).
        let words: &[String] = if self.state.borrow().search_folders { words } else { &[] };
        let vname = self.volume(row.volume_id).map(|v| v.vol.name).unwrap_or_default();
        let vname = glib::markup_escape_text(&vname);
        match (folders.is_empty(), disk) {
            (true, _) => vname.to_string(),
            (false, true) => format!("{vname} › {}", marked(&folders, words)),
            (false, false) => marked(&folders, words),
        }
    }

    /// "Tag: kerja" when a word of the search is in neither the name nor the
    /// folders above, nor a note, but in a tag of the item.
    fn tag_match(&self, row: &Row, words: &[String]) -> Option<String> {
        if row.note_snippet.is_some() {
            return None;
        }
        let name = row.name.to_lowercase();
        let dirs = ops::parent_rel(&row.rel).to_lowercase();
        let missing: Vec<&String> = words.iter().filter(|w| !name.contains(w.as_str()) && !dirs.contains(w.as_str())).collect();
        if missing.is_empty() {
            return None;
        }
        let st = self.state.borrow();
        let names: Vec<&str> = row
            .tags
            .iter()
            .filter_map(|id| st.tag_list.iter().find(|t| t.id == *id))
            .map(|t| t.name.as_str())
            .filter(|n| missing.iter().any(|w| n.to_lowercase().contains(w.as_str())))
            .collect();
        (!names.is_empty()).then(|| format!("{}: {}", if names.len() == 1 { "Tag" } else { "Tags" }, names.join(", ")))
    }

    /// A row's tooltip with, in search, the tag that matched and whether its
    /// disk is away.
    fn search_tooltip(&self, row: &Row, mut tip: String, away: bool) -> String {
        if let Some(words) = self.marks()
            && let Some(t) = self.tag_match(row, &words)
        {
            tip.push_str(&format!("\n{t}"));
        }
        if away && let Some(v) = self.volume(row.volume_id) {
            tip.push_str(&format!("\nAttach “{}” to open", v.vol.name));
        }
        tip
    }

    /// The menu of a path bar crumb: its folder in a new tab, its path, in
    /// Files (when the disk is attached).
    fn crumb_menu(self: &Rc<Self>, widget: &gtk::Widget, volume_id: i64, rel: &str, x: f64, y: f64) {
        let group = gio::SimpleActionGroup::new();
        type Run = Box<dyn Fn(&Rc<App>)>;
        let add = |name: &str, f: Run| {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    f(&app);
                }
            });
            group.add_action(&a);
            a
        };
        let r = rel.to_string();
        add("new-tab", Box::new(move |app| app.open_in_new_tab(Location::Folder { volume_id, rel: r.clone() })));
        let r = rel.to_string();
        add("copy-path", Box::new(move |app| app.copy_paths(vec![(volume_id, r.clone())])));
        let r = rel.to_string();
        let files = add("show-in-files", Box::new(move |app| app.show_in_files(volume_id, &r, false)));
        files.set_enabled(self.volume(volume_id).is_some_and(|v| v.root.is_some()));
        let menu = gio::Menu::new();
        menu.append(Some("Open in New Tab"), Some("crumb.new-tab"));
        menu.append(Some("Copy Path"), Some("crumb.copy-path"));
        menu.append(Some("Show in Files"), Some("crumb.show-in-files"));
        let pop = gtk::PopoverMenu::from_model(Some(&menu));
        pop.insert_action_group("crumb", Some(&group));
        super::popup_at(&pop, widget, x, y);
    }

    /// Lists again what is on screen, folder or search results.
    pub fn reload_view(self: &Rc<Self>) {
        self.refresh_ratings();
        if self.state.borrow().mode == Mode::Tags {
            self.refresh_tags();
            return;
        }
        if self.state.borrow().mode == Mode::Dupes {
            // A disk known by its path comes and goes without a mount.
            self.refresh_volumes();
            self.refresh_dupe_count();
            return;
        }
        if self.state.borrow().mode == Mode::Search {
            self.run_search();
        } else {
            self.load_location(false);
        }
    }

    // ---- search -------------------------------------------------------------

    /// What the scope menu offers here: the open folder's location (its name
    /// and icon), the folder's path in it, and whether its disk can be
    /// searched (or why not).
    fn scope_here(&self) -> (Option<(String, &'static str)>, String, Result<(), &'static str>) {
        let st = self.state.borrow();
        let Location::Folder { volume_id, rel } = &st.location else {
            return (None, String::new(), Err("No folder is open"));
        };
        let Some(v) = st.volumes.iter().find(|v| v.vol.id == *volume_id) else {
            return (None, String::new(), Err("No folder is open"));
        };
        let path = std::iter::once(v.vol.name.as_str()).chain(rel.split('/').filter(|p| !p.is_empty())).collect::<Vec<_>>().join(" › ");
        let disk = if v.vol.fs_uuid.as_deref().is_some_and(|u| u.contains("://")) {
            Err("Not for network locations")
        } else if v.root.is_none() {
            Err("Its location is not attached")
        } else {
            Ok(())
        };
        (Some((v.vol.name.clone(), super::sidebar::location_icon(&v.vol))), path, disk)
    }

    /// The scope menu's items written again for the open folder.
    pub(super) fn refresh_scope(&self) {
        let items: Vec<(gtk::ListItem, bool)> =
            self.br.scope_items.borrow().iter().filter_map(|(w, list): &(glib::WeakRef<gtk::ListItem>, bool)| Some((w.upgrade()?, *list))).collect();
        for (item, list) in items {
            self.fill_scope_item(&item, list);
        }
    }

    /// One item of the scope menu: All Locations, In “Projects”, This
    /// Folder, This Folder, Including Not Indexed (the button: "This
    /// Folder +"). In the list, an item that cannot search here is greyed
    /// out and says why.
    fn fill_scope_item(&self, item: &gtk::ListItem, list: bool) {
        let Some(b) = item.child().and_downcast::<gtk::Box>() else { return };
        let icon = b.first_child().and_downcast::<gtk::Image>().unwrap();
        let label = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
        let check = label.next_sibling().and_downcast::<gtk::Image>().unwrap();
        let pos = item.position();
        let (location, path, disk) = self.scope_here();
        let (text, tip, ok): (String, Option<String>, Result<(), &str>) = match pos {
            SCOPE_LOCATION => match &location {
                Some((name, _)) => (format!("In “{}”", short_name(name, 24)), Some(name.clone()), Ok(())),
                None => ("This Location".into(), None, Err("No folder is open")),
            },
            SCOPE_FOLDER => ("This Folder".into(), (!path.is_empty()).then(|| path.clone()), location.as_ref().map(|_| ()).ok_or("No folder is open")),
            SCOPE_DISK => (
                if list { "This Folder, Including Not Indexed" } else { "This Folder +" }.into(),
                Some(format!("This Folder, Including Not Indexed: also what the catalog does not hold, read from the disk{}", if path.is_empty() { String::new() } else { format!("\n{path}") })),
                disk,
            ),
            _ => ("All Locations".into(), None, Ok(())),
        };
        label.set_text(&text);
        match (pos, &location) {
            (SCOPE_LOCATION, Some((_, i))) => {
                icon.set_icon_name(Some(i));
                icon.set_visible(true);
            }
            _ => icon.set_visible(false),
        }
        check.set_visible(list && self.br.search_scope.selected() == pos);
        if list {
            b.set_sensitive(ok.is_ok());
            item.set_selectable(ok.is_ok());
            item.set_activatable(ok.is_ok());
            b.set_tooltip_text(match ok {
                Err(why) => Some(why),
                Ok(()) => tip.as_deref(),
            });
        } else {
            self.br.search_scope.set_tooltip_text(Some(&match tip {
                Some(t) if pos != SCOPE_DISK => format!("Where to search: {t}"),
                Some(t) => t,
                None => "Where to search".into(),
            }));
        }
    }

    /// True when the results on screen are already those of the search text
    /// and scope (a step restored by Back or Forward).
    fn search_is_shown(&self) -> bool {
        let st = self.state.borrow();
        st.mode == Mode::Search
            && st.history.get(st.history_pos).is_some_and(|p| {
                p.kind
                    == PlaceKind::Search { query: self.br.search_entry.text().to_string(), scope: self.br.search_scope.selected(), at: st.location.clone() }
            })
    }

    pub fn run_search(self: &Rc<Self>) {
        let text = self.br.search_entry.text().to_string();
        // The offers make way for the results (a field's value being picked
        // is not searched meanwhile: see the entry's search-changed).
        self.hide_suggestions();
        // A query with a mistake is not searched: the line under the field
        // says what is wrong, and the results on screen stay.
        if let Err(e) = crate::query::parse(&text) {
            self.show_search_error(Some(&e));
            return;
        }
        self.show_search_error(None);
        {
            let q = crate::query::parse(&text).ok().flatten();
            let mut st = self.state.borrow_mut();
            st.search_words = q.as_ref().map(crate::rank::marked_words).unwrap_or_default();
            st.search_folders = q.as_ref().is_some_and(|q| db::positive_terms(q) > 1);
        }
        if text.trim().is_empty() {
            if self.state.borrow().mode == Mode::Search {
                self.state.borrow_mut().mode = Mode::Browse;
                let loc = self.state.borrow().location.clone();
                self.record_place(PlaceKind::Folder(loc));
                self.load_location(false);
            }
            return;
        }
        // This disk, or this folder and what is below it.
        let at = self.state.borrow().location.clone();
        let scope = self.br.search_scope.selected();
        let within: Option<(i64, String)> = match (scope, &at) {
            (SCOPE_LOCATION, Location::Folder { volume_id, .. }) => Some((*volume_id, String::new())),
            (SCOPE_FOLDER | SCOPE_DISK, Location::Folder { volume_id, rel }) => Some((*volume_id, rel.clone())),
            _ => None,
        };
        // Including Not Indexed: the disk too, where it can be read.
        let disk = (scope == SCOPE_DISK && self.scope_here().2.is_ok()).then(|| within.clone()).flatten();
        let disk_at = disk.clone();
        let title = match &within {
            None => "Search".to_string(),
            Some((v, rel)) => {
                let name = if rel.is_empty() {
                    self.volume(*v).map(|v| v.vol.name).unwrap_or_default()
                } else {
                    rel.rsplit('/').next().unwrap_or(rel).to_string()
                };
                format!("Search in “{name}”")
            }
        };
        let (filter_sql, filter_id, hide_hidden) = {
            let st = self.state.borrow();
            (st.files_cond(), format!("{}:{}", st.filter.id(), st.min_stars), !st.config.show_hidden)
        };
        let query = text.clone();
        // For counting every match once the best are shown.
        let count_args = (text.clone(), within.clone(), filter_sql.clone(), hide_hidden);
        let work = move |conn: &rusqlite::Connection| {
            let prep = disk_at.as_ref().map(|(v, rel)| super::diskscope::DiskPrep::read(conn, *v, rel));
            let found = db::search_ranked(conn, &query, within.as_ref().map(|(v, r)| (*v, r.as_str())), filter_sql.as_deref(), hide_hidden, SEARCH_LIMIT)
                .unwrap_or(db::Ranked { rows: Vec::new(), best: 0 });
            // The best matches (exact names), before the band.
            let best: std::collections::HashSet<i64> = found.rows[..found.best].iter().map(|e| e.id).collect();
            let mut rows: Vec<Row> = found.rows.into_iter().map(Row::from_entry).collect();
            // What matched in a note, shown under the location.
            let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
            let mut snippets = db::note_snippets(conn, &query, &ids).unwrap_or_default();
            for r in rows.iter_mut() {
                r.note_snippet = r.id.and_then(|id| snippets.remove(&id));
            }
            let mut rules: std::collections::HashMap<i64, ExcludeRules> = std::collections::HashMap::new();
            for r in rows.iter().filter(|r| r.kind == KIND_EXCLUDED) {
                rules.entry(r.volume_id).or_insert_with(|| ExcludeRules::load(conn, r.volume_id));
            }
            let show_excluded = db::meta_bool(conn, "show_excluded", true);
            let mut rows = with_reasons(rows, show_excluded, |v| &rules[&v]);
            super::tags::fill_marks(conn, &mut rows);
            // "Other Matches" over the first of the rest, when both are there.
            if rows.first().is_some_and(|r| r.id.is_some_and(|id| best.contains(&id)))
                && let Some(r) = rows.iter_mut().find(|r| !r.id.is_some_and(|id| best.contains(&id)))
            {
                r.band = true;
            }
            (rows, prep)
        };
        let kind = PlaceKind::Search { query: text.clone(), scope: self.br.search_scope.selected(), at };
        let entering = self.state.borrow().mode != Mode::Search;
        if entering {
            self.record_place(kind);
        } else {
            // Typing on refines the same step.
            let mut st = self.state.borrow_mut();
            let pos = st.history_pos;
            if let Some(p) = st.history.get_mut(pos)
                && matches!(p.kind, PlaceKind::Search { .. })
            {
                p.kind = kind;
            }
        }
        self.state.borrow_mut().mode = Mode::Search;
        self.follow_view();
        self.leave_page();
        self.br.banner.set_revealed(false);
        self.br.path_scroller.set_visible(false);
        self.refresh_chips();
        self.br.title.set_title(&title);
        // Every search result list counts as one place: typing on refines it.
        let query = text.clone();
        self.load_rows(format!("search:{filter_id}"), work, move |app, (rows, prep)| {
            app.show_search_results(rows, count_args, disk.is_some());
            if let (Some((v, rel)), Some(prep)) = (disk, prep) {
                app.start_disk_search(v, rel, &query, prep);
            }
        });
        self.refresh_tab_titles();
        self.update_actions();
    }

    fn show_search_results(self: &Rc<Self>, rows: Vec<Row>, count_args: SearchArgs, disk: bool) {
        let n = rows.len();
        let digits = super::sidebar::group_digits;
        // What the results are: "2 folders, 4 files", and on how many disks.
        let folders = rows.iter().filter(|r| r.is_dir()).count();
        let files = n - folders;
        let plural = |k: usize, one: &str, many: &str| format!("{} {}", digits(k as i64), if k == 1 { one } else { many });
        let mut what = match (folders, files) {
            (0, 0) => String::new(),
            (0, f) => plural(f, "file", "files"),
            (d, 0) => plural(d, "folder", "folders"),
            (d, f) => format!("{}, {}", plural(d, "folder", "folders"), plural(f, "file", "files")),
        };
        let disks: std::collections::HashSet<i64> = rows.iter().map(|r| r.volume_id).collect();
        if disks.len() > 1 {
            what.push_str(&format!(" · {}", plural(disks.len(), "disk", "disks")));
        }
        let full = n >= SEARCH_LIMIT;
        // Ranked queries keep the best, the others the first found.
        let first = if full {
            let ranked = crate::query::parse(&self.br.search_entry.text())
                .ok()
                .flatten()
                .and_then(|q| crate::rank::Ranker::new(&q))
                .is_some_and(|r| !r.single_letters());
            if ranked { "Best" } else { "First" }
        } else {
            ""
        };
        let head = match n {
            0 => "No results".to_string(),
            1 => "1 result".to_string(),
            n if full => format!("{first} {} results", digits(n as i64)),
            n => format!("{} results", digits(n as i64)),
        };
        self.state.borrow_mut().search_base = if what.is_empty() { head } else { format!("{head} · {what}") };
        self.set_search_subtitle();
        if full {
            self.count_search(count_args, format!("{first} {}", digits(n as i64)), what);
        }
        self.br.location_col.set_title(Some("Folder"));
        self.br.location_col.set_visible(true);
        self.set_rows(rows);
        self.fit_columns();
        let shown = self.state.borrow().filter_label();
        if let (0, Some(shown)) = (n, shown) {
            self.show_status(
                "system-search-symbolic",
                "No Results",
                &format!("Nothing in “{shown}” has that name."),
                Some(("Show All Files", "win.filter-all")),
            );
        } else if n == 0 && !self.state.borrow().config.show_hidden && self.br.search_entry.text().split_whitespace().any(|w| w.starts_with('.')) {
            // Looking for a hidden file while they are hidden.
            self.show_status(
                "system-search-symbolic",
                "No Results",
                "Nothing shown has that name: hidden files (names starting with a dot) are not shown.",
                Some(("Show Hidden Files", "win.show-hidden")),
            );
        } else if n == 0 && disk {
            self.show_status("system-search-symbolic", "No Results", "Nothing in this folder has that name, in the catalog or on the disk.", None);
        } else if n == 0 {
            self.show_status("system-search-symbolic", "No Results", "Nothing in the catalog has that name. Excluded folders are not searched.", None);
        } else {
            let list = self.state.borrow().shows_list();
            self.br.stack.set_visible_child_name(if list { "list" } else { "grid" });
        }
        self.refresh_tab_titles();
        self.update_actions();
    }

    /// Counts every match of a search that listed only its limit, on the
    /// reading connection after the list is shown: "Best 2,000 of 48,213".
    /// A newer list read interrupts it.
    fn count_search(self: &Rc<Self>, (query, within, filter, hide_hidden): SearchArgs, head: String, what: String) {
        let (conn, seq) = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            (cat.reader.conn.clone(), st.load_seq)
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let total = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                db::search_count(&conn, &query, within.as_ref().map(|(v, r)| (*v, r.as_str())), filter.as_deref(), hide_hidden).ok()
            })
            .await;
            let (Some(app), Ok(Some(total))) = (weak.upgrade(), total) else { return };
            if app.state.borrow().load_seq != seq || app.state.borrow().mode != Mode::Search {
                return;
            }
            let digits = super::sidebar::group_digits;
            let text = format!("{head} of {}", digits(total));
            app.state.borrow_mut().search_base = if what.is_empty() { text } else { format!("{text} · {what}") };
            app.set_search_subtitle();
        });
    }

    // ---- items --------------------------------------------------------------

    pub fn selected_rows(&self) -> Vec<Row> {
        let bs = self.br.selection.selection();
        let mut out = Vec::new();
        for i in 0..bs.size() {
            let pos = bs.nth(i as u32);
            if let Some(obj) = self.br.store.item(pos)
                && let Some(r) = row_of(&obj)
            {
                out.push(r);
            }
        }
        out
    }

    pub fn activate_position(self: &Rc<Self>, pos: u32) {
        let Some(row) = self.br.store.item(pos).as_ref().and_then(row_of) else { return };
        self.activate_row(&row);
    }

    pub fn activate_row(self: &Rc<Self>, row: &Row) {
        if row.is_catalog() {
            self.refuse_open(row);
        } else if row.is_dir() {
            self.navigate(Location::Folder { volume_id: row.volume_id, rel: row.rel.clone() });
        } else {
            self.open_row(row);
        }
    }

    pub fn open_row(self: &Rc<Self>, row: &Row) {
        self.launch_row(row, false);
    }

    /// Opens a file in its default app, or (`choose`) in one picked from the
    /// system's app chooser, which also offers to make it the default.
    pub fn launch_row(self: &Rc<Self>, row: &Row, choose: bool) {
        if row.is_catalog() {
            self.refuse_open(row);
            return;
        }
        let Some(vs) = self.volume(row.volume_id) else { return };
        let Some(root) = &vs.root else {
            self.toast(&format!("Attach “{}” to open “{}”", vs.vol.name, row.name));
            return;
        };
        let path = ops::abs_path(root, &row.rel);
        if !path.exists() {
            self.toast(&format!("“{}” is no longer on the disk. Update the folder to tidy the catalog.", row.name));
            return;
        }
        // Catalogger's own Open With (`openwith.rs`).
        self.open_file(row, path, choose);
    }
}

/// Fills in why each excluded folder is excluded, or leaves them out when
/// the catalog hides them.
/// A row as listed: `None` for an excluded folder when they are hidden; an
/// excluded one says which pattern keeps it out.
pub(super) fn reasoned(mut r: Row, show_excluded: bool, rules: &ExcludeRules) -> Option<Row> {
    if r.kind == KIND_EXCLUDED {
        if !show_excluded {
            return None;
        }
        r.exclude_reason = Some(rules.reason(&r.name, &r.rel));
    }
    Some(r)
}

fn with_reasons<'a>(rows: Vec<Row>, show_excluded: bool, rules: impl Fn(i64) -> &'a ExcludeRules) -> Vec<Row> {
    rows.into_iter()
        .filter(|r| show_excluded || r.kind != KIND_EXCLUDED)
        .map(|mut r| {
            if r.kind == KIND_EXCLUDED {
                r.exclude_reason = Some(rules(r.volume_id).reason(&r.name, &r.rel));
            }
            r
        })
        .collect()
}

fn folder_subtitle(n: usize, size: i64) -> String {
    let items = match n {
        1 => "1 item".to_string(),
        n => format!("{} items", super::sidebar::group_digits(n as i64)),
    };
    if size > 0 { format!("{items} · {}", glib::format_size(size as u64)) } else { items }
}

/// The code files and links of a folder, read from the disk (Exclude Code
/// Files from Index leaves them out of the catalog), in the order a
/// folder's files are listed (`paging::list_key`), each saying why it is
/// not indexed. Only names are looked at until one is code.
fn live_code_rows(volume_id: i64, root: &std::path::Path, rel: &str) -> Vec<Row> {
    let Ok(rd) = std::fs::read_dir(ops::abs_path(root, rel)) else { return Vec::new() };
    let mut rows: Vec<Row> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !crate::exclude::is_code_name(&name) {
                return None;
            }
            let md = e.metadata().ok()?;
            let kind = if md.file_type().is_symlink() {
                KIND_LINK
            } else if md.is_file() {
                KIND_FILE
            } else {
                return None;
            };
            let mut r = Row::from_live(volume_id, rel, name, kind, &md);
            r.exclude_reason = Some(CODE_REASON.into());
            Some(r)
        })
        .collect();
    rows.sort_by_cached_key(super::paging::list_key);
    rows
}

/// The contents of an excluded folder, read from the disk.
fn live_rows(volume_id: i64, root: &std::path::Path, rel: &str) -> Vec<Row> {
    let Ok(rd) = std::fs::read_dir(ops::abs_path(root, rel)) else { return Vec::new() };
    let mut rows: Vec<Row> = rd
        .flatten()
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            let kind = if md.file_type().is_symlink() {
                KIND_LINK
            } else if md.is_dir() {
                if CatalogDir::is_catalog(&e.path()) { KIND_CATALOG } else { KIND_DIR }
            } else {
                KIND_FILE
            };
            Some(Row::from_live(volume_id, rel, name, kind, &md))
        })
        .collect();
    rows.sort_by(|a, b| b.is_folder_like().cmp(&a.is_folder_like()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    rows
}

/// Whether typed search text is worth a search by itself: two characters or
/// more, after a `tag:` or `note:` prefix. Enter searches anything.
fn long_enough(text: &str) -> bool {
    let t = text.trim();
    let t = t.strip_prefix("tag:").or_else(|| t.strip_prefix("note:")).or_else(|| t.strip_prefix("source:")).unwrap_or(t);
    t.chars().count() >= 2
}

/// Fades a thumbnail in when it was decoded just now (once: not when the
/// row is drawn again from the cache).
fn fade_if_fresh(app: &App, pic: &impl IsA<gtk::Widget>, row: &Row) {
    pic.remove_css_class("thumb-new");
    if row.id.is_some_and(|id| app.state.borrow_mut().thumbs_fresh.remove(&id)) {
        pic.add_css_class("thumb-new");
    }
}
