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
                    // What the pattern kept out is indexed again.
                    app.include_unmatched(volume_id);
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
        let dialog = gtk::FileDialog::builder().title("Add Location: a Disk or a Folder").accept_label("Choose").modal(true).build();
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
                &format!("“{}” is a Catalogger catalog, or inside one, so it cannot be added as a location.", c.display()),
            );
            return;
        }
        let existing = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            db::find_volume(&cat.conn, id.info.uuid.as_deref(), &id.root_rel, &id.path.to_string_lossy()).ok().flatten()
        };
        if let Some(v) = existing {
            self.toast("This location is already in the catalog");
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
                body.push_str(&format!("\n“{}” is already in the catalog. It becomes the folder {p} of this location, keeping its thumbnails.", v.name));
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
            .label("Separate patterns with commas, e.g. *.roost, node_modules. Excluded folders are listed, but what is inside them is not indexed. Patterns for every location are in Preferences.")
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .margin_top(10)
            .build();
        let boxed = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        boxed.append(&group);
        boxed.append(&hint);
        // The top folders, read from the disk: turn off what to leave out
        // before the first scan ever goes in (system folders already off).
        let tops = self.top_folder_rows(&id.path);
        if !tops.is_empty() {
            let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
            for (row, _) in &tops {
                list.append(row);
            }
            let scroller = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(260)
                .child(&list)
                .build();
            let title = gtk::Label::builder().label("Folders to Index").xalign(0.0).css_classes(["heading"]).margin_top(18).margin_bottom(6).build();
            let note = gtk::Label::builder()
                .label("Turned off: listed, but nothing inside is indexed. System folders start off.")
                .wrap(true)
                .xalign(0.0)
                .css_classes(["dim-label", "caption"])
                .margin_top(6)
                .build();
            boxed.append(&title);
            boxed.append(&scroller);
            boxed.append(&note);
        }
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
            let mut patterns = split_patterns(&ex_row.text());
            // Each top folder turned off: a path pattern of this disk, as
            // Exclude from Index makes.
            patterns.extend(tops.iter().filter(|(r, _)| r.is_sensitive() && !r.is_active()).map(|(_, n)| exclude::escape(n)));
            app.add_volume(&id, name, &patterns);
        });
        d.present(Some(&self.window));
    }

    /// One switch per top folder of `path` (on: indexed), with the usual
    /// system folders off, and those every-disk patterns already keep out off
    /// and fixed. Hidden folders are left out when Exclude Hidden Folders is on.
    fn top_folder_rows(&self, path: &std::path::Path) -> Vec<(adw::SwitchRow, String)> {
        const SYSTEM: &[&str] = &[
            "windows", "program files", "program files (x86)", "programdata", "$recycle.bin", "system volume information", "node_modules",
        ];
        const LINUX_ROOT: &[&str] = &["proc", "sys", "dev", "run", "tmp", "snap"];
        let (excluder, hide_hidden) = {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return Vec::new() };
            let mut pats: Vec<String> = db::excludes(&c.conn, None).unwrap_or_default().into_iter().map(|(_, p)| p).collect();
            let hidden = db::exclude_hidden(&c.conn);
            if hidden {
                pats.push(db::HIDDEN_PATTERN.into());
            }
            (crate::exclude::Excluder::new(&pats), hidden)
        };
        let Ok(rd) = std::fs::read_dir(path) else { return Vec::new() };
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !(hide_hidden && n.starts_with('.')))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        let root = path == std::path::Path::new("/");
        names
            .into_iter()
            .map(|n| {
                let lower = n.to_lowercase();
                let system = SYSTEM.contains(&lower.as_str()) || (root && LINUX_ROOT.contains(&n.as_str()));
                let every = excluder.is_excluded(&n, &n);
                let row = adw::SwitchRow::builder().title(glib::markup_escape_text(&n)).active(!system && !every).build();
                if every {
                    row.set_sensitive(false);
                    row.set_subtitle("Excluded in every location");
                } else if system {
                    row.set_subtitle("System folder");
                }
                (row, n)
            })
            .collect()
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
                    self.error("Could Not Add the Location", &e.to_string());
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
                self.toast(&format!("“{}” is busy, so it stays a location of its own for now", old.name));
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
            super::sidebar::replace_in_order(&mut st.config.location_order, old.id, new_id);
            drop(st);
            self.clear_history();
            let mut st = self.state.borrow_mut();
            st.queue.retain(|q| q.volume_id != old.id);
            if let Location::Folder { volume_id, rel } = &st.location
                && *volume_id == old.id
            {
                open_rel = ops::join_rel(&prefix, rel);
            }
        }
        let cfg = self.state.borrow().config.clone();
        cfg.save();
        self.refresh_volumes();
        self.navigate(Location::Folder { volume_id: new_id, rel: open_rel });
        self.queue_scan(new_id, String::new());
    }

    // ---- removing a disk ----------------------------------------------------

    pub fn confirm_remove_volume(self: &Rc<Self>, volume_id: i64) {
        let Some(vs) = self.volume(volume_id) else { return };
        // What is lost, counted first.
        let (losses, backed_up) = {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            (db::volume_losses(&c.conn, volume_id).unwrap_or_default(), db::meta_get(&c.conn, "last_backup_at").is_some())
        };
        let (files, folders, marked, sets) = losses;
        let digits = super::sidebar::group_digits;
        let plural = |n: i64, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{} {many}", digits(n)) };
        let mut body = if folders == 0 {
            format!("{} {} removed from the catalog, with their thumbnails.", plural(files, "file", "files"), if files == 1 { "is" } else { "are" })
        } else {
            format!("{} and {} are removed from the catalog, with their thumbnails.", plural(files, "file", "files"), plural(folders, "folder", "folders"))
        };
        if marked > 0 {
            body += &format!(
                " {} of them {} tags, notes, ratings or sources, which are lost; adding the location again does not bring them back{}.",
                digits(marked),
                if marked == 1 { "has" } else { "have" },
                if backed_up { " (restoring a backup does)" } else { "" }
            );
        }
        if sets > 0 {
            body += &format!(" {} of identical files {} a copy.", plural(sets, "set", "sets"), if sets == 1 { "loses" } else { "lose" });
        }
        body += " Nothing on the disk itself is touched.";
        let d = adw::AlertDialog::new(Some(&format!("Remove “{}” from the Catalog?", vs.vol.name)), Some(&body));
        d.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
        d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "remove" {
                return;
            }
            if app.state.borrow().scan.as_ref().is_some_and(|s| s.volume_id == volume_id) {
                app.toast("Stop the scan of this location first");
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
                    app.error("Could Not Remove the Location", &e);
                }
                // Identical sets lose that disk's copies; tag counts change.
                if let Some(c) = &app.state.borrow().catalog {
                    let _ = db::update_dupe_sets(&c.conn);
                }
                app.refresh_dupe_count();
                app.refresh_tags();
                app.refresh_volumes();
                app.clear_history();
                app.forget_volume_in_tabs(volume_id);
                app.offer_clean_up();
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
        first: &[&gtk::Widget],
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder().title(title).description(description).build();
        for w in first {
            group.add(*w);
        }
        let add = adw::EntryRow::builder().title("Add a pattern, e.g. *.roost").show_apply_button(true).build();
        group.add(&add);
        let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
        fill_excludes(self, &group, &rows, volume_id);
        let weak = Rc::downgrade(self);
        let g = group.downgrade();
        add.connect_apply(move |entry| {
            let (Some(app), Some(group)) = (weak.upgrade(), g.upgrade()) else { return };
            let (mut good, mut bad) = (Vec::new(), Vec::new());
            for p in split_patterns(&entry.text()) {
                match exclude::validate(&p) {
                    Ok(p) => good.push(p),
                    Err(e) => bad.push(e),
                }
            }
            if !bad.is_empty() {
                entry.add_css_class("error");
                app.toast(&bad.join("; "));
                return;
            }
            entry.remove_css_class("error");
            if good.is_empty() {
                return;
            }
            // Applied at once, as from the item menu: asks first when the
            // patterns match folders that are indexed now.
            let (entry, rows) = (entry.clone(), rows.clone());
            app.add_patterns(volume_id, good, move |app| {
                entry.set_text("");
                fill_excludes(app, &group, &rows, volume_id);
            });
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
            "Path",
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
            "Excluded Folders in This Location",
            "Folders matching these are listed but not indexed. A pattern with / matches a path from the location's top, e.g. Videos/raw. Applies at once.",
            &[],
        ));

        let actions = adw::PreferencesGroup::new();
        let scan = adw::ButtonRow::builder().title("Scan Location Now").start_icon_name("view-refresh-symbolic").build();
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
        thumbs.set_tooltip_text(Some("Thumbnails for every folder, so the location can be browsed with pictures when it is away"));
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
        let page = adw::PreferencesPage::builder().title("This Catalog").icon_name("drive-multidisk-symbolic").build();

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
        page.add(&self.view_group());
        page.add(&self.backup_group());
        page.add(&self.clean_up_group());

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
            "Excluded Folders in Every Location",
            "Folders whose name matches are listed but what is inside them is not indexed. * matches anything: *.roost, node_modules, .cache. Each location can add its own in its properties.",
            &[show.upcast_ref(), &self.hidden_row(), &self.code_row()],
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
        let large = adw::SwitchRow::builder()
            .title("Large Thumbnails")
            .subtitle("Made 512 px, sharp at the grid's Huge and Giant sizes; about four times the space. Make All Thumbnails makes the smaller ones again.")
            .active(self.thumb_size() > crate::thumbs::SIZE)
            .build();
        let weak = Rc::downgrade(self);
        large.connect_active_notify(move |r| {
            if let Some(app) = weak.upgrade()
                && let Some(cat) = &app.state.borrow().catalog
            {
                let _ = db::meta_set(&cat.conn, "thumbs_large", if r.is_active() { "1" } else { "0" });
            }
        });
        thumbs.add(&large);
        page.add(&thumbs);

        let dupes = adw::PreferencesGroup::builder()
            .title("Identical Files")
            .description("At the end of each scan, files that share a size are compared by their contents. Copies in other locations count, attached or not.")
            .build();
        let kb = {
            let st = self.state.borrow();
            crate::dupes::min_kb(&st.catalog.as_ref().unwrap().conn)
        };
        let min = adw::SpinRow::builder()
            .title("Smallest File Checked")
            .subtitle("In KB (1024 KB = 1 MB); smaller files are left out")
            .adjustment(&gtk::Adjustment::new(kb as f64, 0.0, 102_400_000.0, 64.0, 1024.0, 0.0))
            .build();
        let weak = Rc::downgrade(self);
        min.connect_value_notify(move |r| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(c) = &app.state.borrow().catalog {
                let _ = crate::dupes::set_min_kb(&c.conn, r.value().round() as i64);
            }
        });
        dupes.add(&min);
        let verify = {
            let st = self.state.borrow();
            super::review::verify_bytes(&st.catalog.as_ref().unwrap().conn)
        };
        let verify_row = adw::SwitchRow::builder()
            .title("Compare Every Copy Before Trashing")
            .subtitle("Keep Selected reads each copy byte for byte, even when it is unchanged since the scan. Slower; copies on network disks are always compared")
            .active(verify)
            .build();
        let weak = Rc::downgrade(self);
        verify_row.connect_active_notify(move |r| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(c) = &app.state.borrow().catalog {
                let _ = db::meta_set(&c.conn, "dupes_verify_bytes", if r.is_active() { "1" } else { "0" });
            }
        });
        dupes.add(&verify_row);
        page.add(&dupes);

        dialog.add(&page);
        dialog.add(&self.application_page());
        dialog.present(Some(&self.window));
    }

    /// Preferences' Backup group: when the catalog was last backed up, Back Up
    /// Now, and Restore from Backup (seldom used, so not in the main menu).
    fn backup_group(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title("Backup")
            .description("A backup holds the catalog's database: locations, files, tags, notes and settings. Thumbnails are made again.")
            .build();
        let last = self.state.borrow().catalog.as_ref().and_then(|c| db::meta_get(&c.conn, "last_backup_at")).and_then(|v| v.parse::<i64>().ok());
        let backup_row = adw::ActionRow::builder()
            .title("Last Backup")
            .subtitle(last.map(super::backup::ago).unwrap_or_else(|| "Never backed up".into()))
            .build();
        backup_row.add_suffix(&gtk::Button::builder().label("Back Up Now…").valign(gtk::Align::Center).action_name("win.backup-catalog").build());
        let restore_row = adw::ActionRow::builder()
            .title("Restore from Backup")
            .subtitle("Replaces this catalog with a backup; the database replaced is kept beside it")
            .build();
        restore_row.add_suffix(&gtk::Button::builder().label("Restore…").valign(gtk::Align::Center).action_name("win.restore-catalog").build());
        group.add(&backup_row);
        group.add(&restore_row);
        group
    }

    /// This Catalog → View: settings kept with the catalog
    /// (`catalog_settings`).
    fn view_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let search_in = self.state.borrow().config.search_in.min(2);
        let where_row = adw::ComboRow::builder()
            .title("Search In")
            .subtitle("Where a new search looks; the search bar can change it each time")
            .model(&gtk::StringList::new(&["All Locations", "This Location", "This Folder"]))
            .selected(search_in)
            .build();
        let weak = Rc::downgrade(self);
        where_row.connect_selected_notify(move |r| {
            if let Some(app) = weak.upgrade() {
                let mut st = app.state.borrow_mut();
                st.config.search_in = r.selected();
                st.config.save();
            }
        });
        let files = adw::PreferencesGroup::builder()
            .title("View")
            .description("How this catalog is shown, kept in its folder (settings.json) with its views, zoom, columns and tabs.")
            .build();
        files.add(&where_row);
        let hidden = adw::SwitchRow::builder()
            .title("Show Hidden Files")
            .subtitle("Files and folders whose name starts with a dot (Ctrl+H)")
            .active(self.state.borrow().config.show_hidden)
            .build();
        let weak = Rc::downgrade(self);
        hidden.connect_active_notify(move |r| {
            if let Some(app) = weak.upgrade()
                && let Some(a) = app.window.lookup_action("show-hidden")
                && a.state().and_then(|s| s.get::<bool>()) != Some(r.is_active())
            {
                a.change_state(&r.is_active().to_variant());
            }
        });
        files.add(&hidden);
        let covers = adw::SwitchRow::builder()
            .title("Folder Covers")
            .subtitle("Folders in the grid show some of the pictures they hold")
            .active(self.state.borrow().config.folder_covers)
            .build();
        let weak = Rc::downgrade(self);
        covers.connect_active_notify(move |r| {
            let Some(app) = weak.upgrade() else { return };
            {
                let mut st = app.state.borrow_mut();
                st.config.folder_covers = r.is_active();
                st.config.save();
                st.covers.clear();
            }
            app.reload_view();
        });
        files.add(&covers);
        files
    }

    /// Settings of the application on this machine, for every catalog.
    fn application_page(self: &Rc<Self>) -> adw::PreferencesPage {
        let page = adw::PreferencesPage::builder().title("Application").icon_name("preferences-system-symbolic").build();
        let group = adw::PreferencesGroup::builder()
            .title("Search")
            .description("Kept on this computer, for every catalog.")
            .build();
        let typing = self.state.borrow().config.search_while_typing;
        let typing_row = adw::SwitchRow::builder()
            .title("Search While Typing")
            .subtitle("Search a second after the last key; off, only Enter searches")
            .active(typing)
            .build();
        let weak = Rc::downgrade(self);
        typing_row.connect_active_notify(move |r| {
            if let Some(app) = weak.upgrade() {
                let mut st = app.state.borrow_mut();
                st.config.search_while_typing = r.is_active();
                st.config.save();
            }
        });
        group.add(&typing_row);
        page.add(&group);


        // The apps chosen with "Always use", each with a remove button.
        let apps = adw::PreferencesGroup::builder()
            .title("Default Apps")
            .description("Chosen with “Always use” when opening a file; Open With in the item menu changes them.")
            .build();
        let mut chosen: Vec<(String, crate::config::ChosenApp)> = self.state.borrow().config.default_apps.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        chosen.sort_by_key(|(ct, _)| super::openwith::type_name(ct).to_lowercase());
        if chosen.is_empty() {
            apps.add(&adw::ActionRow::builder().title("None yet").css_classes(["dim-label"]).build());
        }
        for (ct, app) in chosen {
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&super::openwith::type_name(&ct))).subtitle(glib::markup_escape_text(&app.name)).build();
            let del = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text("Ask Again").valign(gtk::Align::Center).css_classes(["flat"]).build();
            let weak = Rc::downgrade(self);
            let (r, g) = (row.downgrade(), apps.downgrade());
            del.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                {
                    let mut st = app.state.borrow_mut();
                    st.config.default_apps.remove(&ct);
                    st.config.save();
                }
                if let (Some(r), Some(g)) = (r.upgrade(), g.upgrade()) {
                    g.remove(&r);
                }
            });
            row.add_suffix(&del);
            apps.add(&row);
        }
        page.add(&apps);
        page
    }

    /// Adds exclude patterns from the settings and applies them at once: the
    /// folders they match leave the index, on every disk they concern.
    pub(super) fn add_patterns(self: &Rc<Self>, scope: Option<i64>, patterns: Vec<String>, done: impl Fn(&Rc<App>) + 'static) {
        let volumes: Vec<i64> = match scope {
            Some(v) => vec![v],
            None => self.state.borrow().volumes.iter().map(|v| v.vol.id).collect(),
        };
        let (folders, items, marked) = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            volumes.iter().filter_map(|v| ops::exclude_preview(&cat.conn, *v, &patterns).ok()).fold((0, 0, 0), |(f, i, m), p| {
                (f + p.folders.len() as i64, i + p.items, m + p.marked)
            })
        };
        let Some(cat) = self.catalog_dir() else { return };
        let done = Rc::new(done);
        let run = move |app: &Rc<App>| {
            let (cat, patterns, volumes, done) = (cat.clone(), patterns.clone(), volumes.clone(), done.clone());
            app.run_op_then(move || ops::add_excludes(&cat, scope, &patterns, &volumes), move |app, out| {
                app.apply_outcome(out, true);
                done(app);
            });
        };
        if folders == 0 {
            run(self);
            return;
        }
        let digits = super::sidebar::group_digits;
        let body = exclude_body(&format!("{} indexed {} {}", digits(folders), if folders == 1 { "folder" } else { "folders" }, if folders == 1 { "matches" } else { "match" }), folders, items, marked);
        self.confirm(&format!("Exclude {} {}?", digits(folders), if folders == 1 { "Folder" } else { "Folders" }), &body, "Exclude", run);
    }

    /// Preferences' Exclude Hidden Folders switch: applied at once, asking
    /// first when hidden folders are indexed now; turned back if not.
    fn hidden_row(self: &Rc<Self>) -> gtk::Widget {
        let on = self.state.borrow().catalog.as_ref().is_some_and(|c| db::exclude_hidden(&c.conn));
        let row = adw::SwitchRow::builder()
            .title("Exclude Hidden Folders")
            .subtitle("Folders whose name starts with a dot (.git, .cache, .local): listed, not indexed")
            .active(on)
            .build();
        let quiet = Rc::new(std::cell::Cell::new(false));
        let weak = Rc::downgrade(self);
        row.connect_active_notify(move |row| {
            if quiet.get() {
                return;
            }
            let Some(app) = weak.upgrade() else { return };
            let on = row.is_active();
            let (row, quiet) = (row.downgrade(), quiet.clone());
            app.set_hidden_excluded(on, move || {
                if let Some(row) = row.upgrade() {
                    quiet.set(true);
                    row.set_active(!on);
                    quiet.set(false);
                }
            });
        });
        row.upcast()
    }

    /// Preferences' Exclude Code Files from Index switch: applied at once,
    /// asking first when code files are in the catalog now; turned back if
    /// not.
    fn code_row(self: &Rc<Self>) -> gtk::Widget {
        let on = self.state.borrow().catalog.as_ref().is_some_and(|c| db::exclude_code(&c.conn));
        let row = adw::SwitchRow::builder()
            .title("Exclude Code Files from Index")
            .subtitle("Source code, build output and project data (.js, .py, .rs, .json, .o, …) are not cataloged, to keep it small; their folders stay")
            .active(on)
            .build();
        let quiet = Rc::new(std::cell::Cell::new(false));
        let weak = Rc::downgrade(self);
        row.connect_active_notify(move |row| {
            if quiet.get() {
                return;
            }
            let Some(app) = weak.upgrade() else { return };
            let on = row.is_active();
            let (row, quiet) = (row.downgrade(), quiet.clone());
            app.set_code_excluded(on, move || {
                if let Some(row) = row.upgrade() {
                    quiet.set(true);
                    row.set_active(!on);
                    quiet.set(false);
                }
            });
        });
        row.upcast()
    }

    /// Switches Exclude Code Files from Index; `undo` turns the switch back
    /// when the question is declined. On, the code files leave the catalog
    /// and a toast offers Clean Up Catalog; off, a toast offers to scan the
    /// attached locations, which brings them back.
    pub(super) fn set_code_excluded(self: &Rc<Self>, on: bool, undo: impl Fn() + 'static) {
        let Some(cat) = self.catalog_dir() else { return };
        let volumes: Vec<i64> = self.state.borrow().volumes.iter().map(|v| v.vol.id).collect();
        let (items, marked) = if on {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            db::code_count(&c.conn).unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        let digits = super::sidebar::group_digits;
        let run = move |app: &Rc<App>| {
            let (cat, volumes) = (cat.clone(), volumes.clone());
            app.run_op_then(move || ops::set_exclude_code(&cat, on, &volumes), move |app, out| {
                app.apply_outcome(out, true);
                let t = if on && items > 0 {
                    let n = if items == 1 { "1 code file".to_string() } else { format!("{} code files", digits(items)) };
                    adw::Toast::builder().title(format!("{n} removed from the catalog")).button_label("Clean Up").action_name("win.clean-up").timeout(10).build()
                } else if on {
                    adw::Toast::builder().title("Code files will not be cataloged").build()
                } else if app.state.borrow().volumes.iter().any(|v| v.root.is_some()) {
                    adw::Toast::builder()
                        .title("Code files come back at each location's next scan")
                        .button_label("Scan Now")
                        .action_name("win.scan-attached")
                        .timeout(10)
                        .build()
                } else {
                    adw::Toast::builder().title("Code files come back at each location's next scan").build()
                };
                app.toasts.add_toast(t);
            });
        };
        if items == 0 {
            run(self);
            return;
        }
        let mut body = format!(
            "{} in the catalog now. {} removed from it, and the files of the same kinds found later are not cataloged",
            if items == 1 { "1 code file is".to_string() } else { format!("{} code files are", digits(items)) },
            if items == 1 { "It is" } else { "They are" },
        );
        if marked > 0 {
            body += &format!(
                "; the tags, notes, ratings and sources of {} of them come back if this is turned off before Clean Up Catalog",
                digits(marked)
            );
        }
        body += ". The files on the disk are not touched; their folders stay. Clean Up Catalog gives the space back.";
        let d = adw::AlertDialog::new(Some(&format!("Remove {} Code {}?", digits(items), if items == 1 { "File" } else { "Files" })), Some(&body));
        d.add_responses(&[("cancel", "Cancel"), ("ok", "Remove")]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp == "ok" {
                run(&app);
            } else {
                undo();
            }
        });
        d.present(Some(&self.window));
    }

    /// Switches Exclude Hidden Folders; `undo` turns the switch back when
    /// the confirmation is declined.
    pub(super) fn set_hidden_excluded(self: &Rc<Self>, on: bool, undo: impl Fn() + 'static) {
        let Some(cat) = self.catalog_dir() else { return };
        let volumes: Vec<(i64, bool)> = self.state.borrow().volumes.iter().map(|v| (v.vol.id, v.root.is_some())).collect();
        let run = {
            let cat = cat.clone();
            let volumes = volumes.clone();
            move |app: &Rc<App>| {
                let (cat, volumes) = (cat.clone(), volumes.clone());
                app.run_op(move || ops::set_exclude_hidden(&cat, on, &volumes));
            }
        };
        let (folders, items, marked) = if on {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            let p = [db::HIDDEN_PATTERN.to_string()];
            volumes.iter().filter_map(|(v, _)| ops::exclude_preview(&c.conn, *v, &p).ok()).fold((0, 0, 0), |(f, i, m), x| {
                (f + x.folders.len() as i64, i + x.items, m + x.marked)
            })
        } else {
            (0, 0, 0)
        };
        if folders == 0 {
            run(self);
            return;
        }
        let digits = super::sidebar::group_digits;
        let what = if folders == 1 { "1 hidden folder is indexed now".to_string() } else { format!("{} hidden folders are indexed now", digits(folders)) };
        let d = adw::AlertDialog::new(
            Some(&format!("Exclude {} Hidden {}?", digits(folders), if folders == 1 { "Folder" } else { "Folders" })),
            Some(&exclude_body(&what, folders, items, marked)),
        );
        d.add_responses(&[("cancel", "Cancel"), ("ok", "Exclude")]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp == "ok" {
                run(&app);
            } else {
                undo();
            }
        });
        d.present(Some(&self.window));
    }

    /// After a pattern was removed: the folders it kept out are indexed again.
    pub(super) fn include_unmatched(self: &Rc<Self>, scope: Option<i64>) {
        let Some(cat) = self.catalog_dir() else { return };
        let volumes: Vec<(i64, bool)> = self
            .state
            .borrow()
            .volumes
            .iter()
            .filter(|v| scope.is_none_or(|s| s == v.vol.id))
            .map(|v| (v.vol.id, v.root.is_some()))
            .collect();
        self.run_op(move || {
            let mut out = ops::Outcome::default();
            for (v, attached) in volumes {
                out.merge(ops::include_unmatched(&cat, v, attached)?);
            }
            Ok(out)
        });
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
        // Select the name without its extension, as file managers do. The
        // entry selects all of its text whenever it is given the focus, and
        // the dialog gives it again once shown: until a key or a click, the
        // name is selected again each time.
        let stem = match initial.rfind('.') {
            Some(i) if i > 0 => initial[..i].chars().count() as i32,
            _ => -1,
        };
        let all = initial.chars().count() as i32;
        if stem > 0 {
            let touched = Rc::new(std::cell::Cell::new(false));
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let t = touched.clone();
            keys.connect_key_pressed(move |_, _, _, _| {
                t.set(true);
                glib::Propagation::Proceed
            });
            entry.add_controller(keys);
            let click = gtk::GestureClick::new();
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            let t = touched.clone();
            click.connect_pressed(move |_, _, _, _| t.set(true));
            entry.add_controller(click);
            // Selecting all moves the cursor to the end (the selection's
            // other end stays at 0).
            entry.connect_cursor_position_notify(move |e| {
                if touched.get() || e.selection_bounds() != Some((0, all)) {
                    return;
                }
                let e = e.downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(e) = e.upgrade() {
                        e.select_region(0, stem);
                    }
                });
            });
        }
        d.present(Some(&self.window));
        entry.grab_focus();
    }

    /// A confirmation whose answer changes nothing that cannot be undone.
    pub fn confirm_plain(self: &Rc<Self>, heading: &str, body: &str, ok: &str, on_ok: impl Fn(&Rc<App>) + 'static) {
        let d = adw::AlertDialog::new(Some(heading), Some(body));
        d.add_responses(&[("cancel", "Cancel"), ("ok", ok)]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("ok"));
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
            .comments("Catalog your disks and folders: browse and search their files, with thumbnails, even when they are not attached.")
            .build();
        about.present(Some(&self.window));
    }
}

/// The confirmation's text when folders leave the index: `what` (how many
/// match), then what is kept and what is not.
fn exclude_body(what: &str, folders: i64, items: i64, marked: i64) -> String {
    let digits = super::sidebar::group_digits;
    let mut body = format!(
        "{what}. {} inside {} removed from the catalog",
        if items == 1 { "1 item".to_string() } else { format!("{} items", digits(items)) },
        if items == 1 { "is" } else { "are" },
    );
    if marked > 0 {
        body += &format!(
            "; the tags, notes, ratings and sources of {} of them come back if they are included again before Clean Up Catalog",
            digits(marked)
        );
    }
    body += if folders == 1 {
        ". The files on the disk are not touched; the folder stays listed, marked not indexed."
    } else {
        ". The files on the disk are not touched; the folders stay listed, marked not indexed."
    };
    body
}
