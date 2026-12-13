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
    /// The sidebar's count of open sets, and the Identical Files window if it
    /// is open: both follow every change of the sets.
    pub fn refresh_dupe_count(&self) {
        let n = self.state.borrow().catalog.as_ref().map(|c| db::open_dupe_count(&c.conn)).unwrap_or(0);
        self.side.dupe_count.set_text(&super::sidebar::group_digits(n));
        self.side.dupe_list.set_visible(n > 0);
        let refill = {
            let mut st = self.state.borrow_mut();
            match st.review.as_mut() {
                Some(r) if !r.pending => {
                    r.pending = true;
                    Some(r.refill.clone())
                }
                _ => None,
            }
        };
        if let Some(f) = refill {
            // After whatever changed the sets is done.
            glib::idle_add_local_once(move || f());
        }
    }

    /// Opens the Review window on the open sets, or on the set of `hash`.
    pub fn show_review(self: &Rc<Self>, hash: Option<Vec<u8>>) {
        let dialog = adw::Dialog::builder().title("Identical Files").content_width(760).content_height(640).build();
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        // Its own toasts: the main window's are hidden behind it.
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&scroller));
        view.set_content(Some(&toasts));
        dialog.set_child(Some(&view));
        let fill: RefillCell = Rc::default();
        let f: Rc<dyn Fn()> = {
            let weak = Rc::downgrade(self);
            let body = body.downgrade();
            let dlg = dialog.downgrade();
            let scroller = scroller.downgrade();
            let fill = fill.clone();
            Rc::new(move || {
                let (Some(app), Some(body), Some(dlg)) = (weak.upgrade(), body.upgrade(), dlg.upgrade()) else { return };
                if let Some(r) = app.state.borrow_mut().review.as_mut() {
                    r.pending = false;
                }
                // Filled again in place: the scroll position stays.
                let at = scroller.upgrade().map(|s| s.vadjustment().value());
                let refill = fill.borrow().clone();
                app.fill_review(&body, &dlg, hash.as_deref(), refill);
                if let (Some(at), Some(s)) = (at, scroller.upgrade()) {
                    glib::idle_add_local_once(move || s.vadjustment().set_value(at));
                }
            })
        };
        *fill.borrow_mut() = Some(f.clone());
        self.state.borrow_mut().review = Some(super::ReviewWindow {
            dialog: dialog.downgrade(),
            toasts: toasts.downgrade(),
            refill: f.clone(),
            pending: false,
            groups: HashMap::new(),
            all_button: None,
            all_bar: None,
        });
        f();
        let weak = Rc::downgrade(self);
        dialog.connect_closed(move |_| {
            fill.borrow_mut().take();
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().review = None;
            }
        });
        dialog.present(Some(&self.window));
    }

    fn fill_review(self: &Rc<Self>, body: &gtk::Box, dialog: &adw::Dialog, hash: Option<&[u8]>, refill: Option<Rc<dyn Fn()>>) {
        while let Some(c) = body.first_child() {
            body.remove(&c);
        }
        if let Some(r) = self.state.borrow_mut().review.as_mut() {
            r.groups.clear();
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
        // At most this many sets at once; resolving them shows the next.
        const PAGE: usize = 100;
        let more = sets.len().saturating_sub(PAGE);
        if hash.is_none() && sets.len() > 1 {
            // One button for every set shown, each keeping its chosen copy: a
            // pill, with what it does said under it.
            let shown = sets.len().min(PAGE);
            let extra: usize = sets.iter().take(PAGE).map(|s| s.copies.len() - 1).sum();
            let all = adw::PreferencesGroup::new();
            let button = gtk::Button::builder()
                .label("Keep Selected…")
                .tooltip_text(format!("{} extra {} to the Trash", super::sidebar::group_digits(extra as i64), if extra == 1 { "copy goes" } else { "copies go" }))
                .halign(gtk::Align::Center)
                .css_classes(["pill", "suggested-action"])
                .build();
            let note = gtk::Label::builder()
                .label(format!("Keeps the selected copy of each of the {shown} sets shown and moves the others to the Trash, each checked first."))
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["dim-label", "caption"])
                .build();
            // While it runs: a bar with where it stands, the box's Stop beside it.
            let bar = gtk::ProgressBar::builder().show_text(true).hexpand(true).visible(false).build();
            let stop = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Stop").css_classes(["flat", "circular"]).valign(gtk::Align::Center).visible(false).build();
            let running = gtk::Box::builder().spacing(8).build();
            running.append(&bar);
            running.append(&stop);
            let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).build();
            column.append(&button);
            column.append(&note);
            column.append(&running);
            all.add(&column);
            page.add(&all);
            let weak = Rc::downgrade(self);
            let (b, bar2, stop2, note2) = (button.clone(), bar.clone(), stop.clone(), note.clone());
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.confirm_keep_all_then(Box::new({
                        let (b, bar, stop, note) = (b.clone(), bar2.clone(), stop2.clone(), note2.clone());
                        move || {
                            b.set_visible(false);
                            note.set_visible(false);
                            bar.set_visible(true);
                            stop.set_visible(true);
                        }
                    }));
                }
            });
            let weak = Rc::downgrade(self);
            stop.connect_clicked(move |s| {
                if let Some(app) = weak.upgrade()
                    && let Some(c) = &app.state.borrow().op_cancel
                {
                    c.store(true, std::sync::atomic::Ordering::Relaxed);
                    s.set_sensitive(false);
                }
            });
            if let Some(r) = self.state.borrow_mut().review.as_mut() {
                r.all_button = Some(button);
                r.all_bar = Some(bar);
            }
        }
        for set in sets.into_iter().take(PAGE) {
            page.add(&self.review_group(set, dialog, refill.clone()));
        }
        if more > 0 {
            let rest = adw::PreferencesGroup::builder()
                .description(format!("{} more {} shown once these are done.", super::sidebar::group_digits(more as i64), if more == 1 { "set is" } else { "sets are" }))
                .build();
            page.add(&rest);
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
        // The set's action, a real button beside Ignore: "Keep Selected" (the
        // others go to the Trash).
        let trash = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["suggested-action"]).build();
        // While the set is handled: a spinner and where it stands instead.
        let spinner = adw::Spinner::builder().visible(false).build();
        let status = gtk::Label::builder().visible(false).css_classes(["dim-label"]).build();
        let header = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
        header.append(&spinner);
        header.append(&status);
        header.append(&ignore);
        header.append(&trash);
        group.set_header_suffix(Some(&header));
        {
            let weak = Rc::downgrade(self);
            let hash = set.hash.clone();
            ignore.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                if let Some(c) = &app.state.borrow().catalog {
                    let _ = db::ignore_dupe_set(&c.conn, &hash);
                }
                app.refresh_dupe_count();
            });
        }
        // The copy modified longest ago is kept unless another is chosen (the
        // owner's choice, 2026-12-13; copies are listed oldest first; of equal
        // times, the one added to the catalog first).
        let oldest = set.copies.iter().enumerate().min_by_key(|(_, e)| (e.mtime.unwrap_or(i64::MAX), e.id)).map(|(i, _)| i).unwrap_or(0);
        let keep: Rc<RefCell<usize>> = Rc::new(RefCell::new(oldest));
        // Which copies could be trashed for each choice of the one kept: only
        // those on attached disks; the button says so before it is pressed.
        let disks: Vec<(String, bool)> = set
            .copies
            .iter()
            .map(|e| {
                let vs = self.volume(e.volume_id);
                (vs.as_ref().map(|v| v.vol.name.clone()).unwrap_or_default(), vs.is_some_and(|v| v.root.is_some_and(|r| r.is_dir())))
            })
            .collect();
        let update = {
            let trash = trash.clone();
            Rc::new(move |keep: usize| {
                let others: Vec<&(String, bool)> = disks.iter().enumerate().filter(|(i, _)| *i != keep).map(|(_, d)| d).collect();
                let mut away: Vec<&str> = others.iter().filter(|d| !d.1).map(|d| d.0.as_str()).collect();
                away.dedup();
                let names = away.iter().map(|n| format!("“{n}”")).collect::<Vec<_>>().join(" and ");
                let here = others.iter().filter(|d| d.1).count();
                trash.set_label("Keep Selected");
                let moved = if here == 1 { "the other copy".to_string() } else { format!("the {here} other copies") };
                if away.is_empty() {
                    trash.set_sensitive(true);
                    trash.set_tooltip_text(Some(&format!("Keeps the selected copy and moves {moved} to the Trash, each checked first")));
                } else if here == 0 {
                    trash.set_sensitive(false);
                    trash.set_tooltip_text(Some(&format!("Attach {names} to trash {}", if others.len() == 1 { "its copy" } else { "the other copies" })));
                } else {
                    trash.set_sensitive(true);
                    trash.set_tooltip_text(Some(&format!("Moves {moved} to the Trash; the copies on {names} stay: not attached")));
                }
            })
        };
        update(oldest);
        let mut leader: Option<gtk::CheckButton> = None;
        let mut checks: Vec<gtk::Widget> = Vec::new();
        for (i, e) in set.copies.iter().enumerate() {
            let vs = self.volume(e.volume_id);
            let vname = vs.as_ref().map(|v| v.vol.name.clone()).unwrap_or_default();
            // A disk known by its path is away when its folder is.
            let attached = vs.as_ref().is_some_and(|v| v.root.as_ref().is_some_and(|r| r.is_dir()));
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
            let check = gtk::CheckButton::builder().active(i == oldest).valign(gtk::Align::Center).tooltip_text("Keep this copy").build();
            if let Some(l) = &leader {
                check.set_group(Some(l));
            } else {
                leader = Some(check.clone());
            }
            let (k, update) = (keep.clone(), update.clone());
            check.connect_toggled(move |c| {
                if c.is_active() {
                    *k.borrow_mut() = i;
                    update(i);
                }
            });
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            checks.push(check.clone().upcast());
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
                app.after_load(move |app| app.select_entry(id));
            });
            row.add_suffix(&show);
            group.add(&row);
        }
        let mut buttons: Vec<gtk::Widget> = vec![ignore.clone().upcast(), trash.clone().upcast()];
        buttons.extend(checks);
        if let Some(r) = self.state.borrow_mut().review.as_mut() {
            r.groups.insert(
                set.hash.clone(),
                super::ReviewGroup { buttons, set: set.clone(), keep: keep.clone(), status, spinner },
            );
        }
        let weak = Rc::downgrade(self);
        trash.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.keep_one(set.clone(), *keep.borrow(), refill.clone());
            }
        });
        group
    }

    /// The one button for every set shown: asks with the count and size.
    pub(super) fn confirm_keep_all(self: &Rc<Self>) {
        self.confirm_keep_all_then(Box::new(|| {}));
    }

    /// The same; `started` runs once it is confirmed (the button gives way
    /// to its bar).
    fn confirm_keep_all_then(self: &Rc<Self>, started: Box<dyn Fn()>) {
        let chosen: Vec<(db::DupeSet, usize)> = {
            let st = self.state.borrow();
            let Some(r) = st.review.as_ref() else { return };
            r.groups.values().map(|g| (g.set.clone(), *g.keep.borrow())).collect()
        };
        let attached = |v: i64| self.volume(v).and_then(|v| v.root).is_some_and(|r| r.is_dir());
        let (mut copies, mut bytes, mut skipped) = (0usize, 0i64, 0usize);
        for (set, keep) in &chosen {
            let others: Vec<&db::Entry> = set.copies.iter().enumerate().filter(|(i, e)| i != keep && attached(e.volume_id)).map(|(_, e)| e).collect();
            if others.is_empty() {
                skipped += 1;
            }
            copies += others.len();
            bytes += others.iter().map(|e| e.size.max(0)).sum::<i64>();
        }
        let digits = super::sidebar::group_digits;
        let mut body = format!(
            "{} in {} go to the Trash, {}. In each set the copy selected there stays. Each is checked byte for byte against it first; one that differs is left alone.",
            if copies == 1 { "1 copy".to_string() } else { format!("{} copies", digits(copies as i64)) },
            if chosen.len() == 1 { "1 set".to_string() } else { format!("{} sets", digits(chosen.len() as i64)) },
            glib::format_size(bytes as u64)
        );
        if skipped > 0 {
            body += &format!(" {} skipped: their other copies are on disks that are not attached.", if skipped == 1 { "1 set is".to_string() } else { format!("{} sets are", digits(skipped as i64)) });
        }
        self.confirm("Keep the Selected Copies?", &body, "Trash the Others", move |app| {
            started();
            app.keep_sets(chosen.clone(), false);
        });
    }

    pub(super) fn keep_one(self: &Rc<Self>, set: db::DupeSet, keep: usize, _refill: Option<Rc<dyn Fn()>>) {
        self.keep_sets(vec![(set, keep)], false);
    }

    /// Keeps the chosen copy of each set and trashes the others that are on
    /// attached disks, each first checked against the kept copy byte for
    /// byte (or, when the kept copy's disk is away, hashed again), so a stale
    /// hash never costs a file. Progress shows in each set's group and in the
    /// operations box; Stop ends it after the copy in hand.
    pub(super) fn keep_sets(self: &Rc<Self>, chosen: Vec<(db::DupeSet, usize)>, permanently: bool) {
        let Some(cat) = self.catalog_dir() else { return };
        let root_of = |v: i64| self.volume(v).and_then(|v| v.root).filter(|r| r.is_dir());
        let mut jobs: Vec<SetJob> = Vec::new();
        let mut away = 0;
        for (set, keep) in &chosen {
            let kept = &set.copies[*keep];
            let mut job = SetJob {
                hash: set.hash.clone(),
                kept: root_of(kept.volume_id).map(|r| ops::abs_path(&r, &kept.path)),
                others: Vec::new(),
                name: kept.name.clone(),
            };
            for (i, e) in set.copies.iter().enumerate() {
                if i == *keep {
                    continue;
                }
                match root_of(e.volume_id) {
                    Some(r) => job.others.push((e.volume_id, r.clone(), e.path.clone(), ops::abs_path(&r, &e.path), e.size.max(0) as u64)),
                    None => away += 1,
                }
            }
            if !job.others.is_empty() {
                jobs.push(job);
            }
        }
        if jobs.is_empty() {
            self.toast("The other copies are on disks that are not attached");
            return;
        }
        let again = (chosen.clone(), permanently);
        if self.queue_if_busy(Box::new(move |app| app.keep_sets(again.0, again.1))) {
            return;
        }
        // Each set's group says where it stands.
        let hashes: Vec<Vec<u8>> = jobs.iter().map(|j| j.hash.clone()).collect();
        self.review_status(&hashes, None, "Waiting…");
        let weak = Rc::downgrade(self);
        let order = hashes.clone();
        self.state.borrow_mut().op_listener = Some(Rc::new(move |d, t, name: &str| {
            // "index\tstatus" from the worker.
            let Some(app) = weak.upgrade() else { return };
            if let Some(bar) = app.state.borrow().review.as_ref().and_then(|r| r.all_bar.clone()) {
                bar.set_fraction(if t == 0 { 0.0 } else { (d as f64 / t as f64).min(1.0) });
            }
            if let Some((i, status)) = name.split_once('\t')
                && let Some(h) = i.parse::<usize>().ok().and_then(|i| order.get(i))
            {
                app.review_status(std::slice::from_ref(h), Some(true), status);
            }
        }));
        let n = jobs.len();
        let title = if n == 1 { format!("Keeping one “{}”", jobs[0].name) } else { format!("Keeping one copy in {} sets", super::sidebar::group_digits(n as i64)) };
        let paths: Vec<std::path::PathBuf> = jobs.iter().flat_map(|j| j.others.iter().map(|o| o.3.clone())).collect();
        self.run_op_boxed(
            title,
            true,
            move |report, cancel| Ok(trash_sets(&cat, jobs, permanently, report, cancel)),
            move |app, mut out| {
                app.state.borrow_mut().op_listener = None;
                let errors = std::mem::take(&mut out.errors);
                let stopped = out.stopped;
                app.apply_outcome(out, false);
                // A disk without a trash: offer to delete the copies instead.
                if !errors.is_empty() {
                    if !permanently && paths.iter().any(|p| p.exists()) {
                        let body = format!("{}\n\nDelete the other copies permanently instead? Each is checked against the kept copy first. This cannot be undone.", ops::summarize(&errors));
                        app.confirm("Could Not Move to the Trash", &body, "Delete Permanently", move |app| {
                            app.keep_sets(chosen.clone(), true);
                        });
                    } else {
                        app.error("Some Copies Were Left Alone", &ops::summarize(&errors));
                    }
                }
                if let Some(c) = &app.state.borrow().catalog {
                    let _ = db::update_dupe_sets(&c.conn);
                }
                app.refresh_dupe_count();
                if stopped {
                    app.toast("Stopped: the copies already trashed stay in the Trash");
                }
                if away > 0 {
                    app.toast(&if away == 1 { "1 copy stays: its disk is not attached".to_string() } else { format!("{away} copies stay: their disks are not attached") });
                }
            },
        );
    }

    /// Sets the status line of the listed sets' groups in an open Identical
    /// Files window, their buttons off while they wait or run.
    fn review_status(&self, hashes: &[Vec<u8>], _running: Option<bool>, status: &str) {
        let st = self.state.borrow();
        let Some(r) = st.review.as_ref() else { return };
        // The overall bar of the all-sets button, while it runs.
        if let Some(bar) = &r.all_bar {
            bar.set_text(Some(status));
        }
        let done = status == "Done";
        for h in hashes {
            if let Some(g) = r.groups.get(h) {
                g.status.set_text(status);
                g.status.set_visible(true);
                g.spinner.set_visible(!done && status != "Waiting…");
                for b in &g.buttons {
                    b.set_sensitive(false);
                }
                // The header's buttons give way to the status.
                for b in g.buttons.iter().take(2) {
                    b.set_visible(false);
                }
            }
        }
    }
}

