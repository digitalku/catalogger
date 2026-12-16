//! Back Up Now… and Restore… (Preferences → Backup): the catalog's
//! database copied into a folder of its own, thumbnails left out
//! (`CatalogDir::backup_to`, `restore_from`).

use super::App;
use crate::catalog::CatalogDir;
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;

/// "3 days ago", for when the last backup was made.
pub fn ago(when: i64) -> String {
    let s = (db::now() - when).max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => plural(s / 60, "minute"),
        3600..86_400 => plural(s / 3600, "hour"),
        86_400..2_592_000 => plural(s / 86_400, "day"),
        _ => glib::DateTime::from_unix_local(when).ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default(),
    }
}

/// "2026-12-12 14.30", for names of backups and replaced databases.
fn now_stamp() -> String {
    glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d %H.%M").ok()).map(|s| s.to_string()).unwrap_or_default()
}

/// The catalog a backup folder came from: "mycatalog backup 2026-12-12
/// 10.29" → "mycatalog".
fn restored_name(backup: &std::path::Path) -> String {
    let name = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Catalog".into());
    match name.rfind(" backup ") {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => format!("{name} (restored)"),
    }
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") }
}

impl App {
    pub(super) fn setup_backup(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let a = gio::SimpleAction::new("backup-catalog", None);
        a.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.choose_backup_place();
            }
        });
        self.window.add_action(&a);
        // From the start page: a backup made into a catalog of its own.
        let weak = Rc::downgrade(self);
        let a = gio::SimpleAction::new("restore-new", None);
        a.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.restore_as_new();
            }
        });
        self.window.add_action(&a);
        let weak = Rc::downgrade(self);
        let a = gio::SimpleAction::new("restore-catalog", None);
        a.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.choose_backup_to_restore();
            }
        });
        self.window.add_action(&a);
        // A toast's Show in Files button.
        let weak = Rc::downgrade(self);
        let a = gio::SimpleAction::new("open-folder-path", Some(glib::VariantTy::STRING));
        a.connect_activate(move |_, p| {
            if let (Some(app), Some(path)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(Some(&app.window), None::<&gio::Cancellable>, |_| {});
            }
        });
        self.window.add_action(&a);
    }

    fn choose_backup_place(self: &Rc<Self>) {
        let Some(cat) = self.catalog_dir() else { return };
        let key = cat.root.to_string_lossy().into_owned();
        let dialog = gtk::FileDialog::builder().title("Back Up Catalog Into").accept_label("Back Up Here").modal(true).build();
        if let Some(last) = self.state.borrow().config.backup_dirs.get(&key).filter(|p| p.is_dir()) {
            dialog.set_initial_folder(Some(&gio::File::for_path(last)));
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let Ok(file) = dialog.select_folder_future(Some(&app.window)).await else { return };
            let Some(parent) = file.path() else { return };
            {
                let mut st = app.state.borrow_mut();
                st.config.backup_dirs.insert(key, parent.clone());
                st.config.save();
            }
            app.back_up_into(parent);
        });
    }

    /// Makes a backup inside `parent`, on a worker.
    pub(super) fn back_up_into(self: &Rc<Self>, parent: PathBuf) {
        let Some(cat) = self.catalog_dir() else { return };
        let catalog_name = cat.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Catalog".into());
        let name = format!("{catalog_name} backup {}", now_stamp());
        self.toast("Backing up the catalog…");
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || cat.backup_to(&parent, &name)).await;
            let Some(app) = weak.upgrade() else { return };
            match r {
                Ok(Ok(folder)) => {
                    if let Some(c) = &app.state.borrow().catalog {
                        let _ = db::meta_set(&c.conn, "last_backup_at", &db::now().to_string());
                    }
                    let t = adw::Toast::new(&format!("Backed up to “{}”", folder.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
                    t.set_button_label(Some("Show in Files"));
                    t.set_action_name(Some("win.open-folder-path"));
                    t.set_action_target_value(Some(&folder.to_string_lossy().to_variant()));
                    t.set_timeout(8);
                    app.toasts.add_toast(t);
                }
                Ok(Err(e)) => app.error("Could Not Back Up the Catalog", &e),
                Err(_) => app.error("Could Not Back Up the Catalog", "The backup stopped unexpectedly."),
            }
        });
    }

    fn choose_backup_to_restore(self: &Rc<Self>) {
        let Some(cat) = self.catalog_dir() else { return };
        let dialog = gtk::FileDialog::builder().title("Restore from Backup").accept_label("Choose").modal(true).build();
        if let Some(last) = self.state.borrow().config.backup_dirs.get(&*cat.root.to_string_lossy()).filter(|p| p.is_dir()) {
            dialog.set_initial_folder(Some(&gio::File::for_path(last)));
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let Ok(file) = dialog.select_folder_future(Some(&app.window)).await else { return };
            let Some(backup) = file.path() else { return };
            app.confirm_restore(cat, backup);
        });
    }

    pub(super) fn confirm_restore(self: &Rc<Self>, cat: CatalogDir, backup: PathBuf) {
        let same = backup.canonicalize().ok() == cat.root.canonicalize().ok();
        if same || !CatalogDir::is_catalog(&backup) {
            self.error(
                "Not a Backup",
                &if same {
                    "That is the catalog open now. Choose the folder of a backup.".to_string()
                } else {
                    format!("“{}” holds no catalog. Choose a backup folder (it holds catalogger.db).", backup.display())
                },
            );
            return;
        }
        // When the backup was made: its database's time.
        let when = std::fs::metadata(CatalogDir::new(&backup).db_path())
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok())
            .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let d = adw::AlertDialog::new(
            Some("Restore the Catalog?"),
            Some(&format!(
                "The catalog is replaced by the backup of {when}. Locations, tags, notes and everything else return to how they were then; changes made since are lost. Thumbnails are made again. The database replaced is kept beside it as catalogger.db.before-restore."
            )),
        );
        d.add_responses(&[("cancel", "Cancel"), ("restore", "Restore")]);
        d.set_response_appearance("restore", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "restore" {
                return;
            }
            // Preferences (where Restore is) closes; every connection is closed
            // first; then the catalog opens again.
            if let Some(d) = app.window.visible_dialog() {
                d.force_close();
            }
            app.close_catalog();
            let (cat, backup) = (cat.clone(), backup.clone());
            let weak = Rc::downgrade(&app);
            glib::spawn_future_local(async move {
                let root = cat.root.clone();
                let stamp = now_stamp();
                let r = gio::spawn_blocking(move || cat.restore_from(&backup, &stamp)).await;
                let Some(app) = weak.upgrade() else { return };
                match r {
                    Ok(Ok(())) => {
                        app.open_catalog(root);
                        app.toast("The catalog is restored");
                    }
                    Ok(Err(e)) => {
                        app.error("Could Not Restore the Catalog", &e);
                        app.open_catalog(root);
                    }
                    Err(_) => app.open_catalog(root),
                }
            });
        });
        d.present(Some(&self.window));
    }

    /// Restore a Backup… (start page): choose a backup, then where the
    /// restored catalog goes; a new catalog folder is made there and opens.
    fn restore_as_new(self: &Rc<Self>) {
        let pick = gtk::FileDialog::builder().title("Choose the Backup").accept_label("Choose").modal(true).build();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let Ok(file) = pick.select_folder_future(Some(&app.window)).await else { return };
            let Some(backup) = file.path() else { return };
            if !CatalogDir::is_catalog(&backup) {
                app.error("Not a Backup", &format!("“{}” holds no catalog. Choose a backup folder (it holds catalogger.db).", backup.display()));
                return;
            }
            let place = gtk::FileDialog::builder().title("Restore the Catalog Into").accept_label("Restore Here").modal(true).build();
            let Ok(file) = place.select_folder_future(Some(&app.window)).await else { return };
            let Some(parent) = file.path() else { return };
            app.restore_into(backup, parent);
        });
    }

    /// Makes a new catalog folder inside `parent` from `backup`, and opens it.
    pub(super) fn restore_into(self: &Rc<Self>, backup: PathBuf, parent: PathBuf) {
        let base = restored_name(&backup);
        let mut dest = parent.join(&base);
        let mut n = 2;
        while dest.exists() {
            dest = parent.join(format!("{base} ({n})"));
            n += 1;
        }
        self.toast("Restoring the catalog…");
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let target = dest.clone();
            let r = gio::spawn_blocking(move || {
                let cat = CatalogDir::create(&target)?;
                cat.restore_from(&backup, &now_stamp()).inspect_err(|_| {
                    let _ = std::fs::remove_dir_all(&target);
                })
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            match r {
                Ok(Ok(())) => {
                    app.open_catalog(dest);
                    app.toast("The catalog is restored");
                }
                Ok(Err(e)) => app.error("Could Not Restore the Catalog", &e),
                Err(_) => app.error("Could Not Restore the Catalog", "The restore stopped unexpectedly."),
            }
        });
    }
}
