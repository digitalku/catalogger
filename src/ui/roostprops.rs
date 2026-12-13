//! roost-props (temporary): the Import File Properties… item and its
//! dialogs; the work is in `crate::roostprops`. Remove with it and the lines
//! marked `roost-props`.

use super::{App, Listing, Location, Mode};
use crate::db::KIND_DIR;
use crate::roostprops::{self, Done};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

impl App {
    pub(super) fn setup_roost_props(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<App>)| {
            let a = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    f(&app);
                }
            });
            self.window.add_action(&a);
        };
        add("import-properties", |app| {
            if let Some((v, rel)) = app.props_here() {
                app.choose_properties(v, rel);
            }
        });
        add("import-properties-selected", |app| {
            if let Some((v, rel)) = app.props_selected() {
                app.choose_properties(v, rel);
            }
        });
    }

    /// The folder on screen, when it is a cataloged folder.
    fn props_here(&self) -> Option<(i64, String)> {
        let st = self.state.borrow();
        if st.mode != Mode::Browse || st.listing != Listing::Catalog {
            return None;
        }
        match &st.location {
            Location::Folder { volume_id, rel } => Some((*volume_id, rel.clone())),
            _ => None,
        }
    }

    /// The one folder selected, when it is a cataloged folder.
    fn props_selected(&self) -> Option<(i64, String)> {
        match self.selected_rows().as_slice() {
            [r] if r.kind == KIND_DIR && r.id.is_some() => Some((r.volume_id, r.rel.clone())),
            _ => None,
        }
    }

    /// Whether the item menu offers the item (one cataloged folder selected).
    pub(super) fn props_item_shown(&self) -> bool {
        self.props_selected().is_some()
    }

    pub(super) fn update_roost_props_actions(&self, has_catalog: bool) {
        for (name, on) in [("import-properties", self.props_here().is_some()), ("import-properties-selected", self.props_selected().is_some())] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(has_catalog && on);
            }
        }
    }

    fn choose_properties(self: &Rc<Self>, volume_id: i64, rel: String) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("File Properties from Roost"));
        filter.add_pattern("*.json");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Import File Properties")
            .accept_label("Import")
            .filters(&filters)
            .default_filter(&filter)
            .modal(true)
            .build();
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let Ok(file) = dialog.open_future(Some(&window)).await else { return };
            let (Some(app), Some(path)) = (weak.upgrade(), file.path()) else { return };
            app.import_properties(volume_id, rel, path);
        });
    }

    /// Imports the export at `path` into folder `rel` of disk `volume_id`.
    pub(super) fn import_properties(self: &Rc<Self>, volume_id: i64, rel: String, path: PathBuf) {
        let (export, dir) = match roostprops::read(&path) {
            Ok(r) => r,
            Err(e) => return self.error("Could Not Import", &e),
        };
        let Some(cat) = self.catalog_dir() else { return };
        let root = self.volume(volume_id).and_then(|v| v.root);
        let folder = rel.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_string).or_else(|| self.volume(volume_id).map(|v| v.vol.name)).unwrap_or_default();
        let disk = self.volume(volume_id).map(|v| v.vol.name).unwrap_or_default();
        let again = (rel.clone(), path.clone());
        if self.queue_if_busy(Box::new(move |app| app.import_properties(volume_id, again.0, again.1))) {
            return;
        }
        let result: Arc<Mutex<Option<Result<Done, String>>>> = Arc::default();
        let put = result.clone();
        self.run_op_boxed(
            format!("Importing File Properties into “{folder}”"),
            false,
            move |report, cancel| {
                let r = roostprops::import(&cat, volume_id, root.as_deref(), &rel, &export, &dir, report, cancel);
                *put.lock().unwrap() = Some(r);
                Ok(crate::ops::Outcome { changed: true, ..Default::default() })
            },
            move |app, out| {
                let r = result.lock().unwrap().take();
                match r {
                    Some(Ok(Done::Imported(s))) => {
                        let n = |n: usize| super::sidebar::group_digits(n as i64);
                        let mut text = format!("Properties imported for {} files", n(s.files));
                        if s.subtitles > 0 {
                            text.push_str(&format!(" · {} subtitles", n(s.subtitles)));
                        }
                        app.toast(&text);
                        app.refresh_tags();
                        app.apply_outcome(out, true);
                        app.refresh_inspector();
                    }
                    Some(Ok(Done::Stopped { problems, needs_disk, total })) => {
                        app.apply_outcome(out, false);
                        app.show_import_stopped(&folder, &disk, &problems, needs_disk, total);
                    }
                    Some(Ok(Done::Cancelled)) => app.toast("Stopped: nothing was imported"),
                    Some(Err(e)) => app.error("Could Not Import", &e),
                    None => {}
                }
            },
        );
    }

    fn show_import_stopped(self: &Rc<Self>, folder: &str, disk: &str, problems: &[roostprops::Problem], needs_disk: bool, total: usize) {
        let n = |n: usize| super::sidebar::group_digits(n as i64);
        let mut body = Vec::new();
        if !problems.is_empty() {
            let of = if problems.len() == 1 && total == 1 { "The file".to_string() } else { format!("{} of {} files", n(problems.len()), n(total)) };
            body.push(format!("{of} could not be used under “{folder}”."));
        }
        if needs_disk {
            body.push(format!("Attach “{disk}”: the subtitles are written beside their files."));
        }
        body.push("Nothing was changed.".into());
        let d = adw::AlertDialog::new(Some("Import Stopped"), Some(&body.join(" ")));
        let list: String = problems.iter().map(|p| format!("{} — {}", p.path, p.why)).collect::<Vec<_>>().join("\n");
        if !problems.is_empty() {
            let view = gtk::TextView::builder().left_margin(10).right_margin(10).top_margin(8).bottom_margin(8).editable(false).cursor_visible(false).wrap_mode(gtk::WrapMode::WordChar).monospace(true).build();
            view.buffer().set_text(&list);
            view.add_css_class("card");
            let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(120).max_content_height(260).propagate_natural_height(true).build();
            d.set_extra_child(Some(&scroll));
            d.add_response("copy", "Copy List");
        }
        d.add_response("close", "Close");
        d.set_default_response(Some("close"));
        d.set_close_response("close");
        let window = self.window.clone();
        d.connect_response(None, move |_, r| {
            if r == "copy" {
                window.clipboard().set_text(&list);
            }
        });
        d.present(Some(&self.window));
    }
}
