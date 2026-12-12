//! The search bar's Tags button: tick several tags and join them by a rule,
//! **All** (`tag:a tag:b`) or **Any** (`(tag:a OR tag:b)`), as Roost's
//! filter bar. It is a view of the query: the ticks and the rule are read
//! back from the search field (`query::tag_view`), and a click rewrites only
//! the tag part of it (`query::with_tags`). The rule is remembered on this
//! machine for when fewer than two tags say it.

use super::App;
use super::tags::dot;
use crate::query::{self, Rule, TagView};
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Widgets {
    pub button: gtk::MenuButton,
    pub popover: gtk::Popover,
    pub rule: adw::ToggleGroup,
    pub filter: gtk::SearchEntry,
    pub list: gtk::ListBox,
    /// "Edit this search in the field", when the tags cannot be shown.
    pub note: gtk::Label,
    /// Each row with its tag's name and whether it is ticked.
    rows: RefCell<Vec<(gtk::ListBoxRow, gtk::CheckButton, String)>>,
    /// Set while the popover is filled, so its own changes do nothing.
    filling: Cell<bool>,
}

pub fn build() -> Widgets {
    let rule = adw::ToggleGroup::new();
    rule.add(adw::Toggle::builder().name("any").label("Any").tooltip("Items with any of the tags").build());
    rule.add(adw::Toggle::builder().name("all").label("All").tooltip("Only items with every tag").build());
    let head = gtk::Box::builder().spacing(12).margin_start(6).margin_end(6).build();
    head.append(&gtk::Label::builder().label("Match").xalign(0.0).hexpand(true).css_classes(["heading"]).build());
    head.append(&rule);
    // At the top, focused when the menu opens: type to find a tag, Enter
    // ticks the first one found.
    let filter = gtk::SearchEntry::builder().placeholder_text("Search Tags").margin_start(6).margin_end(6).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["navigation-sidebar"]).build();
    list.set_placeholder(Some(&gtk::Label::builder().label("No tag has that name").css_classes(["dim-label"]).margin_top(12).margin_bottom(12).build()));
    let note = gtk::Label::builder()
        .label("These tags are joined in a way this menu cannot show. Edit this search in the field.")
        .wrap(true)
        .max_width_chars(30)
        .xalign(0.0)
        .visible(false)
        .css_classes(["dim-label", "caption"])
        .margin_start(6)
        .margin_end(6)
        .build();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(6).margin_bottom(6).build();
    body.append(&filter);
    body.append(&head);
    body.append(&note);
    body.append(&gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(360).hscrollbar_policy(gtk::PolicyType::Never).build());
    let popover = gtk::Popover::builder().child(&body).width_request(280).build();
    let button = gtk::MenuButton::builder().label("Tags").popover(&popover).tooltip_text("Search by tags: Any or All").build();
    Widgets { button, popover, rule, filter, list, note, rows: RefCell::new(Vec::new()), filling: Cell::new(false) }
}

