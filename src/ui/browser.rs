//! The files of a disk: a grid of thumbnails or a list, the path above it,
//! and search across every disk of the catalog.

use super::{App, Listing, Location, Mode, VolumeState};
use crate::config::Config;
use crate::db::{self, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK};
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

const SEARCH_LIMIT: usize = 2000;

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
}

impl Row {
    fn from_entry(e: db::Entry) -> Self {
        Self {
            id: Some(e.id),
            volume_id: e.volume_id,
            name: e.name,
            rel: e.path,
            kind: e.kind,
            size: e.size,
            mtime: e.mtime,
            has_thumb: e.has_thumb,
        }
    }

    pub fn is_dir(&self) -> bool {
        db::is_dir_kind(self.kind)
    }

    pub fn icon(&self) -> gio::Icon {
        match self.kind {
            KIND_DIR | KIND_EXCLUDED => gio::ThemedIcon::from_names(&["folder", "folder-symbolic"]).upcast(),
            KIND_LINK => gio::ThemedIcon::from_names(&["inode-symlink", "emblem-symbolic-link"]).upcast(),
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
    pub title: adw::WindowTitle,
    pub view_button: gtk::Button,
    pub search_bar: gtk::SearchBar,
    pub search_entry: gtk::SearchEntry,
    pub search_scope: gtk::DropDown,
    pub path_bar: gtk::Box,
    pub path_scroller: gtk::ScrolledWindow,
    pub banner: adw::Banner,
    pub stack: gtk::Stack,
    pub status: adw::StatusPage,
    pub store: gio::ListStore,
    pub selection: gtk::MultiSelection,
    pub grid: gtk::GridView,
    pub list: gtk::ColumnView,
    pub location_col: gtk::ColumnViewColumn,
    pub grid_scroller: gtk::ScrolledWindow,
    pub list_scroller: gtk::ScrolledWindow,
}

pub fn build(config: &Config) -> Widgets {
    let title = adw::WindowTitle::new("", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let up_button = gtk::Button::builder().icon_name("go-up-symbolic").tooltip_text("Parent Folder").action_name("win.go-up").build();
    header.pack_start(&up_button);

    let folder_menu = gio::Menu::new();
    let f1 = gio::Menu::new();
    f1.append(Some("New Folder…"), Some("win.new-folder"));
    f1.append(Some("Paste"), Some("win.paste"));
    folder_menu.append_section(None, &f1);
    let f2 = gio::Menu::new();
    f2.append(Some("Update This Folder"), Some("win.scan-folder"));
    f2.append(Some("Show in Files"), Some("win.show-folder-in-files"));
    folder_menu.append_section(None, &f2);
    let folder_button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&folder_menu).tooltip_text("Folder Menu").build();
    header.pack_end(&folder_button);
    let view_button = gtk::Button::builder().action_name("win.toggle-view").build();
    header.pack_end(&view_button);
    let search_button = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Search (Ctrl+F)").build();
    header.pack_end(&search_button);

    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Search file names in the catalog (*.mkv works too)")
        .hexpand(true)
        .build();
    let search_scope = gtk::DropDown::from_strings(&["All Disks", "This Disk"]);
    search_scope.set_tooltip_text(Some("Where to search"));
    let sbox = gtk::Box::builder().spacing(6).build();
    sbox.append(&search_entry);
    sbox.append(&search_scope);
    let sclamp = adw::Clamp::builder().maximum_size(720).child(&sbox).build();
    let search_bar = gtk::SearchBar::builder().child(&sclamp).build();
    search_bar.connect_entry(&search_entry);
    search_button.bind_property("active", &search_bar, "search-mode-enabled").bidirectional().build();

    let path_bar = gtk::Box::builder().spacing(0).css_classes(["path-bar"]).margin_start(6).margin_end(6).margin_top(4).margin_bottom(4).build();
    let path_scroller = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hscrollbar_policy(gtk::PolicyType::External)
        .child(&path_bar)
        .build();

    let banner = adw::Banner::new("");

    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::MultiSelection::new(Some(store.clone()));
    let grid = gtk::GridView::builder().model(&selection).max_columns(30).min_columns(1).enable_rubberband(true).build();
    let list = gtk::ColumnView::builder().model(&selection).enable_rubberband(true).show_row_separators(false).build();
    list.add_css_class("data-table");
    let location_col = gtk::ColumnViewColumn::builder().title("Location").resizable(true).expand(true).visible(false).build();

    let grid_scroller = gtk::ScrolledWindow::builder().child(&grid).vexpand(true).build();
    let list_scroller = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    let status = adw::StatusPage::builder().vexpand(true).build();
    let stack = gtk::Stack::new();
    stack.add_named(&grid_scroller, Some("grid"));
    stack.add_named(&list_scroller, Some("list"));
    stack.add_named(&status, Some("status"));

    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    body.append(&path_scroller);
    body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    body.append(&banner);
    body.append(&stack);

    let root = adw::ToolbarView::new();
    root.add_top_bar(&header);
    root.add_top_bar(&search_bar);
    root.set_content(Some(&body));

    let w = Widgets {
        root,
        title,
        view_button,
        search_bar,
        search_entry,
        search_scope,
        path_bar,
        path_scroller,
        banner,
        stack,
        status,
        store,
        selection,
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

fn label(xalign: f32) -> gtk::Label {
    gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

impl App {
    pub(super) fn setup_browser(self: &Rc<Self>) {
        self.br.grid.set_factory(Some(&self.grid_factory()));
        self.add_column("Name", true, |app, row, w| {
            let b = w.downcast_ref::<gtk::Box>().unwrap();
            let img = b.first_child().and_downcast::<gtk::Image>().unwrap();
            let l = img.next_sibling().and_downcast::<gtk::Label>().unwrap();
            match app.thumb_for(row) {
                Some(t) => img.set_paintable(Some(&t)),
                None => img.set_from_gicon(&row.icon()),
            }
            if row.kind == KIND_EXCLUDED { img.add_css_class("excluded") } else { img.remove_css_class("excluded") }
            l.set_text(&row.name);
            b.set_tooltip_text(Some(&row.name));
        }, || {
            let b = gtk::Box::builder().spacing(8).build();
            b.append(&gtk::Image::builder().pixel_size(24).build());
            b.append(&label(0.0));
            b.upcast()
        });
        self.add_column("Size", false, |_, row, w| {
            w.downcast_ref::<gtk::Label>().unwrap().set_text(&row.size_text());
        }, || label(1.0).upcast());
        self.add_column("Modified", false, |_, row, w| {
            w.downcast_ref::<gtk::Label>().unwrap().set_text(&row.date_text());
        }, || label(0.0).upcast());
        {
            let weak = Rc::downgrade(self);
            let f = gtk::SignalListItemFactory::new();
            let w2 = weak.clone();
            f.connect_setup(move |_, obj| {
                let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
                let l = label(0.0);
                l.add_css_class("dim-label");
                li.set_child(Some(&l));
                if let Some(app) = w2.upgrade() {
                    app.attach_item_menu(&l, li);
                }
            });
            f.connect_bind(move |_, obj| {
                let Some(app) = weak.upgrade() else { return };
                let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
                let (Some(row), Some(l)) = (li.item().as_ref().and_then(row_of), li.child().and_downcast::<gtk::Label>()) else { return };
                let vname = app.volume(row.volume_id).map(|v| v.vol.name).unwrap_or_default();
                let parent = ops::parent_rel(&row.rel);
                let text = if parent.is_empty() { vname } else { format!("{vname} › {}", parent.replace('/', " › ")) };
                l.set_text(&text);
                l.set_tooltip_text(Some(&text));
            });
            self.br.location_col.set_factory(Some(&f));
            self.br.list.append_column(&self.br.location_col);
        }

        let weak = Rc::downgrade(self);
        self.br.grid.connect_activate(move |_, pos| {
            if let Some(app) = weak.upgrade() {
                app.activate_position(pos);
            }
        });
        let weak = Rc::downgrade(self);
        self.br.list.connect_activate(move |_, pos| {
            if let Some(app) = weak.upgrade() {
                app.activate_position(pos);
            }
        });
        let weak = Rc::downgrade(self);
        self.br.selection.connect_selection_changed(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                app.update_actions();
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
        self.br.search_entry.connect_search_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.run_search();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_scope.connect_selected_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.run_search();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_bar.connect_search_mode_enabled_notify(move |bar| {
            let Some(app) = weak.upgrade() else { return };
            if !bar.is_search_mode() && app.state.borrow().mode == Mode::Search {
                app.state.borrow_mut().mode = Mode::Browse;
                app.br.search_entry.set_text("");
                app.load_location(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_stop_search(move |_| {
            if let Some(app) = weak.upgrade() {
                app.br.search_bar.set_search_mode(false);
            }
        });
        // Typing anywhere in the window starts a search.
        self.br.search_bar.set_key_capture_widget(Some(&self.window));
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
            let w = make();
            li.set_child(Some(&w));
            if let Some(app) = weak.upgrade() {
                app.attach_item_menu(&w, li);
            }
        });
        let weak = Rc::downgrade(self);
        f.connect_bind(move |_, obj| {
            let Some(app) = weak.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(row), Some(w)) = (li.item().as_ref().and_then(row_of), li.child()) {
                bind(&app, &row, &w);
            }
        });
        let col = gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).expand(expand).build();
        if !expand {
            col.set_fixed_width(if title == "Size" { 110 } else { 150 });
        }
        self.br.list.append_column(&col);
    }

    fn grid_factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        f.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let icon = gtk::Image::builder().pixel_size(72).build();
            let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).css_classes(["thumb"]).build();
            let media = gtk::Stack::builder().width_request(132).height_request(112).build();
            media.add_named(&icon, Some("icon"));
            media.add_named(&pic, Some("pic"));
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
            let meta = gtk::Label::builder().css_classes(["dim-label", "caption"]).build();
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["grid-cell"]).build();
            b.append(&media);
            b.append(&name);
            b.append(&meta);
            li.set_child(Some(&b));
            if let Some(app) = weak.upgrade() {
                app.attach_item_menu(&b, li);
            }
        });
        let weak = Rc::downgrade(self);
        f.connect_bind(move |_, obj| {
            let Some(app) = weak.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(row), Some(b)) = (li.item().as_ref().and_then(row_of), li.child().and_downcast::<gtk::Box>()) else { return };
            let media = b.first_child().and_downcast::<gtk::Stack>().unwrap();
            let name = media.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let meta = name.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let icon = media.child_by_name("icon").and_downcast::<gtk::Image>().unwrap();
            let pic = media.child_by_name("pic").and_downcast::<gtk::Picture>().unwrap();
            match app.thumb_for(&row) {
                Some(t) => {
                    pic.set_paintable(Some(&t));
                    media.set_visible_child_name("pic");
                }
                None => {
                    pic.set_paintable(None::<&gdk::Paintable>);
                    icon.set_from_gicon(&row.icon());
                    media.set_visible_child_name("icon");
                }
            }
            if row.kind == KIND_EXCLUDED { media.add_css_class("excluded") } else { media.remove_css_class("excluded") }
            name.set_text(&row.name);
            b.set_tooltip_text(Some(&row.name));
            meta.set_text(&row.size_text());
        });
        f
    }

