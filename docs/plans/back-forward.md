# Plan: Back and Forward

Status: **planned, not built.** Asked for by the owner on 2026-12-10; to be
built when the owner says so.

## Today

The header has only **Parent Folder** (`win.go-up`, Alt+Up, and Backspace in
the file view). There is no way back to where you were before, e.g. after
**Show in Folder** from a search, or after clicking another disk.

## What it adds

- **Back** and **Forward** buttons (`go-previous-symbolic`, `go-next-symbolic`)
  at the start of the content header, before Parent Folder, linked as one
  group as in Files. Disabled when there is nowhere to go.
- Long press or right click on either shows a menu of the places in that
  direction (up to 10), named "Disk › folder", to jump several steps at once.
- Keys: **Alt+Left** and **Alt+Right**, as in GNOME Files and browsers, and the
  mouse's back and forward side buttons (buttons 8 and 9).

## What counts as a step

- Every navigation records the place left behind: opening a folder, the path
  bar, Parent Folder, picking a disk in the sidebar, **Show in Folder**, and
  being moved up because a folder disappeared.
- **A search is a step.** Back from search results returns to the folder the
  search started from; Forward returns to the same search (the query and its
  scope are kept and run again, so the results are fresh).
- Back and Forward themselves do not add steps; a new navigation after going
  back clears the forward list, as in a browser.
- Reloads (folder sync, scan finished, file operations) are not steps.

## Coming back to a place

- The scroll position and the selected items of each place are remembered, so
  Back lands where you were in a long folder, with the folder you came out of
  selected.
- A place that no longer exists (folder deleted, disk removed from the catalog)
  is skipped over; a folder that is gone shows its nearest parent, as
  `load_location` already does.

## Design

- `State::history: Vec<Place>`, `State::history_pos: usize`, at most 100
  places, cleared when a catalog is opened or closed.
- `enum Place { Folder { volume_id, rel }, Search { query, scope } }`, each
  with `scroll: f64` and `selected: Vec<String>` (relative paths) saved when
  it is left.
- `navigate()` becomes the one recording entry point; `go_back()` /
  `go_forward()` move `history_pos` and call the loading code without
  recording. Search entering and leaving goes through the same path.
- Actions `win.go-back`, `win.go-forward`, enabled in `update_actions`.
- Side buttons: a `GestureClick` with button 0 on the window, reacting to
  buttons 8 and 9.

## Open question for the owner

Backspace in the file view goes to the **parent folder** today (as in older
Files). Windows Explorer uses it for **Back**. Keep it as parent, or make it
Back?

## Steps

1. History state and `Place`; `navigate`, `go_back`, `go_forward`; search as a
   step.
2. Buttons, their place menus, keys and mouse side buttons; enabled states.
3. Scroll and selection restore.
4. Docs (README keys table, ARCHITECTURE, STATUS); headless snapshots (folder → search → Show in Folder →
   Back → Back → Forward).