impl App {
    pub(super) fn setup_tag_pick(self: &Rc<Self>) {
        let tp = &self.br.tag_pick;
        let weak = Rc::downgrade(self);
        tp.popover.connect_show(move |_| {
            if let Some(app) = weak.upgrade() {
                app.br.tag_pick.filter.set_text("");
                app.fill_tag_pick();
                app.br.tag_pick.filter.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        self.br.search_entry.connect_changed(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.update_tag_button();
            if app.br.tag_pick.popover.is_visible() {
                // After the click that changed it has finished.
                let weak = Rc::downgrade(&app);
                glib::idle_add_local_once(move || {
                    if let Some(app) = weak.upgrade() {
                        app.fill_tag_pick();
                    }
                });
            }
        });
        let weak = Rc::downgrade(self);
        tp.rule.connect_active_name_notify(move |g| {
            let Some(app) = weak.upgrade() else { return };
            if app.br.tag_pick.filling.get() {
                return;
            }
            let rule = if g.active_name().as_deref() == Some("any") { Rule::Any } else { Rule::All };
            app.set_tag_rule(rule);
        });
        let weak = Rc::downgrade(self);
        tp.filter.connect_search_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.filter_tag_pick();
            }
        });
        let weak = Rc::downgrade(self);
        tp.filter.connect_activate(move |_| {
            let Some(app) = weak.upgrade() else { return };
            // By name, not by what is shown: the list follows the typing
            // only after the entry's pause.
            let typed = app.br.tag_pick.filter.text().to_lowercase();
            let first = app.br.tag_pick.rows.borrow().iter().find(|(_, check, name)| !check.is_active() && name.to_lowercase().contains(&typed)).map(|(_, c, _)| c.clone());
            if let Some(check) = first {
                check.set_active(true);
                // Ready for the next one.
                app.br.tag_pick.filter.set_text("");
            }
        });
        tp.list.connect_row_activated(|_, row| {
            if let Some(check) = row.child().and_then(|b| b.first_child()).and_downcast::<gtk::CheckButton>() {
                check.set_active(!check.is_active());
            }
        });
    }

    /// The rule the menu shows: the query's when it has two tags or more,
    /// else the one remembered.
    fn tag_rule(&self, view: &TagView) -> Rule {
        view.rule.unwrap_or(if self.state.borrow().config.tag_rule_any { Rule::Any } else { Rule::All })
    }

    /// "Tags", "liburan" or "liburan +1".
    pub(super) fn update_tag_button(&self) {
        let view = query::tag_view(&self.br.search_entry.text());
        let label = match view.tags.as_slice() {
            [] => "Tags".to_string(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} +{}", rest.len()),
        };
        self.br.tag_pick.button.set_label(&label);
        self.br.tag_pick.button.set_sensitive(!self.state.borrow().tag_list.is_empty());
    }

    /// Lists every tag, ticked as the query says.
    pub(super) fn fill_tag_pick(self: &Rc<Self>) {
        let tp = &self.br.tag_pick;
        let view = query::tag_view(&self.br.search_entry.text());
        // A rule the query says is the one the next tags are joined by.
        if let Some(r) = view.rule {
            let any = r == Rule::Any;
            let mut st = self.state.borrow_mut();
            if st.config.tag_rule_any != any {
                st.config.tag_rule_any = any;
                st.config.save();
            }
        }
        tp.filling.set(true);
        tp.rule.set_active_name(Some(if self.tag_rule(&view) == Rule::Any { "any" } else { "all" }));
        let ticked = |name: &str| view.tags.iter().any(|t| t.to_lowercase() == name.to_lowercase());
        tp.list.remove_all();
        let mut rows = Vec::new();
        let tags = self.state.borrow().tag_list.clone();
        for t in &tags {
            let check = gtk::CheckButton::builder().active(ticked(&t.name)).build();
            let b = gtk::Box::builder().spacing(10).build();
            b.append(&check);
            b.append(&dot(&t.color));
            b.append(&gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            b.append(&gtk::Label::builder().label(super::sidebar::group_digits(t.count)).css_classes(["dim-label", "caption"]).build());
            let row = gtk::ListBoxRow::builder().child(&b).build();
            let weak = Rc::downgrade(self);
            let name = t.name.clone();
            check.connect_toggled(move |c| {
                if let Some(app) = weak.upgrade()
                    && !app.br.tag_pick.filling.get()
                {
                    app.tick_tag(&name, c.is_active());
                }
            });
            tp.list.append(&row);
            rows.push((row, check, t.name.clone()));
        }
        *tp.rows.borrow_mut() = rows;
        tp.list.set_sensitive(view.editable);
        tp.rule.set_sensitive(view.editable);
        tp.note.set_visible(!view.editable);
        self.filter_tag_pick();
        tp.filling.set(false);
    }

    /// Rows whose name holds the typed text; ticked ones always.
    fn filter_tag_pick(&self) {
        let tp = &self.br.tag_pick;
        let typed = tp.filter.text().to_lowercase();
        for (row, check, name) in tp.rows.borrow().iter() {
            row.set_visible(check.is_active() || name.to_lowercase().contains(&typed));
        }
    }

    /// Ticks or unticks one tag, and searches.
    pub(super) fn tick_tag(self: &Rc<Self>, name: &str, on: bool) {
        let text = self.br.search_entry.text().to_string();
        let view = query::tag_view(&text);
        if !view.editable {
            return;
        }
        let rule = self.tag_rule(&view);
        let mut tags: Vec<String> = view.tags.into_iter().filter(|t| t.to_lowercase() != name.to_lowercase()).collect();
        if on {
            tags.push(name.to_string());
        }
        self.search_for(&query::with_tags(&text, &tags, rule));
    }

    /// The rule switched: remembered, and the query rewritten if it has
    /// two tags or more.
    pub(super) fn set_tag_rule(self: &Rc<Self>, rule: Rule) {
        {
            let mut st = self.state.borrow_mut();
            st.config.tag_rule_any = rule == Rule::Any;
            st.config.save();
        }
        let text = self.br.search_entry.text().to_string();
        let view = query::tag_view(&text);
        if view.editable && view.tags.len() > 1 && view.rule != Some(rule) {
            self.search_for(&query::with_tags(&text, &view.tags, rule));
        }
    }

    /// Add to Search (Tags page): the tags join the query's tags under the
    /// rule.
    pub(super) fn add_tags_to_search(self: &Rc<Self>, names: &[String]) {
        let text = self.br.search_entry.text().to_string();
        let view = query::tag_view(&text);
        let query = if view.editable {
            let rule = self.tag_rule(&view);
            let mut tags = view.tags;
            for name in names {
                if !tags.iter().any(|t| t.to_lowercase() == name.to_lowercase()) {
                    tags.push(name.clone());
                }
            }
            query::with_tags(&text, &tags, rule)
        } else {
            let terms: Vec<String> = names.iter().map(|n| query::tag_term(n)).collect();
            format!("{} {}", text.trim(), terms.join(" ")).trim().to_string()
        };
        self.search_for(&query);
    }

    /// Puts `query` in the search field and searches at once.
    pub(super) fn search_for(self: &Rc<Self>, query: &str) {
        self.br.search_bar.set_search_mode(true);
        self.br.search_entry.set_text(query);
        self.br.search_entry.set_position(-1);
        self.run_search();
    }
}
