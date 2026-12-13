//! The grid's divider for Show Subfolder Contents. `GtkGridView` has no
//! section headers, so the grid's model (`Widgets::grid_sel`) is the store's
//! rows in two slices with divider items between them: blank tiles that
//! end the row of the folder's own items, then one whole row (the band
//! tile, whose text reaches across the grid, and blanks). Catalogger sets
//! the number of tiles per row itself, from the grid's width, to know how
//! many blanks that takes. The grid's selection mirrors the store's
//! (`selection`), which is the one the rest of the code reads.

use super::App;
use super::browser::row_of;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

/// A divider item in the grid's model.
pub const BLANK: &str = "blank";
pub const BAND: &str = "band";

/// The divider items for a band after `own` items, `cols` to a row.
pub fn divider_items(own: u32, cols: u32) -> Vec<&'static str> {
    let cols = cols.max(1);
    let spacers = (cols - own % cols) % cols;
    let mut v = vec![BLANK; spacers as usize];
    v.push(BAND);
    v.extend(std::iter::repeat_n(BLANK, cols as usize - 1));
    v
}

/// Store positions to grid positions: those from `band` on move down by
/// `k` divider items.
fn up(bs: &gtk::Bitset, band: Option<(u32, u32)>) -> gtk::Bitset {
    let Some((b, k)) = band else { return bs.copy() };
    let low = bs.copy();
    low.intersect(&gtk::Bitset::new_range(0, b));
    let high = bs.copy();
    high.subtract(&low);
    high.shift_right(k);
    low.union(&high);
    low
}

/// Grid positions to store positions, divider items left out.
fn down(bs: &gtk::Bitset, band: Option<(u32, u32)>) -> gtk::Bitset {
    let Some((b, k)) = band else { return bs.copy() };
    let low = bs.copy();
    low.intersect(&gtk::Bitset::new_range(0, b));
    let high = bs.copy();
    high.subtract(&gtk::Bitset::new_range(0, b + k));
    high.shift_left(k);
    low.union(&high);
    low
}

impl App {
    /// The store position of a grid position (none for a divider item).
    pub(super) fn grid_to_store(&self, pos: u32) -> Option<u32> {
        match self.state.borrow().grid_band {
            Some((b, k)) if pos >= b => (pos >= b + k).then(|| pos - k),
            _ => Some(pos),
        }
    }

    pub(super) fn store_to_grid(&self, pos: u32) -> u32 {
        match self.state.borrow().grid_band {
            Some((b, k)) if pos >= b => pos + k,
            _ => pos,
        }
    }

    /// The store position of the row a cell of either view shows.
    pub(super) fn item_store_pos(&self, li: &gtk::ListItem) -> Option<u32> {
        let row = li.item().as_ref().and_then(row_of)?;
        if let Some(id) = row.id
            && let Some(&p) = self.state.borrow().positions.get(&id)
        {
            return Some(p);
        }
        let p = li.position();
        (p != gtk::INVALID_LIST_POSITION).then_some(p)
    }

    /// Puts the divider where the band row is now (or takes it away), for
    /// the columns set. `refresh` draws the band's text again.
    pub(super) fn update_grid_divider(&self, refresh: bool) {
        let (band, cols, old) = {
            let st = self.state.borrow();
            let n = self.br.store.n_items();
            let band = st.band_id.and_then(|id| st.positions.get(&id).copied()).filter(|&b| b < n);
            (band, st.grid_cols, st.grid_band)
        };
        let cols = if cols == 0 { self.estimate_grid_columns() } else { cols };
        let items = band.map(|b| divider_items(b, cols)).unwrap_or_default();
        let now = band.map(|b| (b, items.len() as u32));
        if now == old && !refresh {
            return;
        }
        self.state.borrow_mut().syncing_selection = true;
        match band {
            Some(b) => {
                if self.br.grid_own.size() != b {
                    self.br.grid_own.set_size(b);
                }
                let objs: Vec<gtk::StringObject> = items.iter().map(|s| gtk::StringObject::new(s)).collect();
                self.br.grid_divider.splice(0, self.br.grid_divider.n_items(), &objs);
                if self.br.grid_below.offset() != b || self.br.grid_below.size() == 0 {
                    self.br.grid_below.set_size(0);
                    self.br.grid_below.set_offset(b);
                    self.br.grid_below.set_size(u32::MAX - b);
                }
                self.br.grid.set_max_columns(cols);
                self.br.grid.set_min_columns(cols);
            }
            None => {
                self.br.grid_own.set_size(u32::MAX);
                self.br.grid_divider.remove_all();
                self.br.grid_below.set_size(0);
                self.br.grid_below.set_offset(0);
                self.br.grid.set_min_columns(1);
                self.br.grid.set_max_columns(30);
            }
        }
        {
            let mut st = self.state.borrow_mut();
            st.grid_band = now;
            st.syncing_selection = false;
        }
        self.selection_to_grid();
    }

