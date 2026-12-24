//! Typing in the files finds among the items on screen (as Directory Opus
//! does): a small field at the bottom right, apart from the search. It jumps
//! to the first item whose name matches and leaves the rest where it is.
//! "On screen" is the list shown: a folder with its filters, its subfolder
//! contents, or search results. Of a long list the rows held are looked
//! through, and further pages (`paging.rs`) only while none matches.

use super::{App, Mode, paging};
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// The field goes this long after the last key.
const CLOSE_AFTER: Duration = Duration::from_secs(5);

pub struct Widgets {
    pub root: gtk::Box,
    entry: gtk::Entry,
    count: gtk::Label,
    /// The matches' positions in the store, best first, and which is selected.
    found: RefCell<Vec<u32>>,
    at: Cell<usize>,
    timer: RefCell<Option<glib::SourceId>>,
    /// What had the focus before, for when nothing is selected.
    before: glib::WeakRef<gtk::Widget>,
}

pub fn build() -> Widgets {
    let entry = gtk::Entry::builder().width_chars(18).placeholder_text("Find in this list").primary_icon_name("edit-find-symbolic").primary_icon_activatable(false).build();
    entry.update_property(&[gtk::accessible::Property::Label("Find in this list")]);
    let count = gtk::Label::builder().css_classes(["dim-label", "numeric"]).visible(false).build();
    let root = gtk::Box::builder()
        .spacing(8)
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .margin_end(18)
        .margin_bottom(12)
        .css_classes(["find-field"])
        .visible(false)
        .build();
    root.append(&entry);
    root.append(&count);
    Widgets { root, entry, count, found: RefCell::default(), at: Cell::new(0), timer: RefCell::default(), before: glib::WeakRef::new() }
}

/// The positions of the names matching `text` (case ignored): those starting
/// with it first, then those containing it, each in the list's order.
fn matches<'a>(names: impl Iterator<Item = &'a str>, text: &str) -> Vec<u32> {
    let text = text.to_lowercase();
    if text.is_empty() {
        return Vec::new();
    }
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for (i, name) in names.enumerate() {
        match name.to_lowercase().find(&text) {
            Some(0) => first.push(i as u32),
            Some(_) => rest.push(i as u32),
            None => {}
        }
    }
    first.append(&mut rest);
    first
}

impl App {
    pub(super) fn setup_find(self: &Rc<Self>) {
        // After the widget with the focus had the key: text fields, the
        // views' own keys (ratings, Space) and shortcuts come first.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            let held = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK;
            match key.to_unicode() {
                Some(c) if !c.is_control() && !c.is_whitespace() && !mods.intersects(held) && app.can_find() => {
                    app.open_find(&c.to_string());
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.window.add_controller(keys);

        let f = &self.br.find;
        let weak = Rc::downgrade(self);
        f.entry.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.keep_find();
                app.find_matches(None);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            app.keep_find();
            match key {
                gdk::Key::Down | gdk::Key::KP_Down => app.find_step(1),
                gdk::Key::Up | gdk::Key::KP_Up => app.find_step(-1),
                gdk::Key::F3 => app.find_step(if mods.contains(gdk::ModifierType::SHIFT_MASK) { -1 } else { 1 }),
                gdk::Key::Escape => app.close_find(true),
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    if !app.br.find.found.borrow().is_empty() {
                        app.close_find(true);
                        let _ = WidgetExt::activate_action(&app.window, "win.open", None);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        f.entry.add_controller(keys);
        // A click elsewhere closes it; another window in front does not (the
        // field is then still this window's focus).
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade()
                    && !gtk::prelude::GtkWindowExt::focus(&app.window).is_some_and(|w| w.is_ancestor(&app.br.find.root))
                {
                    app.close_find(false);
                }
            });
        });
        f.entry.add_controller(focus);
    }

