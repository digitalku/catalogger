//! The inspector: a pane on the right of the files showing the selection (or
//! the folder on screen) with its details, its tags, set right there, and its
//! identical copies.

use super::browser::Row;
use super::tags::dot;
use super::{App, Location, Mode};
use crate::db::{self, KIND_DIR, KIND_EXCLUDED, KIND_FILE, KIND_LINK, TAG_COLORS};
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// The note box's height: at first, and at most before it scrolls.
const NOTE_MIN: i32 = 72;
const NOTE_MAX: i32 = 3 * NOTE_MIN;
use std::time::Duration;

/// Copies listed by name; the rest are counted.
const COPIES_SHOWN: usize = 5;

pub struct Widgets {
    pub root: gtk::ScrolledWindow,
    preview: gtk::Image,
    name: gtk::Label,
    kind: gtk::Label,
    /// The stars under the name (`ratings.rs`), "Mixed" when the items differ.
    pub rating_box: gtk::Box,
    pub star_buttons: Vec<gtk::Button>,
    pub rating_mixed: gtk::Label,
    /// The entries the stars rate, and the rating they share.
    pub rating_ids: RefCell<Vec<i64>>,
    pub rating_now: Cell<Option<u8>>,
    details: adw::PreferencesGroup,
    size_row: adw::ActionRow,
    items_row: adw::ActionRow,
    modified_row: adw::ActionRow,
    location_row: adw::ActionRow,
    reveal_button: gtk::Button,
    disk_row: adw::ActionRow,
    /// Files: the app Open uses, or that it asks.
    opens_row: adw::ActionRow,
    excluded_row: adw::ActionRow,
    protected_row: adw::ActionRow,
    tags_group: adw::PreferencesGroup,
    tag_chips: adw::WrapBox,
    pub tag_entry: gtk::Entry,
    offers_label: gtk::Label,
    suggestions: adw::WrapBox,
    /// "Show All (30)" past the first offered tags, and whether it was used.
    offers_more: gtk::Button,
    offers_all: Cell<bool>,
    tags_note: gtk::Label,
    notes_group: adw::PreferencesGroup,
    pub note_view: gtk::TextView,
    note_card: gtk::ScrolledWindow,
    note_differ: gtk::Box,
    note_differ_label: gtk::Label,
    note_hint: gtk::Label,
    /// "Saved when you leave the note", while the text is not saved yet.
    note_pending: gtk::Label,
    /// The entries the note being edited belongs to, and its text as last
    /// loaded or saved.
    note_ids: RefCell<Vec<i64>>,
    note_saved: RefCell<String>,
    note_loading: Cell<bool>,
    /// Where it came from (`sources.rs`).
    pub source: super::sources::Widgets,
    copies_group: adw::PreferencesGroup,
    copies_list: gtk::ListBox,
    pending: RefCell<Option<glib::SourceId>>,
    /// The entry ids the tags are set on: the selection, or the folder.
    pub target: RefCell<Vec<i64>>,
}

fn row(title: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).css_classes(["property"]).subtitle_selectable(true).build()
}

/// Tags side by side, each as wide as its name, wrapping like words.
fn flow() -> adw::WrapBox {
    adw::WrapBox::builder().child_spacing(8).line_spacing(8).build()
}