    /// A right click on an item selects it (unless it is already part of
    /// the selection) and opens the item menu.
    fn attach_item_menu(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let g = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(self);
        let li = li.downgrade();
        g.connect_pressed(move |g, _, x, y| {
            let (Some(app), Some(li)) = (weak.upgrade(), li.upgrade()) else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return;
            }
            if !app.br.selection.is_selected(pos) {
                app.br.selection.select_item(pos, true);
            }
            if let Some(w) = g.widget() {
                app.popup_menu(&w, x, y, true);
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
            if self.state.borrow().mode == Mode::Search {
                s.append(Some("Show in Folder"), Some("win.reveal"));
            }
            s.append(Some("Show in Files"), Some("win.show-in-files"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Cut"), Some("win.cut"));
            s.append(Some("Copy"), Some("win.copy"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Rename…"), Some("win.rename"));
            s.append(Some("Move to Trash"), Some("win.trash"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Copy Path"), Some("win.copy-path"));
            s.append(Some("Update Folder"), Some("win.scan-selected"));
            menu.append_section(None, &s);
        } else {
            let s = gio::Menu::new();
            s.append(Some("New Folder…"), Some("win.new-folder"));
            s.append(Some("Paste"), Some("win.paste"));
            menu.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Update This Folder"), Some("win.scan-folder"));
            s.append(Some("Show in Files"), Some("win.show-folder-in-files"));
            menu.append_section(None, &s);
        }
        let pop = gtk::PopoverMenu::from_model(Some(&menu));
        pop.set_parent(widget);
        pop.set_has_arrow(false);
        pop.set_halign(gtk::Align::Start);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        pop.popup();
    }

    /// The thumbnail of a row, loaded from the catalog folder once.
    pub fn thumb_for(&self, row: &Row) -> Option<gdk::Texture> {
        let id = row.id?;
        if row.has_thumb != crate::catalog::THUMB_JPEG && row.has_thumb != crate::catalog::THUMB_PNG {
            return None;
        }
        if let Some(t) = self.state.borrow().thumbs.get(&id) {
            return Some(t.clone());
        }
        let path = self.catalog_dir()?.thumb_path(row.volume_id, id, row.has_thumb)?;
        let tex = gdk::Texture::from_filename(path).ok()?;
        let mut st = self.state.borrow_mut();
        if st.thumbs.len() > 4000 {
            st.thumbs.clear();
        }
        st.thumbs.insert(id, tex.clone());
        Some(tex)
    }

    pub fn apply_view(&self) {
        let view = self.state.borrow().config.view.clone();
        self.br.set_view_button(&view);
        if self.state.borrow().listing != Listing::None || self.state.borrow().mode == Mode::Search {
            self.br.stack.set_visible_child_name(if view == "list" { "list" } else { "grid" });
        }
    }

    pub fn toggle_view(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.config.view = if st.config.view == "list" { "grid".into() } else { "list".into() };
            st.config.save();
        }
        self.apply_view();
    }

    // ---- navigation ---------------------------------------------------------

    pub fn navigate(self: &Rc<Self>, loc: Location) {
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

    fn set_rows(&self, rows: Vec<Row>) {
        let objs: Vec<glib::BoxedAnyObject> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.br.store.splice(0, self.br.store.n_items(), &objs);
        self.br.selection.unselect_all();
        if self.br.store.n_items() > 0 {
            self.br.grid.scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }

    fn show_status(&self, icon: &str, title: &str, description: &str, button: Option<(&str, &str)>) {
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
        let loc = self.state.borrow().location.clone();
        self.br.location_col.set_visible(false);
        self.br.banner.set_revealed(false);
        self.br.path_scroller.set_visible(true);
        let Location::Folder { volume_id, rel } = loc else {
            self.state.borrow_mut().listing = Listing::None;
            self.set_rows(Vec::new());
            self.br.title.set_title("");
            self.br.title.set_subtitle("");
            self.rebuild_path_bar(None, "");
            let has_catalog = self.state.borrow().catalog.is_some();
            if has_catalog {
                self.show_status(
                    "drive-harddisk-symbolic",
                    "No Disks Yet",
                    "Add a disk, or any folder, to catalog it. Its files stay searchable when it is not attached.",
                    Some(("Add Disk…", "win.add-disk")),
                );
            }
            self.update_actions();
            return;
        };
        let Some(vs) = self.volume(volume_id) else {
            self.navigate(Location::Nothing);
            return;
        };
        let folder_name = if rel.is_empty() { vs.vol.name.clone() } else { rel.rsplit('/').next().unwrap_or(&rel).to_string() };
        self.br.title.set_title(&folder_name);
        self.rebuild_path_bar(Some(&vs), &rel);

        // What the catalog knows of this folder, or of the nearest folder above it.
        let (entry, ancestor) = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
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
            (entry, ancestor)
        };
        let inside_excluded = entry.as_ref().map(|e| e.kind == KIND_EXCLUDED).unwrap_or(false)
            || ancestor.as_ref().map(|e| e.kind == KIND_EXCLUDED).unwrap_or(false);

        if let Some(e) = entry.as_ref().filter(|e| e.kind == KIND_DIR) {
            let rows: Vec<Row> = {
                let st = self.state.borrow();
                let cat = st.catalog.as_ref().unwrap();
                db::children(&cat.conn, volume_id, e.id).unwrap_or_default().into_iter().map(Row::from_entry).collect()
            };
            self.state.borrow_mut().listing = Listing::Catalog;
            self.br.title.set_subtitle(&folder_subtitle(&rows, e.size));
            let empty = rows.is_empty();
            self.set_rows(rows);
            if vs.root.is_none() {
                self.br.banner.set_title("This disk is not attached. You are browsing the catalog; files open once it is attached.");
                self.br.banner.set_revealed(true);
            }
            if empty {
                self.show_status("folder-symbolic", "Empty Folder", "", None);
            } else {
                self.apply_view();
            }
            if sync && let Some(root) = &vs.root {
                self.sync_folder(volume_id, root.clone(), rel.clone());
            }
        } else if inside_excluded {
            match &vs.root {
                Some(root) => {
                    let rows = live_rows(volume_id, root, &rel);
                    self.state.borrow_mut().listing = Listing::Live;
                    self.br.title.set_subtitle("Not indexed");
                    self.br.banner.set_title("This folder is excluded from the catalog. What you see is read from the disk now.");
                    self.br.banner.set_revealed(true);
                    let empty = rows.is_empty();
                    self.set_rows(rows);
                    if empty {
                        self.show_status("folder-symbolic", "Empty Folder", "", None);
                    } else {
                        self.apply_view();
                    }
                }
                None => {
                    self.state.borrow_mut().listing = Listing::None;
                    self.set_rows(Vec::new());
                    self.br.title.set_subtitle("Not indexed");
                    self.show_status(
                        "folder-symbolic",
                        "Not Indexed",
                        &format!("“{folder_name}” is excluded from the catalog. Attach “{}” to see what is inside.", vs.vol.name),
                        None,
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
                    || st.queue.iter().any(|q| q.volume_id == volume_id && q.sub.is_some())
            };
            if scanning {
                self.show_status(
                    "folder-saved-search-symbolic",
                    "Scanning…",
                    "The files appear here when the scan is done. Its progress is below the list of disks.",
                    None,
                );
            } else if vs.root.is_some() {
                self.show_status("drive-harddisk-symbolic", "Not Scanned Yet", "Scan the disk to add its files to the catalog.", Some(("Scan Disk", "win.scan-current")));
            } else {
                self.show_status(
                    "drive-harddisk-symbolic",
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
        self.update_actions();
    }

    fn rebuild_path_bar(self: &Rc<Self>, vs: Option<&VolumeState>, rel: &str) {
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
                content.append(&gtk::Image::from_icon_name(if vs.root.is_some() { "drive-harddisk-symbolic" } else { "action-unavailable-symbolic" }));
            }
            content.append(&gtk::Label::builder().label(&name).css_classes(if i == last { vec!["heading"] } else { vec![] }).build());
            let b = gtk::Button::builder().child(&content).css_classes(["flat"]).build();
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

    // ---- search -------------------------------------------------------------

    pub fn run_search(self: &Rc<Self>) {
        let text = self.br.search_entry.text().to_string();
        if text.trim().is_empty() {
            if self.state.borrow().mode == Mode::Search {
                self.state.borrow_mut().mode = Mode::Browse;
                self.load_location(false);
            }
            return;
        }
        let scope = if self.br.search_scope.selected() == 1 {
            match &self.state.borrow().location {
                Location::Folder { volume_id, .. } => Some(*volume_id),
                Location::Nothing => None,
            }
        } else {
            None
        };
        let rows: Vec<Row> = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            db::search(&cat.conn, &text, scope, SEARCH_LIMIT).unwrap_or_default().into_iter().map(Row::from_entry).collect()
        };
        self.state.borrow_mut().mode = Mode::Search;
        self.br.banner.set_revealed(false);
        self.br.path_scroller.set_visible(false);
        self.br.title.set_title("Search");
        let n = rows.len();
        self.br.title.set_subtitle(&match n {
            0 => "No results".to_string(),
            1 => "1 result".to_string(),
            n if n >= SEARCH_LIMIT => format!("First {} results", super::sidebar::group_digits(n as i64)),
            n => format!("{} results", super::sidebar::group_digits(n as i64)),
        });
        self.br.location_col.set_visible(true);
        self.set_rows(rows);
        if n == 0 {
            self.show_status("system-search-symbolic", "No Results", "Nothing in the catalog has that name. Excluded folders are not searched.", None);
        } else {
            let view = self.state.borrow().config.view.clone();
            self.br.stack.set_visible_child_name(if view == "list" { "list" } else { "grid" });
        }
        self.update_actions();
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
        if row.is_dir() {
            self.navigate(Location::Folder { volume_id: row.volume_id, rel: row.rel.clone() });
        } else {
            self.open_row(row);
        }
    }

    pub fn open_row(self: &Rc<Self>, row: &Row) {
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
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if let Err(e) = launcher.launch_future(Some(&app.window)).await
                && !e.matches(gtk::DialogError::Dismissed)
            {
                app.toast(&format!("Could not open: {}", e.message()));
            }
        });
    }
}

fn folder_subtitle(rows: &[Row], size: i64) -> String {
    let n = rows.len();
    let items = match n {
        1 => "1 item".to_string(),
        n => format!("{} items", super::sidebar::group_digits(n as i64)),
    };
    if size > 0 { format!("{items} · {}", glib::format_size(size as u64)) } else { items }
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
                KIND_DIR
            } else {
                KIND_FILE
            };
            Some(Row {
                id: None,
                volume_id,
                rel: ops::join_rel(rel, &name),
                name,
                kind,
                size: if kind == KIND_FILE { md.len() as i64 } else { 0 },
                mtime: Some(md.mtime()),
                has_thumb: 0,
            })
        })
        .collect();
    rows.sort_by(|a, b| b.is_dir().cmp(&a.is_dir()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    rows
}
