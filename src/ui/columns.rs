//! The list view's columns: which are shown besides Name (the Columns menu,
//! in the list header's right-click menu and the folder menu; kept with the
//! catalog's settings), their widths (Name and Location fitted to the rows
//! listed, widths dragged by hand kept), and the Source column's cells,
//! whose links open in the browser.

use super::App;
use super::browser::Row;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

/// The columns that can be hidden, in their order.
pub const OPTIONAL: &[&str] = &["Size", "Modified", "Rating", "Source"];

pub(super) fn action_name(title: &str) -> String {
    format!("column-{}", title.to_ascii_lowercase())
}

/// The Columns menu: a check item per column that can be hidden, and
/// Reset Column Widths.
pub fn menu() -> gio::Menu {
    let m = gio::Menu::new();
    let shown = gio::Menu::new();
    for t in OPTIONAL {
        shown.append(Some(t), Some(&format!("win.{}", action_name(t))));
    }
    m.append_section(None, &shown);
    let widths = gio::Menu::new();
    widths.append(Some("Reset Column Widths"), Some("win.reset-column-widths"));
    m.append_section(None, &widths);
    m
}

/// A column's width before it is dragged (Name and Location fill or fit).
pub fn default_width(title: &str) -> i32 {
    match title {
        "Size" => 110,
        "Source" => 180,
        "Name" | "Location" | "Folder" => -1,
        _ => 150,
    }
}

/// The widest the fitting makes Name and Location.
const NAME_MAX: i32 = 600;
const LOCATION_MAX: i32 = 1500;
/// How many rows are measured: the longest texts of those listed first.
const MEASURED: usize = 40;

/// A cell of the Source column.
pub fn source_label() -> gtk::Label {
    let l = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["source-cell"]).build();
    l.connect_activate_link(|l, uri| {
        open_link(l.upcast_ref(), uri);
        glib::Propagation::Stop
    });
    l
}

/// Fills a Source cell: a link shows its site and opens with a click; other
/// text is shown as it is.
pub fn bind_source(l: &gtk::Label, row: &Row) {
    match row.source.as_deref() {
        Some(s) if crate::sources::is_link(s) => {
            let site = glib::markup_escape_text(&crate::sources::short(s));
            l.set_markup(&format!("<a href=\"{}\">{site}</a>", glib::markup_escape_text(s)));
            l.set_tooltip_text(Some(&format!("{s}\nClick to open in the browser")));
            l.remove_css_class("dim-label");
        }
        Some(s) => {
            l.set_text(&crate::sources::short(s));
            l.set_tooltip_text(Some(s));
            l.add_css_class("dim-label");
        }
        None => {
            l.set_text("");
            l.set_tooltip_text(None);
        }
    }
}

/// Opens a link in the browser (through the portal in the Flatpak); a
/// failure is told in the window it was clicked in.
pub fn open_link(from: &gtk::Widget, uri: &str) {
    let window = from.root().and_downcast::<gtk::Window>();
    let uri_owned = uri.to_string();
    let parent = window.clone();
    gtk::UriLauncher::new(uri).launch(parent.as_ref(), None::<&gio::Cancellable>, move |r| {
        if let Err(e) = r {
            let app = window.as_ref().and_then(|w| super::windows::windows().into_iter().find(|a| a.window.upcast_ref::<gtk::Window>() == w));
            match app {
                Some(app) => app.toast(&format!("Could not open {uri_owned}: {}", e.message())),
                None => eprintln!("Could not open {uri_owned}: {e}"),
            }
        }
    });
}

impl App {
    /// The header menu of every list column and one action per column that
    /// can be hidden; columns shown as the settings say.
    pub(super) fn setup_columns(self: &Rc<Self>) {
        let menu = menu();
        let shown = self.state.borrow().config.columns.clone();
        let columns = self.br.list.columns();
        for i in 0..columns.n_items() {
            let Some(col) = columns.item(i).and_downcast::<gtk::ColumnViewColumn>() else { continue };
            col.set_header_menu(Some(&menu));
            let Some(title) = col.title().map(|t| t.to_string()).filter(|t| OPTIONAL.contains(&t.as_str())) else { continue };
            let on = shown.contains(&title);
            col.set_visible(on);
            let a = gio::SimpleAction::new_stateful(&action_name(&title), None, &on.to_variant());
            a.connect_activate(|a, _| {
                let on = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.change_state(&on.to_variant());
            });
            let weak = Rc::downgrade(self);
            a.connect_change_state(move |a, v| {
                let (Some(app), Some(on)) = (weak.upgrade(), v.and_then(|v| v.get::<bool>())) else { return };
                a.set_state(&on.to_variant());
                col.set_visible(on);
                let mut st = app.state.borrow_mut();
                let cols = &mut st.config.columns;
                cols.retain(|c| c != &title);
                if on {
                    cols.push(title.clone());
                    cols.sort_by_key(|c| OPTIONAL.iter().position(|o| o == c));
                }
                st.config.save();
            });
            self.window.add_action(&a);
        }
    }