/// Empties a wrap box (`remove_all` needs libadwaita 1.8).
fn clear(b: &adw::WrapBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// Offered tags shown before "Show All".
const OFFERS_SHOWN: usize = 12;

pub fn build() -> Widgets {
    let preview = gtk::Image::builder().pixel_size(128).css_classes(["inspector-preview"]).margin_top(6).build();
    let name = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .selectable(true)
        .css_classes(["title-4"])
        .build();
    let kind = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build();
    let head = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    head.append(&preview);
    head.append(&name);
    head.append(&kind);
    let rating_box = gtk::Box::builder().spacing(0).halign(gtk::Align::Center).css_classes(["rating-row"]).build();
    let star_buttons: Vec<gtk::Button> = (1..=5)
        .map(|_| gtk::Button::builder().icon_name("non-starred-symbolic").css_classes(["flat", "circular", "star"]).build())
        .collect();
    for b in &star_buttons {
        rating_box.append(b);
    }
    let rating_mixed = gtk::Label::builder().label("Mixed").css_classes(["dim-label", "caption"]).margin_start(6).visible(false).build();
    rating_box.append(&rating_mixed);
    head.append(&rating_box);

    let details = adw::PreferencesGroup::new();
    let size_row = row("Size");
    let items_row = row("Contains");
    let modified_row = row("Modified");
    let location_row = row("Folder");
    let reveal_button = gtk::Button::builder()
        .icon_name("folder-open-symbolic")
        .tooltip_text("Show in Folder")
        .action_name("win.reveal")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    location_row.add_suffix(&reveal_button);
    // The full path of what is shown (the open folder when nothing is selected).
    location_row.add_suffix(
        &gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text("Copy Path (Ctrl+Shift+C)")
            .action_name("win.copy-path")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build(),
    );
    let disk_row = row("Location");
    let opens_row = row("Open");
    let excluded_row = row("Not Indexed");
    let protected_row = row("Protected");
    for r in [&size_row, &items_row, &modified_row, &location_row, &disk_row, &opens_row, &excluded_row, &protected_row] {
        details.add(r);
    }

    let tags_group = adw::PreferencesGroup::builder().title("Tags").build();
    let tag_chips = flow();
    let tag_entry = gtk::Entry::builder().placeholder_text("Add a tag").secondary_icon_name("list-add-symbolic").build();
    tag_entry.set_secondary_icon_tooltip_text(Some("Add (Enter)"));
    let offers_label = gtk::Label::builder().label("Add").xalign(0.0).css_classes(["dim-label", "caption"]).build();
    let suggestions = flow();
    let offers_more = gtk::Button::builder().css_classes(["flat", "tag-offer"]).halign(gtk::Align::Start).visible(false).build();
    let tags_note = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    let tbox = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).build();
    tbox.append(&tag_chips);
    tbox.append(&tag_entry);
    tbox.append(&offers_label);
    tbox.append(&suggestions);
    tbox.append(&offers_more);
    tbox.append(&tags_note);
    tags_group.add(&tbox);

    let notes_group = adw::PreferencesGroup::builder().title("Notes").build();
    let note_view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(10)
        .right_margin(10)
        .accepts_tab(false)
        .css_classes(["note-view"])
        .build();
    let note_card = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        // Small, growing with the note up to three times that before it
        // scrolls (the owner, 2026-12-16): `fit_note`.
        .min_content_height(NOTE_MIN)
        .max_content_height(NOTE_MAX)
        .child(&note_view)
        .css_classes(["card", "note-card"])
        .build();
    let note_differ_label = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    let note_differ = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
    note_differ.append(&note_differ_label);
    note_differ.append(
        &gtk::Button::builder().label("Replace for All…").action_name("win.note-replace-all").halign(gtk::Align::Start).build(),
    );
    let note_hint = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    let note_pending = gtk::Label::builder().wrap(true).xalign(0.0).visible(false).css_classes(["dim-label", "caption"]).build();
    let nbox = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
    nbox.append(&note_card);
    nbox.append(&note_pending);
    nbox.append(&note_differ);
    nbox.append(&note_hint);
    notes_group.add(&nbox);

    let copies_group = adw::PreferencesGroup::builder().title("Identical Copies").build();
    copies_group.set_header_suffix(Some(
        &gtk::Button::builder().label("Review…").action_name("win.show-copies").valign(gtk::Align::Center).css_classes(["flat"]).build(),
    ));
    let copies_list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    copies_group.add(&copies_list);

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&head);
    body.append(&details);
    // The other copies right after the details, before tags (the owner's
    // choice, 2026-12-16).
    body.append(&copies_group);
    body.append(&tags_group);
    body.append(&notes_group);
    let source = super::sources::build();
    body.append(&source.group);
    let root = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&body).css_classes(["inspector"]).build();

    Widgets {
        root,
        preview,
        name,
        kind,
        details,
        size_row,
        items_row,
        modified_row,
        rating_box,
        star_buttons,
        rating_mixed,
        rating_ids: RefCell::new(Vec::new()),
        rating_now: Cell::new(None),
        location_row,
        reveal_button,
        disk_row,
        opens_row,
        excluded_row,
        protected_row,
        tags_group,
        tag_chips,
        tag_entry,
        offers_label,
        suggestions,
        offers_more,
        offers_all: Cell::new(false),
        tags_note,
        notes_group,
        note_view,
        note_card,
        note_differ,
        note_differ_label,
        note_hint,
        note_pending,
        note_ids: RefCell::new(Vec::new()),
        note_saved: RefCell::new(String::new()),
        note_loading: Cell::new(false),
        source,
        copies_group,
        copies_list,
        pending: RefCell::new(None),
        target: RefCell::new(Vec::new()),
    }
}

