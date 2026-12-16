//! Drag and drop. Items are dragged out of the grid and list as files (to
//! other apps, or within Catalogger); files are dropped on folder items, on the
//! folder on screen, on path bar crumbs and on disks. Same filesystem moves,
//! another copies; Ctrl copies and Shift moves whatever the disks.

use super::browser::row_of;
use super::{App, Location, Mode};
use crate::ops;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// Where a drop target puts what is dropped, and the folder that opens when
/// a drag lingers over it.
type DestFn = dyn Fn(&Rc<App>) -> Option<(ops::Item, Option<Location>)>;

fn paths_of(list: &gdk::FileList) -> Vec<PathBuf> {
    list.files().iter().filter_map(|f| f.path()).collect()
}

impl App {
    /// A path as an item of an attached disk, when it lies on one.
    pub(super) fn item_for_path(&self, p: &Path) -> Option<ops::Item> {
        let st = self.state.borrow();
        st.volumes
            .iter()
            .filter_map(|v| {
                let root = v.root.as_ref()?;
                let rel = p.strip_prefix(root).ok()?;
                Some((root.as_os_str().len(), v.vol.id, root.clone(), rel.to_string_lossy().into_owned()))
            })
            .max_by_key(|x| x.0)
            .map(|(_, volume_id, root, rel)| ops::Item { volume_id, root, rel })
    }

    /// Move when everything comes from the destination's filesystem, copy
    /// otherwise; Ctrl and Shift choose for themselves.
    pub(super) fn drop_action(state: gdk::ModifierType, paths: &[PathBuf], dest: &ops::Item) -> gdk::DragAction {
        if state.contains(gdk::ModifierType::CONTROL_MASK) {
            return gdk::DragAction::COPY;
        }
        if state.contains(gdk::ModifierType::SHIFT_MASK) {
            return gdk::DragAction::MOVE;
        }
        let dev = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
        let dest_dev = dev(&ops::abs_path(&dest.root, &dest.rel));
        if !paths.is_empty() && paths.iter().all(|p| dev(p) == dest_dev && dest_dev.is_some()) {
            gdk::DragAction::MOVE
        } else {
            gdk::DragAction::COPY
        }
    }

