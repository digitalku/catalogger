//! Catalog folders on a cataloged disk (`KIND_CATALOG`) are shown but
//! protected: Catalogger does not open, rename, move, copy or delete them,
//! nor delete a folder holding one, nor move the folder holding the catalog
//! that is open.

use super::App;
use super::browser::Row;
use crate::catalog::CatalogDir;
use crate::db;
use crate::ops;
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What is about to happen to some files.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Copy,
    Move,
    Remove,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

impl App {
    pub(super) fn setup_protect(self: &Rc<Self>) {
        // The toast's Open Catalog button.
        let a = gio::SimpleAction::new("open-catalog-at", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        a.connect_activate(move |_, p| {
            if let (Some(app), Some(path)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) {
                app.open_catalog_from_menu(PathBuf::from(path));
            }
        });
        self.window.add_action(&a);
    }

    /// The folder of the catalog open in this window.
    fn open_catalog_root(&self) -> Option<PathBuf> {
        let root = self.catalog_dir()?.root;
        Some(root.canonicalize().unwrap_or(root))
    }

    /// Opening a catalog folder: not as a folder; a toast offers to open it
    /// as the catalog instead.
    pub(super) fn refuse_open(&self, row: &Row) {
        let toast = adw::Toast::new(&format!("“{}” is a Catalogger catalog and is not opened as a folder", row.name));
        toast.set_timeout(6);
        let path = self.volume(row.volume_id).and_then(|v| v.root).map(|root| ops::abs_path(&root, &row.rel));
        if let Some(p) = path.filter(|p| CatalogDir::is_catalog(p)) {
            toast.set_button_label(Some("Open Catalog"));
            toast.set_action_name(Some("win.open-catalog-at"));
            toast.set_action_target_value(Some(&p.to_string_lossy().to_variant()));
        }
        self.toasts.add_toast(toast);
    }

    /// Whether `op` may go ahead on these rows; if not, says why.
    pub(super) fn rows_allowed(&self, rows: &[Row], op: Op) -> bool {
        if let Some(r) = rows.iter().find(|r| r.is_catalog()) {
            self.refuse(&format!("“{}” is a Catalogger catalog. Catalogger does not move, copy or delete catalogs.", r.name));
            return false;
        }
        if op == Op::Remove {
            // Any catalog below, as the catalog knows it (also on a disk away).
            let found = {
                let st = self.state.borrow();
                let Some(cat) = &st.catalog else { return false };
                rows.iter()
                    .filter(|r| r.is_dir())
                    .find_map(|r| db::catalogs_below(&cat.conn, r.volume_id, &r.rel).ok().and_then(|v| v.into_iter().next()).map(|c| (r.name.clone(), c)))
            };
            if let Some((name, inside)) = found {
                self.refuse(&format!(
                    "“{name}” holds a Catalogger catalog ({inside}). Move the catalog out first, or delete it with Files."
                ));
                return false;
            }
        }
        let paths: Vec<PathBuf> = rows
            .iter()
            .filter_map(|r| self.volume(r.volume_id).and_then(|v| v.root).map(|root| ops::abs_path(&root, &r.rel)))
            .collect();
        self.paths_allowed(&paths, op)
    }

    /// The same for files by path (drops and pastes from other apps too).
    pub(super) fn paths_allowed(&self, paths: &[PathBuf], op: Op) -> bool {
        if let Some(p) = paths.iter().find(|p| CatalogDir::is_catalog(p)) {
            self.refuse(&format!("“{}” is a Catalogger catalog. Catalogger does not move, copy or delete catalogs.", name_of(p)));
            return false;
        }
        // The open catalog is in use: its folder stays put, whole.
        if let Some(open) = self.open_catalog_root()
            && let Some(p) = paths.iter().find(|p| open.starts_with(p.canonicalize().unwrap_or_else(|_| p.to_path_buf())))
        {
            let what = match op {
                Op::Copy => "copied",
                Op::Move => "moved or renamed",
                Op::Remove => "deleted",
            };
            self.refuse(&format!("“{}” holds the catalog open now, so it cannot be {what}.", name_of(p)));
            return false;
        }
        true
    }

    fn refuse(&self, text: &str) {
        self.error("Catalog Folders Are Protected", text);
    }
}