    /// The optional columns shown as `Config::columns` says.
    pub(super) fn apply_column_visibility(&self) {
        let shown = self.state.borrow().config.columns.clone();
        let columns = self.br.list.columns();
        for i in 0..columns.n_items() {
            let Some(col) = columns.item(i).and_downcast::<gtk::ColumnViewColumn>() else { continue };
            if let Some(title) = col.title().filter(|t| OPTIONAL.contains(&t.as_str())) {
                col.set_visible(shown.iter().any(|c| c == title.as_str()));
            }
        }
    }

    /// Keeps a width dragged by hand (saved a moment after the drag).
    pub(super) fn watch_width(self: &Rc<Self>, col: &gtk::ColumnViewColumn) {
        let weak = Rc::downgrade(self);
        col.connect_fixed_width_notify(move |c| {
            let Some(app) = weak.upgrade() else { return };
            let Ok(mut st) = app.state.try_borrow_mut() else { return };
            if st.fitting_columns || c.fixed_width() <= 0 {
                return;
            }
            // Folder and Location share one width.
            let title = if c == &app.br.location_col { "Location".to_string() } else { c.title().map(|t| t.to_string()).unwrap_or_default() };
            st.config.column_widths.insert(title, c.fixed_width());
            if st.widths_save_pending {
                return;
            }
            st.widths_save_pending = true;
            let weak = Rc::downgrade(&app);
            glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                if let Some(app) = weak.upgrade() {
                    let mut st = app.state.borrow_mut();
                    st.widths_save_pending = false;
                    st.config.save();
                }
            });
        });
    }

    /// Widths as the settings say: a column dragged by hand keeps its
    /// width; with Location shown (search, subfolder contents) Name and
    /// Location take the width of their longest text among the rows listed
    /// (the list then scrolls sideways if need be), Location filling what
    /// is left; otherwise Name fills the list.
    pub(super) fn fit_columns(&self) {
        let (hand, list_icon) = (self.state.borrow().config.column_widths.clone(), self.list_icon());
        let located = self.br.location_col.is_visible();
        let mut fitted: Vec<(gtk::ColumnViewColumn, i32, bool)> = Vec::new();
        let columns = self.br.list.columns();
        for i in 0..columns.n_items() {
            let Some(col) = columns.item(i).and_downcast::<gtk::ColumnViewColumn>() else { continue };
            let location = col == self.br.location_col;
            let title = if location { "Location".to_string() } else { col.title().map(|t| t.to_string()).unwrap_or_default() };
            let own = hand.get(&title).copied();
            let (width, expand) = match title.as_str() {
                "Name" if located => (own.unwrap_or_else(|| self.fit_width(false, list_icon)), false),
                "Name" => (-1, true),
                "Location" => (own.unwrap_or_else(|| if located { self.fit_width(true, list_icon) } else { -1 }), true),
                t => (own.unwrap_or_else(|| default_width(t)), false),
            };
            fitted.push((col, width, expand));
        }
        self.state.borrow_mut().fitting_columns = true;
        for (col, width, expand) in fitted {
            if col.fixed_width() != width {
                col.set_fixed_width(width);
            }
            if col.expands() != expand {
                col.set_expand(expand);
            }
        }
        self.state.borrow_mut().fitting_columns = false;
    }

    /// The width of the longest Location (or Name) text among the rows
    /// listed first, with the cell's padding, up to the column's most.
    fn fit_width(&self, location: bool, list_icon: i32) -> i32 {
        let n = self.br.store.n_items().min(2000);
        let mut texts: Vec<String> = (0..n)
            .filter_map(|i| self.br.store.item(i).as_ref().and_then(super::browser::row_of))
            .map(|r| if location { self.row_place_text(&r) } else { r.name.clone() })
            .collect();
        // Only the longest few are measured (characters differ in width,
        // not by much).
        texts.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
        texts.truncate(MEASURED);
        let layout = self.br.list.create_pango_layout(None);
        let widest = texts
            .iter()
            .map(|t| {
                layout.set_text(t);
                layout.pixel_size().0
            })
            .max()
            .unwrap_or(0);
        if location {
            // Bold words in a search are a little wider.
            (widest * 21 / 20 + 28).clamp(120, LOCATION_MAX)
        } else {
            // Icon, spacing, tag dots.
            (widest + list_icon + 8 + 48).clamp(160, NAME_MAX)
        }
    }

    /// Reset Column Widths: every column back to its own width, Name and
    /// Location fitted again.
    pub(super) fn reset_column_widths(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.config.column_widths.clear();
            st.config.save();
        }
        self.fit_columns();
    }

    /// Shows or hides a column, as the Columns menu does.
    pub(super) fn show_column(&self, title: &str, on: bool) {
        if let Some(a) = self.window.lookup_action(&action_name(title)) {
            a.change_state(&on.to_variant());
        }
    }
}
