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
                        if s.skipped.is_empty() && s.waiting == 0 {
                            let n = |n: usize| super::sidebar::group_digits(n as i64);
                            let mut text = format!("Properties imported for {} files", n(s.files));
                            if s.subtitles > 0 {
                                text.push_str(&format!(" · {} subtitles", n(s.subtitles)));
                            }
                            app.toast(&text);
                        } else {
                            app.show_import_result("Properties Imported", &imported_text(&s, &folder, &disk), &s.skipped);
                        }
                        app.refresh_tags();
                        app.apply_outcome(out, true);
                        app.refresh_inspector();
                    }
                    Some(Ok(Done::NothingFound { problems, total })) => {
                        app.apply_outcome(out, false);
                        let n = super::sidebar::group_digits(total as i64);
                        let none = if total == 1 { format!("The file was not found under “{folder}”.") } else { format!("None of the {n} files was found under “{folder}”.") };
                        app.show_import_result("Nothing Imported", &format!("{none} Nothing was changed."), &problems);
                    }
                    Some(Ok(Done::Cancelled)) => app.toast("Stopped: nothing was imported"),
                    Some(Err(e)) => app.error("Could Not Import", &e),
                    None => {}
                }
            },
        );
    }

    /// The result with what was skipped listed (Copy List).
    fn show_import_result(self: &Rc<Self>, title: &str, body: &str, problems: &[roostprops::Problem]) {
        let d = adw::AlertDialog::new(Some(title), Some(body));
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

/// What an import that skipped something did, for its dialog.
fn imported_text(s: &roostprops::Summary, folder: &str, disk: &str) -> String {
    let n = |n: usize| super::sidebar::group_digits(n as i64);
    let plural = |k: usize, one: &str, many: &str| if k == 1 { one.to_string() } else { format!("{} {many}", n(k)) };
    let mut body = Vec::new();
    let files = if s.files == s.total { plural(s.files, "the file", "files") } else { format!("{} of {} files", n(s.files), n(s.total)) };
    let subtitles = if s.subtitles > 0 { format!(" and {}", plural(s.subtitles, "1 subtitle", "subtitles")) } else { String::new() };
    body.push(format!("Properties imported for {files}{subtitles}."));
    let missing = s.skipped.iter().filter(|p| !p.subtitle).count();
    if missing > 0 {
        let (what, verb) = if missing == 1 { ("1 file was".to_string(), "was") } else { (format!("{} files were", n(missing)), "were") };
        body.push(format!("{what} not found under “{folder}” and {verb} skipped."));
    }
    let subs = s.skipped.len() - missing;
    if subs > 0 {
        body.push(format!("{} not written.", if subs == 1 { "1 subtitle was".to_string() } else { format!("{} subtitles were", n(subs)) }));
    }
    if s.waiting > 0 {
        let them = if s.waiting == 1 { "its subtitle".to_string() } else { format!("the {} subtitles", n(s.waiting)) };
        body.push(format!("Attach “{disk}” and import again to write {them} beside the files."));
    }
    body.join(" ")
}
