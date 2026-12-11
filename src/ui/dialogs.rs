//! Dialogs: adding a disk, a disk's properties, preferences, names, and
//! confirmations.

use super::{App, Location, APP_ID};
use crate::db;
use crate::exclude;
use crate::mounts;
use crate::ops;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

fn split_patterns(text: &str) -> Vec<String> {
    text.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// (Re)lists the patterns of an exclude group, each with a remove button.
fn fill_excludes(app: &Rc<App>, group: &adw::PreferencesGroup, rows: &Rc<RefCell<Vec<adw::ActionRow>>>, volume_id: Option<i64>) {
    for r in rows.borrow_mut().drain(..) {
        group.remove(&r);
    }
    let patterns = {
        let st = app.state.borrow();
        let Some(cat) = &st.catalog else { return };
        db::excludes(&cat.conn, volume_id).unwrap_or_default()
    };
    for (id, p) in patterns {
        let row = adw::ActionRow::builder().title(glib::markup_escape_text(&p)).build();
        row.add_prefix(&gtk::Image::from_icon_name("folder-symbolic"));
        let del = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Remove Pattern")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let weak = Rc::downgrade(app);
        let g = group.downgrade();
        let rows2 = rows.clone();
        del.connect_clicked(move |_| {
            let (Some(app), Some(group)) = (weak.upgrade(), g.upgrade()) else { return };
            if let Some(cat) = &app.state.borrow().catalog {
                let _ = db::remove_exclude(&cat.conn, id);
            }
            // Removing the row this button sits in, from inside its handler,
            // is left to the next idle.
            let weak = Rc::downgrade(&app);
            let rows2 = rows2.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    fill_excludes(&app, &group, &rows2, volume_id);
                    app.reload_view();
                }
            });
        });
        row.add_suffix(&del);
        group.add(&row);
        rows.borrow_mut().push(row);
    }
}

impl App {
    // ---- adding a disk ------------------------------------------------------

