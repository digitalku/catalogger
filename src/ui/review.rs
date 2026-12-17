//! The Identical Files page: each set with its copies, to keep one and
//! trash the others (after a byte-for-byte check), or to ignore. It shows in
//! the file view's place, as the Tags page, and is a place of the history.
//! The sets are changed in place when they change (a set kept, a scan), so
//! the view stays where it was.

use super::browser::Row;
use super::{App, Location, Mode, PlaceKind};
use crate::db;
use crate::dupes;
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// At most this many sets at once; resolving them shows the next.
const PAGE: usize = 100;

/// The page's widgets, made once (`browser.rs` puts it beside the files).
pub struct Widgets {
    pub root: gtk::Stack,
    pub scroller: gtk::ScrolledWindow,
    /// Above the sets: what they take, Show All Sets, the all-sets button.
    pub summary: gtk::Label,
    pub show_all: gtk::Button,
    /// Attached Disks Only (`Config::dupes_attached_only`), in its list.
    pub attached_only: adw::SwitchRow,
    pub attached_list: gtk::ListBox,
    pub all_box: gtk::Box,
    pub all_button: gtk::Button,
    pub all_note: gtk::Label,
    pub all_bar: gtk::ProgressBar,
    pub all_stop: gtk::Button,
    pub sets: gtk::Box,
    pub more: gtk::Label,
}

pub fn build() -> Widgets {
    let summary = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    let show_all = gtk::Button::builder().label("Show All Sets").halign(gtk::Align::Start).action_name("win.review-dupes").css_classes(["pill"]).build();
    let attached_only = adw::SwitchRow::builder().title("Attached Locations Only").subtitle("Only the sets with copies to trash in the locations attached now").build();
    let attached_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    attached_list.append(&attached_only);
    // One button for every set shown, each keeping its chosen copy: a pill,
    // with what it does said under it; while it runs, a bar with where it
    // stands, the box's Stop beside it.
    let all_button = gtk::Button::builder().label("Keep Selected…").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    let all_note = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "caption"]).build();
    let all_bar = gtk::ProgressBar::builder().show_text(true).hexpand(true).visible(false).build();
    let all_stop = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Stop").css_classes(["flat", "circular"]).valign(gtk::Align::Center).visible(false).build();
    let running = gtk::Box::builder().spacing(8).build();
    running.append(&all_bar);
    running.append(&all_stop);
    let all_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).build();
    all_box.append(&all_button);
    all_box.append(&all_note);
    all_box.append(&running);
    let sets = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).build();
    let more = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).visible(false).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).margin_top(24).margin_bottom(24).margin_start(12).margin_end(12).build();
    column.append(&summary);
    column.append(&show_all);
    column.append(&attached_list);
    column.append(&all_box);
    column.append(&sets);
    column.append(&more);
    let clamp = adw::Clamp::builder().maximum_size(860).child(&column).build();
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    let empty = adw::StatusPage::builder()
        .icon_name("emblem-ok-symbolic")
        .title("Nothing to Review")
        .description("No identical files are waiting. New ones are found by themselves after scans and changes.")
        .vexpand(true)
        .build();
    // While the sets are read the first time: the page is there at once.
    let loading = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).halign(gtk::Align::Center).build();
    loading.append(&adw::Spinner::builder().width_request(32).height_request(32).build());
    loading.append(&gtk::Label::builder().label("Reading identical files…").css_classes(["dim-label"]).build());
    let root = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    root.add_named(&loading, Some("loading"));
    root.add_named(&scroller, Some("sets"));
    root.add_named(&empty, Some("empty"));
    Widgets { root, scroller, summary, show_all, attached_only, attached_list, all_box, all_button, all_note, all_bar, all_stop, sets, more }
}

