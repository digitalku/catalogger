# Undo and Redo of file operations (Ctrl+Z)

Status: **planned, not built** (asked 2026-12-16; the owner agreed to the
answers below the same day, with 5 steps instead of 10, and wants it built
only when they say so).

## What the owner gets

- **Ctrl+Z** undoes the last file operation done in Catalogger, as in Files:
  a move by mistake goes back, items moved to the Trash come back from it.
  **Ctrl+Shift+Z** does it again (Redo).
- Today only Move to Trash can be undone, and only with the toast's Undo
  button for 8 seconds (`toast_undo_trash`). With this, the toast's Undo is
  the same as Ctrl+Z, and Ctrl+Z still works after the toast has gone.
- The folder's right-click menu (on the background) starts with **Undo …**
  and **Redo …** naming what they do ("Undo Move to Trash", "Undo Rename",
  "Redo Move"); greyed out when there is nothing.
- After an undo, a toast says what came back ("3 items moved back to
  Projects"); the view goes to where the items are now and selects them,
  when that folder is the one on screen.

### What can be undone

| Operation | Undo | Redo |
| --- | --- | --- |
| Move to Trash | Put back from the Trash (`ops::untrash`, as the toast does now) | Move to the Trash again |
| Move (Cut and Paste, dragging, across locations too) | Move back to where each item was, under its old name | Move again |
| Copy (Copy and Paste, dragging with Ctrl or across disks, files dropped or pasted from other apps) | The copies go to the Trash | Copy again |
| Rename | The old name back | The new name again |
| New Folder, New File | It goes to the Trash | Made again |
| Delete Permanently | Cannot be undone (it says so before) | — |
| Merging folders, and Replace on a name clash | Cannot be undone: replaced files are overwritten | — |

An operation that cannot be undone clears the history, as in Files, so
Ctrl+Z never skips over it to an older step.

The catalog follows as with any operation: tags, notes, ratings and sources
go back with the items (moves keep them; items back from the Trash get
them from what was parked, as now).

### When things changed since

- Each item's place after the operation is kept with its device and inode;
  undo only touches an item still there and still the same. An item moved,
  renamed or deleted since (in Catalogger or outside) is left alone, and
  the toast or an error dialog says which ("report.pdf: not where it was
  moved to; left alone"). The rest are undone.
- An item whose old place is taken stays where it is (an error), never
  overwrites.
- A location not attached: "Attach Archives to undo this"; the step stays
  in the history for later.
- An operation stopped with Stop: what was done is undone.

### What is not in it

- Tags, notes, ratings, sources, thumbnails, excludes: they keep their own
  toast Undo, outside Ctrl+Z.
- Operations done in Files or other apps.
- Several windows: each window (its catalog) has its own history.

## How it fits the code

- New `ui/undo.rs`: `enum Step { Trash, Move, Copy, Rename, Create }`,
  each with what it needs to go back and forth (volume ids, rels before and
  after, the trash stamp, device and inode after), and a label for the menu.
  `State` gets `undo: Vec<Step>` and `redo: Vec<Step>`; the history is
  emptied when the catalog closes or a location is removed or absorbed (its
  steps only).
- The operations say what they did: `ops::Outcome` gets `done: Vec<Done>`
  (from, to, kind; the final name after a clash's "(2)"), filled by
  `paste`, `paste_external`, `trash_with`, `rename`, `create_folder`,
  `create_file`. The UI turns it into a `Step` when the operation ends.
- Undo and redo run through the operations box and its queue
  (`run_op_boxed`, `queue_if_busy`) with the same `ops` functions as the
  operation itself (moves back by `paste` per old parent folder, names via
  `rename`), so the catalog keeps in step the same way.
- Actions `win.undo`, `win.redo`; keys in the file view's own shortcut
  controller (with Ctrl+C, Ctrl+V), so a text field with the focus (search,
  rename, note) keeps its own Ctrl+Z.
- Tests: unit tests in `ops` on temp folders for each operation and its
  undo and redo, including an item changed since and a place taken;
  `test_hook` steps `undo` and `redo`, checked headless after paste, rename
  and trash steps.

## Open questions

| Question | Agreed (the owner, 2026-12-16) |
| --- | --- |
| How many steps back? | 5 (Files keeps only the last one) |
| Redo (Ctrl+Shift+Z) too? | Yes, as Files |
| Undo of a copy: the copies to the Trash or deleted? | To the Trash |
| Ask before undoing a big operation (e.g. 1,000 files moved back)? | No; it runs in the operations box and can be stopped |
| Tags, notes and ratings in the same Ctrl+Z history? | No; their toast Undo stays |
| Keep the history after closing the catalog or the app? | No |
| Undo / Redo also in the main menu (☰)? | No; folder right-click menu and keys |
