//! The search bar's Tags button: tick several tags and join them by a rule,
//! **All** (`tag:a tag:b`) or **Any** (`(tag:a OR tag:b)`), as Roost's
//! filter bar. It is a view of the query: the ticks and the rule are read
//! back from the search field (`query::tag_view`), and a click rewrites only
//! the tag part of it (`query::with_tags`). The rule is remembered on this
//! machine for when fewer than two tags say it.
//!
//! With the search on This Location or This Folder, it lists only the tags
//! found there, with their counts there (`db::tag_counts_within`, read on a
//! worker each time the menu opens; the last answer shows at once).

use super::{App, Location};
use crate::db;
use super::tags::dot;
use crate::query::{self, Rule, TagView};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What the counts are for: a disk, a folder of it ("" for the whole
/// disk), and whether hidden items are left out.
type Scope = (i64, String, bool);

pub struct Widgets {
    pub button: gtk::MenuButton,
    pub popover: gtk::Popover,
    pub rule: adw::ToggleGroup,
    pub filter: gtk::SearchEntry,
    pub list: gtk::ListBox,
    /// "Edit this search in the field", when the tags cannot be shown.
    pub note: gtk::Label,
    /// What the counts are for ("In “testing”"), and "No tags in this
    /// folder" when there are none there.
    pub scope_note: gtk::Label,
    pub empty: gtk::Label,
    /// The counts last read for a scope, and the read on its way.
    scoped: RefCell<Option<(Scope, HashMap<i64, i64>)>>,
    seq: Cell<u64>,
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
    let scope_note = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).visible(false).css_classes(["dim-label", "caption"]).margin_start(6).margin_end(6).build();
    let empty = gtk::Label::builder().wrap(true).visible(false).css_classes(["dim-label"]).margin_top(12).margin_bottom(12).build();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(6).margin_bottom(6).build();
    body.append(&filter);
    body.append(&head);
    body.append(&scope_note);
    body.append(&note);
    body.append(&empty);
    body.append(&gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(360).hscrollbar_policy(gtk::PolicyType::Never).build());
    let popover = gtk::Popover::builder().child(&body).width_request(280).build();
    let button = gtk::MenuButton::builder().label("Tags").popover(&popover).tooltip_text("Search by tags: Any or All").build();
    Widgets {
        button,
        popover,
        rule,
        filter,
        list,
        note,
        scope_note,
        empty,
        scoped: RefCell::new(None),
        seq: Cell::new(0),
        rows: RefCell::new(Vec::new()),
        filling: Cell::new(false),
    }
}

impl App {
    pub(super) fn setup_tag_pick(self: &Rc<Self>) {
        let tp = &self.br.tag_pick;
        let weak = Rc::downgrade(self);
        tp.popover.connect_show(move |_| {
            if let Some(app) = weak.upgrade() {
                app.br.tag_pick.filter.set_text("");
                app.fill_tag_pick();
                app.read_tag_scope();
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
        // This Location or This Folder: the tags there and their counts there,
        // once read (until then, the catalog's).
        let scope = self.tag_scope();
        let counts: Option<HashMap<i64, i64>> = scope.as_ref().and_then(|s| tp.scoped.borrow().as_ref().filter(|(k, _)| k == s).map(|(_, m)| m.clone()));
        tp.scope_note.set_visible(scope.is_some());
        if let Some((v, folder, _)) = &scope {
            let name = if folder.is_empty() { self.volume(*v).map(|v| v.vol.name).unwrap_or_default() } else { folder.rsplit('/').next().unwrap_or(folder).to_string() };
            tp.scope_note.set_label(&format!("In “{name}”"));
        }
        tp.list.remove_all();
        let mut rows = Vec::new();
        let tags = self.state.borrow().tag_list.clone();
        for t in &tags {
            let count = match &counts {
                Some(m) => m.get(&t.id).copied().unwrap_or(0),
                None => t.count,
            };
            // A ticked tag stays, so it can be unticked.
            if count == 0 && counts.is_some() && !ticked(&t.name) {
                continue;
            }
            let check = gtk::CheckButton::builder().active(ticked(&t.name)).build();
            let b = gtk::Box::builder().spacing(10).build();
            b.append(&check);
            b.append(&dot(&t.color));
            b.append(&gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            b.append(&gtk::Label::builder().label(super::sidebar::group_digits(count)).css_classes(["dim-label", "caption"]).build());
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
        let none_here = counts.is_some() && rows.is_empty();
        tp.empty.set_visible(none_here);
        tp.empty.set_label(if scope.as_ref().is_some_and(|s| s.1.is_empty()) { "No tags in this location" } else { "No tags in this folder" });
        tp.list.set_visible(!none_here);
        *tp.rows.borrow_mut() = rows;
        tp.list.set_sensitive(view.editable);
        tp.rule.set_sensitive(view.editable);
        tp.note.set_visible(!view.editable);
        self.filter_tag_pick();
        tp.filling.set(false);
    }

    /// The search's scope when it is not every disk: This Location (folder
    /// "") or This Folder, with hidden items left out as the search does.
    fn tag_scope(&self) -> Option<Scope> {
        let selected = self.br.search_scope.selected();
        let st = self.state.borrow();
        let hide = !st.config.show_hidden;
        match (selected, &st.location) {
            (1, Location::Folder { volume_id, .. }) => Some((*volume_id, String::new(), hide)),
            (2 | 3, Location::Folder { volume_id, rel }) => Some((*volume_id, rel.clone(), hide)),
            _ => None,
        }
    }

    /// Reads the counts of the tags in the search's scope on a worker, and
    /// lists them again if they differ from those shown.
    pub(super) fn read_tag_scope(self: &Rc<Self>) {
        let Some(scope) = self.tag_scope() else { return };
        let Some(conn) = self.state.borrow().catalog.as_ref().map(|c| c.reader.conn.clone()) else { return };
        let tp = &self.br.tag_pick;
        let seq = tp.seq.get() + 1;
        tp.seq.set(seq);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let s = scope.clone();
            let counts = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                db::tag_counts_within(&conn, s.0, &s.1, s.2).ok()
            })
            .await
            .ok()
            .flatten();
            let Some(app) = weak.upgrade() else { return };
            let tp = &app.br.tag_pick;
            // A later read, or one stopped (a search interrupts the reader).
            let Some(counts) = counts.filter(|_| tp.seq.get() == seq) else { return };
            let same = tp.scoped.borrow().as_ref().is_some_and(|(k, m)| k == &scope && m == &counts);
            *tp.scoped.borrow_mut() = Some((scope, counts));
            if !same && tp.popover.is_visible() {
                app.fill_tag_pick();
            }
        });
    }

    /// For the tests: the menu's rows with their counts, and its notes.
    pub(super) fn print_tag_rows(&self) {
        let tp = &self.br.tag_pick;
        let rows: Vec<String> = tp
            .rows
            .borrow()
            .iter()
            .map(|(row, _, name)| {
                let count = row.child().and_then(|b| b.last_child()).and_downcast::<gtk::Label>().map(|l| l.label().to_string()).unwrap_or_default();
                format!("{name} {count}")
            })
            .collect();
        let note = if tp.scope_note.is_visible() { tp.scope_note.label().to_string() } else { String::new() };
        let empty = if tp.empty.is_visible() { tp.empty.label().to_string() } else { String::new() };
        eprintln!("catalogger: tagrows {rows:?} scope {note:?} empty {empty:?}");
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
