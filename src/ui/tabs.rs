//! Tabs. One file view serves every tab: each `AdwTabView` page holds an
//! empty box, and the browser's `body` moves into the selected one. A tab is
//! its Back/Forward history (places with scroll, selection, Show Subfolder Contents and
//! filter); the tab on screen keeps it in `State::history`, the others in
//! `State::tabs`. Switching saves the one and shows the other's place.

use super::{App, Location, Place, PlaceKind};
use crate::config::{SavedTab, SavedTabs};
use crate::filetype::TypeFilter;
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::rc::Rc;

/// How many closed tabs Ctrl+Shift+T can bring back.
const CLOSED_KEPT: usize = 10;

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: u64,
    pub history: Vec<Place>,
    pub history_pos: usize,
}

fn tab_id(page: &adw::TabPage) -> Option<u64> {
    page.child().widget_name().strip_prefix("tab-")?.parse().ok()
}

impl App {
    pub(super) fn setup_tabs(self: &Rc<Self>) {
        let tv = &self.br.tab_view;
        // The first tab, holding the file view.
        let id = self.state.borrow().next_tab;
        {
            let mut st = self.state.borrow_mut();
            st.next_tab += 1;
            st.tab = id;
            st.tabs.push(Tab { id, history: Vec::new(), history_pos: 0 });
        }
        let child = self.tab_child(id);
        child.append(&self.br.body);
        tv.append(&child);

        let weak = Rc::downgrade(self);
        tv.connect_selected_page_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.tab_selected();
            }
        });
        let weak = Rc::downgrade(self);
        tv.connect_close_page(move |_, page| {
            if let Some(app) = weak.upgrade() {
                app.close_tab_page(page);
            }
            glib::Propagation::Stop
        });
        // A tab is not torn off into a window of its own.
        tv.connect_create_window(|_| None);
        let weak = Rc::downgrade(self);
        tv.connect_page_reordered(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                app.update_actions();
            }
        });

        // Files dropped on a tab go into its folder; holding a drag over a
        // tab selects it (the tab bar does that by itself).
        let bar = &self.br.tab_bar;
        bar.setup_extra_drop_target(gdk::DragAction::COPY | gdk::DragAction::MOVE, &[gdk::FileList::static_type()]);
        bar.set_extra_drag_preload(true);
        let weak = Rc::downgrade(self);
        bar.connect_extra_drag_value(move |bar, page, value| {
            let Some(app) = weak.upgrade() else { return gdk::DragAction::empty() };
            let Some(dest) = tab_id(page).and_then(|id| app.tab_dest(id)) else { return gdk::DragAction::empty() };
            let paths = value.and_then(|v| v.get::<gdk::FileList>().ok()).map(|l| l.files().iter().filter_map(|f| f.path()).collect::<Vec<_>>()).unwrap_or_default();
            Self::drop_action(modifiers(bar), &paths, &dest)
        });
        let weak = Rc::downgrade(self);
        bar.connect_extra_drag_drop(move |bar, page, value| {
            let (Some(app), Ok(list)) = (weak.upgrade(), value.get::<gdk::FileList>()) else { return false };
            let Some(dest) = tab_id(page).and_then(|id| app.tab_dest(id)) else { return false };
            let dest_dir = ops::abs_path(&dest.root, &dest.rel);
            let paths: Vec<std::path::PathBuf> = list.files().iter().filter_map(|f| f.path()).filter(|p| *p != dest_dir).collect();
            if paths.is_empty() {
                return false;
            }
            let cut = Self::drop_action(modifiers(bar), &paths, &dest) == gdk::DragAction::MOVE;
            app.drop_paths(paths, dest, cut);
            true
        });
    }

    fn tab_child(&self, id: u64) -> gtk::Box {
        let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        b.set_widget_name(&format!("tab-{id}"));
        b
    }

    fn page_of(&self, id: u64) -> Option<adw::TabPage> {
        let tv = &self.br.tab_view;
        (0..tv.n_pages()).map(|i| tv.nth_page(i)).find(|p| tab_id(p) == Some(id))
    }

    /// The place a tab shows now.
    fn tab_place(&self, id: u64) -> Option<Place> {
        let st = self.state.borrow();
        if id == st.tab {
            return st.history.get(st.history_pos).cloned();
        }
        let t = st.tabs.iter().find(|t| t.id == id)?;
        t.history.get(t.history_pos).cloned()
    }

    /// Where files dropped on a tab go: its folder, on an attached disk.
    fn tab_dest(&self, id: u64) -> Option<ops::Item> {
        let PlaceKind::Folder(Location::Folder { volume_id, rel }) = self.tab_place(id)?.kind else { return None };
        let root = self.volume(volume_id)?.root?;
        Some(ops::Item { volume_id, root, rel })
    }

    /// The tab on screen's history goes to its `Tab`; `id`'s comes out.
    fn swap_history(&self, id: u64) {
        let mut st = self.state.borrow_mut();
        let (history, pos, cur) = (std::mem::take(&mut st.history), st.history_pos, st.tab);
        if let Some(t) = st.tabs.iter_mut().find(|t| t.id == cur) {
            t.history = history;
            t.history_pos = pos;
        }
        if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
            let (h, p) = (std::mem::take(&mut t.history), t.history_pos);
            st.history = h;
            st.history_pos = p;
        }
        st.tab = id;
    }

    fn move_body_to(&self, page: &adw::TabPage) {
        let body = &self.br.body;
        let Ok(target) = page.child().downcast::<gtk::Box>() else { return };
        if let Some(parent) = body.parent().and_downcast::<gtk::Box>() {
            if parent == target {
                return;
            }
            parent.remove(body);
        }
        target.append(body);
    }

    fn tab_selected(self: &Rc<Self>) {
        if self.state.borrow().tabs_resetting {
            return;
        }
        let Some(page) = self.br.tab_view.selected_page() else { return };
        let Some(id) = tab_id(&page) else { return };
        self.move_body_to(&page);
        if id == self.state.borrow().tab {
            return;
        }
        self.save_place_view();
        self.swap_history(id);
        let pos = self.state.borrow().history_pos;
        if self.state.borrow().history.is_empty() {
            let first = self.state.borrow().volumes.first().map(|v| v.vol.id);
            self.navigate(first.map_or(Location::Nothing, |v| Location::Folder { volume_id: v, rel: String::new() }));
        } else {
            self.show_history(pos);
        }
        self.update_actions();
    }

    /// Adds a tab showing `history`; `select` brings it to the front, else
    /// it opens beside the current tab.
    pub(super) fn add_tab(self: &Rc<Self>, history: Vec<Place>, history_pos: usize, select: bool) -> adw::TabPage {
        let id = {
            let mut st = self.state.borrow_mut();
            let id = st.next_tab;
            st.next_tab += 1;
            st.tabs.push(Tab { id, history, history_pos });
            id
        };
        let tv = &self.br.tab_view;
        let child = self.tab_child(id);
        let page = match tv.selected_page() {
            Some(cur) => {
                let p = tv.add_page(&child, None);
                tv.reorder_page(&p, tv.page_position(&cur) + 1);
                p
            }
            None => tv.append(&child),
        };
        self.refresh_tab_titles();
        if select {
            tv.set_selected_page(&page);
        }
        self.update_actions();
        page
    }

    /// A new tab showing what the current one shows (Ctrl+T).
    pub fn new_tab(self: &Rc<Self>) {
        self.save_place_view();
        let place = {
            let st = self.state.borrow();
            st.history.get(st.history_pos).cloned()
        };
        let Some(place) = place else { return };
        self.add_tab(vec![place], 0, true);
    }

    /// Opens a folder in a new tab beside this one, leaving this one in front.
    pub fn open_in_new_tab(self: &Rc<Self>, loc: Location) {
        if self.state.borrow().catalog.is_none() {
            return;
        }
        let (subfolders, filter, min_stars) = {
            let st = self.state.borrow();
            (st.subfolders, st.filter.clone(), st.min_stars)
        };
        self.add_tab(vec![Place { kind: PlaceKind::Folder(loc), subfolders, filter, min_stars, scroll: 0.0, selected: Vec::new() }], 0, false);
    }

    pub fn close_current_tab(&self) {
        if let Some(p) = self.br.tab_view.selected_page() {
            self.br.tab_view.close_page(&p);
        }
    }

    fn close_tab_page(&self, page: &adw::TabPage) {
        let tv = &self.br.tab_view;
        if self.state.borrow().tabs_resetting {
            tv.close_page_finish(page, true);
            return;
        }
        // The last tab stays.
        if tv.n_pages() <= 1 {
            tv.close_page_finish(page, false);
            return;
        }
        let Some(id) = tab_id(page) else {
            tv.close_page_finish(page, true);
            return;
        };
        if id == self.state.borrow().tab {
            self.save_place_view();
            // The file view is not closed with the page.
            if let Some(parent) = self.br.body.parent().and_downcast::<gtk::Box>() {
                parent.remove(&self.br.body);
            }
        }
        {
            let mut st = self.state.borrow_mut();
            let closed = if id == st.tab {
                Some(Tab { id, history: st.history.clone(), history_pos: st.history_pos })
            } else {
                st.tabs.iter().find(|t| t.id == id).cloned()
            };
            st.tabs.retain(|t| t.id != id);
            if let Some(t) = closed.filter(|t| !t.history.is_empty()) {
                st.closed_tabs.push(t);
                if st.closed_tabs.len() > CLOSED_KEPT {
                    st.closed_tabs.remove(0);
                }
            }
        }
        tv.close_page_finish(page, true);
        self.update_actions();
    }

    /// Brings back the tab closed last (Ctrl+Shift+T).
    pub fn reopen_tab(self: &Rc<Self>) {
        let Some(t) = self.state.borrow_mut().closed_tabs.pop() else { return };
        self.add_tab(t.history, t.history_pos, true);
    }

    pub fn select_tab(&self, n: i32) {
        let tv = &self.br.tab_view;
        if (0..tv.n_pages()).contains(&n) {
            tv.set_selected_page(&tv.nth_page(n));
        }
    }

    /// Titles, tooltips and icons of every tab, from where each one is.
    pub fn refresh_tab_titles(&self) {
        let tv = &self.br.tab_view;
        for i in 0..tv.n_pages() {
            let page = tv.nth_page(i);
            let Some(place) = tab_id(&page).and_then(|id| self.tab_place(id)) else { continue };
            let (title, tip, icon) = self.place_label(&place);
            page.set_title(&title);
            page.set_tooltip(&glib::markup_escape_text(&tip));
            page.set_icon(Some(&gio::ThemedIcon::new(icon)));
        }
    }

    fn place_label(&self, place: &Place) -> (String, String, &'static str) {
        let mut out = match &place.kind {
            PlaceKind::Folder(Location::Folder { volume_id, rel }) => {
                let vname = self.volume(*volume_id).map(|v| v.vol.name).unwrap_or_else(|| "Removed location".into());
                let title = rel.rsplit('/').next().filter(|s| !s.is_empty()).map_or(vname.clone(), str::to_string);
                let tip = if rel.is_empty() { vname } else { format!("{vname} › {}", rel.replace('/', " › ")) };
                let icon = match self.volume(*volume_id) {
                    Some(v) if rel.is_empty() => super::sidebar::location_icon(&v.vol),
                    None if rel.is_empty() => "drive-harddisk-symbolic",
                    _ => "folder-symbolic",
                };
                (title, tip, icon)
            }
            PlaceKind::Folder(Location::Nothing) => ("No Location".into(), "No location".into(), "drive-harddisk-symbolic"),
            PlaceKind::Search { query, .. } => (format!("Search “{query}”"), format!("Search “{query}”"), "system-search-symbolic"),
            PlaceKind::Tags { .. } => ("Tags".into(), "Tags".into(), "catalogger-tag-symbolic"),
            PlaceKind::Dupes { .. } => ("Identical Files".into(), "Identical Files".into(), "edit-copy-symbolic"),
        };
        let mut notes = Vec::new();
        if place.subfolders && matches!(place.kind, PlaceKind::Folder(_)) {
            notes.push("with subfolder contents".to_string());
        }
        if !place.filter.is_all() {
            notes.push(place.filter.label());
        }
        if place.min_stars > 0 {
            notes.push(super::ratings::and_up(place.min_stars));
        }
        if !notes.is_empty() {
            out.1 = format!("{} ({})", out.1, notes.join(", "));
        }
        out
    }

    /// Closes every tab but the one with the file view, forgetting them.
    pub fn reset_tabs(&self) {
        let tv = &self.br.tab_view;
        let cur = self.state.borrow().tab;
        self.state.borrow_mut().tabs_resetting = true;
        if let Some(keep) = self.page_of(cur) {
            tv.set_selected_page(&keep);
            tv.close_other_pages(&keep);
        }
        let mut st = self.state.borrow_mut();
        st.tabs_resetting = false;
        st.tabs.retain(|t| t.id == cur);
        st.closed_tabs.clear();
    }

    /// Remembers the open tabs of the catalog (on this machine). With
    /// `write`, the settings file is written now.
    pub fn save_tabs(&self, write: bool) {
        self.save_place_view();
        let tv = &self.br.tab_view;
        let mut saved = SavedTabs::default();
        for i in 0..tv.n_pages() {
            let page = tv.nth_page(i);
            let Some(place) = tab_id(&page).and_then(|id| self.tab_place(id)) else { continue };
            let mut t = SavedTab { subfolders: place.subfolders, filter: place.filter.id(), rating: place.min_stars, ..Default::default() };
            match place.kind {
                PlaceKind::Folder(Location::Folder { volume_id, rel }) => {
                    t.volume_id = Some(volume_id);
                    t.rel = rel;
                }
                PlaceKind::Folder(Location::Nothing) => continue,
                PlaceKind::Dupes { at, .. } => {
                    t.dupes = true;
                    if let Location::Folder { volume_id, rel } = at {
                        t.volume_id = Some(volume_id);
                        t.rel = rel;
                    }
                }
                PlaceKind::Tags { at } => {
                    t.tags = true;
                    if let Location::Folder { volume_id, rel } = at {
                        t.volume_id = Some(volume_id);
                        t.rel = rel;
                    }
                }
                PlaceKind::Search { query, scope, at } => {
                    t.search = query;
                    t.scope = scope;
                    if let Location::Folder { volume_id, rel } = at {
                        t.volume_id = Some(volume_id);
                        t.rel = rel;
                    }
                }
            }
            if Some(&page) == tv.selected_page().as_ref() {
                saved.selected = saved.tabs.len();
            }
            saved.tabs.push(t);
        }
        let mut st = self.state.borrow_mut();
        let Some(key) = st.catalog.as_ref().map(|c| c.dir.root.to_string_lossy().into_owned()) else { return };
        st.config.tabs.insert(key, saved);
        if write {
            st.config.save();
        }
    }

    /// Opens the tabs left open in this catalog last time; false if none.
    pub fn restore_tabs(self: &Rc<Self>) -> bool {
        let saved = {
            let st = self.state.borrow();
            let Some(key) = st.catalog.as_ref().map(|c| c.dir.root.to_string_lossy().into_owned()) else { return false };
            st.config.tabs.get(&key).cloned().unwrap_or_default()
        };
        let places: Vec<(usize, Place)> = saved
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                // Where it was: a folder of a disk still in the catalog.
                let at = t.volume_id.filter(|v| self.volume(*v).is_some()).map(|v| Location::Folder { volume_id: v, rel: t.rel.clone() });
                let kind = if t.dupes {
                    PlaceKind::Dupes { hash: None, at: at.unwrap_or(Location::Nothing) }
                } else if t.tags {
                    PlaceKind::Tags { at: at.unwrap_or(Location::Nothing) }
                } else if !t.search.trim().is_empty() {
                    PlaceKind::Search { query: t.search.clone(), scope: t.scope, at: at.unwrap_or(Location::Nothing) }
                } else {
                    PlaceKind::Folder(at?)
                };
                Some((i, Place { kind, subfolders: t.subfolders, filter: TypeFilter::from_id(&t.filter), min_stars: t.rating.min(5), scroll: 0.0, selected: Vec::new() }))
            })
            .collect();
        let Some(((_, first), rest)) = places.split_first() else { return false };
        {
            let mut st = self.state.borrow_mut();
            st.history = vec![first.clone()];
            st.history_pos = 0;
        }
        self.show_history(0);
        let mut select = None;
        for (i, p) in rest {
            // Appended in order: each new tab goes after the one in front.
            let page = self.add_tab(vec![p.clone()], 0, false);
            self.br.tab_view.reorder_page(&page, self.br.tab_view.n_pages() - 1);
            if *i == saved.selected {
                select = Some(page);
            }
        }
        if let Some(p) = select {
            self.br.tab_view.set_selected_page(&p);
        }
        self.refresh_tab_titles();
        true
    }

    /// Tabs of a disk removed from the catalog close (one tab always stays).
    pub fn forget_volume_in_tabs(&self, volume_id: i64) {
        let tv = &self.br.tab_view;
        let cur = self.state.borrow().tab;
        let pages: Vec<adw::TabPage> = (0..tv.n_pages()).map(|i| tv.nth_page(i)).collect();
        for page in pages {
            let Some(id) = tab_id(&page).filter(|id| *id != cur) else { continue };
            let on_disk = matches!(self.tab_place(id).map(|p| p.kind), Some(PlaceKind::Folder(Location::Folder { volume_id: v, .. })) if v == volume_id);
            if on_disk && tv.n_pages() > 1 {
                tv.close_page(&page);
            }
        }
        self.state.borrow_mut().closed_tabs.retain(|t| {
            !matches!(t.history.get(t.history_pos).map(|p| &p.kind), Some(PlaceKind::Folder(Location::Folder { volume_id: v, .. })) if *v == volume_id)
        });
    }

    /// A disk folded into another as its folder `prefix`: every place of
    /// every tab follows.
    pub fn remap_volume_in_tabs(&self, old: i64, new: i64, prefix: &str) {
        let fix = |p: &mut Place| {
            if let PlaceKind::Folder(Location::Folder { volume_id, rel }) = &mut p.kind
                && *volume_id == old
            {
                *volume_id = new;
                *rel = ops::join_rel(prefix, rel);
            }
        };
        let mut guard = self.state.borrow_mut();
        let st = &mut *guard;
        st.history.iter_mut().for_each(fix);
        for t in st.tabs.iter_mut().chain(st.closed_tabs.iter_mut()) {
            t.history.iter_mut().for_each(fix);
        }
    }

    /// The selected folders, each in a tab of its own.
    pub fn open_selected_in_tabs(self: &Rc<Self>) {
        for r in self.selected_rows().into_iter().filter(|r| r.is_dir()) {
            self.open_in_new_tab(Location::Folder { volume_id: r.volume_id, rel: r.rel });
        }
    }
}

/// The modifier keys held now (during a drag over the tab bar).
fn modifiers(w: &impl IsA<gtk::Widget>) -> gdk::ModifierType {
    w.display().default_seat().and_then(|s| s.keyboard()).map(|k| k.modifier_state()).unwrap_or_else(gdk::ModifierType::empty)
}
