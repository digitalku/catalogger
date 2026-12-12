//! The Tags page: every tag of the catalog, in the file view's place, to
//! find, rename (or merge), recolour, delete and make tags. The sidebar has
//! one "Tags" row that opens it; it is a history place of its own.

use super::tags::{dot, tag_term};
use super::{App, Mode, PlaceKind};
use crate::db::{self, TAG_COLORS};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

pub struct Widgets {
    pub root: gtk::Box,
    pub filter: gtk::SearchEntry,
    pub sort: adw::ToggleGroup,
    pub list: gtk::ListBox,
    stack: gtk::Stack,
    /// The tags listed, in the list's order.
    shown: RefCell<Vec<db::Tag>>,
    actions: gio::SimpleActionGroup,
}

pub fn build() -> Widgets {
    let filter = gtk::SearchEntry::builder().placeholder_text("Search Tags").hexpand(true).build();
    let sort = adw::ToggleGroup::builder().valign(gtk::Align::Center).build();
    sort.add(adw::Toggle::builder().name("name").label("Name").build());
    sort.add(adw::Toggle::builder().name("used").label("Most Used").build());
    sort.set_active_name(Some("name"));
    let new = gtk::Button::builder().label("New Tag…").action_name("tp.new").valign(gtk::Align::Center).build();
    let top = gtk::Box::builder().spacing(12).margin_start(12).margin_end(12).margin_top(12).margin_bottom(6).build();
    top.append(&filter);
    top.append(&sort);
    top.append(&new);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Multiple)
        .activate_on_single_click(false)
        .css_classes(["boxed-list"])
        .margin_start(12)
        .margin_end(12)
        .margin_top(6)
        .margin_bottom(12)
        .valign(gtk::Align::Start)
        .build();
    list.set_placeholder(Some(&gtk::Label::builder().label("No tag has that name").css_classes(["dim-label"]).margin_top(18).margin_bottom(18).build()));
    let clamp = adw::Clamp::builder().maximum_size(900).child(&list).build();
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    let empty = adw::StatusPage::builder()
        .icon_name("catalogger-tag-symbolic")
        .title("No Tags Yet")
        .description("Tags are added to files in the inspector (Ctrl+I), or made here with New Tag…")
        .vexpand(true)
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&scroller, Some("list"));
    stack.add_named(&empty, Some("empty"));

    let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    root.append(&adw::Clamp::builder().maximum_size(900).child(&top).build());
    root.append(&stack);
    let actions = gio::SimpleActionGroup::new();
    root.insert_action_group("tp", Some(&actions));
    Widgets { root, filter, sort, list, stack, shown: RefCell::new(Vec::new()), actions }
}

fn items(n: i64) -> String {
    match n {
        0 => "No items".into(),
        1 => "1 item".into(),
        n => format!("{} items", super::sidebar::group_digits(n)),
    }
}

/// The page's right-click menu, for the tags chosen.
fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("Show Items"), Some("tp.show"));
    s1.append(Some("Add to Search"), Some("tp.add-to-search"));
    s1.append(Some("Search Without"), Some("tp.search-without"));
    menu.append_section(None, &s1);
    let s2 = gio::Menu::new();
    s2.append(Some("Rename…"), Some("tp.rename"));
    let colors = gio::Menu::new();
    for c in TAG_COLORS {
        let mut label = c.to_string();
        label[..1].make_ascii_uppercase();
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some("tp.color"), Some(&c.to_variant()));
        colors.append_item(&item);
    }
    s2.append_submenu(Some("Colour"), &colors);
    menu.append_section(None, &s2);
    let s3 = gio::Menu::new();
    s3.append(Some("Delete…"), Some("tp.delete"));
    menu.append_section(None, &s3);
    menu
}