/// One set to resolve: the copy kept (where it is, if attached) and the
/// others on attached disks (volume, root, path in the disk, full path, size).
struct SetJob {
    hash: Vec<u8>,
    kept: Option<std::path::PathBuf>,
    others: Vec<(i64, std::path::PathBuf, String, std::path::PathBuf, u64)>,
    name: String,
}

/// The worker of `keep_sets`: compares, then trashes, set after set,
/// reporting bytes compared and "index\tstatus" for each set's group.
fn trash_sets(cat: &crate::catalog::CatalogDir, jobs: Vec<SetJob>, permanently: bool, report: super::opbox::Report, cancel: &std::sync::atomic::AtomicBool) -> ops::Outcome {
    use std::sync::atomic::Ordering;
    let total: u64 = jobs.iter().flat_map(|j| j.others.iter().map(|o| o.4)).sum();
    let n = jobs.len();
    let mut done = 0u64;
    let mut out = ops::Outcome::default();
    for (i, job) in jobs.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let set_total: u64 = job.others.iter().map(|o| o.4).sum();
        let mut set_done = 0u64;
        let say = |done: u64, set_done: u64, what: &str| {
            let step = if n > 1 { format!("Set {} of {n} · ", i + 1) } else { String::new() };
            report(done, total, &format!("{i}\t{step}{what} {} of {}", glib::format_size(set_done), glib::format_size(set_total)));
        };
        let mut by_volume: HashMap<i64, (std::path::PathBuf, Vec<String>)> = HashMap::new();
        for (v, root, rel, path, size) in job.others {
            say(done, set_done, "Checking copies…");
            let same = match &job.kept {
                Some(k) => dupes::same_bytes_with(k, &path, &mut |b| {
                    done += b;
                    set_done += b;
                    say(done, set_done, "Checking copies…");
                }, cancel),
                None => dupes::full_hash(&path, cancel).map(|h| {
                    done += size;
                    set_done += size;
                    h.map(|(h, _)| h == job.hash)
                }),
            };
            match same {
                Ok(Some(true)) => by_volume.entry(v).or_insert_with(|| (root, Vec::new())).1.push(rel),
                Ok(None) => {
                    out.stopped = true;
                    break;
                }
                _ => out.errors.push(format!("{rel}: not the same as the kept copy any more; left alone")),
            }
        }
        if out.stopped {
            break;
        }
        report(done, total, &format!("{i}\tMoving the other copies to the Trash…"));
        for (v, (root, rels)) in by_volume {
            out.merge(ops::trash(cat, v, &root, &rels, permanently));
        }
        report(done, total, &format!("{i}\tDone"));
    }
    out
}