    pub fn choose_disk(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Add Disk or Folder").accept_label("Choose").modal(true).build();
        let user = glib::user_name().to_string_lossy().into_owned();
        for start in [format!("/run/media/{user}"), format!("/media/{user}"), "/media".into()] {
            if std::path::Path::new(&start).is_dir() {
                dialog.set_initial_folder(Some(&gio::File::for_path(&start)));
                break;
            }
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let Ok(file) = dialog.select_folder_future(Some(&app.window)).await else { return };
            let Some(path) = file.path() else {
                app.toast("Only local folders and mounted disks can be cataloged");
                return;
            };
            match mounts::identify(&path) {
                Ok(id) => app.confirm_add_disk(id),
                Err(e) => app.error("Could Not Add This Folder", &e),
            }
        });
    }

    pub fn confirm_add_disk(self: &Rc<Self>, id: mounts::Identified) {
        // A catalog folder, or a folder inside one, is not a disk.
        if let Some(c) = id.path.ancestors().find(|p| crate::catalog::CatalogDir::is_catalog(p)) {
            self.error(
                "Catalog Folders Are Protected",
                &format!("“{}” is a Catalogger catalog, or inside one, so it cannot be added as a disk.", c.display()),
            );
            return;
        }
        let existing = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            db::find_volume(&cat.conn, id.info.uuid.as_deref(), &id.root_rel, &id.path.to_string_lossy()).ok().flatten()
        };
        if let Some(v) = existing {
            self.toast("This disk is already in the catalog");
            self.navigate(Location::Folder { volume_id: v, rel: String::new() });
            return;
        }
        let (below, above) = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            db::overlapping_volumes(&cat.conn, id.info.uuid.as_deref(), &id.root_rel, &id.path.to_string_lossy()).unwrap_or_default()
        };
        // A folder of a disk already here is opened there instead.
        if let Some((v, rel)) = above {
            let folder = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            self.toast(&format!("“{folder}” is already in the catalog, as part of “{}”", v.name));
            self.navigate(Location::Folder { volume_id: v.id, rel });
            return;
        }
        let whole_disk = id.path == id.mount_point;
        let default_name = if whole_disk {
            id.info.label.clone().or_else(|| id.path.file_name().map(|n| n.to_string_lossy().into_owned()))
        } else {
            id.path.file_name().map(|n| n.to_string_lossy().into_owned())
        }
        .unwrap_or_else(|| "Disk".into());

        let mut facts = vec![id.path.display().to_string()];
        if !id.info.fstype.is_empty() {
            facts.push(id.info.fstype.clone());
        }
        if id.info.size > 0 {
            facts.push(glib::format_size(id.info.size as u64).to_string());
        }
        let mut body = facts.join(" · ");
        if id.info.uuid.is_none() {
            body.push_str("\n\nThis disk has no UUID that Catalogger can read, so it is recognised by its path instead.");
        }
        if !below.is_empty() {
            let patterns: Vec<String> = {
                let st = self.state.borrow();
                let conn = &st.catalog.as_ref().unwrap().conn;
                below
                    .iter()
                    .flat_map(|(v, p)| db::excludes(conn, Some(v.id)).unwrap_or_default().into_iter().map(move |(_, x)| db::absorbed_pattern(p, &x)))
                    .collect()
            };
            body.push('\n');
            for (v, p) in &below {
                body.push_str(&format!("\n“{}” is already in the catalog. It becomes the folder {p} of this disk, keeping its thumbnails.", v.name));
            }
            if !patterns.is_empty() {
                body.push_str(&format!("\nIts excluded folders carry over as {}.", patterns.join(", ")));
            }
        }

        let name_row = adw::EntryRow::builder().title("Name").text(&default_name).build();
        let ex_row = adw::EntryRow::builder().title("Exclude folders").build();
        let group = adw::PreferencesGroup::new();
        group.add(&name_row);
        group.add(&ex_row);
        let hint = gtk::Label::builder()
            .label("Separate patterns with commas, e.g. *.roost, node_modules. Excluded folders are listed, but what is inside them is not indexed. Patterns for every disk are in Preferences.")
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .margin_top(10)
            .build();
        let boxed = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        boxed.append(&group);
        boxed.append(&hint);

        let d = adw::AlertDialog::new(Some("Add to the Catalog"), Some(&body));
        d.set_extra_child(Some(&boxed));
        d.add_responses(&[("cancel", "Cancel"), ("add", "Add and Scan")]);
        d.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("add"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "add" {
                return;
            }
            let name = name_row.text().trim().to_string();
            let name = if name.is_empty() { default_name.clone() } else { name };
            app.add_volume(&id, name, &split_patterns(&ex_row.text()));
        });
        d.present(Some(&self.window));
    }

    /// Adds a chosen folder to the catalog and scans it.
    pub fn add_volume(self: &Rc<Self>, id: &mounts::Identified, name: String, patterns: &[String]) {
        let new_id = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            let r = db::add_volume(
                &cat.conn,
                &db::NewVolume {
                    name,
                    fs_uuid: id.info.uuid.clone(),
                    fs_label: id.info.label.clone(),
                    fs_type: Some(id.info.fstype.clone()).filter(|s| !s.is_empty()),
                    capacity: id.info.size,
                    root_rel: id.root_rel.clone(),
                    last_path: id.path.to_string_lossy().into_owned(),
                },
            );
            match r {
                Ok(v) => {
                    for p in patterns {
                        if let Ok(p) = exclude::validate(p) {
                            let _ = db::add_exclude(&cat.conn, Some(v), &p);
                        }
                    }
                    v
                }
                Err(e) => {
                    drop(st);
                    self.error("Could Not Add the Disk", &e.to_string());
                    return;
                }
            }
        };
        // Disks already here that are folders of this one become those folders.
        let mut open_rel = String::new();
        let below = {
            let st = self.state.borrow();
            let cat = st.catalog.as_ref().unwrap();
            db::overlapping_volumes(&cat.conn, id.info.uuid.as_deref(), &id.root_rel, &id.path.to_string_lossy())
                .map(|(b, _)| b)
                .unwrap_or_default()
        };
        if !below.is_empty()
            && let Some(c) = self.state.borrow_mut().folder_thumbs.take()
        {
            c.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for (old, prefix) in below {
            let busy = self.state.borrow().scan.as_ref().is_some_and(|s| s.volume_id == old.id)
                || self.state.borrow().disk_thumbs.as_ref().is_some_and(|d| d.volume_id == old.id);
            if busy {
                self.toast(&format!("“{}” is busy, so it stays a disk of its own for now", old.name));
                continue;
            }
            let r = {
                let st = self.state.borrow();
                let cat = st.catalog.as_ref().unwrap();
                db::absorb_volume(&cat.conn, new_id, old.id, &prefix).map(|_| cat.dir.move_volume_thumbs(old.id, new_id))
            };
            if let Err(e) = r {
                self.error("Could Not Take Over a Folder", &format!("“{}”: {e}", old.name));
                continue;
            }
            self.remap_volume_in_tabs(old.id, new_id, &prefix);
            let mut st = self.state.borrow_mut();
            st.queue.retain(|q| q.volume_id != old.id);
            if let Location::Folder { volume_id, rel } = &st.location
                && *volume_id == old.id
            {
                open_rel = ops::join_rel(&prefix, rel);
            }
        }
        self.refresh_volumes();
        self.navigate(Location::Folder { volume_id: new_id, rel: open_rel });
        self.queue_scan(new_id, String::new());
    }

    // ---- removing a disk ----------------------------------------------------

    pub fn confirm_remove_volume(self: &Rc<Self>, volume_id: i64) {
        let Some(vs) = self.volume(volume_id) else { return };
        let d = adw::AlertDialog::new(
            Some(&format!("Remove “{}” from the Catalog?", vs.vol.name)),
            Some("Its files and thumbnails are removed from the catalog. Nothing on the disk itself is touched."),
        );
        d.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
        d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "remove" {
                return;
            }
            if app.state.borrow().scan.as_ref().is_some_and(|s| s.volume_id == volume_id) {
                app.toast("Stop the scan of this disk first");
                return;
            }
            app.state.borrow_mut().queue.retain(|q| q.volume_id != volume_id);
            if app.state.borrow().disk_thumbs.as_ref().is_some_and(|d| d.volume_id == volume_id) {
                app.stop_disk_thumbs();
            }
            let Some(cat) = app.catalog_dir() else { return };
            let weak = Rc::downgrade(&app);
            app.toast("Removing…");
            glib::spawn_future_local(async move {
                let r = gio::spawn_blocking(move || {
                    let conn = db::open(&cat.db_path()).map_err(|e| e.to_string())?;
                    db::remove_volume(&conn, volume_id).map_err(|e| e.to_string())?;
                    cat.remove_volume_thumbs(volume_id);
                    Ok::<_, String>(())
                })
                .await;
                let Some(app) = weak.upgrade() else { return };
                if let Ok(Err(e)) = r {
                    app.error("Could Not Remove the Disk", &e);
                }
                app.refresh_volumes();
                app.forget_volume_in_tabs(volume_id);
                let first = app.state.borrow().volumes.first().map(|v| v.vol.id);
                let here = matches!(&app.state.borrow().location, Location::Folder { volume_id: v, .. } if *v == volume_id);
                if here {
                    app.navigate(first.map(|id| Location::Folder { volume_id: id, rel: String::new() }).unwrap_or(Location::Nothing));
                }
            });
        });
        d.present(Some(&self.window));
    }

    // ---- excluded folders ---------------------------------------------------

    /// A group listing the patterns of one disk (or, with `None`, of all),
    /// with a row to add one.
    /// The patterns of one scope, with `first` (if any) above them.
    fn exclude_group(
        self: &Rc<Self>,
        volume_id: Option<i64>,
        title: &str,
        description: &str,
        first: Option<&gtk::Widget>,
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder().title(title).description(description).build();
        if let Some(w) = first {
            group.add(w);
        }
        let add = adw::EntryRow::builder().title("Add a pattern, e.g. *.roost").show_apply_button(true).build();
        group.add(&add);
        let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
        fill_excludes(self, &group, &rows, volume_id);
        let weak = Rc::downgrade(self);
        let g = group.downgrade();
        add.connect_apply(move |entry| {
            let (Some(app), Some(group)) = (weak.upgrade(), g.upgrade()) else { return };
            let mut bad = Vec::new();
            for p in split_patterns(&entry.text()) {
                match exclude::validate(&p) {
                    Ok(p) => {
                        if let Some(cat) = &app.state.borrow().catalog {
                            let _ = db::add_exclude(&cat.conn, volume_id, &p);
                        }
                    }
                    Err(e) => bad.push(e),
                }
            }
            if bad.is_empty() {
                entry.set_text("");
                entry.remove_css_class("error");
            } else {
                entry.add_css_class("error");
                app.toast(&bad.join("; "));
            }
            fill_excludes(&app, &group, &rows, volume_id);
            app.reload_view();
        });
        group
    }

    // ---- disk properties ----------------------------------------------------

    pub fn show_volume_properties(self: &Rc<Self>, volume_id: i64) {
        let Some(vs) = self.volume(volume_id) else { return };
        let v = &vs.vol;
        let dialog = adw::PreferencesDialog::builder().title(&v.name).build();
        let page = adw::PreferencesPage::new();

        let general = adw::PreferencesGroup::new();
        let name_row = adw::EntryRow::builder().title("Name").text(&v.name).show_apply_button(true).build();
        let weak = Rc::downgrade(self);
        let dlg = dialog.downgrade();
        name_row.connect_apply(move |row| {
            let Some(app) = weak.upgrade() else { return };
            let name = row.text().trim().to_string();
            if name.is_empty() {
                return;
            }
            if let Some(cat) = &app.state.borrow().catalog {
                let _ = db::rename_volume(&cat.conn, volume_id, &name);
            }
            if let Some(d) = dlg.upgrade() {
                d.set_title(&name);
            }
            app.refresh_volumes();
            app.load_location(false);
        });
        general.add(&name_row);
        let info = |title: &str, value: String| {
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(glib::markup_escape_text(&value))
                .subtitle_selectable(true)
                .css_classes(["property"])
                .build();
            general.add(&row);
        };
        info(
            "Location",
            match &vs.root {
                Some(r) => format!("{} (attached)", r.display()),
                None => format!("{} (not attached)", v.last_path),
            },
        );
        let mut fs = Vec::new();
        if let Some(t) = &v.fs_type {
            fs.push(t.clone());
        }
        if let Some(l) = &v.fs_label {
            fs.push(format!("label “{l}”"));
        }
        if v.capacity > 0 {
            fs.push(glib::format_size(v.capacity as u64).to_string());
        }
        if !fs.is_empty() {
            info("Filesystem", fs.join(" · "));
        }
        info("Identified by", v.fs_uuid.clone().map(|u| format!("UUID {u}")).unwrap_or_else(|| "its path".into()));
        if v.root_rel != "/" {
            info("Folder on the disk", v.root_rel.clone());
        }
        info(
            "In the catalog",
            format!(
                "{} files · {} folders · {}",
                super::sidebar::group_digits(v.file_count),
                super::sidebar::group_digits(v.dir_count),
                glib::format_size(v.total_size.max(0) as u64)
            ),
        );
        info(
            "Last full scan",
            v.scanned_at
                .and_then(|t| glib::DateTime::from_unix_local(t).ok())
                .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "Never".into()),
        );
        page.add(&general);

        page.add(&self.exclude_group(
            Some(volume_id),
            "Excluded Folders on This Disk",
            "Folders matching these are listed but not indexed. A pattern with / matches a path from the disk's root, e.g. Videos/raw. Applies at the next scan, or when the folder is opened.",
            None,
        ));

        let actions = adw::PreferencesGroup::new();
        let scan = adw::ButtonRow::builder().title("Scan Disk Now").start_icon_name("view-refresh-symbolic").build();
        scan.set_sensitive(vs.root.is_some());
        let weak = Rc::downgrade(self);
        let dlg = dialog.downgrade();
        scan.connect_activated(move |_| {
            if let Some(app) = weak.upgrade() {
                app.queue_scan(volume_id, String::new());
            }
            if let Some(d) = dlg.upgrade() {
                d.close();
            }
        });
        actions.add(&scan);
        let thumbs = adw::ButtonRow::builder().title("Make All Thumbnails").start_icon_name("image-x-generic-symbolic").build();
        thumbs.set_tooltip_text(Some("Thumbnails for every folder, so the disk can be browsed with pictures when it is away"));
        thumbs.set_sensitive(vs.root.is_some());
        let weak = Rc::downgrade(self);
        let dlg = dialog.downgrade();
        thumbs.connect_activated(move |_| {
            if let Some(app) = weak.upgrade() {
                app.make_all_thumbs(volume_id);
            }
            if let Some(d) = dlg.upgrade() {
                d.close();
            }
        });
        actions.add(&thumbs);
        let remove = adw::ButtonRow::builder().title("Remove from Catalog…").css_classes(["destructive-action"]).build();
        let weak = Rc::downgrade(self);
        let dlg = dialog.downgrade();
        remove.connect_activated(move |_| {
            if let Some(d) = dlg.upgrade() {
                d.close();
            }
            if let Some(app) = weak.upgrade() {
                app.confirm_remove_volume(volume_id);
            }
        });
        actions.add(&remove);
        page.add(&actions);

        dialog.add(&page);
        dialog.present(Some(&self.window));
        // Don't start with the name selected, one key away from replacing it.
        let d = dialog.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || {
            if let Some(d) = d.upgrade() {
                d.set_focus(None::<&gtk::Widget>);
            }
        });
    }

    // ---- preferences --------------------------------------------------------

    pub fn show_preferences(self: &Rc<Self>) {
        let Some(dir) = self.catalog_dir() else { return };
        let dialog = adw::PreferencesDialog::builder().title("Preferences").build();
        let page = adw::PreferencesPage::new();

        let cat_group = adw::PreferencesGroup::builder()
            .title("This Catalog")
            .description("Everything below is kept in the catalog folder, and goes wherever it is copied.")
            .build();
        let row = adw::ActionRow::builder()
            .title("Folder")
            .subtitle(glib::markup_escape_text(&dir.root.to_string_lossy()))
            .subtitle_selectable(true)
            .css_classes(["property"])
            .build();
        let open = gtk::Button::builder().icon_name("folder-open-symbolic").tooltip_text("Show in Files").valign(gtk::Align::Center).css_classes(["flat"]).build();
        let weak = Rc::downgrade(self);
        let root = dir.root.clone();
        open.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                let l = gtk::FileLauncher::new(Some(&gio::File::for_path(&root)));
                l.launch(Some(&app.window), None::<&gio::Cancellable>, |_| {});
            }
        });
        row.add_suffix(&open);
        cat_group.add(&row);
        page.add(&cat_group);

        let show = adw::SwitchRow::builder()
            .title("Show Excluded Folders")
            .subtitle("List them in folders and search results, marked as not indexed")
            .active(self.state.borrow().catalog.as_ref().is_some_and(|c| db::meta_bool(&c.conn, "show_excluded", true)))
            .build();
        let weak = Rc::downgrade(self);
        show.connect_active_notify(move |row| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(cat) = &app.state.borrow().catalog {
                let _ = db::meta_set(&cat.conn, "show_excluded", if row.is_active() { "1" } else { "0" });
            }
            app.reload_view();
        });
        page.add(&self.exclude_group(
            None,
            "Excluded Folders on Every Disk",
            "Folders whose name matches are listed but what is inside them is not indexed. * matches anything: *.roost, node_modules, .cache. Each disk can add its own in its properties.",
            Some(show.upcast_ref()),
        ));

        let thumbs = adw::PreferencesGroup::builder().title("Thumbnails").build();
        let ffmpeg = crate::thumbs::ffmpeg_available();
        let (pics, vids) = {
            let st = self.state.borrow();
            let conn = &st.catalog.as_ref().unwrap().conn;
            (db::meta_bool(conn, "thumbs_pictures", true), db::meta_bool(conn, "thumbs_videos", true))
        };
        let pic_row = adw::SwitchRow::builder().title("Pictures").subtitle("JPEG, PNG, WebP, GIF, TIFF, BMP").active(pics).build();
        let vid_row = adw::SwitchRow::builder()
            .title("Videos")
            .subtitle(if ffmpeg { "A frame from each video, made with ffmpeg" } else { "Needs ffmpeg, which was not found" })
            .active(vids && ffmpeg)
            .sensitive(ffmpeg)
            .build();
        for (row, key) in [(&pic_row, "thumbs_pictures"), (&vid_row, "thumbs_videos")] {
            let weak = Rc::downgrade(self);
            row.connect_active_notify(move |r| {
                if let Some(app) = weak.upgrade()
                    && let Some(cat) = &app.state.borrow().catalog
                {
                    let _ = db::meta_set(&cat.conn, key, if r.is_active() { "1" } else { "0" });
                }
            });
        }
        thumbs.add(&pic_row);
        thumbs.add(&vid_row);
        page.add(&thumbs);

        let dupes = adw::PreferencesGroup::builder()
            .title("Identical Files")
            .description("At the end of each scan, files that share a size are compared by their contents. Copies on other disks count, attached or not.")
            .build();
        let mb = {
            let st = self.state.borrow();
            let conn = &st.catalog.as_ref().unwrap().conn;
            db::meta_get(conn, "dupes_min_mb").and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0)
        };
        let min = adw::SpinRow::builder()
            .title("Smallest File Checked")
            .subtitle("In MB; smaller files are left out")
            .adjustment(&gtk::Adjustment::new(mb, 0.0, 100_000.0, 1.0, 10.0, 0.0))
            .build();
        let weak = Rc::downgrade(self);
        min.connect_value_notify(move |r| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(c) = &app.state.borrow().catalog {
                let _ = db::meta_set(&c.conn, "dupes_min_mb", &(r.value() as i64).to_string());
            }
        });
        dupes.add(&min);
        page.add(&dupes);

        dialog.add(&page);
        dialog.present(Some(&self.window));
    }

    // ---- names and confirmations --------------------------------------------

    /// Asks for a name; `on_ok` gets it when confirmed.
    pub fn ask_name(self: &Rc<Self>, heading: &str, initial: &str, ok: &str, on_ok: impl Fn(&Rc<App>, String) + 'static) {
        let entry = gtk::Entry::builder().text(initial).activates_default(true).build();
        let d = adw::AlertDialog::new(Some(heading), None);
        d.set_extra_child(Some(&entry));
        d.add_responses(&[("cancel", "Cancel"), ("ok", ok)]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("ok"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        let e2 = entry.clone();
        d.connect_response(None, move |_, resp| {
            if resp == "ok"
                && let Some(app) = weak.upgrade()
            {
                on_ok(&app, e2.text().to_string());
            }
        });
        d.present(Some(&self.window));
        // Select the name without its extension, as file managers do.
        let stem = match initial.rfind('.') {
            Some(i) if i > 0 => initial[..i].chars().count() as i32,
            _ => -1,
        };
        entry.grab_focus();
        entry.select_region(0, stem);
    }

    pub fn confirm(self: &Rc<Self>, heading: &str, body: &str, ok: &str, on_ok: impl Fn(&Rc<App>) + 'static) {
        let d = adw::AlertDialog::new(Some(heading), Some(body));
        d.add_responses(&[("cancel", "Cancel"), ("ok", ok)]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            if resp == "ok"
                && let Some(app) = weak.upgrade()
            {
                on_ok(&app);
            }
        });
        d.present(Some(&self.window));
    }

    pub fn show_about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Catalogger")
            .application_icon(APP_ID)
            .developer_name("Digitalku")
            .version(env!("CARGO_PKG_VERSION"))
            .website("https://github.com/digitalku/catalogger")
            .license_type(gtk::License::MitX11)
            .comments("Catalog your disks: browse and search their files, with thumbnails, even when they are not attached.")
            .build();
        about.present(Some(&self.window));
    }
}
