//! Clean Up Catalog (Preferences → This Catalog → Maintenance): the
//! database gives back the space of deleted rows, its search indexes are
//! tidied, unused thumbnails go, and it is checked (`CatalogDir::clean_up`).
//! The catalog is closed meanwhile (no connection may be open) and opens
//! again where it was, as after a restore. Offered after a removal that
//! leaves much of the database unused (`offer_clean_up`).

use super::App;
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

/// The offer after a removal: at least this much unused…
const OFFER_BYTES: i64 = 50 * 1024 * 1024;
/// …and more than this part of the database.
const OFFER_SHARE: f64 = 0.25;
/// Or more than this many items of gone files and folders kept.
const OFFER_GONE: i64 = 20_000;

impl App {
    pub(super) fn setup_clean_up(self: &Rc<Self>) {
        let a = gio::SimpleAction::new("clean-up", None);
        let weak = Rc::downgrade(self);
        a.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.confirm_clean_up();
            }
        });
        self.window.add_action(&a);
    }

    /// Something else writes to the catalog now: a scan, a file operation,
    /// Make All Thumbnails.
    pub(super) fn clean_up_blocked(&self) -> bool {
        let st = self.state.borrow();
        st.scan.is_some() || st.busy || st.op_cancel.is_some() || st.disk_thumbs.is_some()
    }

    /// (database bytes, unused bytes) of the open catalog.
    fn catalog_bytes(&self) -> Option<(i64, i64)> {
        let st = self.state.borrow();
        let c = st.catalog.as_ref()?;
        Some((db::db_bytes(&c.conn), db::free_bytes(&c.conn)))
    }

    /// How many items of gone files and folders the catalog keeps until
    /// Clean Up (`db::park_subtree`).
    fn gone_count(&self) -> i64 {
        let st = self.state.borrow();
        st.catalog.as_ref().and_then(|c| db::gone_count(&c.conn).ok()).unwrap_or(0)
    }

    /// Preferences' Maintenance group.
    pub(super) fn clean_up_group(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder().title("Maintenance").build();
        let (size, free) = self.catalog_bytes().unwrap_or((0, 0));
        let mut subtitle = if free >= 1024 * 1024 {
            format!("{} · {} can be freed", glib::format_size(size as u64), glib::format_size(free as u64))
        } else {
            format!("{} · Nothing much to free", glib::format_size(size as u64))
        };
        let last = self.state.borrow().catalog.as_ref().and_then(|c| db::meta_get(&c.conn, "last_cleanup_at")).and_then(|v| v.parse::<i64>().ok());
        if let Some(t) = last {
            subtitle.push_str(&format!(" · Last cleaned up {}", super::backup::ago(t)));
        }
        let row = adw::ActionRow::builder().title("Clean Up Catalog").subtitle(subtitle).build();
        let button = gtk::Button::builder().label("Clean Up…").valign(gtk::Align::Center).action_name("win.clean-up").build();
        if self.clean_up_blocked() {
            button.set_tooltip_text(Some("Not while a scan, a file operation or Make All Thumbnails runs"));
        } else {
            button.set_tooltip_text(Some("Gives back the space of removed items, tidies the search, removes unused thumbnails and checks the catalog"));
        }
        row.add_suffix(&button);
        group.add(&row);
        let gone = self.gone_count();
        let kept = adw::ActionRow::builder()
            .title("Kept for Items That Are Gone")
            .subtitle(if gone == 0 {
                "Nothing".to_string()
            } else {
                format!(
                    "{} · tags, notes and thumbnails of items moved to the Trash or gone from their disks, given back if they return. Clean Up forgets them.",
                    super::sidebar::group_digits(gone)
                )
            })
            .subtitle_lines(3)
            .build();
        group.add(&kept);
        group
    }

    fn confirm_clean_up(self: &Rc<Self>) {
        if self.clean_up_blocked() {
            self.toast("Wait until the scan, the file operation or Make All Thumbnails is done");
            return;
        }
        let Some(dir) = self.catalog_dir() else { return };
        let (size, free) = self.catalog_bytes().unwrap_or((0, 0));
        let name = dir.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let gone = self.gone_count();
        let kept = if gone == 0 {
            "Tags, notes, ratings and thumbnails stay.".to_string()
        } else {
            format!(
                "Tags, notes, ratings and thumbnails stay, except those of the {} items moved to the Trash or gone from their disks: they are forgotten, and do not come back if the items do.",
                super::sidebar::group_digits(gone)
            )
        };
        let d = adw::AlertDialog::new(
            Some(&format!("Clean Up “{name}”?")),
            Some(&format!(
                "The catalog closes for a moment and opens again. It needs about {} free beside the catalog; {} can be freed. {kept}",
                glib::format_size((size - free).max(0) as u64),
                glib::format_size(free.max(0) as u64)
            )),
        );
        d.add_responses(&[("cancel", "Cancel"), ("clean", "Clean Up")]);
        d.set_response_appearance("clean", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("clean"));
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, r| {
            if r == "clean"
                && let Some(app) = weak.upgrade()
            {
                app.run_clean_up();
            }
        });
        // Over Preferences when it is open.
        match self.window.visible_dialog() {
            Some(p) => d.present(Some(&p)),
            None => d.present(Some(&self.window)),
        }
    }

    /// Closes the catalog, cleans it up on a worker with a dialog saying
    /// the step, then opens it again.
    pub(super) fn run_clean_up(self: &Rc<Self>) {
        if self.clean_up_blocked() {
            return;
        }
        let Some(dir) = self.catalog_dir() else { return };
        if let Some(d) = self.window.visible_dialog() {
            d.force_close();
        }
        let progress = adw::AlertDialog::new(Some("Cleaning Up the Catalog…"), Some("Checking the catalog…"));
        progress.set_extra_child(Some(&adw::Spinner::builder().height_request(32).build()));
        progress.set_can_close(false);
        progress.present(Some(&self.window));
        self.close_catalog();
        let root = dir.root.clone();
        let (tx, rx) = async_channel::unbounded::<String>();
        let p = progress.clone();
        glib::spawn_future_local(async move {
            while let Ok(text) = rx.recv().await {
                p.set_body(&text);
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || dir.clean_up(&|s: &str| drop(tx.send_blocking(s.to_string())))).await;
            progress.set_can_close(true);
            progress.force_close();
            let Some(app) = weak.upgrade() else { return };
            app.open_catalog(root);
            match r {
                Ok(Ok(out)) => match out.damage {
                    Some(what) => app.error(
                        "The Catalog Is Damaged",
                        &format!(
                            "SQLite reports:\n{what}\n\nNothing was changed. Restore a backup (Preferences → Backup), or make a new catalog and scan the locations again."
                        ),
                    ),
                    None => {
                        let freed = out.bytes_before.saturating_sub(out.bytes_after);
                        let mut text = if freed >= 1024 * 1024 {
                            format!("Catalog cleaned up · {} freed", glib::format_size(freed))
                        } else {
                            "Catalog cleaned up and checked".to_string()
                        };
                        if out.forgotten > 0 {
                            text.push_str(&format!(" · {} gone items forgotten", super::sidebar::group_digits(out.forgotten as i64)));
                        }
                        if out.thumbs_removed > 0 {
                            text.push_str(&format!(" · {} unused thumbnails removed", super::sidebar::group_digits(out.thumbs_removed as i64)));
                        }
                        app.toast(&text);
                    }
                },
                Ok(Err(e)) => app.error("Could Not Clean Up the Catalog", &e),
                Err(_) => app.error("Could Not Clean Up the Catalog", "It stopped unexpectedly. The catalog is as it was."),
            }
        });
    }

    /// After a removal (a disk, excluded folders): when much of the database
    /// is unused now, a toast offers Clean Up.
    pub(super) fn offer_clean_up(&self) {
        let Some((size, free)) = self.catalog_bytes() else { return };
        let gone = self.gone_count();
        let title = if free >= OFFER_BYTES && (free as f64) >= size as f64 * OFFER_SHARE {
            format!("{} can be freed", glib::format_size(free as u64))
        } else if gone > OFFER_GONE {
            format!("{} gone items are kept", super::sidebar::group_digits(gone))
        } else {
            return;
        };
        let t = adw::Toast::builder()
            .title(title)
            .button_label("Clean Up")
            .action_name("win.clean-up")
            .timeout(10)
            .build();
        self.toasts.add_toast(t);
    }
}
