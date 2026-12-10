//! Work off the UI thread: scans (one at a time, queued), file operations,
//! the light sync of an opened folder, and watching for disks coming and going.

use super::{ActiveScan, App, Listing, Location, Mode, QueuedScan};
use crate::db;
use crate::ops::{self, Outcome};
use crate::scanner::{self, ScanJob, ScanMsg};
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
                    if app.state.borrow().mode == Mode::Browse {
                        app.load_location(true);
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }

    // ---- scans --------------------------------------------------------------

    /// Queues a scan of a disk (`sub == Some("")`), of one folder of it, or
    /// (`None`) only of its missing thumbnails.
    pub fn queue_scan(self: &Rc<Self>, volume_id: i64, sub: Option<String>) {
        {
            let mut st = self.state.borrow_mut();
            let q = QueuedScan { volume_id, sub: sub.clone() };
            let active = st.scan.as_ref().is_some_and(|s| s.volume_id == volume_id && s.sub == sub);
            // A whole-disk scan covers anything queued for that disk.
            let covered = st.queue.iter().any(|x| x.volume_id == volume_id && x.sub.as_deref() == Some(""));
            if active || st.queue.contains(&q) || (covered && sub.is_some()) {
                return;
            }
            if sub.as_deref() == Some("") {
                st.queue.retain(|x| x.volume_id != volume_id || x.sub.is_none());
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
                if next.sub.is_some() {
                    self.toast(&format!("“{}” is not attached", vs.vol.name));
                }
                continue;
            };
            let Some(cat) = self.catalog_dir() else { return };
            let (pictures, videos) = {
                let st = self.state.borrow();
                let conn = &st.catalog.as_ref().unwrap().conn;
                (db::meta_bool(conn, "thumbs_pictures", true), db::meta_bool(conn, "thumbs_videos", true))
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let job = ScanJob { catalog: cat, volume_id: vs.vol.id, root, sub: next.sub.clone(), pictures, videos, cancel: cancel.clone() };
            self.state.borrow_mut().scan = Some(ActiveScan { volume_id: vs.vol.id, sub: next.sub.clone(), cancel });
            let what = match next.sub.as_deref() {
                Some("") => format!("Scanning “{}”", vs.vol.name),
                Some(sub) => format!("Updating “{}”", sub.rsplit('/').next().unwrap_or(sub)),
                None => format!("Thumbnails for “{}”", vs.vol.name),
            };
            self.side.scan_title.set_text(&what);
            self.side.scan_detail.set_text("Starting…");
            self.side.scan_bar.set_fraction(0.0);
            self.side.scan_box.set_visible(true);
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
                            app.side.scan_bar.pulse();
                            app.side.scan_detail.set_text(&format!(
                                "{} files · {} · {}",
                                super::sidebar::group_digits(files as i64),
                                glib::format_size(bytes),
                                current
                            ));
                        }
                        ScanMsg::Thumbs { done, total } => {
                            app.side.scan_bar.set_fraction(done as f64 / total.max(1) as f64);
                            app.side.scan_detail.set_text(&format!(
                                "Thumbnails: {} of {}",
                                super::sidebar::group_digits(done as i64),
                                super::sidebar::group_digits(total as i64)
                            ));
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
        self.side.scan_box.set_visible(false);
    }

    fn scan_finished(self: &Rc<Self>, volume_id: i64, error: Option<String>, s: scanner::Summary) {
        let sub = self.state.borrow_mut().scan.take().and_then(|a| a.sub);
        let name = self.volume(volume_id).map(|v| v.vol.name).unwrap_or_default();
        if let Some(e) = error {
            self.toast(&format!("Scanning “{name}” failed: {e}"));
        } else if s.cancelled {
            self.toast(&format!("Stopped scanning “{name}”"));
        } else if sub.as_deref() == Some("") {
            let mut msg = format!(
                "“{name}”: {} files, {}",
                super::sidebar::group_digits(s.files as i64),
                glib::format_size(s.bytes)
            );
            if s.errors > 0 {
                msg.push_str(&format!(", {} could not be read", s.errors));
            }
            self.toast(&msg);
        }
        self.state.borrow_mut().thumbs.clear();
        self.refresh_volumes();
        let here = matches!(&self.state.borrow().location, Location::Folder { volume_id: v, .. } if *v == volume_id);
        if here && self.state.borrow().mode == Mode::Browse {
            self.load_location(false);
        } else if self.state.borrow().mode == Mode::Search {
            self.run_search();
        }
        self.pump_scans();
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
        if self.state.borrow().busy {
            self.toast("Another operation is still running");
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
                Ok(Ok(out)) => then(&app, out),
                Ok(Err(e)) => app.error("Could Not Do That", &e),
                Err(_) => app.error("Could Not Do That", "The operation stopped unexpectedly."),
            }
            app.update_actions();
        });
    }

    /// Paste, with its progress shown where scans show theirs.
    pub fn run_paste(self: &Rc<Self>, items: Vec<ops::Item>, dest: ops::Item, cut: bool) {
        let Some(cat) = self.catalog_dir() else { return };
        if self.state.borrow().busy {
            self.toast("Another operation is still running");
            return;
        }
        self.state.borrow_mut().busy = true;
        self.update_actions();
        let (tx, rx) = async_channel::unbounded::<(String, u64)>();
        let n = items.len();
        let verb = if cut { "Moving" } else { "Copying" };
        let label = if n == 1 {
            format!("{verb} “{}”", items[0].rel.rsplit('/').next().unwrap_or(""))
        } else {
            format!("{verb} {n} items")
        };
        let scanning = self.state.borrow().scan.is_some();
        if !scanning {
            self.side.scan_title.set_text(&label);
            self.side.scan_detail.set_text("");
            self.side.scan_box.set_visible(true);
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut total = 0u64;
            while let Ok((name, bytes)) = rx.recv().await {
                let Some(app) = weak.upgrade() else { return };
                total += bytes;
                if app.state.borrow().scan.is_none() {
                    app.side.scan_bar.pulse();
                    app.side.scan_detail.set_text(&format!("{} · {name}", glib::format_size(total)));
                }
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let mut progress = |name: &str, bytes: u64| {
                    let _ = tx.send_blocking((name.to_string(), bytes));
                };
                ops::paste(&cat, &items, &dest, cut, &mut progress)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            app.state.borrow_mut().busy = false;
            if app.state.borrow().scan.is_none() {
                app.side.scan_box.set_visible(false);
            }
            if let Ok(out) = r {
                if cut {
                    app.state.borrow_mut().clipboard = None;
                }
                app.apply_outcome(out, true);
            }
            app.update_actions();
        });
    }

    pub fn apply_outcome(self: &Rc<Self>, out: Outcome, report: bool) {
        if report && !out.errors.is_empty() {
            self.error("Some Items Could Not Be Changed", &out.errors.join("\n"));
        }
        for (v, rel) in out.rescan {
            self.queue_scan(v, Some(rel));
        }
        let mut thumbs = out.thumbs;
        thumbs.dedup();
        for v in thumbs {
            self.queue_scan(v, None);
        }
        if out.changed {
            self.refresh_volumes();
            let mode = self.state.borrow().mode;
            if mode == Mode::Browse {
                self.load_location(false);
            } else {
                self.run_search();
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
