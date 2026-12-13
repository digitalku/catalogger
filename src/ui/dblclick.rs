//! Double click on an item of the grid or the list, counted by the view.
//!
//! GTK counts a double click on the item's own widget. Catalogger draws a
//! row again by putting a new object in its place (a thumbnail or a cover
//! read, `redraw_row`), and GTK then gives that row a new widget: a double
//! click whose two presses straddle that change was lost, and nothing
//! opened. The view itself stays, so its count holds; it opens the item
//! and keeps the press from GTK's own, so nothing opens twice. Enter still
//! comes through the view's `activate`.
//!
//! The two presses are matched by their event times, not by GTK's count:
//! GTK ends a click series with a main-loop timer, so when the window was
//! busy past the double-click time after the first press, the timer ran
//! before the second press was read, and the double click was lost.

use super::App;
use super::browser::row_of;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::Cell;
use std::rc::Rc;

const KEY: &str = "catalogger-list-item";

/// Marks an item's widget as showing `li`, for `item_at`.
pub(super) fn mark_item(widget: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
    // SAFETY: KEY only ever holds a `WeakRef<ListItem>` (here and in `item_at`).
    unsafe { widget.as_ref().set_data::<glib::WeakRef<gtk::ListItem>>(KEY, li.downgrade()) };
}

/// The list item whose widget is at (`x`, `y`) of `view`.
fn item_at(view: &gtk::Widget, x: f64, y: f64) -> Option<gtk::ListItem> {
    let mut w = view.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(cur) = w {
        if &cur == view {
            return None;
        }
        // SAFETY: see `mark_item`.
        if let Some(li) = unsafe { cur.data::<glib::WeakRef<gtk::ListItem>>(KEY) } {
            return unsafe { li.as_ref() }.upgrade();
        }
        w = cur.parent();
    }
    None
}

/// A press that may start a double click.
#[derive(Clone, Copy)]
struct Press {
    time: u32,
    x: f64,
    y: f64,
    pos: u32,
}

/// Whether `now` ends the double click `first` began, by the desktop's
/// double-click time (ms) and distance (px).
fn is_double(first: Press, now: Press, time: u32, distance: f64) -> bool {
    first.pos == now.pos
        && now.time.wrapping_sub(first.time) <= time
        && (now.x - first.x).abs() <= distance
        && (now.y - first.y).abs() <= distance
}

impl App {
    pub(super) fn attach_double_click(self: &Rc<Self>, view: &impl IsA<gtk::Widget>) {
        let g = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        // The last press on an item that no double click took.
        let last: Rc<Cell<Option<Press>>> = Rc::default();
        let weak = Rc::downgrade(self);
        g.connect_pressed(move |g, _, x, y| {
            let Some(app) = weak.upgrade() else { return };
            let Some(view) = g.widget() else { return };
            let Some(pos) = item_at(&view, x, y).and_then(|li| app.item_store_pos(&li)) else {
                last.set(None);
                return;
            };
            let now = Press { time: g.current_event_time(), x, y, pos };
            let settings = gtk::Settings::for_display(&view.display());
            let (time, distance) = (settings.gtk_double_click_time(), settings.gtk_double_click_distance());
            let double = last.get().is_some_and(|first| is_double(first, now, time.max(0) as u32, distance.max(0) as f64));
            if !double {
                last.set(Some(now));
                return;
            }
            // A third press starts anew.
            last.set(None);
            let Some(row) = app.br.store.item(pos).as_ref().and_then(row_of) else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            // Opened after the press is done with: opening a folder lists it
            // anew, and the widgets under the pointer go.
            glib::idle_add_local_once(move || app.activate_row(&row));
        });
        view.as_ref().add_controller(g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(time: u32, x: f64, pos: u32) -> Press {
        Press { time, x, y: 10.0, pos }
    }

    #[test]
    fn double_by_event_time() {
        let first = press(1000, 10.0, 3);
        // Read late (a busy window) does not matter; the times do.
        assert!(is_double(first, press(1300, 12.0, 3), 400, 5.0));
        assert!(!is_double(first, press(1500, 12.0, 3), 400, 5.0));
        assert!(!is_double(first, press(1100, 30.0, 3), 400, 5.0));
        assert!(!is_double(first, press(1100, 10.0, 4), 400, 5.0));
        // The clock wrapping around.
        assert!(is_double(press(u32::MAX - 50, 10.0, 3), press(100, 10.0, 3), 400, 5.0));
    }
}
