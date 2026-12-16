//! Zoom: grid and list each have a few sizes, as in Files (Ctrl++, Ctrl+−,
//! Ctrl+0, Ctrl + scroll wheel, a pinch, or the view button's menu). The
//! level is a setting of this machine (`Config::grid_zoom`, `list_zoom`);
//! cells read it when they are bound, and a change binds the cells on screen
//! again.

use super::App;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::Cell;
use std::rc::Rc;

/// One size of the grid.
pub struct GridLevel {
    pub name: &'static str,
    /// The picture area of a cell.
    pub width: i32,
    pub height: i32,
    pub icon: i32,
    /// Lines of the name, and its width in characters.
    pub lines: i32,
    pub chars: i32,
}

pub const GRID: [GridLevel; 6] = [
    GridLevel { name: "Small", width: 88, height: 72, icon: 48, lines: 1, chars: 10 },
    GridLevel { name: "Medium", width: 132, height: 112, icon: 72, lines: 2, chars: 15 },
    GridLevel { name: "Large", width: 196, height: 168, icon: 112, lines: 2, chars: 22 },
    GridLevel { name: "Extra Large", width: 260, height: 230, icon: 160, lines: 3, chars: 30 },
    // Above the 256 px thumbnails: sharp with Large Thumbnails (512 px).
    GridLevel { name: "Huge", width: 380, height: 340, icon: 224, lines: 3, chars: 44 },
    GridLevel { name: "Giant", width: 520, height: 460, icon: 288, lines: 3, chars: 60 },
];

/// The list's sizes: name and icon size. Compact also makes the rows
/// tighter and the text smaller (the `compact` class on the list).
pub const LIST: [(&str, i32); 4] = [("Compact", 16), ("Small", 16), ("Medium", 24), ("Large", 48)];

impl App {
    pub(super) fn grid_level(&self) -> &'static GridLevel {
        &GRID[(self.state.borrow().config.grid_zoom as usize).min(GRID.len() - 1)]
    }

    pub(super) fn list_icon(&self) -> i32 {
        LIST[(self.state.borrow().config.list_zoom as usize).min(LIST.len() - 1)].1
    }

    /// Zooms the view in use: `1` in, `-1` out, `0` back to Medium.
    pub fn zoom(self: &Rc<Self>, step: i32) {
        {
            let mut st = self.state.borrow_mut();
            let list = st.shows_list();
            let (level, max) = if list { (&mut st.config.list_zoom, LIST.len() as i32 - 1) } else { (&mut st.config.grid_zoom, GRID.len() as i32 - 1) };
            let medium = if list { 2 } else { 1 };
            let new = if step == 0 { medium } else { (*level as i32 + step).clamp(0, max) };
            if new == *level as i32 {
                return;
            }
            *level = new as u32;
            st.config.save();
        }
        self.apply_zoom();
    }

    /// Binds the cells on screen again at the level now set, and updates the
    /// zoom controls.
    pub(super) fn apply_zoom(self: &Rc<Self>) {
        let list = self.state.borrow().shows_list();
        let compact = self.state.borrow().config.list_zoom == 0;
        if compact {
            self.br.list.add_css_class("compact");
        } else {
            self.br.list.remove_css_class("compact");
        }
        if list {
            if let Some(col) = self.br.list.columns().item(0).and_downcast::<gtk::ColumnViewColumn>() {
                let f = col.factory();
                col.set_factory(None::<&gtk::ListItemFactory>);
                col.set_factory(f.as_ref());
            }
        } else {
            let f = self.br.grid.factory();
            self.br.grid.set_factory(None::<&gtk::ListItemFactory>);
            self.br.grid.set_factory(f.as_ref());
            self.refit_grid_soon();
        }
        self.sync_zoom_actions();
    }

    pub(super) fn sync_zoom_actions(&self) {
        let (list, g, l) = {
            let st = self.state.borrow();
            (st.shows_list(), st.config.grid_zoom as usize, st.config.list_zoom as usize)
        };
        let (level, max, name) = if list { (l, LIST.len() - 1, LIST[l.min(LIST.len() - 1)].0) } else { (g, GRID.len() - 1, GRID[g.min(GRID.len() - 1)].name) };
        self.br.zoom_label.set_text(name);
        let medium = if list { 2 } else { 1 };
        for (action, on) in [("zoom-in", level < max), ("zoom-out", level > 0), ("zoom-reset", level != medium)] {
            if let Some(a) = self.window.lookup_action(action).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(on);
            }
        }
    }

    pub(super) fn setup_zoom(self: &Rc<Self>) {
        for (name, step) in [("zoom-in", 1), ("zoom-out", -1), ("zoom-reset", 0)] {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    app.zoom(step);
                }
            });
            self.window.add_action(&a);
        }
        if let Some(app) = self.window.application() {
            app.set_accels_for_action("win.zoom-in", &["<Control>plus", "<Control>equal", "<Control>KP_Add"]);
            app.set_accels_for_action("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]);
            app.set_accels_for_action("win.zoom-reset", &["<Control>0", "<Control>KP_0"]);
        }
        for scroller in [&self.br.grid_scroller, &self.br.list_scroller] {
            // Ctrl + scroll wheel; smooth scrolling adds up to whole steps.
            let c = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            c.set_propagation_phase(gtk::PropagationPhase::Capture);
            let weak = Rc::downgrade(self);
            let sum = Cell::new(0.0);
            c.connect_scroll(move |c, _, dy| {
                if !c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                    return glib::Propagation::Proceed;
                }
                let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
                sum.set(sum.get() + dy);
                while sum.get().abs() >= 1.0 {
                    let step = if sum.get() > 0.0 { -1 } else { 1 };
                    sum.set(sum.get() + step as f64);
                    app.zoom(step);
                }
                glib::Propagation::Stop
            });
            scroller.add_controller(c);
            // A pinch on a touchpad or a screen.
            let g = gtk::GestureZoom::new();
            let weak = Rc::downgrade(self);
            let base = Rc::new(Cell::new(1.0));
            let b = base.clone();
            g.connect_begin(move |_, _| b.set(1.0));
            g.connect_scale_changed(move |_, scale| {
                let Some(app) = weak.upgrade() else { return };
                if scale > base.get() * 1.3 {
                    base.set(scale);
                    app.zoom(1);
                } else if scale < base.get() / 1.3 {
                    base.set(scale);
                    app.zoom(-1);
                }
            });
            scroller.add_controller(g);
        }
        self.sync_zoom_actions();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn levels_named_as_the_settings_file_says() {
        let grid: Vec<&str> = super::GRID.iter().map(|l| l.name).collect();
        assert_eq!(grid, crate::catalog_settings::GRID_LEVELS);
        let list: Vec<&str> = super::LIST.iter().map(|l| l.0).collect();
        assert_eq!(list, crate::catalog_settings::LIST_LEVELS);
    }
}