impl App {
    pub(super) fn setup_tags_page(self: &Rc<Self>) {
        let tp = &self.br.tags_page;
        let action = |name: &str, f: fn(&Rc<App>)| {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    f(&app);
                }
            });
            tp.actions.add_action(&a);
        };
        action("show", |app| {
            if let [t] = app.chosen_tags().as_slice() {
                app.show_tag(&t.name);
            }
        });
        action("add-to-search", |app| app.tags_to_search(false));
        action("search-without", |app| app.tags_to_search(true));
        action("rename", |app| {
            if let [t] = app.chosen_tags().as_slice() {
                app.rename_tag(t.id);
            }
        });
        action("delete", |app| app.confirm_delete_tags());
        action("new", |app| app.new_tag());
        let color = gio::SimpleAction::new("color", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        color.connect_activate(move |_, v| {
            let Some(app) = weak.upgrade() else { return };
            let Some(c) = v.and_then(|v| v.get::<String>()) else { return };
            for t in app.chosen_tags() {
                if let Some(cat) = &app.state.borrow().catalog {
                    let _ = db::set_tag_color(&cat.conn, t.id, &c);
                }
            }
            app.tags_changed();
        });
        tp.actions.add_action(&color);

        let weak = Rc::downgrade(self);
        tp.list.connect_selected_rows_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.update_tag_actions();
            }
        });
        let weak = Rc::downgrade(self);
        tp.list.connect_row_activated(move |_, row| {
            let Some(app) = weak.upgrade() else { return };
            let t = app.br.tags_page.shown.borrow().get(row.index() as usize).cloned();
            if let Some(t) = t {
                app.show_tag(&t.name);
            }
        });
        let weak = Rc::downgrade(self);
        tp.filter.connect_search_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.fill_tags_page();
            }
        });
        let weak = Rc::downgrade(self);
        tp.sort.connect_active_name_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.fill_tags_page();
            }
        });
        // Delete and F2 are about tags here, never files.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            let name = match key {
                gdk::Key::Delete | gdk::Key::KP_Delete => "delete",
                gdk::Key::F2 => "rename",
                _ => return glib::Propagation::Proceed,
            };
            gtk::prelude::ActionGroupExt::activate_action(&app.br.tags_page.actions, name, None);
            glib::Propagation::Stop
        });
        tp.list.add_controller(keys);
        // Right click: the menu for the tags chosen (the one clicked, if it
        // was not chosen).
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, x, y| {
            let Some(app) = weak.upgrade() else { return };
            let list = &app.br.tags_page.list;
            let Some(row) = list.row_at_y(y as i32) else { return };
            if !row.is_selected() {
                list.unselect_all();
                list.select_row(Some(&row));
            }
            // On the row (a child of the list itself would never leave it:
            // ListBox's remove_all only removes rows), gone once closed.
            let popover = gtk::PopoverMenu::from_model(Some(&menu()));
            popover.set_parent(&row);
            popover.set_has_arrow(false);
            popover.set_halign(gtk::Align::Start);
            let at = list.compute_point(&row, &gtk::graphene::Point::new(x as f32, y as f32)).map_or((x as f32, y as f32), |p| (p.x(), p.y()));
            popover.set_pointing_to(Some(&gdk::Rectangle::new(at.0 as i32, at.1 as i32, 1, 1)));
            popover.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            popover.popup();
        });
        tp.list.add_controller(click);
    }

    /// Opens the Tags page, as a new step in the Back/Forward history.
    pub fn open_tags_page(self: &Rc<Self>) {
        let at = self.state.borrow().location.clone();
        self.record_place(PlaceKind::Tags { at });
        self.enter_tags_page();
    }

    /// Shows the Tags page in the file view's place (no history step).
    pub(super) fn enter_tags_page(self: &Rc<Self>) {
        self.cancel_load();
        if self.br.search_bar.is_search_mode() {
            // Closing the search must not load the folder over the page.
            self.state.borrow_mut().mode = Mode::Tags;
            self.br.search_bar.set_search_mode(false);
        }
        self.state.borrow_mut().mode = Mode::Tags;
        // Files chosen before are not acted on from here.
        self.br.selection.unselect_all();
        self.br.pages.set_visible_child_name("tags");
        self.br.banner.set_revealed(false);
        // The inspector is about files: away while the page is shown.
        self.state.borrow_mut().inspector_away = true;
        self.br.inspector_split.set_show_sidebar(false);
        self.br.tags_page.filter.set_text("");
        self.fill_tags_page();
        self.br.tags_page.list.grab_focus();
        self.side.list.unselect_all();
        self.side.tags_row_list.select_row(self.side.tags_row_list.row_at_index(0).as_ref());
        self.refresh_tab_titles();
        self.update_actions();
    }

    /// Back to the files (a folder or search is being shown instead).
    pub(super) fn leave_tags_page(&self) {
        if self.br.pages.visible_child_name().as_deref() != Some("tags") {
            return;
        }
        self.br.pages.set_visible_child_name("files");
        self.side.tags_row_list.unselect_all();
        let show = self.state.borrow().config.inspector;
        self.br.inspector_split.set_show_sidebar(show);
        self.state.borrow_mut().inspector_away = false;
    }

    /// Lists the tags, filtered and sorted as the page says.
    pub fn fill_tags_page(&self) {
        let tp = &self.br.tags_page;
        let mut tags = self.state.borrow().tag_list.clone();
        let typed = tp.filter.text().trim().to_lowercase();
        tags.retain(|t| typed.is_empty() || t.name.to_lowercase().contains(&typed));
        if tp.sort.active_name().as_deref() == Some("used") {
            tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        }
        let chosen: Vec<i64> = self.chosen_tags().iter().map(|t| t.id).collect();
        tp.list.remove_all();
        for t in &tags {
            let b = gtk::Box::builder().spacing(12).margin_start(12).margin_end(6).margin_top(8).margin_bottom(8).build();
            b.append(&dot(&t.color));
            b.append(&gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            b.append(&gtk::Label::builder().label(items(t.count)).css_classes(["dim-label", "numeric"]).build());
            b.append(
                &gtk::MenuButton::builder()
                    .icon_name("view-more-symbolic")
                    .menu_model(&menu())
                    .css_classes(["flat", "circular"])
                    .valign(gtk::Align::Center)
                    .tooltip_text("Tag Menu")
                    .build(),
            );
            let row = gtk::ListBoxRow::builder().child(&b).tooltip_text(format!("Double click to list everything tagged “{}”", t.name)).build();
            tp.list.append(&row);
            if chosen.contains(&t.id) {
                tp.list.select_row(Some(&row));
            }
        }
        *tp.shown.borrow_mut() = tags;
        let any = !self.state.borrow().tag_list.is_empty();
        tp.stack.set_visible_child_name(if any { "list" } else { "empty" });
        tp.filter.set_sensitive(any);
        let n = self.state.borrow().tag_list.len() as i64;
        if self.state.borrow().mode == Mode::Tags {
            self.br.title.set_title("Tags");
            self.br.title.set_subtitle(&match n {
                0 => "No tags".to_string(),
                1 => "1 tag".to_string(),
                n => format!("{} tags", super::sidebar::group_digits(n)),
            });
        }
        self.update_tag_actions();
    }

    /// The tags chosen on the page (a ⋮ menu opened on a row that was not
    /// chosen chooses it first: see `update_tag_actions`).
    fn chosen_tags(&self) -> Vec<db::Tag> {
        let tp = &self.br.tags_page;
        let shown = tp.shown.borrow();
        tp.list.selected_rows().iter().filter_map(|r| shown.get(r.index() as usize).cloned()).collect()
    }

    fn update_tag_actions(&self) {
        let n = self.chosen_tags().len();
        for (name, on) in [("show", n == 1), ("rename", n == 1), ("add-to-search", n > 0), ("search-without", n > 0), ("color", n > 0), ("delete", n > 0)] {
            if let Some(a) = self.br.tags_page.actions.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(on);
            }
        }
    }

    /// Adds `tag:NAME` (or `-tag:NAME`) of the chosen tags to the query in the
    /// search bar, and searches.
    /// Add to Search (joined to the query's tags by the Tags button's Any /
    /// All rule) or Search Without (`-tag:` after the query).
    fn tags_to_search(self: &Rc<Self>, without: bool) {
        let names: Vec<String> = self.chosen_tags().into_iter().map(|t| t.name).collect();
        if names.is_empty() {
            return;
        }
        if without {
            let terms: Vec<String> = names.iter().map(|n| format!("-{}", tag_term(n))).collect();
            let before = self.br.search_entry.text().trim().to_string();
            self.search_for(&if before.is_empty() { terms.join(" ") } else { format!("{before} {}", terms.join(" ")) });
        } else {
            self.add_tags_to_search(&names);
        }
    }

    /// Deletes the chosen tags, asking once.
    fn confirm_delete_tags(self: &Rc<Self>) {
        let tags = self.chosen_tags();
        match tags.as_slice() {
            [] => {}
            [one] => self.confirm_delete_tag(one.id),
            many => {
                let ids: Vec<i64> = many.iter().map(|t| t.id).collect();
                self.confirm(
                    &format!("Delete {} Tags?", many.len()),
                    "They are taken off the items that carry them. The files themselves stay as they are.",
                    "Delete",
                    move |app| {
                        if let Some(c) = &app.state.borrow().catalog {
                            for id in &ids {
                                let _ = db::delete_tag(&c.conn, *id);
                            }
                        }
                        app.tags_changed();
                    },
                );
            }
        }
    }

    /// New Tag…: a name and a colour; the tag is made with no items.
    fn new_tag(self: &Rc<Self>) {
        let d = adw::AlertDialog::new(Some("New Tag"), Some("It is put on files in the inspector."));
        let entry = adw::EntryRow::builder().title("Name").build();
        let colors = gtk::StringList::new(&[]);
        for c in TAG_COLORS {
            let mut label = c.to_string();
            label[..1].make_ascii_uppercase();
            colors.append(&label);
        }
        let color = adw::ComboRow::builder().title("Colour").model(&colors).build();
        let lb = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        lb.append(&entry);
        lb.append(&color);
        d.set_extra_child(Some(&lb));
        d.add_responses(&[("cancel", "Cancel"), ("make", "Make Tag")]);
        d.set_response_appearance("make", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("make"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(Some("make"), move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            let name = entry.text().trim().to_string();
            if name.is_empty() {
                return;
            }
            let c = TAG_COLORS.get(color.selected() as usize).copied().unwrap_or("blue");
            let r = app.state.borrow().catalog.as_ref().map(|cat| db::create_tag(&cat.conn, &name, c));
            if let Some(Err(e)) = r {
                app.toast(&format!("Could not make the tag: {e}"));
                return;
            }
            app.tags_changed();
        });
        d.present(Some(&self.window));
    }


    /// Test hook: chooses the listed tags with these names (lower case).
    pub(super) fn choose_tags_named(&self, names: &[String]) {
        let tp = &self.br.tags_page;
        tp.list.unselect_all();
        let shown = tp.shown.borrow().clone();
        for (i, t) in shown.iter().enumerate() {
            if names.contains(&t.name.to_lowercase())
                && let Some(row) = tp.list.row_at_index(i as i32)
            {
                tp.list.select_row(Some(&row));
            }
        }
        self.update_tag_actions();
    }

    /// Test hook: runs a Tags page action.
    pub(super) fn tags_page_action(&self, name: &str, target: Option<&glib::Variant>) {
        gtk::prelude::ActionGroupExt::activate_action(&self.br.tags_page.actions, name, target);
    }
}