impl App {
    /// The page's buttons that are not a set's own.
    pub(super) fn setup_review_page(self: &Rc<Self>) {
        let w = &self.br.dupes_page;
        let weak = Rc::downgrade(self);
        let (b, bar, stop, note) = (w.all_button.clone(), w.all_bar.clone(), w.all_stop.clone(), w.all_note.clone());
        w.all_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                let (b, bar, stop, note) = (b.clone(), bar.clone(), stop.clone(), note.clone());
                app.confirm_keep_all_then(Box::new(move || {
                    b.set_visible(false);
                    note.set_visible(false);
                    bar.set_visible(true);
                    stop.set_visible(true);
                }));
            }
        });
        let weak = Rc::downgrade(self);
        w.attached_only.connect_active_notify(move |s| {
            let Some(app) = weak.upgrade() else { return };
            let on = s.is_active();
            // Set from the settings when the sets are shown: nothing to do.
            if app.state.borrow().config.dupes_attached_only == on {
                return;
            }
            let cfg = {
                let mut st = app.state.borrow_mut();
                st.config.dupes_attached_only = on;
                st.config.clone()
            };
            cfg.save();
            app.fill_review();
        });
        let weak = Rc::downgrade(self);
        w.all_stop.connect_clicked(move |s| {
            if let Some(app) = weak.upgrade()
                && let Some(c) = &app.state.borrow().op_cancel
            {
                c.store(true, std::sync::atomic::Ordering::Relaxed);
                s.set_sensitive(false);
            }
        });
    }

    /// The sidebar's count of open sets, and the Identical Files page if it
    /// is shown: both follow every change of the sets.
    pub fn refresh_dupe_count(&self) {
        let n = self.state.borrow().catalog.as_ref().map(|c| db::open_dupe_count(&c.conn)).unwrap_or(0);
        self.side.dupe_count.set_text(&super::sidebar::group_digits(n));
        self.side.dupe_list.set_visible(n > 0 || self.state.borrow().mode == Mode::Dupes);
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

    /// Opens the Identical Files page on the open sets, or on the set of
    /// `hash`, as a new step in the history.
    pub fn show_review(self: &Rc<Self>, hash: Option<Vec<u8>>) {
        // Already there: it stays where it is.
        if self.state.borrow().review.as_ref().is_some_and(|r| r.hash == hash) {
            self.split.set_show_content(true);
            return;
        }
        let at = self.state.borrow().location.clone();
        self.record_place(PlaceKind::Dupes { hash: hash.clone(), at });
        self.enter_review_page(hash);
    }

    /// Shows the Identical Files page in the file view's place (no history
    /// step), at its top.
    pub(super) fn enter_review_page(self: &Rc<Self>, hash: Option<Vec<u8>>) {
        // What a notification told of is on screen now.
        self.withdraw_notifications();
        self.cancel_load();
        if self.br.search_bar.is_search_mode() {
            // Closing the search must not load the folder over the page.
            self.state.borrow_mut().mode = Mode::Dupes;
            self.br.search_bar.set_search_mode(false);
        }
        self.leave_page();
        self.state.borrow_mut().mode = Mode::Dupes;
        self.br.selection.unselect_all();
        self.br.pages.set_visible_child_name("dupes");
        self.br.banner.set_revealed(false);
        // The inspector is about files: away while the page is shown.
        self.state.borrow_mut().inspector_away = true;
        self.br.inspector_split.set_show_sidebar(false);
        self.side.list.unselect_all();
        self.side.tags_row_list.unselect_all();
        self.side.dupe_list.set_visible(true);
        self.side.dupe_list.select_row(self.side.dupe_list.row_at_index(0).as_ref());
        let weak = Rc::downgrade(self);
        let refill: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(app) = weak.upgrade() {
                app.fill_review();
            }
        });
        {
            let mut st = self.state.borrow_mut();
            st.review = Some(super::ReviewWindow { hash, refill, pending: false, seq: 0, restore: None, groups: HashMap::new() });
        }
        let w = &self.br.dupes_page;
        while let Some(c) = w.sets.first_child() {
            w.sets.remove(&c);
        }
        for (b, on) in [(w.all_button.upcast_ref::<gtk::Widget>(), true), (w.all_note.upcast_ref(), true), (w.all_bar.upcast_ref(), false), (w.all_stop.upcast_ref(), false)] {
            b.set_visible(on);
        }
        w.all_stop.set_sensitive(true);
        w.scroller.vadjustment().set_value(0.0);
        w.root.set_visible_child_name("loading");
        self.br.title.set_title("Identical Files");
        self.br.title.set_subtitle("");
        self.fill_review();
        self.br.dupes_page.scroller.grab_focus();
        self.refresh_tab_titles();
        self.update_actions();
    }

    /// Back to the files from the Tags or Identical Files page (a folder or
    /// search is being shown instead).
    pub(super) fn leave_page(&self) {
        let page = self.br.pages.visible_child_name();
        if page.as_deref() == Some("files") || page.is_none() {
            return;
        }
        self.br.pages.set_visible_child_name("files");
        self.side.tags_row_list.unselect_all();
        self.side.dupe_list.unselect_all();
        if page.as_deref() == Some("dupes") {
            self.state.borrow_mut().review = None;
            self.refresh_dupe_count();
        }
        let show = self.state.borrow().config.inspector;
        self.br.inspector_split.set_show_sidebar(show);
        self.state.borrow_mut().inspector_away = false;
    }

    /// Lists the sets as they are now, changing the page in place: sets
    /// gone leave, new ones come in at their place, the others stay as they
    /// are (the copy chosen in them too), so the view does not move. A set
    /// gone that held the focus hands it to the set now in its place.
    ///
    /// The sets are read on a worker (the second connection), so the page
    /// shows at once; their groups are then built a few at a time between
    /// frames.
    fn fill_review(self: &Rc<Self>) {
        let (hash, seq, conn) = {
            let mut st = self.state.borrow_mut();
            let conn = match &st.catalog {
                Some(c) => c.reader.conn.clone(),
                None => return,
            };
            let Some(r) = st.review.as_mut() else { return };
            r.pending = false;
            r.seq += 1;
            (r.hash.clone(), r.seq, conn)
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let h = hash.clone();
            let sets = gio::spawn_blocking(move || {
                let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                db::dupe_sets(&conn, h.as_deref()).unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            let Some(app) = weak.upgrade() else { return };
            if app.state.borrow().review.as_ref().map(|r| r.seq) != Some(seq) {
                return;
            }
            app.show_review_sets(hash, seq, sets);
        });
    }

    /// Puts the sets just read on the page (see `fill_review`).
    fn show_review_sets(self: &Rc<Self>, hash: Option<Vec<u8>>, seq: u64, sets: Vec<db::DupeSet>) {
        let w = &self.br.dupes_page;
        let digits = super::sidebar::group_digits;
        let all = sets.len();
        // Attached Disks Only: the sets with a copy to trash now (not the one
        // set of Show Identical Copies), and only those copies count.
        let only = hash.is_none() && self.state.borrow().config.dupes_attached_only;
        w.attached_only.set_active(self.state.borrow().config.dupes_attached_only);
        w.attached_list.set_visible(hash.is_none() && all > 0);
        // Each disk looked at once (a disk known by its path is away when
        // its folder is).
        let attached: HashMap<i64, bool> = self.state.borrow().volumes.iter().map(|v| (v.vol.id, v.root.as_ref().is_some_and(|r| r.is_dir()))).collect();
        let now = |s: &db::DupeSet| dupes::trashable_now(s.copies.iter().map(|e| e.volume_id), |v| attached.get(&v).copied().unwrap_or(false));
        let sets: Vec<db::DupeSet> = if only { sets.into_iter().filter(|s| now(s) > 0).collect() } else { sets };
        let waste = |s: &db::DupeSet| s.copies[0].size * (if only { now(s) } else { s.copies.len() - 1 }) as i64;
        let total_waste: i64 = sets.iter().map(waste).sum();
        let count = if sets.len() == 1 { "1 set".to_string() } else { format!("{} sets", digits(sets.len() as i64)) };
        if self.state.borrow().mode == Mode::Dupes {
            self.br.title.set_title("Identical Files");
            self.br.title.set_subtitle(&if all == 0 {
                "Nothing to review".to_string()
            } else if only && sets.is_empty() {
                format!("None of {} to trash in attached locations", if all == 1 { "1 set".to_string() } else { format!("{} sets", digits(all as i64)) })
            } else if only {
                format!("{} of {} sets · {} taken by extra copies in attached locations", digits(sets.len() as i64), digits(all as i64), glib::format_size(total_waste.max(0) as u64))
            } else {
                format!("{count} · {} taken by extra copies", glib::format_size(total_waste.max(0) as u64))
            });
        }
        w.root.set_visible_child_name(if all == 0 { "empty" } else { "sets" });
        w.summary.set_label(if hash.is_some() {
            "The copies of one file. Keep one; the others go to the Trash."
        } else {
            "Copies in other locations count too; ignore a set that is a backup on purpose."
        });
        w.show_all.set_visible(hash.is_some());
        let shown: Vec<db::DupeSet> = sets.iter().take(PAGE).cloned().collect();
        w.all_box.set_visible(hash.is_none() && shown.len() > 1);
        // The button acts on attached disks only: when copies shown are away,
        // its label and the line under it say so.
        let is_attached = |v: i64| attached.get(&v).copied().unwrap_or(false);
        let any_away = shown.iter().flat_map(|s| s.copies.iter()).any(|e| !is_attached(e.volume_id));
        let extra: usize = shown.iter().map(now).sum();
        w.all_button.set_tooltip_text(Some(&format!("{} extra {} to the Trash", digits(extra as i64), if extra == 1 { "copy goes" } else { "copies go" })));
        let sets_shown = if shown.len() == 1 { "the set shown".to_string() } else { format!("each of the {} sets shown", digits(shown.len() as i64)) };
        if !any_away {
            w.all_button.set_label("Keep Selected…");
            w.all_note.set_label(&format!("Keeps the selected copy of {sets_shown} and moves the others to the Trash, each checked first."));
        } else {
            w.all_button.set_label("Keep Selected in Attached Locations…");
            w.all_note.set_label(&format!(
                "Keeps the selected copy of {sets_shown} and moves the other copies in attached locations to the Trash, each checked first. Copies in locations that are not attached are skipped."
            ));
        }
        let more = sets.len().saturating_sub(PAGE);
        if only && sets.is_empty() && all > 0 {
            w.more.set_visible(true);
            w.more.set_label(&format!(
                "Nothing to trash in the locations attached now: {} {} copies in locations that are not attached.",
                digits(all as i64),
                if all == 1 { "set has its" } else { "sets have their" }
            ));
        } else {
            w.more.set_visible(more > 0);
            w.more.set_label(&format!("{} more {} shown once these are done.", digits(more as i64), if more == 1 { "set is" } else { "sets are" }));
        }

        // The sets gone (or changed: a copy more or less) leave.
        let ids = |s: &db::DupeSet| s.copies.iter().map(|e| e.id).collect::<Vec<_>>();
        let focus: Option<gtk::Widget> = gtk::prelude::GtkWindowExt::focus(&self.window);
        let mut focus_at: Option<usize> = None;
        let old: Vec<(Vec<u8>, adw::PreferencesGroup)> = {
            let st = self.state.borrow();
            let Some(r) = st.review.as_ref() else { return };
            let mut v: Vec<(Vec<u8>, adw::PreferencesGroup)> = r.groups.iter().map(|(h, g)| (h.clone(), g.widget.clone())).collect();
            // In their order on the page.
            let pos = |g: &adw::PreferencesGroup| {
                let mut i = 0;
                let mut c = w.sets.first_child();
                while let Some(x) = c {
                    if &x == g.upcast_ref::<gtk::Widget>() {
                        return i;
                    }
                    i += 1;
                    c = x.next_sibling();
                }
                i
            };
            v.sort_by_key(|(_, g)| pos(g));
            v
        };
        for (i, (h, g)) in old.iter().enumerate() {
            let keep = shown.iter().find(|s| &s.hash == h).is_some_and(|s| {
                self.state.borrow().review.as_ref().and_then(|r| r.groups.get(h)).is_some_and(|og| ids(&og.set) == ids(s))
            });
            if keep {
                continue;
            }
            if focus.as_ref().is_some_and(|f| f.is_ancestor(g)) && focus_at.is_none() {
                focus_at = Some(i);
            }
            w.sets.remove(g);
            if let Some(r) = self.state.borrow_mut().review.as_mut() {
                r.groups.remove(h);
            }
        }
        // The others in the order listed, new ones built at their place:
        // the first screenful now, the rest a few at a time between frames.
        // The all-sets button waits until every set shown has its group.
        w.all_button.set_sensitive(false);
        self.place_review_groups(seq, shown.into(), None, 6);
        if let Some(i) = focus_at {
            self.focus_set_at(i);
        }
    }

    /// Places `todo`'s groups after `prev` (`fill_review`), `n` now and the
    /// rest on later idles, while `seq` is still the latest reading.
    fn place_review_groups(self: &Rc<Self>, seq: u64, mut todo: std::collections::VecDeque<db::DupeSet>, mut prev: Option<gtk::Widget>, n: usize) {
        let w = &self.br.dupes_page;
        for _ in 0..n {
            let Some(set) = todo.pop_front() else { break };
            let existing = self.state.borrow().review.as_ref().and_then(|r| r.groups.get(&set.hash).map(|g| g.widget.clone()));
            let widget: gtk::Widget = match existing {
                Some(g) => {
                    if g.prev_sibling() != prev {
                        w.sets.reorder_child_after(&g, prev.as_ref());
                    }
                    g.upcast()
                }
                None => {
                    let g = self.review_group(set);
                    w.sets.insert_child_after(&g, prev.as_ref());
                    g.upcast()
                }
            };
            prev = Some(widget);
        }
        if todo.is_empty() {
            w.all_button.set_sensitive(true);
            let restore = self.state.borrow_mut().review.as_mut().and_then(|r| r.restore.take());
            if let Some(v) = restore {
                // Once the groups have their height.
                let s = w.scroller.clone();
                glib::idle_add_local_once(move || s.vadjustment().set_value(v));
            }
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            if let Some(app) = weak.upgrade()
                && app.state.borrow().review.as_ref().map(|r| r.seq) == Some(seq)
            {
                app.place_review_groups(seq, std::mem::take(&mut todo), prev.take(), 8);
            }
            glib::ControlFlow::Break
        });
    }

    /// Gives the focus to the Keep Selected button of the `i`-th set on the
    /// page (the last if fewer), or to the page: never to a place that
    /// would scroll it.
    fn focus_set_at(&self, i: usize) {
        let w = &self.br.dupes_page;
        let mut c = w.sets.first_child();
        let mut n = 0;
        let mut last = None;
        while let Some(x) = c {
            if n == i {
                last = Some(x.clone());
                break;
            }
            last = Some(x.clone());
            n += 1;
            c = x.next_sibling();
        }
        let button = last.and_then(|g| {
            let st = self.state.borrow();
            st.review.as_ref()?.groups.values().find(|r| r.widget.upcast_ref::<gtk::Widget>() == &g).map(|r| r.keep_button.clone())
        });
        match button {
            Some(b) if b.is_visible() && b.is_sensitive() => {
                b.grab_focus();
            }
            _ => {
                w.scroller.grab_focus();
            }
        }
    }

    fn review_group(self: &Rc<Self>, set: db::DupeSet) -> adw::PreferencesGroup {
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
        // times, the one added to the catalog first). A copy chosen before,
        // still in the set, stays chosen when the page is built again.
        let remembered = self.state.borrow().dupe_keeps.get(&set.hash).copied();
        let start = remembered
            .and_then(|id| set.copies.iter().position(|e| e.id == id))
            .or_else(|| set.copies.iter().enumerate().min_by_key(|(_, e)| (e.mtime.unwrap_or(i64::MAX), e.id)).map(|(i, _)| i))
            .unwrap_or(0);
        let keep: Rc<RefCell<usize>> = Rc::new(RefCell::new(start));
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
        update(start);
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
                .subtitle(format!("{date} · {}", if attached { "attached" } else { "location not attached" }))
                .build();
            let check = gtk::CheckButton::builder().active(i == start).valign(gtk::Align::Center).tooltip_text("Keep this copy").build();
            if let Some(l) = &leader {
                check.set_group(Some(l));
            } else {
                leader = Some(check.clone());
            }
            let (k, update) = (keep.clone(), update.clone());
            let (weak, hash, id) = (Rc::downgrade(self), set.hash.clone(), e.id);
            check.connect_toggled(move |c| {
                if c.is_active() {
                    *k.borrow_mut() = i;
                    update(i);
                    if let Some(app) = weak.upgrade() {
                        app.state.borrow_mut().dupe_keeps.insert(hash.clone(), id);
                    }
                }
            });
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            checks.push(check.clone().upcast());
            let rowdata = Row::from_entry(e.clone());
            let img = gtk::Image::builder().pixel_size(40).build();
            // The icon now, the thumbnail when it is decoded (on a worker).
            match self.cached_thumb(e.id) {
                Some(t) => img.set_paintable(Some(&t)),
                None => {
                    img.set_from_gicon(&rowdata.icon());
                    if let Some(path) = self.catalog_dir().and_then(|c| c.thumb_path(e.volume_id, e.id, e.has_thumb)) {
                        let (weak, img, id) = (Rc::downgrade(self), img.downgrade(), e.id);
                        glib::spawn_future_local(async move {
                            let tex = gio::spawn_blocking(move || gdk::Texture::from_filename(path).ok()).await.ok().flatten();
                            if let (Some(app), Some(img), Some(tex)) = (weak.upgrade(), img.upgrade(), tex) {
                                app.cache_thumb(id, tex.clone());
                                img.set_paintable(Some(&tex));
                            }
                        });
                    }
                }
            }
            row.add_prefix(&img);
            let show = gtk::Button::builder().icon_name("folder-open-symbolic").valign(gtk::Align::Center).css_classes(["flat"]).tooltip_text("Show in Folder").build();
            let weak = Rc::downgrade(self);
            let (vid, rel, id) = (e.volume_id, parent.to_string(), e.id);
            show.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                // Back comes back to the page, where it was.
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
                super::ReviewGroup { widget: group.clone(), keep_button: trash.clone(), buttons, set: set.clone(), keep: keep.clone(), status, spinner },
            );
        }
        let weak = Rc::downgrade(self);
        trash.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.keep_one(set.clone(), *keep.borrow());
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
        let verify = self.state.borrow().catalog.as_ref().is_some_and(|c| verify_bytes(&c.conn));
        let check = if verify {
            "Each is checked byte for byte against it first; one that differs is left alone."
        } else {
            "Each is checked first: one changed since the last scan is compared byte for byte with it, and left alone if it differs."
        };
        let acting = chosen.len() - skipped;
        let mut body = format!(
            "{} in {} {} to the Trash, {}. In each set the copy selected there stays. {check}",
            if copies == 1 { "1 copy".to_string() } else { format!("{} copies", digits(copies as i64)) },
            if acting == 1 { "1 set".to_string() } else { format!("{} sets", digits(acting as i64)) },
            if copies == 1 { "goes" } else { "go" },
            glib::format_size(bytes as u64)
        );
        // The copies on disks away are skipped.
        let stay: usize = chosen.iter().map(|(set, keep)| set.copies.iter().enumerate().filter(|(i, e)| i != keep && !attached(e.volume_id)).count()).sum();
        if stay > 0 {
            body += &format!(
                " {} in locations that are not attached {} skipped.",
                if stay == 1 { "1 copy".to_string() } else { format!("{} copies", digits(stay as i64)) },
                if stay == 1 { "is" } else { "are" }
            );
        }
        self.confirm("Keep the Selected Copies?", &body, "Trash the Others", move |app| {
            started();
            app.keep_sets(chosen.clone(), false);
        });
    }

    pub(super) fn keep_one(self: &Rc<Self>, set: db::DupeSet, keep: usize) {
        self.keep_sets(vec![(set, keep)], false);
    }

    /// Keeps the chosen copy of each set and trashes the others that are on
    /// attached disks, each checked first so a stale hash never costs a file:
    /// a copy that still looks as cataloged (`dupes::unchanged`, the kept copy
    /// too) keeps its stored hash; any other is compared with the kept copy
    /// byte for byte (or, when the kept copy's disk is away, hashed again).
    /// Network disks, and every copy when the catalog's "dupes_verify_bytes"
    /// is on, get the comparison. Progress shows in each set's group and in
    /// the operations box; Stop ends it after the copy in hand.
    pub(super) fn keep_sets(self: &Rc<Self>, chosen: Vec<(db::DupeSet, usize)>, permanently: bool) {
        let Some(cat) = self.catalog_dir() else { return };
        let root_of = |v: i64| self.volume(v).and_then(|v| v.root).filter(|r| r.is_dir());
        // Network disks: mtime and inode say less there, so always read.
        let network = |v: i64| self.volume(v).and_then(|v| v.vol.fs_uuid).is_some_and(|u| u.contains("://"));
        let (verify, inodes) = {
            let st = self.state.borrow();
            let Some(c) = st.catalog.as_ref() else { return };
            let ids: Vec<i64> = chosen.iter().flat_map(|(s, _)| s.copies.iter().map(|e| e.id)).collect();
            (verify_bytes(&c.conn), db::hashed_inodes(&c.conn, &ids).unwrap_or_default())
        };
        let stored = |e: &db::Entry| dupes::Stored { size: e.size, mtime: e.mtime, inode: inodes.get(&e.id).copied() };
        let mut jobs: Vec<SetJob> = Vec::new();
        let mut away = 0;
        for (set, keep) in &chosen {
            let kept = &set.copies[*keep];
            let mut job = SetJob {
                hash: set.hash.clone(),
                kept: root_of(kept.volume_id).map(|r| ops::abs_path(&r, &kept.path)),
                kept_stored: stored(kept),
                read_all: verify || network(kept.volume_id),
                others: Vec::new(),
                name: kept.name.clone(),
            };
            for (i, e) in set.copies.iter().enumerate() {
                if i == *keep {
                    continue;
                }
                match root_of(e.volume_id) {
                    Some(r) => job.others.push(Other {
                        volume: e.volume_id,
                        path: ops::abs_path(&r, &e.path),
                        root: r,
                        rel: e.path.clone(),
                        stored: stored(e),
                        read: network(e.volume_id),
                    }),
                    None => away += 1,
                }
            }
            if !job.others.is_empty() {
                jobs.push(job);
            }
        }
        if jobs.is_empty() {
            self.toast("The other copies are in locations that are not attached");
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
            if app.state.borrow().review.is_some() {
                let bar = &app.br.dupes_page.all_bar;
                bar.set_fraction(if t == 0 { 0.0 } else { (d as f64 / t as f64).min(1.0) });
            }
            if let Some((i, status)) = name.split_once('\t')
                && let Some(h) = i.parse::<usize>().ok().and_then(|i| order.get(i))
            {
                app.review_status(std::slice::from_ref(h), Some(true), status);
            }
        }));
        let n = jobs.len();
        let many = chosen.len() > 1;
        let title = if n == 1 { format!("Keeping one “{}”", jobs[0].name) } else { format!("Keeping one copy in {} sets", super::sidebar::group_digits(n as i64)) };
        let paths: Vec<std::path::PathBuf> = jobs.iter().flat_map(|j| j.others.iter().map(|o| o.path.clone())).collect();
        self.run_op_boxed(
            title,
            true,
            move |report, cancel| Ok(trash_sets(&cat, jobs, permanently, report, cancel)),
            move |app, mut out| {
                app.state.borrow_mut().op_listener = None;
                // The all-sets button is back; after it, the next sets
                // from the top (nothing is left where the view was).
                {
                    let w = &app.br.dupes_page;
                    w.all_button.set_visible(true);
                    w.all_note.set_visible(true);
                    w.all_bar.set_visible(false);
                    w.all_stop.set_visible(false);
                    w.all_stop.set_sensitive(true);
                    if many && app.state.borrow().review.is_some() {
                        w.scroller.vadjustment().set_value(0.0);
                    }
                }
                let errors = std::mem::take(&mut out.errors);
                let stopped = out.stopped;
                app.apply_outcome(out, false);
                // A disk without a trash: offer to delete the copies instead.
                if !errors.is_empty() {
                    if !permanently && paths.iter().any(|p| p.exists()) {
                        let body = format!("{}\n\nDelete the other copies permanently instead? Each is checked first, as before. This cannot be undone.", ops::summarize(&errors));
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
                    app.toast(&if away == 1 { "1 copy stays: its location is not attached".to_string() } else { format!("{away} copies stay: their locations are not attached") });
                }
            },
        );
    }

    /// Sets the status line of the listed sets' groups on the Identical
    /// Files page, their buttons off while they wait or run. A button that
    /// had the focus hands it to the next set's (a focus lost would pull the
    /// view to the top).
    fn review_status(&self, hashes: &[Vec<u8>], _running: Option<bool>, status: &str) {
        let focus: Option<gtk::Widget> = gtk::prelude::GtkWindowExt::focus(&self.window);
        let mut hand_on: Option<adw::PreferencesGroup> = None;
        {
            let st = self.state.borrow();
            let Some(r) = st.review.as_ref() else { return };
            for h in hashes {
                if let Some(g) = r.groups.get(h)
                    && focus.as_ref().is_some_and(|f| f.is_ancestor(&g.widget))
                {
                    hand_on = Some(g.widget.clone());
                }
            }
        }
        if let Some(g) = hand_on {
            let mut next = g.next_sibling();
            let target = loop {
                let Some(n) = next else { break None };
                let b = {
                    let st = self.state.borrow();
                    st.review.as_ref().and_then(|r| r.groups.iter().find(|(h, x)| x.widget.upcast_ref::<gtk::Widget>() == &n && !hashes.contains(h)).map(|(_, x)| x.keep_button.clone()))
                };
                if let Some(b) = b.filter(|b| b.is_sensitive()) {
                    break Some(b);
                }
                next = n.next_sibling();
            };
            match target {
                Some(b) => {
                    b.grab_focus();
                }
                None => {
                    self.br.dupes_page.scroller.grab_focus();
                }
            }
        }
        let st = self.state.borrow();
        let Some(r) = st.review.as_ref() else { return };
        // The overall bar of the all-sets button, while it runs.
        self.br.dupes_page.all_bar.set_text(Some(status));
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

/// Whether Keep Selected compares every copy byte for byte (Preferences),
/// not only those changed since the scan.
pub(super) fn verify_bytes(conn: &rusqlite::Connection) -> bool {
    db::meta_get(conn, "dupes_verify_bytes").as_deref() == Some("1")
}

/// One set to resolve: the copy kept (where it is, if attached, and how the
/// catalog has it) and the others on attached disks.
struct SetJob {
    hash: Vec<u8>,
    kept: Option<std::path::PathBuf>,
    kept_stored: dupes::Stored,
    /// Compare every copy byte for byte: the setting is on, or the kept copy
    /// is on a network disk.
    read_all: bool,
    others: Vec<Other>,
    name: String,
}

/// A copy to trash once checked.
struct Other {
    volume: i64,
    root: std::path::PathBuf,
    /// In the disk, and in full.
    rel: String,
    path: std::path::PathBuf,
    stored: dupes::Stored,
    /// Always compared (on a network disk).
    read: bool,
}

/// The worker of `keep_sets`: compares, then trashes, set after set,
/// reporting bytes compared and "index\tstatus" for each set's group.
fn trash_sets(cat: &crate::catalog::CatalogDir, jobs: Vec<SetJob>, permanently: bool, report: super::opbox::Report, cancel: &std::sync::atomic::AtomicBool) -> ops::Outcome {
    use std::sync::atomic::Ordering;
    let total: u64 = jobs.iter().flat_map(|j| j.others.iter().map(|o| o.stored.size.max(0) as u64)).sum();
    let n = jobs.len();
    let mut done = 0u64;
    let mut out = ops::Outcome::default();
    for (i, job) in jobs.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let set_total: u64 = job.others.iter().map(|o| o.stored.size.max(0) as u64).sum();
        let mut set_done = 0u64;
        let say = |done: u64, set_done: u64, what: &str| {
            let step = if n > 1 { format!("Set {} of {n} · ", i + 1) } else { String::new() };
            report(done, total, &format!("{i}\t{step}{what} {} of {}", glib::format_size(set_done), glib::format_size(set_total)));
        };
        let mut by_volume: HashMap<i64, (std::path::PathBuf, Vec<String>)> = HashMap::new();
        // The kept copy as cataloged (or away): the others' stored hashes
        // can stand for them. Changed, it is read against each other copy.
        let kept_as_cataloged = !job.read_all && job.kept.as_ref().is_none_or(|k| dupes::unchanged(k, &job.kept_stored));
        for o in job.others {
            let (v, root, rel, path, size) = (o.volume, o.root, o.rel, o.path, o.stored.size.max(0) as u64);
            if kept_as_cataloged && !o.read && dupes::unchanged(&path, &o.stored) {
                done += size;
                set_done += size;
                by_volume.entry(v).or_insert_with(|| (root, Vec::new())).1.push(rel);
                continue;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CatalogDir;
    use crate::scanner::{self, ScanJob};
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime};

    /// Writes new bytes into a file in place (same inode, same size) and puts
    /// its old mtime back: a change only reading can see.
    fn change_in_place(path: &Path) {
        let mtime = fs::metadata(path).unwrap().modified().unwrap();
        let mut bytes = fs::read(path).unwrap();
        bytes[500_000] ^= 1;
        fs::write(path, &bytes).unwrap();
        fs::File::options().write(true).open(path).unwrap().set_modified(mtime).unwrap();
    }

    fn touch(path: &Path) {
        let later = SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(path).unwrap().set_modified(later).unwrap();
    }

    #[test]
    fn keep_selected_reads_only_what_changed_since_the_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        fs::create_dir_all(&disk).unwrap();
        let big: Vec<u8> = (0..1_100_000u32).map(|i| (i % 251) as u8).collect();
        for n in ["keep.bin", "same.bin", "touched.bin", "edited.bin", "sneaky.bin"] {
            fs::write(disk.join(n), &big).unwrap();
        }
        let cat = CatalogDir::create(&tmp.path().join("cat")).unwrap();
        let conn = db::open(&cat.db_path()).unwrap();
        let v = db::add_volume(
            &conn,
            &db::NewVolume {
                name: "D".into(),
                fs_uuid: None,
                fs_label: None,
                fs_type: None,
                capacity: 0,
                root_rel: "/".into(),
                last_path: disk.to_string_lossy().into(),
            },
        )
        .unwrap();
        let (tx, _rx) = async_channel::unbounded();
        let job = ScanJob {
            catalog: cat.clone(),
            volume_id: v,
            root: disk.clone(),
            sub: String::new(),
            cancel: Arc::default(),
            dupes: Some(HashMap::from([(v, disk.clone())])),
        };
        scanner::run(&job, &tx).unwrap();
        let set = db::dupe_sets(&conn, None).unwrap().remove(0);
        assert_eq!(set.copies.len(), 5);

        // Since the scan: one copy touched (same bytes), one edited, one
        // edited with its mtime put back.
        touch(&disk.join("touched.bin"));
        fs::write(disk.join("edited.bin"), big.iter().map(|b| b ^ 1).collect::<Vec<u8>>()).unwrap();
        touch(&disk.join("edited.bin"));
        change_in_place(&disk.join("sneaky.bin"));

        let ids: Vec<i64> = set.copies.iter().map(|e| e.id).collect();
        let inodes = db::hashed_inodes(&conn, &ids).unwrap();
        assert_eq!(inodes.len(), 5);
        let stored = |e: &db::Entry| dupes::Stored { size: e.size, mtime: e.mtime, inode: inodes.get(&e.id).copied() };
        let make = |read_all: bool| {
            let keep = set.copies.iter().find(|e| e.path == "keep.bin").unwrap();
            SetJob {
                hash: set.hash.clone(),
                kept: Some(disk.join("keep.bin")),
                kept_stored: stored(keep),
                read_all,
                others: set
                    .copies
                    .iter()
                    .filter(|e| e.path != "keep.bin" && disk.join(&e.path).exists())
                    .map(|e| Other { volume: v, root: disk.clone(), rel: e.path.clone(), path: disk.join(&e.path), stored: stored(e), read: false })
                    .collect(),
                name: "keep.bin".into(),
            }
        };
        let run = |job: SetJob| trash_sets(&cat, vec![job], true, &|_, _, _| {}, &AtomicBool::new(false));
        let left = |n: &str| disk.join(n).exists();

        // Comparing every copy: the touched one goes, both edits stay.
        let out = run(make(true));
        assert_eq!(out.errors.len(), 2, "{:?}", out.errors);
        assert!(!left("same.bin") && !left("touched.bin"));
        assert!(left("edited.bin") && left("sneaky.bin") && left("keep.bin"));

        // By default the unchanged-looking copy is trusted without a read
        // (the cost: an edit that keeps size, mtime and inode goes too); the
        // changed one is still read and stays.
        let out = run(make(false));
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        assert!(!left("sneaky.bin") && left("edited.bin") && left("keep.bin"));

        // A kept copy changed since the scan makes every other one read: a
        // copy that still looks as cataloged but differs from it stays.
        fs::write(disk.join("same.bin"), &big).unwrap();
        scanner::run(&job, &tx).unwrap();
        let set2 = db::dupe_sets(&conn, None).unwrap().remove(0);
        let ids: Vec<i64> = set2.copies.iter().map(|e| e.id).collect();
        let inodes = db::hashed_inodes(&conn, &ids).unwrap();
        let st = |e: &db::Entry| dupes::Stored { size: e.size, mtime: e.mtime, inode: inodes.get(&e.id).copied() };
        let keep = set2.copies.iter().find(|e| e.path == "keep.bin").unwrap();
        let other = set2.copies.iter().find(|e| e.path == "same.bin").unwrap();
        let job2 = SetJob {
            hash: set2.hash.clone(),
            kept: Some(disk.join("keep.bin")),
            kept_stored: st(keep),
            read_all: false,
            others: vec![Other { volume: v, root: disk.clone(), rel: other.path.clone(), path: disk.join(&other.path), stored: st(other), read: false }],
            name: "keep.bin".into(),
        };
        fs::write(disk.join("keep.bin"), big.iter().map(|b| b ^ 2).collect::<Vec<u8>>()).unwrap();
        touch(&disk.join("keep.bin"));
        let out = run(job2);
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        assert!(left("same.bin"));
    }
}
