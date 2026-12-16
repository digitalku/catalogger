//! Work off the UI thread: scans (one at a time, queued), thumbnails for the
//! folder on screen and for a whole disk, file operations, the light sync of
//! an opened folder, and watching for disks coming and going.

use super::browser::Row;
use super::{ActiveScan, App, DiskThumbs, Listing, Location, Mode, QueuedScan};
use crate::db;
use crate::ops::{self, Outcome};
use crate::scanner::{self, ScanJob, ScanMsg};
use crate::thumbjob::{self, ThumbItem, ThumbJob, ThumbMsg};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

impl App {
    pub(super) fn start_mount_watch(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local(2, move || {
            let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
            if app.state.borrow().catalog.is_none() {
                return glib::ControlFlow::Continue;
            }
            let raw = crate::mounts::read_mountinfo();
            if raw != app.state.borrow().mountinfo {
                let before: Vec<(i64, bool)> = app.state.borrow().volumes.iter().map(|v| (v.vol.id, v.root.is_some())).collect();
                app.refresh_volumes();
                let after: Vec<(i64, bool)> = app.state.borrow().volumes.iter().map(|v| (v.vol.id, v.root.is_some())).collect();
                if before != after {
                    for (id, online) in &after {
                        if !before.contains(&(*id, *online))
                            && let Some(v) = app.volume(*id)
                        {
                            app.toast(&if *online { format!("“{}” is attached", v.vol.name) } else { format!("“{}” was removed", v.vol.name) });
                        }
                    }
                    let mode = app.state.borrow().mode;
                    match mode {
                        Mode::Browse => app.load_location(true),
                        // Attached Disks Only follows the disks.
                        Mode::Dupes => app.refresh_dupe_count(),
                        _ => {}
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }

    // ---- scans --------------------------------------------------------------

    /// Queues a scan of a disk (`sub == ""`) or of one folder of it.
    pub fn queue_scan(self: &Rc<Self>, volume_id: i64, sub: String) {
        {
            let mut st = self.state.borrow_mut();
            let q = QueuedScan { volume_id, sub: sub.clone() };
            let active = st.scan.as_ref().is_some_and(|s| s.volume_id == volume_id && s.sub == sub);
            // A whole-disk scan covers anything queued for that disk.
            let covered = st.queue.iter().any(|x| x.volume_id == volume_id && x.sub.is_empty());
            if active || st.queue.contains(&q) || covered {
                return;
            }
            if sub.is_empty() {
                st.queue.retain(|x| x.volume_id != volume_id);
            }
            st.queue.push_back(q);
        }
        self.pump_scans();
    }

    pub fn cancel_scans(&self) {
        let mut st = self.state.borrow_mut();
        st.queue.clear();
        if let Some(s) = &st.scan {
            s.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn pump_scans(self: &Rc<Self>) {
        loop {
            let next = {
                let mut st = self.state.borrow_mut();
                if st.scan.is_some() {
                    return;
                }
                match st.queue.pop_front() {
                    Some(n) => n,
                    None => break,
                }
            };
            let Some(vs) = self.volume(next.volume_id) else { continue };
            let Some(root) = vs.root.clone() else {
                self.toast(&format!("“{}” is not attached", vs.vol.name));
                continue;
            };
            let Some(cat) = self.catalog_dir() else { return };
            let cancel = Arc::new(AtomicBool::new(false));
            // Identical files are looked for on every attached disk.
            let roots: std::collections::HashMap<i64, PathBuf> =
                self.state.borrow().volumes.iter().filter_map(|v| Some((v.vol.id, v.root.clone()?))).collect();
            let job = ScanJob { catalog: cat, volume_id: vs.vol.id, root, sub: next.sub.clone(), cancel: cancel.clone(), dupes: Some(roots) };
            self.state.borrow_mut().scan = Some(ActiveScan { volume_id: vs.vol.id, sub: next.sub.clone(), cancel, current: String::new() });
            let what = if next.sub.is_empty() {
                format!("Scanning “{}”", vs.vol.name)
            } else {
                format!("Updating “{}”", next.sub.rsplit('/').next().unwrap_or(&next.sub))
            };
            self.side.scan.title.set_text(&what);
            self.side.scan.detail.set_text("Starting…");
            self.side.scan.bar.set_fraction(0.0);
            self.side.scan.cancel.set_sensitive(true);
            self.side.scan.root.set_visible(true);
            self.rebuild_sidebar();

            let (tx, rx) = async_channel::unbounded();
            scanner::spawn(job, tx);
            let weak = Rc::downgrade(self);
            let volume_id = vs.vol.id;
            glib::spawn_future_local(async move {
                while let Ok(msg) = rx.recv().await {
                    let Some(app) = weak.upgrade() else { return };
                    match msg {
                        ScanMsg::Walking { files, bytes, current } => {
                            // The folder being walked (`scanexclude` in tests).
                            if let Some(s) = app.state.borrow_mut().scan.as_mut() {
                                s.current = ops::parent_rel(&current).to_string();
                            }
                            app.side.scan.bar.pulse();
                            app.side.scan.detail.set_text(&format!(
                                "{} files · {} · {}",
                                super::sidebar::group_digits(files as i64),
                                glib::format_size(bytes),
                                current
                            ));
                        }
                        ScanMsg::Hashing { done, total } => {
                            app.side.scan.bar.set_fraction(if total == 0 { 1.0 } else { done as f64 / total as f64 });
                            app.side.scan.detail.set_text(&if total == 1 {
                                "Checking 1 possible copy".to_string()
                            } else {
                                format!("Checking {} possible copies", super::sidebar::group_digits(total as i64))
                            });
                        }
                        ScanMsg::Done(s) => {
                            app.scan_finished(volume_id, None, s);
                            return;
                        }
                        ScanMsg::Failed(e) => {
                            app.scan_finished(volume_id, Some(e), Default::default());
                            return;
                        }
                    }
                }
            });
            return;
        }
        self.side.scan.root.set_visible(false);
    }

    fn scan_finished(self: &Rc<Self>, volume_id: i64, error: Option<String>, s: scanner::Summary) {
        let sub = self.state.borrow_mut().scan.take().map(|a| a.sub);
        // A scan grows the WAL a lot; fold it in while nothing else writes.
        if let Some(c) = &self.state.borrow().catalog {
            db::checkpoint(&c.conn);
        }
        let name = self.volume(volume_id).map(|v| v.vol.name).unwrap_or_default();
        if let Some(e) = error {
            self.toast(&format!("Scanning “{name}” failed: {e}"));
        } else if s.cancelled {
            self.toast(&format!("Stopped scanning “{name}”"));
        } else {
            let mut msg = String::new();
            if sub.as_deref() == Some("") {
                msg = format!("“{name}”: {} files, {}", super::sidebar::group_digits(s.files as i64), glib::format_size(s.bytes));
                if s.errors > 0 {
                    msg.push_str(&format!(", {} could not be read", s.errors));
                }
            }
            if s.restored > 0 {
                let back = came_back(s.restored);
                msg = if msg.is_empty() { back } else { format!("{msg} · {back}") };
            }
            if s.dupes_opened > 0 {
                self.notify_dupes(s.dupes_opened, &msg);
            } else if !msg.is_empty() {
                self.toast(&msg);
            }
        }
        self.state.borrow_mut().thumbs.clear();
        self.state.borrow_mut().thumb_order.clear();
        self.refresh_volumes();
        self.refresh_dupe_count();
        let here = matches!(&self.state.borrow().location, Location::Folder { volume_id: v, .. } if *v == volume_id);
        if here && self.state.borrow().mode == Mode::Browse {
            self.load_location(false);
        } else if self.state.borrow().mode == Mode::Search {
            self.run_search();
        }
        self.pump_scans();
    }

    // ---- thumbnails ---------------------------------------------------------

    /// How big thumbnails are made in this catalog (Large Thumbnails).
    pub(super) fn thumb_size(&self) -> u32 {
        let st = self.state.borrow();
        match &st.catalog {
            Some(c) if db::meta_bool(&c.conn, "thumbs_large", false) => crate::thumbs::LARGE,
            _ => crate::thumbs::SIZE,
        }
    }

    fn thumb_settings(&self) -> (bool, bool) {
        let st = self.state.borrow();
        match &st.catalog {
            Some(c) => (db::meta_bool(&c.conn, "thumbs_pictures", true), db::meta_bool(&c.conn, "thumbs_videos", true)),
            None => (false, false),
        }
    }

    /// Makes the missing thumbnails of the rows just listed, top first,
    /// stopping the job of what was listed before.
    pub fn start_folder_thumbs(self: &Rc<Self>, rows: &[Row], limit: usize) {
        if let Some(old) = self.state.borrow_mut().folder_thumbs.take() {
            old.store(true, Ordering::Relaxed);
        }
        let Some(cat) = self.catalog_dir() else { return };
        let (pictures, videos) = self.thumb_settings();
        let items: Vec<ThumbItem> = {
            let st = self.state.borrow();
            rows.iter()
                .take(limit)
                .filter(|r| r.kind == db::KIND_FILE && r.has_thumb == 0)
                .filter_map(|r| {
                    let entry_id = r.id?;
                    let kind = thumbjob::wanted(&r.name, pictures, videos)?;
                    let root = st.volumes.iter().find(|v| v.vol.id == r.volume_id)?.root.as_ref()?;
                    Some(ThumbItem { volume_id: r.volume_id, entry_id, path: ops::abs_path(root, &r.rel), kind, remake: false })
                })
                .collect()
        };
        // Then what the folders' covers lack (`covers.rs`), found by the job.
        let covers = self.cover_folders(&rows[..rows.len().min(limit)]);
        let cover_rules = thumbjob::CoverRules { pictures, videos, hidden: self.state.borrow().config.show_hidden };
        if items.is_empty() && covers.is_empty() {
            self.set_disk_thumbs_paused(false);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.state.borrow_mut().folder_thumbs = Some(cancel.clone());
        self.set_disk_thumbs_paused(true);
        let (tx, rx) = async_channel::unbounded();
        let size = self.thumb_size();
        thumbjob::spawn(ThumbJob { catalog: cat, items, covers, cover_rules, size, cancel: cancel.clone(), pause: Arc::default() }, tx);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(app) = weak.upgrade() else { return };
                match msg {
                    // Results of a job already replaced are still right for their rows.
                    ThumbMsg::Batch { done, .. } => {
                        app.apply_thumbs(&done);
                        app.covers_after_thumbs();
                    }
                    ThumbMsg::Done { .. } => {
                        let current = app.state.borrow().folder_thumbs.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cancel));
                        if current {
                            app.state.borrow_mut().folder_thumbs = None;
                            app.set_disk_thumbs_paused(false);
                        }
                        return;
                    }
                }
            }
        });
    }

    fn set_disk_thumbs_paused(&self, on: bool) {
        if let Some(d) = &self.state.borrow().disk_thumbs {
            d.pause.store(on, Ordering::Relaxed);
        }
    }

    /// Redraws the listed rows whose thumbnails were just made.
    fn apply_thumbs(&self, done: &[(i64, i64)]) {
        for &(id, has) in done {
            let Some(pos) = self.state.borrow().positions.get(&id).copied() else { continue };
            let Some(obj) = self.br.store.item(pos).and_downcast::<glib::BoxedAnyObject>() else { continue };
            let mut row = obj.borrow::<Row>().clone();
            if row.id != Some(id) {
                continue;
            }
            row.has_thumb = has;
            self.state.borrow_mut().thumbs.remove(&id);
            let selected = self.br.selection.is_selected(pos);
            self.br.store.splice(pos, 1, &[glib::BoxedAnyObject::new(row)]);
            if selected {
                self.br.selection.select_item(pos, false);
            }
        }
    }

    /// Make All Thumbnails: every missing thumbnail of a disk, in the
    /// background, yielding to the folder on screen.
    pub fn make_all_thumbs(self: &Rc<Self>, volume_id: i64) {
        if self.state.borrow().disk_thumbs.is_some() {
            self.toast("Thumbnails are already being made for a location");
            return;
        }
        let Some(vs) = self.volume(volume_id) else { return };
        let Some(root) = vs.root.clone() else {
            self.toast(&format!("Attach “{}” to make its thumbnails", vs.vol.name));
            return;
        };
        let Some(cat) = self.catalog_dir() else { return };
        let (pictures, videos) = self.thumb_settings();
        let size = self.thumb_size();
        let items = {
            let st = self.state.borrow();
            thumbjob::disk_items(&st.catalog.as_ref().unwrap().conn, volume_id, &root, pictures, videos, size > crate::thumbs::SIZE)
        };
        if items.is_empty() {
            self.toast(&format!("Every thumbnail of “{}” is made", vs.vol.name));
            return;
        }
        let total = items.len();
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(self.state.borrow().folder_thumbs.is_some()));
        self.state.borrow_mut().disk_thumbs = Some(DiskThumbs { volume_id, cancel: cancel.clone(), pause: pause.clone() });
        let p = &self.side.thumbs;
        p.title.set_text(&format!("Thumbnails for “{}”", vs.vol.name));
        p.detail.set_text(&format!("0 of {}", super::sidebar::group_digits(total as i64)));
        p.bar.set_fraction(0.0);
        p.root.set_visible(true);
        self.rebuild_sidebar();
        let (tx, rx) = async_channel::unbounded();
        thumbjob::spawn(ThumbJob { catalog: cat, items, covers: Vec::new(), cover_rules: Default::default(), size, cancel, pause }, tx);
        let weak = Rc::downgrade(self);
        let name = vs.vol.name.clone();
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(app) = weak.upgrade() else { return };
                match msg {
                    ThumbMsg::Batch { done, count, total } => {
                        app.apply_thumbs(&done);
                        app.side.thumbs.bar.set_fraction(count as f64 / total.max(1) as f64);
                        app.side.thumbs.detail.set_text(&format!(
                            "{} of {}",
                            super::sidebar::group_digits(count as i64),
                            super::sidebar::group_digits(total as i64)
                        ));
                    }
                    ThumbMsg::Done { made, cancelled } => {
                        app.state.borrow_mut().disk_thumbs = None;
                        app.side.thumbs.root.set_visible(false);
                        app.rebuild_sidebar();
                        app.toast(&if cancelled {
                            format!("Stopped making thumbnails for “{name}”")
                        } else {
                            format!("“{name}”: {} thumbnails made", super::sidebar::group_digits(made as i64))
                        });
                        return;
                    }
                }
            }
        });
    }

    pub fn stop_disk_thumbs(&self) {
        if let Some(d) = &self.state.borrow().disk_thumbs {
            d.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop_all_thumbs(&self) {
        self.stop_disk_thumbs();
        if let Some(c) = self.state.borrow_mut().folder_thumbs.take() {
            c.store(true, Ordering::Relaxed);
        }
    }

    // ---- identical files ----------------------------------------------------

    /// Starts the background check for identical files, or asks a running
    /// one to go again when it ends.
    /// Tells of identical files a scan found, after the scan's own `news`.
    fn notify_dupes(self: &Rc<Self>, opened: usize, news: &str) {
        let found = if opened == 1 { "1 set of identical files found".to_string() } else { format!("{opened} sets of identical files found") };
        let text = if news.is_empty() { found } else { format!("{news} · {found}") };
        let t = adw::Toast::builder().title(&text).button_label("Review").action_name("win.review-dupes").timeout(8).build();
        self.toasts.add_toast(t);
        if !self.window.is_active()
            && let Some(app) = self.window.application()
        {
            let n = gio::Notification::new("Identical files");
            n.set_body(Some(&text));
            let path = self.catalog_dir().map(|d| d.root.to_string_lossy().into_owned()).unwrap_or_default();
            n.set_default_action_and_target_value("app.review-dupes", Some(&path.to_variant()));
            app.send_notification(Some("dupes"), &n);
        }
    }

    // ---- folder sync --------------------------------------------------------

    pub fn sync_folder(self: &Rc<Self>, volume_id: i64, root: PathBuf, rel: String) {
        let Some(cat) = self.catalog_dir() else { return };
        // Not while a scan of that disk writes to the same rows.
        if self.state.borrow().scan.as_ref().is_some_and(|s| s.volume_id == volume_id) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || ops::sync_folder(&cat, volume_id, &root, &rel)).await;
            let Some(app) = weak.upgrade() else { return };
            if let Ok(Ok(out)) = r {
                app.apply_outcome(out, false);
            }
        });
    }

    // ---- operations ---------------------------------------------------------

    /// Runs a file operation off the UI thread, then shows its result.
    pub fn run_op<F>(self: &Rc<Self>, f: F)
    where
        F: FnOnce() -> Result<Outcome, String> + Send + 'static,
    {
        self.run_op_then(f, |app, out| app.apply_outcome(out, true));
    }

    /// Like `run_op`, with the outcome handed to `then` instead.
    pub fn run_op_then<F>(self: &Rc<Self>, f: F, then: impl FnOnce(&Rc<App>, Outcome) + 'static)
    where
        F: FnOnce() -> Result<Outcome, String> + Send + 'static,
    {
        // One at a time: this one waits for the one running now.
        if self.state.borrow().busy {
            let _ = self.queue_if_busy(Box::new(move |app| app.run_op_then(f, then)));
            return;
        }
        self.state.borrow_mut().busy = true;
        self.update_actions();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(f).await;
            let Some(app) = weak.upgrade() else { return };
            app.state.borrow_mut().busy = false;
            match r {
                Ok(Ok(out)) => {
                    then(&app, out);
                    app.tell_other_windows();
                }
                Ok(Err(e)) => app.error("Could Not Do That", &e),
                Err(_) => app.error("Could Not Do That", "The operation stopped unexpectedly."),
            }
            app.update_actions();
            app.pump_ops();
        });
    }

    /// Paste (and drops: `outside` are files from outside the catalog), with
    /// its progress shown where scans show theirs.
    /// Names taken in the target folder are asked about first (`merge.rs`).
    pub fn run_paste(self: &Rc<Self>, items: Vec<ops::Item>, outside: Vec<PathBuf>, dest: ops::Item, cut: bool) {
        let paths: Vec<PathBuf> = items.iter().map(|i| ops::abs_path(&i.root, &i.rel)).chain(outside.iter().cloned()).collect();
        if !self.paths_allowed(&paths, if cut { super::protect::Op::Move } else { super::protect::Op::Copy }) {
            return;
        }
        let clashes = ops::clashes(&paths, &ops::abs_path(&dest.root, &dest.rel));
        if clashes.is_empty() {
            self.run_paste_with(items, outside, dest, cut, ops::OnClash::KeepBoth);
            return;
        }
        let to = self.folder_title(&dest);
        self.ask_clash(clashes, &to, move |app, on_clash| app.run_paste_with(items.clone(), outside.clone(), dest.clone(), cut, on_clash));
    }

    /// The name of a target folder (the disk's at its top).
    fn folder_title(&self, dest: &ops::Item) -> String {
        dest.rel.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_string).or_else(|| self.volume(dest.volume_id).map(|v| v.vol.name)).unwrap_or_default()
    }

    /// The paste itself, with the answer about taken names; one that has to
    /// wait in line keeps that answer.
    fn run_paste_with(self: &Rc<Self>, items: Vec<ops::Item>, outside: Vec<PathBuf>, dest: ops::Item, cut: bool, on_clash: ops::OnClash) {
        let Some(cat) = self.catalog_dir() else { return };
        let paths: Vec<PathBuf> = items.iter().map(|i| ops::abs_path(&i.root, &i.rel)).chain(outside.iter().cloned()).collect();
        if !self.paths_allowed(&paths, if cut { super::protect::Op::Move } else { super::protect::Op::Copy }) {
            return;
        }
        let n = items.len() + outside.len();
        let verb = if cut { "Moving" } else { "Copying" };
        let to = self.folder_title(&dest);
        let title = if n == 1 {
            let name = match items.first() {
                Some(i) => i.rel.rsplit('/').next().unwrap_or("").to_string(),
                None => outside[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            format!("{verb} “{name}” to “{to}”")
        } else {
            format!("{verb} {n} items to “{to}”")
        };
        let again = (items.clone(), outside.clone(), dest.clone());
        if self.queue_if_busy(Box::new(move |app| app.run_paste_with(again.0, again.1, again.2, cut, on_clash))) {
            return;
        }
        self.run_op_boxed(
            title,
            true,
            move |report, cancel| {
                // The total first: sizes from the catalog, files from other
                // apps measured on the disk.
                report(0, 0, "Counting…");
                let mut total: u64 = 0;
                if let Ok(conn) = db::open(&cat.db_path()) {
                    for i in &items {
                        total += db::entry_by_path(&conn, i.volume_id, &i.rel).ok().flatten().map(|e| e.size.max(0) as u64).unwrap_or(0);
                    }
                }
                for p in &outside {
                    total += disk_size(p);
                }
                let mut done = 0u64;
                let mut progress = |name: &str, bytes: u64| {
                    done += bytes;
                    report(done, total.max(done), name);
                };
                let mut out = ops::paste(&cat, &items, &dest, cut, on_clash, &mut progress, cancel);
                if !outside.is_empty() && !out.stopped {
                    out.merge(ops::paste_external(&cat, &outside, &dest, cut, on_clash, &mut progress, cancel));
                }
                Ok(out)
            },
            move |app, out| {
                if cut {
                    super::windows::set_clipboard(None);
                    app.clear_desktop_files();
                }
                if out.stopped {
                    app.toast("Stopped: what was copied stays");
                } else if out.skipped > 0 {
                    let n = out.skipped as i64;
                    let what = if n == 1 { "1 file".to_string() } else { format!("{} files", super::sidebar::group_digits(n)) };
                    let stays = match (cut, n) {
                        (false, _) => "",
                        (true, 1) => "; it stays where it was",
                        (true, _) => "; they stay where they were",
                    };
                    app.toast(&format!("{what} skipped: a file of the same name was there{stays}"));
                }
                app.record_outcome(if cut { "Move" } else { "Copy" }, &out, cut);
                app.apply_outcome(out, true);
            },
        );
    }

    pub fn apply_outcome(self: &Rc<Self>, out: Outcome, report: bool) {
        if report && !out.errors.is_empty() {
            self.error("Some Items Could Not Be Changed", &ops::summarize(&out.errors));
        }
        if out.restored > 0 {
            self.toast(&came_back(out.restored));
        }
        for (v, rel) in out.rescan {
            self.queue_scan(v, rel);
        }
        if out.changed {
            // Copies made here take their originals' hashes; removed ones leave sets.
            if let Some(c) = &self.state.borrow().catalog {
                let _ = db::update_dupe_sets(&c.conn);
            }
            self.refresh_dupe_count();
            self.refresh_volumes();
            // Read first: no borrow may be held while the view loads again.
            let mode = self.state.borrow().mode;
            match mode {
                Mode::Browse => self.load_location(false),
                Mode::Search => self.run_search(),
                // The pages follow by themselves (refresh_dupe_count above).
                Mode::Tags | Mode::Dupes => {}
            }
        }
    }

    /// The folder on screen as an operation target, if it is on an attached disk.
    pub fn current_target(&self) -> Option<ops::Item> {
        let st = self.state.borrow();
        if st.mode != Mode::Browse || st.listing == Listing::None {
            return None;
        }
        let Location::Folder { volume_id, rel } = &st.location else { return None };
        let vs = st.volumes.iter().find(|v| v.vol.id == *volume_id)?;
        let root = vs.root.clone()?;
        if !ops::abs_path(&root, rel).is_dir() {
            return None;
        }
        Some(ops::Item { volume_id: *volume_id, root, rel: rel.clone() })
    }
}

/// The bytes of the files at or below `p` (files dropped from other apps).
fn disk_size(p: &std::path::Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(md) if md.is_dir() => std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| disk_size(&e.path())).sum()).unwrap_or(0),
        Ok(md) if md.is_file() => md.len(),
        _ => 0,
    }
}

/// The toast when items came back and got their tags and notes back
/// (`db::unpark`).
pub(super) fn came_back(n: usize) -> String {
    if n == 1 { "Tags and notes of 1 item came back".to_string() } else { format!("Tags and notes of {} items came back", super::sidebar::group_digits(n as i64)) }
}
