# Architecture

Rust 2024, GTK 4 (gtk4-rs 0.11, `v4_14`), libadwaita 0.9 (`v1_7`), rusqlite
(bundled SQLite, FTS5), `image`, `rayon`, `globset`, `async-channel`. One
binary, no build script, no GObject subclasses, no `.ui` files.

## Modules

| File | Role | Depends on GTK? |
| --- | --- | --- |
| `catalog.rs` | `CatalogDir`: paths inside a catalog folder; thumbnail files (write, remove) | no |
| `db.rs` | Schema + migrations, all SQL: volumes, excludes, entries, search, subtree ops | no |
| `exclude.rs` | `Excluder` (glob patterns), `validate` | no |
| `thumbs.rs` | `kind_for(name)`, `make(path, kind)`: `image` for pictures, `ffmpeg` CLI for video/HEIC/AVIF | no |
| `mounts.rs` | mountinfo parsing, `Probe` (UUID/label via `/dev/disk/by-*` or UDisks2 D-Bus), `identify`, `locate` | gio only |
| `scanner.rs` | `ScanJob` on its own thread: walk + upsert, then the thumbnail phase | no |
| `ops.rs` | File ops that update disk and catalog together; `sync_folder` | gio (trash) |
| `config.rs` | Per-machine settings JSON (recent catalogs, view, window size) | glib dir |
| `ui/mod.rs` | `App`, `State`, `run()`, open/create/close catalog | yes |
| `ui/welcome.rs` | Catalog chooser page | yes |
| `ui/sidebar.rs` | Disk list, scan progress box, `refresh_volumes` | yes |
| `ui/browser.rs` | `Row`, grid/list factories, `navigate`, `load_location`, path bar, search, open | yes |
| `ui/actions.rs` | All `win.*` actions, shortcuts, `update_actions` (enabled states) | yes |
| `ui/jobs.rs` | Scan queue, mount watch, folder sync, `run_op`/`run_paste`, `apply_outcome` | yes |
| `ui/dialogs.rs` | Add disk, remove disk, disk properties, preferences, name prompt, confirm, about | yes |
| `ui/test_hook.rs` | `CATALOGGER_TEST` script runner + window snapshots | yes |

The non-GTK modules carry the unit tests (`cargo test`, 9 tests, temp dirs).

## UI structure

- `App` (one per window) holds all widgets and `state: RefCell<State>`. Methods
  are split across `ui/*.rs` as `impl App` blocks.
- **Ownership:** every signal handler captures `Rc::downgrade(&app)`. The only
  strong `Rc<App>` lives in the thread-local `WINDOWS` (ui/mod.rs), removed on
  window destroy. Dropping it kills every handler silently (this was a real
  bug once: the window showed but nothing responded).
- **RefCell discipline:** never hold a `state` borrow while calling GTK code
  that can call back (list store splice, selection, dialogs): grid/list `bind`
  calls `thumb_for`, which borrows `state` mutably. Collect data, drop the
  borrow, then touch widgets.
- `State` key fields: `catalog: Option<Catalog>` (dir + main-thread
  `Connection`), `volumes: Vec<VolumeState>` (volume + `root: Option<PathBuf>`
  = where attached now), `location: Location::{Nothing, Folder{volume_id, rel}}`,
  `listing: Listing::{Catalog, Live, None}`, `mode: Mode::{Browse, Search}`,
  `scan` + `queue` (scans), `clipboard`, `thumbs` (texture cache, cleared at
  4000), `busy` (one file op at a time), `rebuilding` (ignore sidebar
  selection signal while rebuilding).
- Views: one `gio::ListStore<BoxedAnyObject(Row)>` → `MultiSelection`, shown
  by a `GridView` or a `ColumnView` (stack pages `grid`/`list`/`status`).
  `Row.id == None` means a live row (read from disk, not in the catalog).
- Item context menu: per-cell `GestureClick` (button 3) selects the item and
  pops a `PopoverMenu` parented to the cell; background right-click on the
  scrolled window gives the folder menu.
- Shortcuts: global ones via `set_accels_for_action`; file keys (Ctrl+C/X/V,
  Delete, F2, Backspace, Ctrl+Shift+C) in a `ShortcutController` on the
  browser stack, so they only act when the file view has focus.

## Data flow

- **Open folder** (`navigate` → `load_location(sync=true)`): looks up the entry
  for `rel`. Catalog folder → list children from DB; if the disk is attached,
  `sync_folder` runs on a blocking thread and, if anything changed, the folder
  reloads (`sync=false`, so no loop). Inside an excluded folder → live
  `read_dir` listing when attached, "Not Indexed" status page when not. Root
  with no entry → "Not Scanned Yet" / "Scanning…". Missing folder → nearest
  parent.
- **Scans**: `queue_scan(volume, Some(rel))` (`""` = whole disk, `None` = only
  thumbnails). One at a time (`pump_scans`); progress over `async_channel` to
  the sidebar box; on finish: refresh volumes, reload current folder, next.
  A whole-disk scan supersedes queued folder scans of that disk.
- **File ops**: `run_op(closure)` runs `ops::*` in `gio::spawn_blocking`; the
  `ops::Outcome` says which folders to rescan, which volumes need thumbnails,
  whether anything changed, and per-item errors. `apply_outcome` acts on it.
  Paste has its own runner with byte progress.
- **Disk presence**: a 2 s timer compares `/proc/self/mountinfo`; on change,
  `refresh_volumes` (new `Probe`, `locate` every volume, update `last_path`)
  and toasts attach/remove. Path-identified volumes are rechecked on navigate.

## Invariants

- Every thread opens its own SQLite connection (`db::open`); WAL, busy timeout
  10 s. The scanner commits every 2000 rows.
- A folder's `size` is the total of everything indexed below it; any change of
  a file's size must go through `db::adjust_ancestors`. `refresh_volume_stats`
  recounts a volume afterwards.
- Paths in `entries.path` are relative to the volume root, `/`-separated, `""`
  for the root. Subtree SQL uses `substr` prefix tests, never `LIKE`, so `%`
  and `_` in names stay literal (`db::subtree_cond`).
- Entry ids are stable across rescans and moves within a volume (upsert keyed
  by path; `move_subtree` rewrites paths in place). Thumbnails (and planned
  tags) hang on ids.
- Exclude patterns apply to folders only. A folder changes kind (dir ⇄
  excluded) through sync, rename or move, which forget or queue its contents.
- Nothing in the catalog may depend on the catalog's own location.

## Known limits

- Non-UTF-8 file names are stored lossily; such files cannot be opened.
- Scans do not cross into other filesystems mounted inside a volume.
- `sync_folder` is one level deep; deeper outside changes are found when those
  folders are opened (changed subfolder mtimes queue a rescan) or by a scan.
- Scans currently make every missing thumbnail afterwards; slow on large
  disks. Replacement planned: `plans/thumbnails-on-browse.md`.
