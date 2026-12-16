//! Locate… for a disk that is not found any more (formatted again, moved,
//! renamed folder, mounted elsewhere): the folder chosen is compared with
//! what the catalog holds (`ops::likeness`), then becomes where the disk is
//! (`db::set_volume_identity`). Its entries, tags, notes and thumbnails stay.

use super::App;
use crate::catalog::CatalogDir;
use crate::{db, mounts, ops};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;

impl App {
    pub(super) fn setup_locate(self: &Rc<Self>) {
        let a = gio::SimpleAction::new("volume-locate", Some(glib::VariantTy::INT64));
        let weak = Rc::downgrade(self);
        a.connect_activate(move |_, p| {
            if let (Some(app), Some(id)) = (weak.upgrade(), p.and_then(|p| p.get::<i64>())) {
                app.choose_locate(id);
            }
        });
        self.window.add_action(&a);
    }

    fn choose_locate(self: &Rc<Self>, volume_id: i64) {
        let Some(vs) = self.volume(volume_id) else { return };
        let dialog = gtk::FileDialog::builder().title(format!("Where Is “{}” Now?", vs.vol.name)).accept_label("Choose").modal(true).build();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let Ok(file) = dialog.select_folder_future(Some(&app.window)).await else { return };
            if let Some(path) = file.path() {
                app.locate_at(volume_id, path);
            }
        });
    }

    /// Checks `path` as the new place of the disk, then asks.
    pub(super) fn locate_at(self: &Rc<Self>, volume_id: i64, path: PathBuf) {
        let Some(vs) = self.volume(volume_id) else { return };
        let id = match mounts::identify(&path) {
            Ok(id) => id,
            Err(e) => return self.error("Could Not Use That Folder", &e),
        };
        let refuse = |why: String| self.error("Not This Folder", &why);
        if id.path.ancestors().any(CatalogDir::is_catalog) {
            return refuse("That folder is a catalog folder, or inside one.".into());
        }
        let clash = {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            let uuid = id.info.uuid.as_deref();
            let path_s = id.path.to_string_lossy();
            let same = db::find_volume(&c.conn, uuid, &id.root_rel, &path_s).ok().flatten().filter(|v| *v != volume_id);
            let (below, above) = db::overlapping_volumes(&c.conn, uuid, &id.root_rel, &path_s).unwrap_or_default();
            let name = |v: i64| st.volumes.iter().find(|x| x.vol.id == v).map(|x| x.vol.name.clone()).unwrap_or_default();
            if let Some(v) = same {
                Some(format!("That folder is already in the catalog as “{}”.", name(v)))
            } else if let Some((v, _)) = above.filter(|(v, _)| v.id != volume_id) {
                Some(format!("That folder is part of “{}”, which is in the catalog.", v.name))
            } else {
                below.into_iter().find(|(v, _)| v.id != volume_id).map(|(v, _)| format!("That folder holds “{}”, which is in the catalog as a location of its own.", v.name))
            }
        };
        if let Some(why) = clash {
            return refuse(why);
        }
        let Some(cat) = self.catalog_dir() else { return };
        let folder = id.path.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
                ops::likeness(&conn, volume_id, &folder).map_err(|e| e.to_string())
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            match r {
                Ok(Ok(l)) => app.confirm_locate(vs.vol, id, l),
                Ok(Err(e)) => app.error("Could Not Compare", &e),
                Err(_) => {}
            }
        });
    }

    fn confirm_locate(self: &Rc<Self>, vol: db::Volume, id: mounts::Identified, l: ops::Likeness) {
        let (found, total, what) = if l.sample_total > 0 {
            (l.sample_found, l.sample_total, "sampled files are there, with the same size")
        } else {
            (l.top_found, l.top_total, "top folders and files are there")
        };
        let good = l.good();
        let body = if good {
            format!("{found} of {total} {what}. This looks like “{}”.\n\n{}", vol.name, id.path.display())
        } else {
            format!("Only {found} of {total} {what}. This may be another location.\n\n{}", id.path.display())
        };
        let d = adw::AlertDialog::new(Some(&format!("Find “{}” Here?", vol.name)), Some(&body));
        let ok = if good { "Use This Folder" } else { "Use It Anyway" };
        d.add_responses(&[("cancel", "Cancel"), ("use", ok)]);
        d.set_response_appearance("use", if good { adw::ResponseAppearance::Suggested } else { adw::ResponseAppearance::Destructive });
        d.set_default_response(Some(if good { "use" } else { "cancel" }));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "use" {
                return;
            }
            let nv = db::NewVolume {
                name: vol.name.clone(),
                fs_uuid: id.info.uuid.clone(),
                fs_label: id.info.label.clone(),
                fs_type: Some(id.info.fstype.clone()).filter(|s| !s.is_empty()),
                capacity: id.info.size,
                root_rel: id.root_rel.clone(),
                last_path: id.path.to_string_lossy().into_owned(),
            };
            if let Some(c) = &app.state.borrow().catalog
                && let Err(e) = db::set_volume_identity(&c.conn, vol.id, &nv)
            {
                app.error("Could Not Use That Folder", &e.to_string());
                return;
            }
            app.refresh_volumes();
            app.load_location(true);
            let t = adw::Toast::new(&format!("“{}” is found again", vol.name));
            t.set_button_label(Some("Update It Now"));
            t.set_action_name(Some("win.volume-scan"));
            t.set_action_target_value(Some(&vol.id.to_variant()));
            t.set_timeout(10);
            app.toasts.add_toast(t);
        });
        d.present(Some(&self.window));
    }
}
