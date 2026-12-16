//! The first screen: every start begins by choosing a catalog.

use super::{App, APP_ID};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;

pub struct Widgets {
    pub root: adw::ToolbarView,
    pub new_button: gtk::Button,
    pub open_button: gtk::Button,
    pub recent_group: adw::PreferencesGroup,
    pub recent_list: gtk::ListBox,
}

pub fn build() -> Widgets {
    let header = adw::HeaderBar::new();
    let menu = gio::Menu::new();
    menu.append(Some("Restore a Backup…"), Some("win.restore-new"));
    menu.append(Some("About Catalogger"), Some("win.about"));
    header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Main Menu").build());

    let new_button = gtk::Button::builder().label("New Catalog…").css_classes(["pill", "suggested-action"]).build();
    let open_button = gtk::Button::builder().label("Open Catalog…").css_classes(["pill"]).build();
    let buttons = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).build();
    buttons.append(&new_button);
    buttons.append(&open_button);
    let restore = gtk::Button::builder().label("Restore a Backup…").action_name("win.restore-new").css_classes(["flat"]).halign(gtk::Align::Center).build();
    let buttons_col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    buttons_col.append(&buttons);
    buttons_col.append(&restore);

    let recent_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let recent_group = adw::PreferencesGroup::builder().title("Recent Catalogs").css_classes(["welcome-recent"]).build();
    recent_group.add(&recent_list);

    let inner = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(30).build();
    inner.append(&buttons_col);
    inner.append(&recent_group);
    let clamp = adw::Clamp::builder().maximum_size(560).child(&inner).build();

    let status = adw::StatusPage::builder()
        .icon_name(APP_ID)
        .title("Catalogger")
        .description(
            "Choose a catalog, or make a new one. A catalog is a folder: keep it on any disk and copy it anywhere.",
        )
        .child(&clamp)
        .vexpand(true)
        .build();
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&status).build();

    let root = adw::ToolbarView::new();
    root.add_top_bar(&header);
    root.set_content(Some(&scroller));
    Widgets { root, new_button, open_button, recent_group, recent_list }
}

impl App {
    pub(super) fn setup_welcome(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.welcome.new_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.choose_new_catalog();
            }
        });
        let weak = Rc::downgrade(self);
        self.welcome.open_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.choose_catalog();
            }
        });
    }

    pub fn show_welcome(self: &Rc<Self>) {
        let list = &self.welcome.recent_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let recent = self.state.borrow().config.recent.clone();
        self.welcome.recent_group.set_visible(!recent.is_empty());
        for path in recent {
            let exists = super::CatalogDir::is_catalog(&path);
            let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
            let subtitle = if exists {
                path.to_string_lossy().into_owned()
            } else {
                format!("{} — not found (on a disk that is not attached?)", path.display())
            };
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&title))
                .subtitle(glib::markup_escape_text(&subtitle))
                .activatable(true)
                .build();
            row.add_prefix(&gtk::Image::from_icon_name(if exists { "folder-symbolic" } else { "action-unavailable-symbolic" }));
            let forget = gtk::Button::builder()
                .icon_name("window-close-symbolic")
                .tooltip_text("Remove from This List")
                .valign(gtk::Align::Center)
                .css_classes(["flat", "circular"])
                .build();
            row.add_suffix(&forget);
            let weak = Rc::downgrade(self);
            let p = path.clone();
            forget.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.state.borrow_mut().config.forget_recent(&p);
                    app.show_welcome();
                }
            });
            // A right click: Open in New Window, so this window stays free.
            let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).build();
            let weak = Rc::downgrade(self);
            let p = path.clone();
            click.connect_pressed(move |g, _, x, y| {
                let Some(app) = weak.upgrade() else { return };
                let Some(row) = g.widget() else { return };
                g.set_state(gtk::EventSequenceState::Claimed);
                app.recent_menu(&row, &p, x, y);
            });
            row.add_controller(click);
            let weak = Rc::downgrade(self);
            row.connect_activated(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_catalog(path.clone());
                }
            });
            list.append(&row);
        }
        self.top.set_visible_child_name("welcome");
        self.welcome.new_button.grab_focus();
    }

    fn recent_menu(self: &Rc<Self>, row: &gtk::Widget, path: &std::path::Path, x: f64, y: f64) {
        let pop = gtk::Popover::new();
        let b = gtk::Button::builder().label("Open in New Window").css_classes(["flat"]).build();
        b.child().and_downcast::<gtk::Label>().inspect(|l| l.set_xalign(0.0));
        pop.set_child(Some(&b));
        let weak = Rc::downgrade(self);
        let (p, pop2) = (path.to_path_buf(), pop.clone());
        b.connect_clicked(move |_| {
            pop2.popdown();
            if let Some(app) = weak.upgrade() {
                app.open_in_new_window(p.clone());
            }
        });
        super::popup_at(&pop, row, x, y);
    }

    /// Opens the catalog in a window of its own (or presents its window).
    pub(super) fn open_in_new_window(self: &Rc<Self>, path: std::path::PathBuf) {
        if let Some(other) = super::windows::window_with_catalog(&path) {
            other.window.present();
            return;
        }
        let Some(app) = self.window.application().and_downcast::<adw::Application>() else { return };
        let w = super::windows::new_window(&app);
        w.open_catalog(path);
    }

    /// Open Catalog… and the like from a window: in a new window when this
    /// one shows a catalog (it keeps it), here on the start page.
    pub(super) fn open_catalog_from_menu(self: &Rc<Self>, path: PathBuf) {
        let shown = self.state.borrow().catalog.is_some();
        if shown {
            self.open_in_new_window(path);
        } else {
            self.open_catalog(path);
        }
    }

    /// New Catalog…, by the same rule.
    pub(super) fn create_catalog_from_menu(self: &Rc<Self>, path: PathBuf) {
        let shown = self.state.borrow().catalog.is_some();
        if !shown {
            self.create_catalog(path);
            return;
        }
        let Some(app) = self.window.application().and_downcast::<adw::Application>() else { return };
        super::windows::new_window(&app).create_catalog(path);
    }

    pub fn choose_new_catalog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("New Catalog")
            .accept_label("Create")
            .initial_name("My Catalog")
            .modal(true)
            .build();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if let Ok(file) = dialog.save_future(Some(&app.window)).await
                && let Some(path) = file.path()
            {
                app.create_catalog_from_menu(path);
            }
        });
    }

    pub fn choose_catalog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Open Catalog").accept_label("Open").modal(true).build();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if let Ok(file) = dialog.select_folder_future(Some(&app.window)).await
                && let Some(path) = file.path()
            {
                app.open_catalog_from_menu(path);
            }
        });
    }
}
