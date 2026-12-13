//! Folder covers: in the grid, a folder shows up to four of its pictures
//! inside its icon, from the catalog's thumbnails (so with the disk away
//! too). Read only for the folders drawn (`cover_of`, batched at idle) and
//! kept in `State::covers` until the listing changes. The folder job makes
//! the thumbnails a cover lacks when the disk is attached
//! (`thumbjob::cover_items`, on its thread).

use super::App;
use super::browser::Row;
use crate::db;
use crate::thumbjob::CoverFolder;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::rc::Rc;

/// At most this many folders of a listing get the thumbnails their cover
/// lacks made (the folder job, after the files).
const COVER_JOB_FOLDERS: usize = 200;

impl App {
    fn covers_on(&self) -> bool {
        self.state.borrow().config.folder_covers
    }

    /// The pictures (decoded so far) of a folder's cover, or `None`: not a
    /// folder with one, or not read yet (then read soon and drawn again).
    pub(super) fn cover_of(self: &Rc<Self>, row: &Row) -> Option<Vec<gdk::Texture>> {
        if !row.is_dir() || row.is_catalog() || !self.covers_on() {
            return None;
        }
        let id = row.id?;
        let cover = self.state.borrow().covers.get(&id).cloned();
        let Some(cover) = cover else {
            self.queue_cover(row);
            return None;
        };
        let pics: Vec<gdk::Texture> = cover.iter().filter_map(|&(pid, kind)| self.thumb_by_id(row.volume_id, pid, kind, id)).collect();
        (!pics.is_empty()).then_some(pics)
    }

    fn queue_cover(self: &Rc<Self>, row: &Row) {
        let Some(id) = row.id else { return };
        let first = {
            let mut st = self.state.borrow_mut();
            if st.covers_pending.iter().any(|(_, f, _)| *f == id) {
                return;
            }
            st.covers_pending.push((row.volume_id, id, row.rel.clone()));
            st.covers_pending.len() == 1
        };
        if first {
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.read_covers();
                }
            });
        }
    }

    /// Reads the covers asked for since the last time, then draws those
    /// folders again.
    fn read_covers(self: &Rc<Self>) {
        let pending = std::mem::take(&mut self.state.borrow_mut().covers_pending);
        let hidden = self.state.borrow().config.show_hidden;
        let mut found = Vec::new();
        {
            let mut st = self.state.borrow_mut();
            let Some(cat) = &st.catalog else { return };
            let read: Vec<(i64, Vec<(i64, i64)>)> = pending
                .iter()
                .map(|(v, id, rel)| (*id, db::folder_cover(&cat.conn, *v, *id, rel, hidden).unwrap_or_default()))
                .collect();
            for (id, cover) in read {
                if !cover.is_empty() {
                    found.push(id);
                }
                st.covers.insert(id, cover);
            }
        }
        for id in found {
            self.redraw_row(id);
        }
    }

    /// After thumbnails were made: covers with room for more are read again.
    pub(super) fn covers_after_thumbs(self: &Rc<Self>) {
        let short: Vec<i64> = {
            let mut st = self.state.borrow_mut();
            let ids: Vec<i64> = st.covers.iter().filter(|(_, c)| c.len() < 4).map(|(id, _)| *id).collect();
            for id in &ids {
                st.covers.remove(id);
            }
            ids
        };
        for id in short {
            self.redraw_row(id);
        }
    }

    /// Covers showing entry `ids` (a thumbnail changed) are read again.
    pub(super) fn covers_with(self: &Rc<Self>, ids: &[i64]) {
        let hit: Vec<i64> = {
            let mut st = self.state.borrow_mut();
            let hit: Vec<i64> = st
                .covers
                .iter()
                .filter(|(_, c)| c.len() < 4 || c.iter().any(|(p, _)| ids.contains(p)))
                .map(|(id, _)| *id)
                .collect();
            for id in &hit {
                st.covers.remove(id);
            }
            hit
        };
        for id in hit {
            self.redraw_row(id);
        }
    }

    /// The folders in `rows` (their disk attached) whose covers the folder
    /// job looks at, on its own thread (`thumbjob::cover_items`).
    pub(super) fn cover_folders(&self, rows: &[Row]) -> Vec<CoverFolder> {
        if !self.covers_on() {
            return Vec::new();
        }
        let st = self.state.borrow();
        rows.iter()
            .filter(|r| r.is_dir() && !r.is_catalog())
            .filter(|r| st.covers.get(&r.id.unwrap_or(0)).is_none_or(|c| c.len() < 4))
            .filter_map(|r| {
                let root = st.volumes.iter().find(|v| v.vol.id == r.volume_id)?.root.clone()?;
                Some(CoverFolder { volume_id: r.volume_id, folder_id: r.id?, rel: r.rel.clone(), root })
            })
            .take(COVER_JOB_FOLDERS)
            .collect()
    }
}

/// The pictures' box over a folder icon of `icon` px: its front, below
/// the tab.
fn front(icon: i32) -> (i32, i32) {
    ((icon as f32 * 0.80) as i32, (icon as f32 * 0.56) as i32)
}

/// Places the pictures over the front of the folder icon (centred in the
/// cell), at their own size: a picture's natural size is its texture's.
pub(super) fn place_cover(ov: &gtk::Overlay, _: &gtk::Widget) -> Option<gdk::Rectangle> {
    let icon = ov.child().and_downcast::<gtk::Image>()?.pixel_size();
    let (w, h) = front(icon);
    let top = (ov.height() - icon) / 2 + (icon as f32 * 0.32) as i32;
    Some(gdk::Rectangle::new((ov.width() - w) / 2, top, w, h))
}

/// Lays a folder's pictures over its icon at zoom level `z`: one fills the
/// front, two to four sit in a 2×2; at the smallest zoom, one.
pub(super) fn fill_cover(grid: &gtk::Grid, pics: &[gdk::Texture], z: &super::zoom::GridLevel) {
    let (w, h) = front(z.icon);
    let one = pics.len() == 1 || z.icon < 64;
    let (cw, ch) = if one { (w, h) } else { ((w - 2) / 2, (h - 2) / 2) };
    for (i, t) in pics.iter().take(if one { 1 } else { 4 }).enumerate() {
        let p = gtk::Picture::builder()
            .paintable(t)
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .width_request(cw)
            .height_request(ch)
            .css_classes(["cover-pic"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        grid.attach(&p, (i % 2) as i32, (i / 2) as i32, 1, 1);
    }
}