fn kind_text(row: &Row) -> String {
    match row.kind {
        KIND_DIR => "Folder".into(),
        KIND_EXCLUDED => "Folder, not indexed".into(),
        KIND_LINK => "Link".into(),
        db::KIND_CATALOG => "Catalogger catalog".into(),
        _ => {
            let (ct, _) = gio::content_type_guess(Some(&row.name), None);
            gio::content_type_get_description(&ct).to_string()
        }
    }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", super::sidebar::group_digits(n)) }
}

fn set_row(r: &adw::ActionRow, text: Option<String>) {
    match text.filter(|t| !t.is_empty()) {
        Some(t) => {
            r.set_subtitle(&glib::markup_escape_text(&t));
            r.set_visible(true);
        }
        None => r.set_visible(false),
    }
}

impl App {
    pub(super) fn setup_inspector(self: &Rc<Self>) {
        let shown = gio::SimpleAction::new_stateful("inspector", None, &self.br.inspector_split.shows_sidebar().to_variant());
        let weak = Rc::downgrade(self);
        shown.connect_activate(move |_, _| {
            let Some(app) = weak.upgrade() else { return };
            if app.br.inspector_split.shows_sidebar() {
                app.br.inspector_split.set_show_sidebar(false);
            } else {
                app.show_inspector();
            }
        });
        self.window.add_action(&shown);
        let weak = Rc::downgrade(self);
        self.br.inspector_split.connect_show_sidebar_notify(move |s| {
            let Some(app) = weak.upgrade() else { return };
            let on = s.shows_sidebar();
            if let Some(a) = app.window.lookup_action("inspector").and_downcast::<gio::SimpleAction>() {
                a.set_state(&on.to_variant());
            }
            {
                let mut st = app.state.borrow_mut();
                // Hidden by the Tags page: the owner's choice stays as it was.
                if !st.inspector_away && st.config.inspector != on {
                    st.config.inspector = on;
                    st.config.save();
                }
            }
            if !on {
                app.save_note();
                app.save_source();
            }
        });

        let weak = Rc::downgrade(self);
        self.insp.tag_entry.connect_activate(move |e| {
            if let Some(app) = weak.upgrade() {
                app.add_typed_tag(&e.text());
            }
        });
        let weak = Rc::downgrade(self);
        self.insp.tag_entry.connect_icon_release(move |e, _| {
            if let Some(app) = weak.upgrade() {
                app.add_typed_tag(&e.text());
            }
        });
        // Typing narrows the tags offered below.
        let weak = Rc::downgrade(self);
        self.insp.tag_entry.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.filter_offers();
            }
        });
        let weak = Rc::downgrade(self);
        self.insp.offers_more.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.insp.offers_all.set(true);
                app.filter_offers();
            }
        });
        // Escape goes back to the files.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            app.insp.tag_entry.set_text("");
            if app.state.borrow().shows_list() {
                app.br.list.grab_focus();
            } else {
                app.br.grid.grab_focus();
            }
            glib::Propagation::Stop
        });
        self.insp.tag_entry.add_controller(keys);

        // Notes are saved when the note is left (focus elsewhere, Escape,
        // Ctrl+Enter, another selection), never while typing: with several
        // items selected a half-typed note would go on all of them.
        let weak = Rc::downgrade(self);
        self.insp.note_view.buffer().connect_changed(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if !app.insp.note_loading.get() {
                app.show_note_pending();
            }
            app.fit_note_soon();
        });
        let weak = Rc::downgrade(self);
        self.insp.note_view.connect_map(move |_| {
            if let Some(app) = weak.upgrade() {
                app.fit_note_soon();
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save_note();
            }
        });
        self.insp.note_view.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            let ctrl_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) && state.contains(gdk::ModifierType::CONTROL_MASK);
            if key != gdk::Key::Escape && !ctrl_enter {
                return glib::Propagation::Proceed;
            }
            app.save_note();
            if app.state.borrow().shows_list() {
                app.br.list.grab_focus();
            } else {
                app.br.grid.grab_focus();
            }
            glib::Propagation::Stop
        });
        self.insp.note_view.add_controller(keys);
        let replace = gio::SimpleAction::new("note-replace-all", None);
        let weak = Rc::downgrade(self);
        replace.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.confirm_replace_notes();
            }
        });
        self.window.add_action(&replace);
        self.setup_sources();
    }

    /// Sizes the note box to its text, between `NOTE_MIN` and `NOTE_MAX`,
    /// once the text view has laid out the change.
    fn fit_note_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(app) = weak.upgrade() else { return };
            let view = &app.insp.note_view;
            if view.width() <= 0 {
                return;
            }
            let (y, h) = view.line_yrange(&view.buffer().end_iter());
            let need = y + h + view.top_margin() + view.bottom_margin();
            app.insp.note_card.set_min_content_height(need.clamp(NOTE_MIN, NOTE_MAX));
        });
    }

    /// Shows a note for editing, as the note of `ids`.
    fn load_note(&self, ids: Vec<i64>, text: &str) {
        let w = &self.insp;
        w.note_loading.set(true);
        w.note_view.buffer().set_text(text);
        w.note_loading.set(false);
        *w.note_ids.borrow_mut() = ids;
        *w.note_saved.borrow_mut() = text.to_string();
        w.note_pending.set_visible(false);
    }

    fn note_text(&self) -> String {
        let buffer = self.insp.note_view.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
    }

    /// Under the note while what is typed is not saved yet.
    fn show_note_pending(&self) {
        let w = &self.insp;
        let n = w.note_ids.borrow().len();
        let changed = n > 0 && self.note_text() != *w.note_saved.borrow();
        w.note_pending.set_visible(changed);
        w.note_pending.set_text(&if n > 1 {
            format!("Goes on all {} items when you leave the note", super::sidebar::group_digits(n as i64))
        } else {
            "Saved when you leave the note".to_string()
        });
    }

    /// Saves the note being edited, if it changed, on the items it was
    /// written for. On several items a toast offers Undo.
    pub fn save_note(self: &Rc<Self>) {
        let ids = self.insp.note_ids.borrow().clone();
        let text = self.note_text();
        if ids.is_empty() || text == *self.insp.note_saved.borrow() {
            return;
        }
        let r = self.state.borrow().catalog.as_ref().map(|c| {
            let before = if ids.len() > 1 { db::notes_of(&c.conn, &ids)? } else { Default::default() };
            db::set_note(&c.conn, &ids, &text).map(|_| before)
        });
        let before = match r {
            Some(Ok(b)) => b,
            Some(Err(e)) => {
                self.toast(&format!("Could not save the note: {e}"));
                return;
            }
            None => return,
        };
        *self.insp.note_saved.borrow_mut() = text.clone();
        self.insp.note_pending.set_visible(false);
        self.redraw_rows(&ids);
        if ids.len() > 1 {
            let what = if text.trim().is_empty() { "Note removed from" } else { "Note saved on" };
            let t = adw::Toast::builder()
                .title(format!("{what} {} items", super::sidebar::group_digits(ids.len() as i64)))
                .button_label("Undo")
                .priority(adw::ToastPriority::High)
                .timeout(8)
                .build();
            let weak = Rc::downgrade(self);
            t.connect_button_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.undo_note(&ids, &before);
                }
            });
            self.toasts.add_toast(t);
        }
    }

    /// Puts back each item's note as it was before a note went on all of them.
    fn undo_note(self: &Rc<Self>, ids: &[i64], before: &HashMap<i64, String>) {
        let r = self.state.borrow().catalog.as_ref().map(|c| {
            ids.iter().try_for_each(|id| db::set_note(&c.conn, &[*id], before.get(id).map(String::as_str).unwrap_or("")))
        });
        if let Some(Err(e)) = r {
            self.toast(&format!("Could not put the notes back: {e}"));
        }
        // The inspector shows the notes as they are now.
        self.insp.note_ids.borrow_mut().clear();
        self.redraw_rows(ids);
        self.fill_inspector();
    }

    /// Forgets the note being edited (after saving it), before the catalog
    /// it belongs to closes.
    pub fn drop_note(self: &Rc<Self>) {
        self.save_note();
        self.insp.note_ids.borrow_mut().clear();
    }

    fn inspect_notes(&self, rows: &[Row]) {
        let w = &self.insp;
        w.notes_group.set_visible(true);
        let indexed = rows.iter().all(|r| r.id.is_some());
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
        // While typing, the same items keep what is typed.
        if indexed && *w.note_ids.borrow() == ids && w.note_view.has_focus() {
            return;
        }
        w.note_card.set_visible(false);
        w.note_differ.set_visible(false);
        w.note_hint.set_visible(false);
        if !indexed {
            w.note_ids.borrow_mut().clear();
            w.note_hint.set_visible(true);
            w.note_hint.set_text("Notes need the item in the catalog, and a folder that is not indexed is not in it.");
            return;
        }
        let first = rows[0].note.as_deref();
        if rows.iter().all(|r| r.note.as_deref() == first) {
            self.load_note(ids, first.unwrap_or_default());
            w.note_card.set_visible(true);
            if rows.len() > 1 {
                w.note_hint.set_visible(true);
                w.note_hint.set_text(if first.is_some() { "The same note is on all of them." } else { "A note written here goes on all of them." });
            }
        } else {
            w.note_ids.borrow_mut().clear();
            let with = rows.iter().filter(|r| r.note.is_some()).count();
            w.note_differ_label.set_text(&format!("{with} of {} have notes, and they differ.", rows.len()));
            w.note_differ.set_visible(true);
        }
    }

    /// Several items with different notes: one note for all, once asked.
    fn confirm_replace_notes(self: &Rc<Self>) {
        let ids = self.insp.target.borrow().clone();
        if ids.is_empty() {
            return;
        }
        self.confirm(
            "Replace Their Notes?",
            &format!("The note written next replaces the notes of all {} items. Their notes now differ.", ids.len()),
            "Replace",
            move |app| {
                let w = &app.insp;
                // Saved when the note is left; left empty, nothing changes.
                app.load_note(ids.clone(), "");
                w.note_differ.set_visible(false);
                w.note_card.set_visible(true);
                w.note_view.grab_focus();
            },
        );
    }

    /// Shows the inspector, filled, with the tag field focused.
    pub fn show_inspector(self: &Rc<Self>) {
        self.br.inspector_split.set_show_sidebar(true);
        self.fill_inspector();
        if WidgetExt::is_visible(&self.insp.tag_entry) && self.insp.tag_entry.is_sensitive() {
            self.insp.tag_entry.grab_focus();
        }
    }

    /// Fills the inspector once things settle (a rubber band selection
    /// changes it many times in a row).
    pub fn refresh_inspector(self: &Rc<Self>) {
        if !self.br.inspector_split.shows_sidebar() {
            return;
        }
        if let Some(id) = self.insp.pending.borrow_mut().take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(80), move || {
            if let Some(app) = weak.upgrade() {
                app.insp.pending.borrow_mut().take();
                app.fill_inspector();
            }
        });
        *self.insp.pending.borrow_mut() = Some(id);
    }

    /// The folder on screen as a row: from the catalog when it is indexed.
    fn folder_row(&self, volume_id: i64, rel: &str) -> Row {
        let entry = self.state.borrow().catalog.as_ref().and_then(|c| db::entry_by_path(&c.conn, volume_id, rel).ok().flatten());
        let mut row = match entry {
            Some(e) => Row::from_entry(e),
            None => Row {
                id: None,
                volume_id,
                name: rel.rsplit('/').next().unwrap_or_default().to_string(),
                rel: rel.to_string(),
                kind: KIND_DIR,
                size: 0,
                mtime: None,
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
            },
        };
        if rel.is_empty()
            && let Some(v) = self.volume(volume_id)
        {
            row.name = v.vol.name;
        }
        if row.kind == KIND_EXCLUDED
            && let Some(cat) = &self.state.borrow().catalog
        {
            row.exclude_reason = Some(super::browser::ExcludeRules::load(&cat.conn, volume_id).reason(&row.name, rel));
        }
        self.fill_row_tags(std::slice::from_mut(&mut row));
        row
    }

    pub fn fill_inspector(self: &Rc<Self>) {
        if !self.br.inspector_split.shows_sidebar() {
            return;
        }
        // A note or source being typed belongs to what was shown until now.
        self.save_note();
        self.save_source();
        let mut rows = self.selected_rows();
        if rows.is_empty() {
            let (mode, loc) = {
                let st = self.state.borrow();
                (st.mode, st.location.clone())
            };
            match (mode, loc) {
                (Mode::Browse, Location::Folder { volume_id, rel }) => rows.push(self.folder_row(volume_id, &rel)),
                (Mode::Search, _) => {
                    let n = self.br.store.n_items() as i64;
                    return self.inspect_nothing("system-search-symbolic", "Search Results", &plural(n, "item found", "items found"));
                }
                _ => return self.inspect_nothing("edit-select-all-symbolic", "Nothing Selected", ""),
            }
        }
        let w = &self.insp;
        if let [one] = rows.as_slice() {
            match self.thumb_for(one) {
                Some(t) => w.preview.set_paintable(Some(&t)),
                None => w.preview.set_from_gicon(&one.icon()),
            }
            w.name.set_text(&one.name);
            // Why it looks that way.
            w.kind.set_text(&if one.custom_thumb { format!("{} · Custom thumbnail", kind_text(one)) } else { kind_text(one) });
            self.inspect_details(one);
        } else {
            w.preview.set_icon_name(Some("edit-select-all-symbolic"));
            w.name.set_text(&plural(rows.len() as i64, "item", "items"));
            let dirs = rows.iter().filter(|r| r.is_dir()).count() as i64;
            let files = rows.len() as i64 - dirs;
            w.kind.set_text(&match (files, dirs) {
                (_, 0) => plural(files, "file", "files"),
                (0, _) => plural(dirs, "folder", "folders"),
                _ => format!("{}, {}", plural(files, "file", "files"), plural(dirs, "folder", "folders")),
            });
            let bytes: i64 = rows.iter().filter(|r| r.kind == KIND_FILE || (r.kind == KIND_DIR && r.id.is_some())).map(|r| r.size.max(0)).sum();
            set_row(&w.size_row, Some(glib::format_size(bytes as u64).to_string()));
            for r in [&w.items_row, &w.modified_row, &w.location_row, &w.disk_row, &w.opens_row, &w.excluded_row, &w.protected_row] {
                r.set_visible(false);
            }
            let same: Option<i64> = rows.first().map(|r| r.volume_id).filter(|v| rows.iter().all(|r| r.volume_id == *v));
            if let Some(v) = same.and_then(|v| self.volume(v)) {
                set_row(&w.disk_row, Some(disk_text(&v)));
            }
        }
        w.details.set_visible(true);
        self.inspect_rating(&rows);
        self.inspect_tags(&rows);
        self.inspect_notes(&rows);
        self.inspect_source(&rows);
        self.inspect_copies(&rows);
    }

    fn inspect_nothing(&self, icon: &str, title: &str, text: &str) {
        let w = &self.insp;
        w.preview.set_icon_name(Some(icon));
        w.name.set_text(title);
        w.kind.set_text(text);
        w.details.set_visible(false);
        w.rating_box.set_visible(false);
        w.rating_ids.borrow_mut().clear();
        w.tags_group.set_visible(false);
        w.notes_group.set_visible(false);
        w.note_ids.borrow_mut().clear();
        self.hide_source();
        w.copies_group.set_visible(false);
        w.target.borrow_mut().clear();
    }

    fn inspect_details(&self, row: &Row) {
        let w = &self.insp;
        let size = match row.kind {
            KIND_FILE => Some(glib::format_size(row.size.max(0) as u64).to_string()),
            KIND_DIR if row.id.is_some() => Some(format!("{} indexed", glib::format_size(row.size.max(0) as u64))),
            _ => None,
        };
        set_row(&w.size_row, size);
        let items = (row.kind == KIND_DIR && row.id.is_some())
            .then(|| self.state.borrow().catalog.as_ref().and_then(|c| db::count_below(&c.conn, row.volume_id, &row.rel).ok()))
            .flatten()
            .map(|n| plural(n, "item", "items"));
        set_row(&w.items_row, items);
        let modified = row
            .mtime
            .and_then(|t| glib::DateTime::from_unix_local(t).ok())
            .and_then(|d| d.format("%-d %B %Y, %H:%M").ok())
            .map(|s| s.to_string());
        set_row(&w.modified_row, modified);
        let vol = self.volume(row.volume_id);
        let location = (!row.rel.is_empty()).then(|| {
            let parent = ops::parent_rel(&row.rel);
            let disk = vol.as_ref().map(|v| v.vol.name.clone()).unwrap_or_default();
            if parent.is_empty() { disk } else { format!("{disk} › {}", parent.replace('/', " › ")) }
        });
        set_row(&w.location_row, location);
        w.reveal_button.set_visible(self.long_list() && !self.selected_rows().is_empty());
        set_row(&w.disk_row, vol.as_ref().map(disk_text));
        set_row(&w.opens_row, (row.kind == KIND_FILE).then(|| self.opens_with_text(&row.name)));
        set_row(&w.excluded_row, row.exclude_reason.clone().map(|r| r.trim_start_matches("Not indexed: ").to_string()));
        set_row(
            &w.protected_row,
            row.is_catalog().then(|| {
                "Catalogger does not open, rename, move, copy or delete catalog folders, nor index what is inside. Open it with Open Catalog.".to_string()
            }),
        );
    }

    fn inspect_tags(self: &Rc<Self>, rows: &[Row]) {
        let w = &self.insp;
        w.tags_group.set_visible(true);
        clear(&w.tag_chips);
        clear(&w.suggestions);
        let indexed = rows.iter().all(|r| r.id.is_some());
        *w.target.borrow_mut() = if indexed { rows.iter().filter_map(|r| r.id).collect() } else { Vec::new() };
        w.tag_entry.set_visible(indexed);
        w.tags_note.set_visible(!indexed);
        if !indexed {
            w.tag_chips.set_visible(false);
            w.suggestions.set_visible(false);
            w.tags_note.set_text(if rows.len() == 1 {
                "Tags need the item in the catalog, and this one is in a folder that is not indexed."
            } else {
                "Tags need the items in the catalog, and some of these are in a folder that is not indexed."
            });
            return;
        }
        let n = rows.len();
        let mut count: HashMap<i64, usize> = HashMap::new();
        for r in rows {
            for t in &r.tags {
                *count.entry(*t).or_default() += 1;
            }
        }
        let tags = self.state.borrow().tag_list.clone();
        let (mut on, mut offered) = (0, 0);
        for t in &tags {
            match count.get(&t.id).copied().unwrap_or(0) {
                0 => {
                    w.suggestions.append(&self.tag_button(t));
                    offered += 1;
                }
                c => {
                    w.tag_chips.append(&self.tag_chip(t, (c < n).then_some((c, n))));
                    on += 1;
                }
            }
        }
        w.tag_chips.set_visible(on > 0);
        w.suggestions.set_visible(offered > 0);
        w.offers_label.set_visible(offered > 0);
        self.filter_offers();
        // libadwaita 1.9's wrap box keeps its old height when its tags change
        // while it is shown: what follows is drawn over the new lines, and
        // with its spacing set it can abort the app (`box_allocate:
        // extra_space >= 0`). Measuring it again avoids both.
        w.tag_chips.queue_resize();
        w.suggestions.queue_resize();
        if tags.is_empty() {
            w.tags_note.set_visible(true);
            w.tags_note.set_text("Type a name and press Enter to make the first tag.");
        }
    }

    /// Shows the offered tags whose name has what is typed; with nothing
    /// typed, the first few and "Show All (N)" for the rest.
    fn filter_offers(&self) {
        let w = &self.insp;
        let typed = w.tag_entry.text().trim().to_lowercase();
        let mut matching = 0;
        let mut child = w.suggestions.first_child();
        while let Some(c) = child {
            let fits = typed.is_empty() || c.widget_name().to_lowercase().contains(&typed);
            c.set_visible(fits && (!typed.is_empty() || w.offers_all.get() || matching < OFFERS_SHOWN));
            matching += usize::from(fits);
            child = c.next_sibling();
        }
        let hidden = typed.is_empty() && !w.offers_all.get() && matching > OFFERS_SHOWN;
        w.offers_more.set_visible(hidden);
        w.offers_more.set_label(&format!("Show All ({matching})"));
    }

    /// A tag that is on the items: × takes it off; on only some of them
    /// (`part`), + puts it on the rest.
    fn tag_chip(self: &Rc<Self>, t: &db::Tag, part: Option<(usize, usize)>) -> gtk::Widget {
        let b = gtk::Box::builder().spacing(6).css_classes(["tag-chip"]).build();
        b.append(&dot(&t.color));
        let label = match part {
            Some((c, n)) => format!("{} · {c} of {n}", t.name),
            None => t.name.clone(),
        };
        b.append(&gtk::Label::builder().label(&label).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).build());
        if part.is_some() {
            b.add_css_class("partial");
            b.set_tooltip_text(Some(&format!("“{}” is on some of the selected items", t.name)));
            b.append(&self.tag_action_button(t.id, true, "list-add-symbolic", "Put on All"));
        }
        b.append(&self.tag_action_button(t.id, false, "window-close-symbolic", if part.is_some() { "Take off All" } else { "Take Off" }));
        b.upcast()
    }

    fn tag_action_button(self: &Rc<Self>, id: i64, on: bool, icon: &str, tip: &str) -> gtk::Button {
        let button = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat", "circular", "tag-chip-button"]).build();
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.apply_tag(id, on);
            }
        });
        button
    }

    /// A tag the items don't have, offered with a click.
    fn tag_button(self: &Rc<Self>, t: &db::Tag) -> gtk::Widget {
        let b = gtk::Box::builder().spacing(6).build();
        b.append(&dot(&t.color));
        b.append(&gtk::Label::builder().label(&t.name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).build());
        let button = gtk::Button::builder().child(&b).css_classes(["tag-offer"]).tooltip_text(format!("Add “{}”", t.name)).build();
        button.set_widget_name(&t.name);
        let (weak, id) = (Rc::downgrade(self), t.id);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.apply_tag(id, true);
            }
        });
        button.upcast()
    }

    /// Fills the inspector now if the selection changed meanwhile, so tags
    /// go on what is selected, not on what was.
    fn flush_inspector(self: &Rc<Self>) {
        let pending = self.insp.pending.borrow_mut().take();
        if let Some(id) = pending {
            id.remove();
            self.fill_inspector();
        }
    }

    /// Puts a tag on what the inspector shows, or takes it off.
    pub fn apply_tag(self: &Rc<Self>, tag: i64, on: bool) {
        self.flush_inspector();
        let ids = self.insp.target.borrow().clone();
        if ids.is_empty() {
            return;
        }
        let r = self.state.borrow().catalog.as_ref().map(|c| db::set_tag(&c.conn, &ids, tag, on));
        if let Some(Err(e)) = r {
            self.toast(&format!("Could not change the tags: {e}"));
            return;
        }
        self.tags_set();
    }

    /// The tag field: an existing tag by name (case ignored), or a new one.
    fn add_typed_tag(self: &Rc<Self>, text: &str) {
        self.flush_inspector();
        let name = text.trim();
        let ids = self.insp.target.borrow().clone();
        if name.is_empty() || ids.is_empty() {
            return;
        }
        let r = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            let color = TAG_COLORS[st.tag_list.len() % TAG_COLORS.len()];
            db::create_tag(&cat.conn, name, color).and_then(|t| db::set_tag(&cat.conn, &ids, t, true))
        };
        if let Err(e) = r {
            self.toast(&format!("Could not make the tag: {e}"));
            return;
        }
        self.insp.tag_entry.set_text("");
        self.tags_set();
    }

    /// After tags were set: the dots, the sidebar's counts and the pane.
    fn tags_set(self: &Rc<Self>) {
        self.refresh_tags();
        self.redraw_selected_tags();
        self.fill_inspector();
    }

    fn inspect_copies(&self, rows: &[Row]) {
        let w = &self.insp;
        w.copies_list.remove_all();
        let set = match rows {
            [one] if one.dupes => one.id.and_then(|id| {
                let st = self.state.borrow();
                let conn = &st.catalog.as_ref()?.conn;
                let hash = db::dupe_hash_of(conn, id)?;
                let set = db::dupe_sets(conn, Some(&hash)).ok()?.into_iter().next()?;
                Some(set.copies.into_iter().filter(|e| e.id != id).collect::<Vec<_>>())
            }),
            _ => None,
        };
        let Some(copies) = set.filter(|c| !c.is_empty()) else {
            w.copies_group.set_visible(false);
            return;
        };
        w.copies_group.set_visible(true);
        w.copies_group.set_description(Some(&plural(copies.len() as i64, "other copy in the catalog", "other copies in the catalog")));
        for e in copies.iter().take(COPIES_SHOWN) {
            let vol = self.volume(e.volume_id);
            let parent = ops::parent_rel(&e.path);
            let disk = vol.as_ref().map(|v| v.vol.name.clone()).unwrap_or_default();
            let mut place = if parent.is_empty() { disk } else { format!("{disk} › {}", parent.replace('/', " › ")) };
            if vol.is_some_and(|v| v.root.is_none()) {
                place.push_str(" (not attached)");
            }
            let r = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&e.name))
                .subtitle(glib::markup_escape_text(&place))
                .title_lines(1)
                .subtitle_lines(2)
                .build();
            w.copies_list.append(&r);
        }
        if copies.len() > COPIES_SHOWN {
            let more = adw::ActionRow::builder().title(format!("And {} more", copies.len() - COPIES_SHOWN)).css_classes(["dim-label"]).build();
            w.copies_list.append(&more);
        }
    }
}

fn disk_text(v: &super::VolumeState) -> String {
    match &v.root {
        Some(root) => format!("{}, attached at {}", v.vol.name, root.display()),
        None => format!("{}, not attached", v.vol.name),
    }
}
