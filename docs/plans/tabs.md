# Tabs

Status: **planned, not built** (asked 2026-12-10).

## What the owner gets

- Several places open at once in one window, as in Files (Nautilus): each tab
  is a folder or a search, with its own Back/Forward history.
- `AdwTabBar` above the file view, shown only when there are two or more tabs
  (`autohide`). Tabs can be reordered by dragging; a tab is not torn off into
  a new window.
- Tab title: the folder name (the disk name at its root) or `Search “text”`;
  tooltip: `Disk › path`; icon: the disk's icon, or a search icon. A tab on a
  detached disk keeps its title and shows the offline page when selected.

### Opening and closing

| What | How |
| --- | --- |
| New tab | Ctrl+T, or the `+` button on the tab bar: a copy of the current place |
| Open in a new tab | Middle click on a folder (grid, list), a disk in the sidebar or a path bar crumb; "Open in New Tab" in the item menu (folders) and the disk menu; Ctrl+Enter on a selected folder |
| Close tab | Ctrl+W, the tab's close button, middle click on the tab |
| Switch | Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+PgDn / Ctrl+PgUp, Alt+1…9 |
| Move | Ctrl+Shift+PgDn / Ctrl+Shift+PgUp |
| Reopen a closed tab | Ctrl+Shift+T (the last 10 closed, this run only) |

The last tab cannot be closed: Ctrl+W does nothing when it is alone.

### With the other features

- **Drag and drop:** holding a drag over a tab selects it (built into
  `AdwTabBar`); dropping on a tab drops into its folder
  (`setup_extra_drop_target`, the same move/copy rule as other drops). Not for
  a search tab.
- **Thumbnails:** only the selected tab's folder gets them; switching tabs
  stops that job and starts one for the new tab (as moving to another folder
  does now).
- **File operations:** they refresh the tab on screen; other tabs read the
  catalog again when they are selected, so they are never stale.
- **A disk removed from the catalog:** its tabs go to the disk list (or close,
  when another tab is open). **A disk absorbing another** (overlapping disks):
  tabs on the old disk move to the folder inside the new one.
- **Closing the catalog** closes every tab; opening one starts with one tab.

## How it fits the code

- New `Tab` struct: `id`, `history: Vec<Place>`, `history_pos`, plus the
  search text and scope when it is a search. `State` gets `tabs: Vec<Tab>` and
  `tab: usize`; `history`/`history_pos` move into `Tab` (the current place is
  always the tab's `history[history_pos]`, already saved with scroll and
  selection by `save_place_view`).
- One file view for all tabs, not one per tab: `AdwTabView` pages hold empty
  boxes, and on `selected-page` changes the browser widget is moved into the
  selected page's box, the old tab's place is saved (`save_place_view`), and
  the new tab's place is shown with `go_history_to(tab.history_pos)` (which
  already restores scroll and selection). Memory stays as now however many
  tabs are open.
- `navigate`, `go_history*`, `history_menu` work on the current tab; the
  sidebar selection, path bar and search bar follow the selected tab.
- `apply_outcome`, scans finishing and mount changes refresh only the tab on
  screen (as now); a tab's title is updated when its place changes.
- New actions: `win.new-tab`, `win.close-tab`, `win.open-in-new-tab`,
  `win.reopen-tab`, `win.tab-n` (int). `test_hook` steps: `tab:new`, `tab:N`,
  `tab:close`, `tab:open:REL`.

## Open questions

| Question | Default if not answered |
| --- | --- |
| Remember the open tabs for next time? | Yes, per catalog, in `settings.json` on this machine (a catalog holds nothing about windows) |
| Where a new tab (Ctrl+T) opens | A copy of the current place |
| Ctrl+Enter for "Open in New Tab" (it was a candidate for Open With) | Yes, Open in New Tab |
| Closing the last tab | Not possible (Files closes the window) |

## Tests

- Headless: open three tabs on different folders and a search, switch between
  them (path bar, rows, selection and scroll come back), Back/Forward stays
  per tab, close and reopen a tab, drop onto a tab's folder, remove a disk that
  a tab shows.
- Unit-level: none new (no catalog change).