    /// Makes the grid's selection the store's.
    pub(super) fn selection_to_grid(&self) {
        let band = {
            let mut st = self.state.borrow_mut();
            if st.syncing_selection {
                return;
            }
            st.syncing_selection = true;
            st.grid_band
        };
        let mapped = up(&self.br.selection.selection(), band);
        self.br.grid_sel.set_selection(&mapped, &gtk::Bitset::new_range(0, self.br.grid_sel.n_items()));
        self.state.borrow_mut().syncing_selection = false;
    }

    /// Makes the store's selection the grid's (a click, the rubber band),
    /// and drops any divider item from the grid's.
    pub(super) fn selection_from_grid(&self) {
        let band = {
            let mut st = self.state.borrow_mut();
            if st.syncing_selection {
                return;
            }
            st.syncing_selection = true;
            st.grid_band
        };
        let mapped = down(&self.br.grid_sel.selection(), band);
        self.br.selection.set_selection(&mapped, &gtk::Bitset::new_range(0, self.br.store.n_items()));
        self.br.grid_sel.set_selection(&up(&mapped, band), &gtk::Bitset::new_range(0, self.br.grid_sel.n_items()));
        self.state.borrow_mut().syncing_selection = false;
    }

    /// Sets the tiles per row from the grid's width, as GTK would count them
    /// (the width over the narrowest a cell can be).
    pub(super) fn fit_grid_columns(&self) {
        let width = self.br.grid_scroller.width();
        let Some(cell) = self.grid_cell_width() else { return };
        if width <= 0 {
            return;
        }
        let cols = (width / cell).clamp(1, 30) as u32;
        if cols != self.state.borrow().grid_cols {
            self.state.borrow_mut().grid_cols = cols;
            self.update_grid_divider(false);
        }
    }

    /// After the grid's cells are built again (another view, zoom).
    pub(super) fn refit_grid_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.fit_grid_columns();
            }
        });
    }

    /// The narrowest a cell of the grid on screen can be (none before any is built).
    fn grid_cell_width(&self) -> Option<i32> {
        let mut widest = 0;
        let mut c = self.br.grid.first_child();
        while let Some(w) = c {
            if w.is_visible() {
                widest = widest.max(w.measure(gtk::Orientation::Horizontal, -1).0);
            }
            c = w.next_sibling();
        }
        (widest > 0).then_some(widest)
    }

    /// Before any cell is built: from the zoom's tile width.
    fn estimate_grid_columns(&self) -> u32 {
        let z = self.grid_level();
        let width = self.br.grid_scroller.width().max(self.window.default_width() / 2);
        (width / (z.width + 24)).clamp(1, 30) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divider_fills_rows() {
        for cols in 1..=7u32 {
            for own in 0..=15u32 {
                let items = divider_items(own, cols);
                // The band starts a row, and the subfolder files start the next.
                let band = own + items.iter().position(|s| *s == BAND).unwrap() as u32;
                assert_eq!(band % cols, 0, "own {own} cols {cols}");
                assert_eq!((own + items.len() as u32) % cols, 0, "own {own} cols {cols}");
                assert!(items.len() as u32 >= cols && (items.len() as u32) < 2 * cols);
            }
        }
    }

    #[test]
    fn positions_map_both_ways() {
        gtk::init().ok();
        let band = Some((5, 3));
        let s = gtk::Bitset::new_empty();
        for p in [0, 4, 5, 9] {
            s.add(p);
        }
        let g = up(&s, band);
        let got: Vec<u32> = (0..20).filter(|&i| g.contains(i)).collect();
        assert_eq!(got, vec![0, 4, 8, 12]);
        // Divider items selected in the grid do not reach the store.
        g.add(5);
        g.add(7);
        let back = down(&g, band);
        let got: Vec<u32> = (0..20).filter(|&i| back.contains(i)).collect();
        assert_eq!(got, vec![0, 4, 5, 9]);
        assert_eq!(down(&s, None).size(), 4);
    }
}
