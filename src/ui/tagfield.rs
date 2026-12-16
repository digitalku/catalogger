//! The inspector's tag field and chips. Focus on the field opens a list
//! under it: the tags put on last (Recent, filled up with the most used), or
//! while typing the tags whose name has the text, those starting with it
//! first, and Create “…” when no tag has that name. Up/Down choose, Enter or
//! a click puts the tag on, Escape closes the list. A chip's right click (or
//! long press) offers searches with its tag (`tag_chip` searches on a click).

use super::tags::{dot, tag_term};
use super::{App, Place, PlaceKind};
use crate::config::RECENT_TAGS;
use crate::db::Tag;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::rc::Rc;

/// What a row of the list puts on.
#[derive(Clone, Debug, PartialEq)]
pub enum TagOffer {
    Tag(i64),
    Create(String),
}

/// The popover under the field, its title (Recent) and its rows.
pub fn build_popover() -> (gtk::Popover, gtk::Label, gtk::ListBox) {
    let title = gtk::Label::builder().label("Recent").xalign(0.0).margin_start(10).margin_top(4).margin_bottom(2).css_classes(["dim-label", "caption"]).build();
    let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    body.append(&title);
    body.append(&gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(360).hscrollbar_policy(gtk::PolicyType::Never).build());
    // Never takes the focus from the field (as the search field's list).
    let pop = gtk::Popover::builder().child(&body).autohide(false).has_arrow(false).can_focus(false).halign(gtk::Align::Start).position(gtk::PositionType::Bottom).build();
    (pop, title, list)
}

/// The offers for `typed` among `tags` (by name): nothing typed, the recent
/// ones then the most used, `RECENT_TAGS` in all; else those holding the
/// text, starting with it first, and Create when no tag has that name. Tags
/// in `on_all` (on every item already) are left out.
pub fn offers(tags: &[Tag], recent: &[i64], on_all: &std::collections::HashSet<i64>, typed: &str) -> Vec<TagOffer> {
    let typed = typed.trim();
    let free = |t: &&Tag| !on_all.contains(&t.id);
    if typed.is_empty() {
        let mut out: Vec<i64> = recent.iter().copied().filter(|id| tags.iter().filter(free).any(|t| t.id == *id)).collect();
        let mut by_use: Vec<&Tag> = tags.iter().filter(free).filter(|t| !out.contains(&t.id)).collect();
        // Stable: equal counts stay by name.
        by_use.sort_by_key(|t| std::cmp::Reverse(t.count));
        out.extend(by_use.iter().map(|t| t.id));
        out.truncate(RECENT_TAGS);
        return out.into_iter().map(TagOffer::Tag).collect();
    }
    let low = typed.to_lowercase();
    let mut found: Vec<&Tag> = tags.iter().filter(free).filter(|t| t.name.to_lowercase().contains(&low)).collect();
    found.sort_by_key(|t| !t.name.to_lowercase().starts_with(&low));
    let mut out: Vec<TagOffer> = found.into_iter().map(|t| TagOffer::Tag(t.id)).collect();
    if !tags.iter().any(|t| t.name.to_lowercase() == low) {
        out.push(TagOffer::Create(typed.to_string()));
    }
    out
}

