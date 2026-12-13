//! The list view's columns: which are shown besides Name (the Columns menu,
//! in the list header's right-click menu and the folder menu; kept per
//! window in the settings), and the Source column's cells, whose links open
//! in the browser.

use super::App;
use super::browser::Row;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

/// The columns that can be hidden, in their order.
pub const OPTIONAL: &[&str] = &["Size", "Modified", "Rating", "Source"];

fn action_name(title: &str) -> String {
    format!("column-{}", title.to_ascii_lowercase())
}

/// The Columns menu: a check item per column that can be hidden.
pub fn menu() -> gio::Menu {
    let m = gio::Menu::new();
    for t in OPTIONAL {
        m.append(Some(t), Some(&format!("win.{}", action_name(t))));
    }
    m
}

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

    /// Shows or hides a column, as the Columns menu does.
    pub(super) fn show_column(&self, title: &str, on: bool) {
        if let Some(a) = self.window.lookup_action(&action_name(title)) {
            a.change_state(&on.to_variant());
        }
    }
}