    /// Whether a typed letter may start finding: files are listed and nothing
    /// (a dialog, a menu) is over them.
    fn can_find(&self) -> bool {
        let files = matches!(self.state.borrow().mode, Mode::Browse | Mode::Search)
            && self.br.stack.is_mapped()
            && self.br.stack.visible_child_name().is_some_and(|n| n != "status")
            && self.br.store.n_items() > 0;
        let in_menu = gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|w| w.ancestor(gtk::Popover::static_type()).is_some());
        files && !in_menu && self.window.visible_dialog().is_none()
    }

    /// Opens the field with `text`, as typed.
    pub(super) fn open_find(self: &Rc<Self>, text: &str) {
        let f = &self.br.find;
        if !f.root.is_visible() {
            f.before.set(gtk::prelude::GtkWindowExt::focus(&self.window).as_ref());
            f.root.set_visible(true);
        }
        f.entry.grab_focus_without_selecting();
        f.entry.set_text(text);
        f.entry.set_position(-1);
    }

    /// Closes the field. With `focus`, the keyboard goes to the item found
    /// (or back where it was).
    pub(super) fn close_find(self: &Rc<Self>, focus: bool) {
        let f = &self.br.find;
        if !f.root.is_visible() {
            return;
        }
        if let Some(t) = f.timer.take() {
            t.remove();
        }
        let selected = self.br.selection.selection();
        let to = f.found.borrow().get(f.at.get()).copied().or_else(|| (!selected.is_empty()).then(|| selected.nth(0)));
        if focus {
            match (to, f.before.upgrade()) {
                (Some(pos), _) => self.focus_item(pos),
                (None, Some(w)) if w.is_mapped() => {
                    w.grab_focus();
                }
                _ => {}
            }
        }
        f.root.set_visible(false);
        f.before.set(None);
        f.entry.set_text("");
        // Emptying the text started the timer again.
        if let Some(t) = f.timer.take() {
            t.remove();
        }
    }

    /// Starts the time until the field closes by itself again.
    fn keep_find(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(CLOSE_AFTER, move || {
            if let Some(app) = weak.upgrade() {
                app.br.find.timer.take();
                app.close_find(true);
            }
        });
        if let Some(old) = self.br.find.timer.replace(Some(id)) {
            old.remove();
        }
    }

    /// Looks for the text among the rows held and selects the first match,
    /// or keeps the one at `keep`. Reads on while a long list has none.
    fn find_matches(self: &Rc<Self>, keep: Option<u32>) {
        let f = &self.br.find;
        let text = f.entry.text();
        let n = self.br.store.n_items();
        let names: Vec<String> = if text.is_empty() {
            Vec::new()
        } else {
            (0..n).map(|i| self.br.store.item(i).as_ref().and_then(super::browser::row_of).map(|r| r.name).unwrap_or_default()).collect()
        };
        let found = matches(names.iter().map(String::as_str), &text);
        let kept = keep.and_then(|p| found.iter().position(|&q| q == p));
        f.at.set(kept.unwrap_or(0));
        let none = found.is_empty();
        f.found.replace(found);
        if !none && kept.is_none() {
            self.show_found();
        }
        if none && !text.is_empty() && self.paging_more() && n < paging::PICK_LIMIT {
            self.more_rows();
        }
        self.say_found();
    }

    /// The list on screen got more rows, or was listed again.
    pub(super) fn find_again(self: &Rc<Self>, same_rows: bool) {
        let f = &self.br.find;
        if !f.root.is_visible() || f.entry.text().is_empty() {
            return;
        }
        let keep = f.found.borrow().get(f.at.get()).copied().filter(|_| same_rows);
        self.find_matches(keep);
    }

    fn find_step(self: &Rc<Self>, by: isize) {
        let f = &self.br.find;
        let n = f.found.borrow().len();
        if n == 0 {
            return;
        }
        f.at.set((f.at.get() as isize + by).rem_euclid(n as isize) as usize);
        self.show_found();
        self.say_found();
    }

    /// Selects the match and scrolls to it; the field keeps the keyboard.
    fn show_found(&self) {
        let f = &self.br.find;
        let Some(pos) = f.found.borrow().get(f.at.get()).copied() else { return };
        self.br.selection.select_item(pos, true);
        self.scroll_view_to(pos, gtk::ListScrollFlags::NONE);
    }

    fn say_found(&self) {
        let f = &self.br.find;
        let n = f.found.borrow().len();
        let empty = f.entry.text().is_empty();
        let more = self.paging_more();
        // Not red while further pages are still looked through.
        let looking = more && self.br.store.n_items() < paging::PICK_LIMIT;
        if n == 0 && !empty && !looking {
            f.entry.add_css_class("error");
        } else {
            f.entry.remove_css_class("error");
        }
        let digits = |n: usize| super::sidebar::group_digits(n as i64);
        f.count.set_visible(!empty);
        f.count.set_text(&match n {
            0 if looking => "Looking…".to_string(),
            0 => "No match".to_string(),
            _ => format!("{} of {}{}", digits(f.at.get() + 1), digits(n), if more { "+" } else { "" }),
        });
    }

    /// For the test script: the field as shown.
    pub(super) fn find_state(&self) -> String {
        let f = &self.br.find;
        if !f.root.is_visible() {
            return "closed".into();
        }
        format!("{:?} {:?}{}", f.entry.text(), f.count.text(), if f.entry.has_css_class("error") { " red" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn starts_come_before_contains() {
        let names = ["My Photo", "photo b", "Other", "PHOTO a", "a photograph"];
        assert_eq!(matches(names.into_iter(), "Photo"), [1, 3, 0, 4]);
        assert_eq!(matches(names.into_iter(), "x"), Vec::<u32>::new());
        assert_eq!(matches(names.into_iter(), ""), Vec::<u32>::new());
    }

    #[test]
    fn case_ignored_beyond_ascii() {
        assert_eq!(matches(["ÉTÉ 2024", "été"].into_iter(), "Été"), [0, 1]);
    }
}