impl App {
    pub(super) fn setup_tag_field(self: &Rc<Self>) {
        let entry = &self.insp.tag_entry;
        let weak = Rc::downgrade(self);
        entry.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.refresh_tag_field();
            }
        });
        // Opens with the focus, and on a click after Escape closed it. A turn
        // later: while `enter` runs, the window does not name the field as
        // its focus yet.
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.refresh_tag_field();
                }
            });
        });
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(app) = weak.upgrade() {
                glib::idle_add_local_once(move || {
                    if !app.typing_tag() {
                        app.insp.tag_pop.popdown();
                    }
                });
            }
        });
        entry.add_controller(focus);
        // Capture: the field's text claims its clicks before they bubble up.
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade()
                    && !app.insp.tag_pop.is_visible()
                {
                    app.refresh_tag_field();
                }
            });
        });
        entry.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            if !app.insp.tag_pop.is_visible() {
                return glib::Propagation::Proceed;
            }
            let list = &app.insp.tag_pop_list;
            let index = list.selected_row().map(|r| r.index());
            match key {
                gdk::Key::Down | gdk::Key::Up => {
                    let n = app.insp.tag_offers.borrow().len() as i32;
                    let next = match (key, index) {
                        (gdk::Key::Down, None) => 0,
                        (gdk::Key::Down, Some(i)) => (i + 1).min(n - 1),
                        (_, None) | (_, Some(0)) => {
                            list.unselect_all();
                            return glib::Propagation::Stop;
                        }
                        (_, Some(i)) => i - 1,
                    };
                    list.select_row(list.row_at_index(next).as_ref());
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter if index.is_some() => {
                    app.take_tag_offer(index.unwrap_or(0));
                    glib::Propagation::Stop
                }
                gdk::Key::Escape => {
                    app.insp.tag_pop.popdown();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        entry.add_controller(keys);
        let weak = Rc::downgrade(self);
        self.insp.tag_pop_list.connect_row_activated(move |_, row| {
            if let Some(app) = weak.upgrade() {
                app.take_tag_offer(row.index());
            }
        });
    }

    /// The focus is in the tag field.
    fn typing_tag(&self) -> bool {
        let entry = &self.insp.tag_entry;
        gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|f| f == *entry.upcast_ref::<gtk::Widget>() || f.is_ancestor(entry))
    }

    /// Fills the list under the tag field and shows it, while the field has
    /// the focus and there is something to offer.
    pub(super) fn refresh_tag_field(&self) {
        let w = &self.insp;
        if !self.typing_tag() || !WidgetExt::is_visible(&w.tag_entry) || w.target.borrow().is_empty() {
            w.tag_pop.popdown();
            return;
        }
        let typed = w.tag_entry.text().to_string();
        let (tags, recent) = {
            let st = self.state.borrow();
            (st.tag_list.clone(), st.config.recent_tags.clone())
        };
        let offers = offers(&tags, &recent, &w.tags_on_all.borrow(), &typed);
        let list = &w.tag_pop_list;
        list.remove_all();
        if offers.is_empty() {
            w.tag_offers.borrow_mut().clear();
            w.tag_pop.popdown();
            return;
        }
        for o in &offers {
            let b = gtk::Box::builder().spacing(10).margin_start(4).margin_end(4).build();
            match o {
                TagOffer::Tag(id) => {
                    let Some(t) = tags.iter().find(|t| t.id == *id) else { continue };
                    b.append(&dot(&t.color));
                    b.append(&gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
                    b.append(&gtk::Label::builder().label(super::sidebar::group_digits(t.count)).css_classes(["dim-label", "caption"]).build());
                }
                TagOffer::Create(name) => {
                    b.append(&gtk::Image::from_icon_name("list-add-symbolic"));
                    b.append(&gtk::Label::builder().label(format!("Create “{name}”")).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
                }
            }
            list.append(&gtk::ListBoxRow::builder().child(&b).focusable(false).build());
        }
        *w.tag_offers.borrow_mut() = offers;
        list.unselect_all();
        w.tag_pop_title.set_visible(typed.trim().is_empty());
        // Under the field, as wide as it.
        let width = w.tag_entry.width().max(200);
        w.tag_pop.set_size_request(width, -1);
        w.tag_pop.set_pointing_to(Some(&gdk::Rectangle::new(0, 0, width, w.tag_entry.height())));
        w.tag_pop.popup();
    }

    /// Puts on the tag of row `index` (or makes it), then offers again.
    fn take_tag_offer(self: &Rc<Self>, index: i32) {
        let Some(offer) = usize::try_from(index).ok().and_then(|i| self.insp.tag_offers.borrow().get(i).cloned()) else { return };
        match offer {
            TagOffer::Tag(id) => {
                self.apply_tag(id, true);
                self.note_recent_tag(id);
                self.insp.tag_entry.set_text("");
            }
            TagOffer::Create(name) => self.add_typed_tag(&name),
        }
        self.insp.tag_entry.grab_focus();
        self.refresh_tag_field();
    }

    /// What the list under the tag field shows (headless steps).
    pub(super) fn print_tag_field(&self) {
        let w = &self.insp;
        let tags = self.state.borrow().tag_list.clone();
        let rows: Vec<String> = w
            .tag_offers
            .borrow()
            .iter()
            .map(|o| match o {
                TagOffer::Tag(id) => tags.iter().find(|t| t.id == *id).map_or("?".into(), |t| t.name.clone()),
                TagOffer::Create(n) => format!("Create “{n}”"),
            })
            .collect();
        let shown = if w.tag_pop.is_visible() { "shown" } else { "hidden" };
        let title = if w.tag_pop_title.is_visible() { " Recent" } else { "" };
        eprintln!("catalogger: tag field {shown}{title} {rows:?}");
    }

    /// Takes row `index` of the list (headless steps).
    pub(super) fn take_tag_row(self: &Rc<Self>, index: i32) {
        self.take_tag_offer(index);
    }

    /// The items of a chip's menu, and runs `item` of them (headless steps).
    pub(super) fn chip_menu_step(&self, name: &str, partial: bool, item: Option<&str>, chip: &gtk::Box) {
        let menu = self.chip_menu(name, partial);
        let mut items = Vec::new();
        for s in 0..menu.n_items() {
            let Some(sec) = menu.item_link(s, "section").and_downcast::<gio::MenuModel>() else { continue };
            for i in 0..sec.n_items() {
                let label = sec.item_attribute_value(i, "label", None).and_then(|v| v.get::<String>()).unwrap_or_default();
                let action = sec.item_attribute_value(i, "action", None).and_then(|v| v.get::<String>()).unwrap_or_default();
                items.push(format!("{label} ({action})"));
            }
        }
        eprintln!("catalogger: chip menu {items:?}");
        if let Some(item) = item {
            let _ = WidgetExt::activate_action(chip, &format!("chip.{item}"), None);
        }
    }

    /// Remembers tag `id` as put on just now (this catalog's `settings.json`).
    pub(super) fn note_recent_tag(&self, id: i64) {
        let cfg = {
            let mut st = self.state.borrow_mut();
            let recent = &mut st.config.recent_tags;
            if recent.first() == Some(&id) {
                return;
            }
            recent.retain(|t| *t != id);
            recent.insert(0, id);
            recent.truncate(RECENT_TAGS);
            st.config.clone()
        };
        cfg.save();
    }

    /// The menu of a chip: right click, or a long press.
    pub(super) fn chip_menu_on(self: &Rc<Self>, chip: &gtk::Box, t: &Tag, partial: bool) {
        let group = gio::SimpleActionGroup::new();
        fn action(app: &Rc<App>, group: &gio::SimpleActionGroup, name: &str, f: impl Fn(&Rc<App>) + 'static) {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(app);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    f(&app);
                }
            });
            group.add_action(&a);
        }
        let (name, id) = (t.name.clone(), t.id);
        let n = name.clone();
        action(self, &group, "search", move |app| app.show_tag(&n));
        let n = name.clone();
        action(self, &group, "add", move |app| app.add_tags_to_search(std::slice::from_ref(&n)));
        let n = name.clone();
        action(self, &group, "without", move |app| app.search_without_tag(&n));
        let n = name.clone();
        action(self, &group, "newtab", move |app| app.search_tag_in_new_tab(&n));
        action(self, &group, "take-off", move |app| app.apply_tag(id, false));
        action(self, &group, "put-on", move |app| {
            app.apply_tag(id, true);
            app.note_recent_tag(id);
        });
        chip.insert_action_group("chip", Some(&group));

        let open = {
            let weak = Rc::downgrade(self);
            let chip = chip.downgrade();
            move |x: f64, y: f64| {
                let (Some(app), Some(chip)) = (weak.upgrade(), chip.upgrade()) else { return };
                let menu = app.chip_menu(&name, partial);
                super::popup_at(&gtk::PopoverMenu::from_model(Some(&menu)), &chip, x, y);
            }
        };
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let o = open.clone();
        click.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            o(x, y);
        });
        chip.add_controller(click);
        let press = gtk::GestureLongPress::builder().touch_only(true).build();
        press.connect_pressed(move |_, x, y| open(x, y));
        chip.add_controller(press);
    }

    fn chip_menu(&self, name: &str, partial: bool) -> gio::Menu {
        let searching = self.br.search_bar.is_search_mode() && !self.br.search_entry.text().trim().is_empty();
        let menu = gio::Menu::new();
        let s1 = gio::Menu::new();
        s1.append(Some(&format!("Search for “{name}”")), Some("chip.search"));
        if searching {
            s1.append(Some("Add to Search"), Some("chip.add"));
            s1.append(Some("Search Without"), Some("chip.without"));
        }
        s1.append(Some("Search in New Tab"), Some("chip.newtab"));
        menu.append_section(None, &s1);
        let s2 = gio::Menu::new();
        if partial {
            s2.append(Some("Put on All"), Some("chip.put-on"));
        }
        s2.append(Some(if partial { "Take off All" } else { "Take Off" }), Some("chip.take-off"));
        menu.append_section(None, &s2);
        menu
    }

    /// `-tag:NAME` after the query in the search bar, and searches.
    fn search_without_tag(self: &Rc<Self>, name: &str) {
        let before = self.br.search_entry.text().trim().to_string();
        let term = format!("-{}", tag_term(name));
        self.search_for(&if before.is_empty() { term } else { format!("{before} {term}") });
    }

    /// `tag:NAME` over every location, in a new tab in front.
    fn search_tag_in_new_tab(self: &Rc<Self>, name: &str) {
        let (at, subfolders, filter, min_stars) = {
            let st = self.state.borrow();
            if st.catalog.is_none() {
                return;
            }
            (st.location.clone(), st.subfolders, st.filter.clone(), st.min_stars)
        };
        let kind = PlaceKind::Search { query: tag_term(name), scope: 0, at };
        self.add_tab(vec![Place { kind, subfolders, filter, min_stars, scroll: 0.0, selected: Vec::new() }], 0, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn tag(id: i64, name: &str, count: i64) -> Tag {
        Tag { id, name: name.into(), color: "blue".into(), count }
    }

    #[test]
    fn recent_then_most_used_then_typed() {
        let tags = vec![tag(1, "efewf", 1), tag(2, "kantor", 9), tag(3, "lucu", 4), tag(4, "sedang-proses", 4), tag(5, "travel", 0)];
        let none = HashSet::new();
        // Recent first, then by use (equal counts by name), never twice.
        assert_eq!(offers(&tags, &[5, 3, 99], &none, ""), [5, 3, 2, 4, 1].map(TagOffer::Tag));
        // On every item already: left out.
        let on: HashSet<i64> = [2, 5].into();
        assert_eq!(offers(&tags, &[5, 3], &on, " "), [3, 4, 1].map(TagOffer::Tag));
        // Typing: starting with it first, then holding it, then Create.
        let tags2 = vec![tag(1, "Atrip", 1), tag(2, "trip-2026", 1), tag(3, "lucu", 1)];
        assert_eq!(offers(&tags2, &[], &none, "TRI"), [TagOffer::Tag(2), TagOffer::Tag(1), TagOffer::Create("TRI".into())]);
        // The name exists (any case): no Create.
        assert_eq!(offers(&tags2, &[], &none, "LUCU "), [TagOffer::Tag(3)]);
        assert_eq!(offers(&tags2, &[], &[3].into(), "lucu"), []);
        // At most RECENT_TAGS when nothing is typed.
        let many: Vec<Tag> = (0..20).map(|i| tag(i, &format!("t{i:02}"), i)).collect();
        assert_eq!(offers(&many, &[], &none, "").len(), RECENT_TAGS);
    }
}