    /// Lets a grid or list cell be dragged out, and receive drops when it
    /// shows a folder.
    pub(super) fn attach_dnd(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let source = gtk::DragSource::builder().actions(gdk::DragAction::COPY | gdk::DragAction::MOVE).build();
        let weak = Rc::downgrade(self);
        let wli = li.downgrade();
        source.connect_prepare(move |_, _, _| {
            let (app, li) = (weak.upgrade()?, wli.upgrade()?);
            let pos = app.item_store_pos(&li)?;
            if !app.br.selection.is_selected(pos) {
                app.br.selection.select_item(pos, true);
            }
            let mut files = Vec::new();
            let rows = app.selected_rows();
            if let Some(c) = rows.iter().find(|r| r.is_catalog()) {
                app.toast(&format!("“{}” is a Catalogger catalog and cannot be dragged", c.name));
                return None;
            }
            for r in rows {
                let vs = app.volume(r.volume_id)?;
                let Some(root) = vs.root else {
                    app.toast(&format!("Attach “{}” to drag its files", vs.vol.name));
                    return None;
                };
                files.push(gio::File::for_path(ops::abs_path(&root, &r.rel)));
            }
            let list = gdk::FileList::from_array(&files);
            Some(gdk::ContentProvider::for_value(&list.to_value()))
        });
        // GTK lets a drag start only 100 ms after the press, while the
        // view's rubberband takes the press as soon as the pointer passes
        // the drag threshold: a quick drag from an item drew a selection
        // box instead. Past the threshold the press is claimed for the drag
        // when the item can be dragged (the rubberband then stops), and the
        // drag starts on the next motion after GTK's wait.
        let start: Rc<Cell<Option<(f64, f64)>>> = Rc::default();
        let s = start.clone();
        source.connect_begin(move |g, seq| s.set(g.point(seq)));
        let weak = Rc::downgrade(self);
        let wli = li.downgrade();
        source.connect_update(move |g, seq| {
            let (Some((x0, y0)), Some((x, y)), Some(w)) = (start.get(), g.point(seq), g.widget()) else { return };
            let t = f64::from(gtk::Settings::for_display(&w.display()).gtk_dnd_drag_threshold());
            if (x - x0).abs() <= t && (y - y0).abs() <= t {
                return;
            }
            // Decided once per press.
            start.set(None);
            let draggable = || {
                let (app, li) = (weak.upgrade()?, wli.upgrade()?);
                let row = li.item().as_ref().and_then(row_of)?;
                (!row.is_catalog() && app.volume(row.volume_id)?.root.is_some()).then_some(())
            };
            if draggable().is_some() {
                g.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        let w = widget.as_ref().downgrade();
        source.connect_drag_begin(move |src, _| {
            if let Some(w) = w.upgrade() {
                src.set_icon(Some(&gtk::WidgetPaintable::new(Some(&w))), w.width() / 2, w.height() / 2);
            }
        });
        widget.add_controller(source);

        let wli = li.downgrade();
        self.attach_drop(
            widget,
            Rc::new(move |app: &Rc<App>| {
                let row = wli.upgrade()?.item().as_ref().and_then(row_of)?;
                if !row.is_dir() || app.state.borrow().mode == Mode::Search {
                    return None;
                }
                let root = app.volume(row.volume_id)?.root?;
                let loc = Location::Folder { volume_id: row.volume_id, rel: row.rel.clone() };
                Some((ops::Item { volume_id: row.volume_id, root, rel: row.rel }, Some(loc)))
            }),
        );
    }

    /// Makes `widget` take dropped files into the folder `dest` names.
    pub(super) fn attach_drop(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, dest: Rc<DestFn>) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        target.set_preload(true);
        let spring: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();

        let weak = Rc::downgrade(self);
        let d = dest.clone();
        target.connect_accept(move |_, drop| {
            drop.formats().contains_type(gdk::FileList::static_type()) && weak.upgrade().is_some_and(|app| d(&app).is_some())
        });

        let action = {
            let weak = Rc::downgrade(self);
            let d = dest.clone();
            move |t: &gtk::DropTarget| -> gdk::DragAction {
                let Some(app) = weak.upgrade() else { return gdk::DragAction::empty() };
                let Some((item, _)) = d(&app) else { return gdk::DragAction::empty() };
                let paths = t.value().and_then(|v| v.get::<gdk::FileList>().ok()).map(|l| paths_of(&l)).unwrap_or_default();
                Self::drop_action(t.current_event_state(), &paths, &item)
            }
        };
        let a = action.clone();
        target.connect_motion(move |t, _, _| a(t));
        let a = action.clone();
        let weak = Rc::downgrade(self);
        let d = dest.clone();
        let s = spring.clone();
        target.connect_enter(move |t, _, _| {
            // Lingering over a folder opens it, to drop deeper.
            if let Some(app) = weak.upgrade()
                && let Some((_, Some(loc))) = d(&app)
            {
                let weak = Rc::downgrade(&app);
                let s2 = s.clone();
                let id = glib::timeout_add_local_once(Duration::from_millis(900), move || {
                    s2.borrow_mut().take();
                    if let Some(app) = weak.upgrade() {
                        app.navigate(loc);
                    }
                });
                if let Some(old) = s.borrow_mut().replace(id) {
                    old.remove();
                }
            }
            a(t)
        });
        let s = spring.clone();
        target.connect_leave(move |_| {
            if let Some(id) = s.borrow_mut().take() {
                id.remove();
            }
        });
        let weak = Rc::downgrade(self);
        target.connect_drop(move |t, value, _, _| {
            if let Some(id) = spring.borrow_mut().take() {
                id.remove();
            }
            let (Some(app), Ok(list)) = (weak.upgrade(), value.get::<gdk::FileList>()) else { return false };
            let Some((item, _)) = dest(&app) else { return false };
            let dest_dir = ops::abs_path(&item.root, &item.rel);
            // Dropping a folder on itself does nothing.
            let paths: Vec<PathBuf> = paths_of(&list).into_iter().filter(|p| *p != dest_dir).collect();
            if paths.is_empty() {
                return false;
            }
            let cut = Self::drop_action(t.current_event_state(), &paths, &item) == gdk::DragAction::MOVE;
            app.drop_paths(paths, item, cut);
            true
        });
        widget.add_controller(target);
    }

    pub(super) fn drop_paths(self: &Rc<Self>, paths: Vec<PathBuf>, dest: ops::Item, cut: bool) {
        let mut items = Vec::new();
        let mut outside = Vec::new();
        for p in paths {
            match self.item_for_path(&p) {
                Some(i) => items.push(i),
                None => outside.push(p),
            }
        }
        self.run_paste(items, outside, dest, cut);
    }

    /// The folder on screen takes drops on its empty space.
    pub(super) fn setup_dnd(self: &Rc<Self>) {
        for scroller in [&self.br.grid_scroller, &self.br.list_scroller] {
            self.attach_drop(scroller, Rc::new(|app: &Rc<App>| app.current_target().map(|i| (i, None))));
        }
    }
}
