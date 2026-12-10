# Plan: drag and drop

Status: **planned, not built.** Asked about by the owner on 2026-12-10; to be
built when the owner says so.

## Today

Nothing can be dragged: files move only through Cut/Copy/Paste. Rubberband
selection (dragging on empty space) works in the grid and the list.

## What it adds

Three kinds of drag, all keeping the catalog up to date as Cut/Copy/Paste does:

1. **Inside Catalogger.** Drag items onto a folder in the grid or list, onto a
   crumb of the path bar, or onto a disk in the sidebar (its top folder).
2. **Out of Catalogger** to other apps: Files, a browser's upload area, an
   editor, a chat window. The drag carries the files themselves.
3. **Into Catalogger** from Files or the desktop: dropped on the empty space of
   the folder on screen, or on a folder item, path bar crumb or disk.

### What a drop does

As in GNOME Files and file managers in general (owner, 2026-12-10):

- Same disk: **move**. Another disk: **copy**. The same for files dropped in
  from Files.
- Holding **Ctrl** copies, holding **Shift** moves, whatever the disks.
- A move across disks (Shift) is a copy followed by removing the original (as
  Cut and Paste does today); if removing fails, the copy stays and an error
  says so.
- Copies made this way are not exempt from duplicate detection: a copy to
  another disk is reported like any other duplicate (`duplicates.md`).
- The drop target is highlighted while hovering; holding over a folder for a
  moment opens it (spring-loaded folders), to drop deeper.

### What cannot be dragged or dropped

- Files on a **detached disk** cannot be dragged (there is nothing to carry);
  the drag does not start, and a toast says the disk must be attached.
- Nothing can be dropped on a detached disk, nor into search results.
- A folder dropped into itself or into one of its own folders is refused, as
  Paste does now.
- Dropping into an excluded folder works on the disk; nothing is recorded,
  since its contents are not in the catalog (as with Paste today).

## Design

- **Drag source:** a `gtk::DragSource` on each grid cell and list cell,
  offering a `gdk::FileList` of the selected items (the dragged item is added
  to the selection first, as with the right click). GTK turns that into
  `text/uri-list` for other apps, and inside the Flatpak into the file
  transfer portal, so the receiving app gets access to the files.
- **Drop targets:** `gtk::DropTarget` for `gdk::FileList` with COPY and MOVE on
  folder cells, on the views' empty space (the folder on screen), on path bar
  buttons and on sidebar rows. The action follows the disks and the modifier
  keys as above.
- **Inside Catalogger** the drop resolves to catalog items and goes through
  `ops::paste`, so a move on one disk keeps entry ids, tags and thumbnails.
- **From outside** the files are not in the catalog: a new
  `ops::paste_external(paths, dest, cut)` copies or moves them in and records
  them as new (folders scanned afterwards), with the same progress in the
  sidebar as Paste.
- **Flatpak:** with `--filesystem=host`, the portal hands over real paths for
  files the app can already see; a file it cannot see arrives as a
  `/run/user/<uid>/doc/...` path, which is copied in (a move falls back to copy
  and leaves the original where it was, with a toast).

## Steps

1. Drag source on cells; dragging out to Files and other apps.
2. Drop targets and the move/copy rule (Ctrl copies, Shift moves); drags inside Catalogger through
   `ops::paste`.
3. `ops::paste_external` and drops from outside, with tests.
4. Highlighting and spring-loaded folders.
5. Docs (README, ARCHITECTURE, STATUS); a manual check with Files, on the host and in the Flatpak (drag and
   drop cannot be driven in the headless shell, which has no pointer input).
