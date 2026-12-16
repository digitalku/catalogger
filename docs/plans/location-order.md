# Location order by dragging

Status: **planned, not built** (asked 2026-12-16; the owner agreed to every
default below the same day, and wants it built only when they say so).

## What the owner gets

- The sidebar's locations (Archives, Areas, doc11h-vgen, …) are put in any
  order by dragging a row up or down. Today they are always by name
  (`db::volumes`, `ORDER BY name`).
- While dragging, the row follows the pointer as its picture and a line
  between rows shows where it will land; dropping it there keeps that order
  for the catalog, also after closing and reopening it.
- Without a mouse: **Move Up** and **Move Down** in the location menu (⋮),
  greyed out at the top and the bottom.
- A new location goes to the end of the list. A catalog opened for the
  first time with this keeps its name order until a row is moved.

### With the other features

- **Dropping files on a location** (copy/move into its top folder, the
  folder opening after 900 ms) stays as it is. A location being dragged is
  its own kind of drag: dropping it on a row only reorders, never copies,
  and it does not spring the location open.
- **Out of the sidebar:** a location dropped on the file view, the path bar
  or another app does nothing (the drag is local to the sidebar).
- **A disk absorbing its folders** (adding a disk whose folders are already
  locations): the disk takes the place of the first of them; the others
  leave the list.
- **Removing a location:** the rest keep their order.
- **Several windows:** a catalog is open in one window only, so there is
  nothing to keep in step.

## How it fits the code

- **Where the order lives:** `settings.json`, a new key `location_order`
  (volume ids, top first; `catalog_settings.rs`). It is how the catalog is
  shown, as the views and tabs; the database format stays (no schema step),
  and Catalogger 1.1.0 still opens the catalog (it keeps keys it does not
  know). Backups copy it with the file; a restore leaves the one in use, as
  for the other settings.
- **Reading it:** `refresh_volumes` sorts `st.volumes` by the saved order;
  ids not in it (new locations) go after, by name; ids no longer in the
  catalog are dropped at the next save. `open_disk_row` already finds a
  location by row index in `st.volumes`, so it follows.
- **Dragging** (`sidebar.rs`, beside the file drop target in
  `rebuild_sidebar`): a `gtk::DragSource` on each row whose content is a
  value of a small private type (`LocationDrag(volume_id)`, a boxed GType),
  so no other app or file drop target accepts it. Its icon is the row
  (`WidgetPaintable`, as the grid cells). One `gtk::DropTarget` for that
  type on the list: on motion it works out the gap from the row under the
  pointer (upper or lower half) and marks it with a CSS class drawing a line
  on that row's top or bottom (`.drop-above` / `.drop-below`); on drop it
  moves the id in the order, saves `settings.json` and rebuilds the
  sidebar, keeping the selection on the location that was selected.
- **Move Up / Move Down:** `win.volume-move-up` / `win.volume-move-down`
  (int target, as the other location actions), the same reorder function.
- **Long lists:** GTK does not scroll a list while dragging; with the
  sidebar taller than the window, the list scrolls when the pointer is held
  near its top or bottom edge (a short timer on the drop target's motion).
- **Tests:** a unit test for the reorder and for merging the saved order
  with the catalog's ids (new, removed, absorbed); a `test_hook` step
  `moveloc:FROM,TO` calling the same reorder, checked with a headless
  snapshot and by reopening the catalog. A real mouse drag is for the owner
  to try (headless has no pointer).

## Open questions

| Question | Agreed (the owner, 2026-12-16) |
| --- | --- |
| Keep the order in `settings.json`, or in the database (a `position` column, schema v13, which 1.1.0 can then no longer open)? | `settings.json` |
| A way back to name order ("Sort by Name")? | No; Move Up / Move Down and dragging only |
| Move Up / Move Down in the location menu, keys too? | In the menu; no keys |
| Where a new location goes | At the end |
| Dragging a location out as its folder (to Files, or onto a folder to copy the whole location)? | No; a plan of its own if wanted |
| Groups or separators between locations (disks, folders)? | No; one list |
