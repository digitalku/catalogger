//! The Review window for identical files: each set with its copies, to keep
//! one and trash the others (after a byte-for-byte check), or to ignore.

use super::browser::Row;
use super::{App, Location};
use crate::db;
use crate::dupes;
use crate::ops;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Lists the sets again; it holds itself, so a resolved set can refresh the list.
type Refill = Rc<dyn Fn()>;
type RefillCell = Rc<RefCell<Option<Refill>>>;

impl App {
    pub fn refresh_dupe_count(&self) {
        let n = self.state.borrow().catalog.as_ref().map(|c| db::open_dupe_count(&c.conn)).unwrap_or(0);
        self.side.dupe_count.set_text(&super::sidebar::group_digits(n));
        self.side.dupe_list.set_visible(n > 0);
    }

    /// Opens the Review window on the open sets, or on the set of `hash`.
    pub fn show_review(self: &Rc<Self>, hash: Option<Vec<u8>>) {
        let dialog = adw::Dialog::builder().title("Identical Files").content_width(760).content_height(640).build();
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&scroller));
        dialog.set_child(Some(&view));
        let fill: RefillCell = Rc::default();
        let f: Rc<dyn Fn()> = {
            let weak = Rc::downgrade(self);
            let body = body.downgrade();
            let dlg = dialog.downgrade();
            let fill = fill.clone();
            Rc::new(move || {
                let (Some(app), Some(body), Some(dlg)) = (weak.upgrade(), body.upgrade(), dlg.upgrade()) else { return };
                let refill = fill.borrow().clone();
                app.fill_review(&body, &dlg, hash.as_deref(), refill);
            })
        };
        *fill.borrow_mut() = Some(f.clone());
        f();
        dialog.connect_closed(move |_| {
            fill.borrow_mut().take();
        });
        dialog.present(Some(&self.window));
    }

    fn fill_review(self: &Rc<Self>, body: &gtk::Box, dialog: &adw::Dialog, hash: Option<&[u8]>, refill: Option<Rc<dyn Fn()>>) {
        while let Some(c) = body.first_child() {
            body.remove(&c);
        }
        let sets = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            db::dupe_sets(&cat.conn, hash).unwrap_or_default()
        };
        if sets.is_empty() {
            let s = adw::StatusPage::builder()
                .icon_name("emblem-ok-symbolic")
                .title("Nothing to Review")
                .description("No identical files are waiting. New ones are found by themselves after scans and changes.")
                .vexpand(true)
                .build();
            body.append(&s);
            return;
        }
        let page = adw::PreferencesPage::new();
        let total_waste: i64 = sets.iter().map(|s| s.copies[0].size * (s.copies.len() as i64 - 1)).sum();
        if hash.is_none() {
            page.set_description(&format!(
                "{} · {} taken by extra copies. Copies on other disks count too; ignore a set that is a backup on purpose.",
                if sets.len() == 1 { "1 set".to_string() } else { format!("{} sets", super::sidebar::group_digits(sets.len() as i64)) },
                glib::format_size(total_waste.max(0) as u64)
            ));
        }
        // Show at most this many sets at once; resolving some shows the next.
        for set in sets.into_iter().take(100) {
            page.add(&self.review_group(set, dialog, refill.clone()));
        }
        body.append(&page);
    }

    fn review_group(self: &Rc<Self>, set: db::DupeSet, dialog: &adw::Dialog, refill: Option<Rc<dyn Fn()>>) -> adw::PreferencesGroup {
        let first = &set.copies[0];
        let n = set.copies.len();
        let group = adw::PreferencesGroup::builder()
            .title(glib::markup_escape_text(&first.name))
            .description(format!(
                "{} each · {n} copies · {} taken by the extra copies",
                glib::format_size(first.size.max(0) as u64),
                glib::format_size((first.size * (n as i64 - 1)).max(0) as u64)
            ))
            .build();
        let ignore = gtk::Button::builder().label("Ignore").valign(gtk::Align::Center).css_classes(["flat"]).tooltip_text("Not reported again unless a further copy appears").build();
        group.set_header_suffix(Some(&ignore));
        {
            let weak = Rc::downgrade(self);
            let hash = set.hash.clone();
            let refill = refill.clone();
            ignore.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                if let Some(c) = &app.state.borrow().catalog {
                    let _ = db::ignore_dupe_set(&c.conn, &hash);
                }
                app.refresh_dupe_count();
                if let Some(f) = &refill {
                    f();
                }
            });
        }
        let keep: Rc<RefCell<usize>> = Rc::default();
        let mut leader: Option<gtk::CheckButton> = None;
        for (i, e) in set.copies.iter().enumerate() {
            let vs = self.volume(e.volume_id);
            let vname = vs.as_ref().map(|v| v.vol.name.clone()).unwrap_or_default();
            let attached = vs.as_ref().is_some_and(|v| v.root.is_some());
            let parent = ops::parent_rel(&e.path);
            let place = if parent.is_empty() { vname.clone() } else { format!("{vname} › {}", parent.replace('/', " › ")) };
            let date = e
                .mtime
                .and_then(|t| glib::DateTime::from_unix_local(t).ok())
                .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&format!("{place} › {}", e.name)))
                .subtitle(format!("{date} · {}", if attached { "attached" } else { "disk not attached" }))
                .build();
            let check = gtk::CheckButton::builder().active(i == 0).valign(gtk::Align::Center).tooltip_text("Keep this copy").build();
            if let Some(l) = &leader {
                check.set_group(Some(l));
            } else {
                leader = Some(check.clone());
            }
            let k = keep.clone();
            check.connect_toggled(move |c| {
                if c.is_active() {
                    *k.borrow_mut() = i;
                }
            });
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            let rowdata = Row::from_entry(e.clone());
            let img = gtk::Image::builder().pixel_size(40).build();
            match self.thumb_for(&rowdata) {
                Some(t) => img.set_paintable(Some(&t)),
                None => img.set_from_gicon(&rowdata.icon()),
            }
            row.add_prefix(&img);
            let show = gtk::Button::builder().icon_name("folder-open-symbolic").valign(gtk::Align::Center).css_classes(["flat"]).tooltip_text("Show in Folder").build();
            let weak = Rc::downgrade(self);
            let dlg = dialog.downgrade();
            let (vid, rel, id) = (e.volume_id, parent.to_string(), e.id);
            show.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                if let Some(d) = dlg.upgrade() {
                    d.close();
                }
                app.navigate(Location::Folder { volume_id: vid, rel: rel.clone() });
                let pos = app.state.borrow().positions.get(&id).copied();
                if let Some(pos) = pos {
                    app.br.selection.select_item(pos, true);
                    app.br.grid.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
                }
            });
            row.add_suffix(&show);
            group.add(&row);
        }
        let trash = adw::ButtonRow::builder().title("Keep the Selected Copy, Trash the Others").css_classes(["destructive-action"]).build();
        let weak = Rc::downgrade(self);
        trash.connect_activated(move |_| {
            if let Some(app) = weak.upgrade() {
                app.keep_one(set.clone(), *keep.borrow(), refill.clone());
            }
        });
        group.add(&trash);
        group
    }

    /// Trashes every copy but `keep` that is on an attached disk, each first
    /// checked against the kept copy byte for byte (or, when the kept copy's
    /// disk is away, hashed again), so a stale hash never costs a file.
    pub(super) fn keep_one(self: &Rc<Self>, set: db::DupeSet, keep: usize, refill: Option<Rc<dyn Fn()>>) {
        self.remove_copies(set, keep, refill, false);
    }

    fn remove_copies(self: &Rc<Self>, set: db::DupeSet, keep: usize, refill: Option<Rc<dyn Fn()>>, permanently: bool) {
        let Some(cat) = self.catalog_dir() else { return };
        let root_of = |v: i64| self.volume(v).and_then(|v| v.root);
        let kept = &set.copies[keep];
        let kept_path = root_of(kept.volume_id).map(|r| ops::abs_path(&r, &kept.path));
        let mut others: Vec<(i64, std::path::PathBuf, String, std::path::PathBuf)> = Vec::new();
        let mut away = 0;
        for (i, e) in set.copies.iter().enumerate() {
            if i == keep {
                continue;
            }
            match root_of(e.volume_id) {
                Some(r) => others.push((e.volume_id, r.clone(), e.path.clone(), ops::abs_path(&r, &e.path))),
                None => away += 1,
            }
        }
        if others.is_empty() {
            self.toast("The other copies are on disks that are not attached");
            return;
        }
        let hash = set.hash.clone();
        let paths: Vec<std::path::PathBuf> = others.iter().map(|o| o.3.clone()).collect();
        self.run_op_then(
            move || {
                let mut out = ops::Outcome::default();
                let mut by_volume: HashMap<i64, (std::path::PathBuf, Vec<String>)> = HashMap::new();
                for (v, root, rel, path) in others {
                    let same = match &kept_path {
                        Some(k) => dupes::same_bytes(k, &path).unwrap_or(false),
                        None => dupes::full_hash(&path, &Default::default()).ok().flatten().is_some_and(|(h, _)| h == hash),
                    };
                    if same {
                        by_volume.entry(v).or_insert_with(|| (root, Vec::new())).1.push(rel);
                    } else {
                        out.errors.push(format!("{rel}: not the same as the kept copy any more; left alone"));
                    }
                }
                for (v, (root, rels)) in by_volume {
                    out.merge(ops::trash(&cat, v, &root, &rels, permanently));
                }
                Ok(out)
            },
            move |app, mut out| {
                let errors = std::mem::take(&mut out.errors);
                app.apply_outcome(out, false);
                // A disk without a trash: offer to delete the copies instead.
                if !errors.is_empty() {
                    if !permanently && paths.iter().any(|p| p.exists()) {
                        let body = format!("{}\n\nDelete the other copies permanently instead? Each is checked against the kept copy first. This cannot be undone.", errors.join("\n"));
                        let refill = refill.clone();
                        app.confirm("Could Not Move to the Trash", &body, "Delete Permanently", move |app| {
                            app.remove_copies(set.clone(), keep, refill.clone(), true);
                        });
                    } else {
                        app.error("Some Copies Were Left Alone", &errors.join("\n"));
                    }
                }
                if let Some(c) = &app.state.borrow().catalog {
                    let _ = db::update_dupe_sets(&c.conn);
                }
                app.refresh_dupe_count();
                if away > 0 {
                    app.toast(&format!("{away} copies stay: their disks are not attached"));
                }
                if let Some(f) = &refill {
                    f();
                }
            },
        );
    }
}
