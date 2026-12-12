# Architecture

Rust 2024, GTK 4 (gtk4-rs 0.11, `v4_14`), libadwaita 0.9 (`v1_7`), rusqlite
(bundled SQLite, FTS5), `image`, `rayon`, `globset`, `async-channel`. One
binary, no build script, no GObject subclasses, no `.ui` files.

## Modules

| File | Role | Depends on GTK? |
| --- | --- | --- |
| `catalog.rs` | `CatalogDir`: paths inside a catalog folder; thumbnail files (write, remove); `backup_to` / `restore_from` (`VACUUM INTO`, thumbnails left out) | no |
| `apps.rs` | The computer's apps for Open With: `gio::AppInfo` outside the Flatpak; inside it the host's `.desktop` files (`/run/host`, Flatpak and Snap exports) and `mimeapps.list`, launched with `flatpak-spawn --host gio launch` | gio |
| `query.rs` | The search language (Roost's grammar): parser to a `Node` tree, errors with their place, `last_word` for suggestions, `tag_view` / `with_tags` for the Tags button, `tag_term` quoting | no |
| `db.rs` | Schema + migrations, all SQL: volumes (overlaps, absorb), excludes, entries, search (`query_sql` from a `query::Node`), subtree ops, tags (rename, `merge_tags`), hashes and duplicate sets | no |
| `exclude.rs` | `Excluder` (glob patterns), `validate`, `escape` | no |
| `filetype.rs` | `TypeFilter` (all, a `Category` of extensions, typed extensions): `matches(name)`, `sql(col)`, `id`/`from_id` (the `win.filter` state) | no |
| `thumbs.rs` | `kind_for(name)`, `make(path, kind)`: `image` for pictures, `ffmpeg` CLI for video/HEIC/AVIF | no |
| `mounts.rs` | mountinfo parsing, `Probe` (UUID/label via `/dev/disk/by-*` or UDisks2 D-Bus), `identify`, `locate` | gio only |
| `scanner.rs` | `ScanJob` on its own thread: walk + upsert (no thumbnails), then the duplicate phase (`dupes::hash_files`). Reloads exclude patterns when `exclude::changes()` moves, leaves a folder excluded meanwhile, and at the end clears below excluded folders and recounts sizes | no |
| `thumbjob.rs` | `ThumbJob` on its own thread: make thumbnails for a list of `ThumbItem`s, up to 4 readers, cancel + pause flags, batches to the UI every 250 ms | no |
| `dupes.rs` | `hash_files` (run by the scanner): quick hash then BLAKE3 of the files `db::hash_todo` picks, `update_dupe_sets`; `same_bytes`, `full_hash` | no |
| `ops.rs` | File ops that update disk and catalog together (copies scanned at once and given the originals' tags), `paste_external` (drops from other apps), `sync_folder` (follows outside renames), `exclude_preview`/`exclude_folders`/`include_folders` | gio (trash) |
| `config.rs` | Per-machine settings JSON (recent catalogs, view, window size, open tabs per catalog folder) | glib dir |
| `ui/mod.rs` | `App`, `State`, `run()`, open/create/close catalog | yes |
| `ui/welcome.rs` | Catalog chooser page | yes |
| `ui/sidebar.rs` | Disk list, Identical Files row, Tags row (`tags_row_list`, the count), progress boxes (scan, thumbnails), `refresh_volumes` | yes |
| `ui/browser.rs` | `Row`, grid/list factories, `navigate`/history (Back/Forward), `load_location`, exclude reasons, path bar, search, open/Open With | yes |
| `ui/flat.rs` | Flat view (`load_flat`, `db::subtree_files`), the type filter (`set_filter`), chips, `win.flat`/`win.filter` state, thumbnails of long lists by scroll position | yes |
| `ui/tabs.rs` | Tabs: `AdwTabView` pages with empty boxes, the one `body` moved into the selected page; per-tab history swapped in and out of `State::history`; new/close/reopen, drops on tabs, remembered tabs | yes |
| `ui/dnd.rs` | Drag sources on cells, drop targets (folder cells, view background, crumbs, disks), move/copy rule, spring-loaded folders | yes |
| `ui/tags.rs` | Tag dots (five, then "+N"), `refresh_tags` (the count, `tag_list`, the Tags page), tag rename (merge)/colour/delete, `redraw_selected_tags` | yes |
| `ui/tagspage.rs` | The Tags page (`pages` stack page `tags`, `Mode::Tags`, history `PlaceKind::Tags`): filter, sort, multiple selection, the `tp.*` actions, New Tag; hides the inspector while shown (`inspector_away`) | yes |
| `ui/tagpick.rs` | The search bar's Tags button: tick tags, Any / All rule; a view of the query (`query::tag_view`, `with_tags`), the rule in `config.tag_rule_any`; a search field on top (Enter ticks the first match) | yes |
| `ui/suggest.rs` | The search field's error line and offers popover (tags, fields, `is:` values) | yes |
| `ui/protect.rs` | Catalog folders (`KIND_CATALOG`): `rows_allowed`/`paths_allowed` (refuse copy, move or delete of a catalog, delete of a folder holding one, any change to the folder holding the open catalog), `refuse_open` (toast with Open Catalog). Detection is `CatalogDir::is_catalog` in the scanner, `ops::folder_kind` and `live_rows`; `load_location` sends places inside a catalog to its parent | yes |
| `ui/inspector.rs` | The right pane (`AdwOverlaySplitView` around the tabs, `br.inspector_split`, collapsed below 900sp): the selection or the folder on screen, its details, tags set in place (`apply_tag`, `target` ids), the note (`note_ids`, saved when left: focus out, Escape, Ctrl+Enter, and before the selection or catalog changes: `save_note`, `drop_note`; several items get a toast with Undo), identical copies; filled 80 ms after selection changes, only while shown | yes |
| `ui/opbox.rs` | The operations box: `run_op_boxed` (worker, progress `Report`, Stop flag, notification when long), `queue_if_busy`/`pump_ops` (one operation at a time, the rest wait), `State::op_listener` for Identical Files' groups |
| `ui/locate.rs` | Locate…: refusals (catalog folder, another disk's folder), `ops::likeness` on a worker, then `db::set_volume_identity` |
| `ui/loader.rs` | `Reader` (second connection), `load_rows`/`after_load`/`cancel_load`, the loading spinners |
| `ui/paging.rs` | Long lists by pages: `Source` (folder or flat view, keyset cursor), `start_paging`, `check_more` (near the end), `more_rows`, `select_entry` (Show in Folder pages towards an item), `select_all_rows` (Ctrl+A loads the rest first) |
| `ui/zoom.rs` | Grid levels (`GRID`) and list levels (`LIST`), `zoom`, Ctrl++/−/0, Ctrl + scroll, pinch; cells read the level in `bind`, a change re-sets the factory |
| `ui/indexing.rs` | Exclude from Index… (confirmation with scope and counts) and Include in Index (only a folder's own path pattern goes; otherwise points to the exclude settings) | yes |
| `ui/backup.rs` | Back Up Now… / Restore… from Preferences → Backup (folder choosers, worker, `last_backup_at`) |
| `ui/openwith.rs` | Open and Open With: `Config::default_apps` per content type, the app chooser (Always use), the portal as fallback when no app list |
| `ui/review.rs` | Identical Files review window: keep one (byte check, trash or delete), ignore | yes |
| `ui/actions.rs` | All `win.*` actions, shortcuts, `update_actions` (enabled states) | yes |
| `ui/jobs.rs` | Scan queue (with the duplicate phase's progress and notice), thumbnail jobs, mount watch, folder sync, `run_op`/`run_paste`, `apply_outcome` | yes |
| `ui/dialogs.rs` | Add disk, remove disk, disk properties, preferences, name prompt, confirm, about | yes |
| `ui/test_hook.rs` | `CATALOGGER_TEST` script runner + window snapshots | yes |

The non-GTK modules carry the unit tests (`cargo test`, 34 tests, temp dirs).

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
- `State` key fields: `catalog: Option<Catalog>` (dir, main-thread
  `Connection`, and `reader`: a second, query-only connection for lists), `volumes: Vec<VolumeState>` (volume + `root: Option<PathBuf>`
  = where attached now), `location: Location::{Nothing, Folder{volume_id, rel}}`,
  `listing: Listing::{Catalog, Live, None}`, `mode: Mode::{Browse, Search, Tags}`,
  `scan` + `queue` (scans), `clipboard`, `thumbs` (texture cache, oldest
  dropped past 4000, `thumb_order`), `positions` (entry id → list store position, set in `set_rows`),
  `folder_thumbs` / `disk_thumbs` (thumbnail jobs), `flat` + `filter` +
  `flat_limit` (also saved in each history `Place`, restored by Back/Forward;
  reset when a catalog opens), `tabs` (the other tabs' histories; the tab on
  screen, `tab`, keeps its own in `history`), `closed_tabs` (last 10), `busy` (one file op at a time), `rebuilding` (ignore sidebar
  selection signal while rebuilding).
- Views: one `gio::ListStore<BoxedAnyObject(Row)>` → `MultiSelection`, shown
  by a `GridView` or a `ColumnView` (stack pages `grid`/`list`/`status`).
  Only the view in use has the model (`apply_view`): the hidden one would
  build and drop its own rows on every list change (most of a list swap's
  time). Scroll with `scroll_view_to`.
- **Lists load off the UI thread** (`ui/loader.rs`): `load_rows(place, work,
  show)` runs `work` (children, flat view, search, `live_rows`, with
  `tags::fill_marks`) on a `gio::spawn_blocking` worker with the reader
  connection, then `show` on the UI thread. `load_seq` numbers loads; a newer
  one interrupts the reader (`InterruptHandle`) and an older answer is
  dropped; `load_location` starts with `cancel_load`. Past 150 ms a spinner
  shows (header or search bar); the old rows stay, dimmed (`stack.loading`),
  if `place` is the one on screen (`shown_place`), else a spinner page.
  Meanwhile the stack takes no clicks. Code that needs the new rows (select an
  item, restore a history place's selection) goes through `after_load`.
  Folders and flat view load **by pages** (`ui/paging.rs`, as Roost): the
  first page (1,000 rows, with the total counted) through `load_rows`, then
  `State::paging` holds the keyset cursor (`db::FolderKey` or the last
  path); when the view comes within about two screens of the end
  (`check_more`, on the scroll adjustment's changes) the next 2,000 are read
  on the reader and appended (`append_rows`). One page in flight; `set_rows`
  and `cancel_load` drop the paging; an answer for an older load is ignored.
  No cap: flat view scrolls to the last file of a disk. Flat view's total
  (`subtree_count`) is counted after its first page (`count_paged`,
  `set_paged_total`); until then `Paging::total` is `i64::MAX`.
- **Toasts** go to the dialog on top when it is Preferences (its own toasts)
  or Identical Files (`State::review`, its `ToastOverlay`), else to the main
  window. While Identical Files is open, `refresh_dupe_count` refills it
  (at the next idle, scroll kept).
- **Thumbnails in the views** are decoded on a worker (`thumb_in_view`); the
  cell shows its icon until `redraw_row` binds it again. `thumb_for` (UI
  thread) stays for single pictures (inspector, review).
  `Row.id == None` means a live row (read from disk, not in the catalog).
- Item context menu: per-cell `GestureClick` (button 3) selects the item and
  pops a `PopoverMenu` parented to the cell; background right-click on the
  scrolled window gives the folder menu.
- Shortcuts: global ones via `set_accels_for_action`; file keys (Ctrl+C/X/V,
  Delete, F2, Backspace, Ctrl+Shift+C) in a `ShortcutController` on the
  browser stack, so they only act when the file view has focus.

## Data flow

- **Open folder** (`navigate` → `load_location(sync=true)`): looks up the entry
  for `rel`. Catalog folder → list children from DB (on the loader); if the disk is attached,
  `sync_folder` runs on a blocking thread and, if anything changed, the folder
  reloads (`sync=false`, so no loop). Inside an excluded folder → live
  `read_dir` listing when attached, "Not Indexed" status page when not. Root
  with no entry → "Not Scanned Yet" / "Scanning…". Missing folder → nearest
  parent.
- **Tabs**: on `selected-page`, `save_place_view` for the old tab, swap the
  histories, move `body` into the page, `show_history(pos)` (restores flat,
  filter, scroll, selection). Titles follow each tab's current place
  (`refresh_tab_titles`, after every listing). The last tab cannot be closed;
  tear-off is refused. Removing a disk closes its other tabs; absorbing a disk
  remaps every place (`remap_volume_in_tabs`). Open tabs are saved per catalog
  in `settings.json` on close and restored by `open_catalog`.
- **Scans**: `queue_scan(volume, rel)` (`""` = whole disk). One at a time (`pump_scans`); progress over `async_channel` to
  the sidebar box; on finish: refresh volumes, reload current folder, next.
  A whole-disk scan supersedes queued folder scans of that disk.
- **Thumbnails**: `set_rows` (every folder listing and search) cancels the
  previous folder job and starts one for its rows lacking a thumbnail. Long
  lists (search, flat view: `long_list`) start with the first 300; when
  scrolling stops (300 ms) a job starts for the rows in view plus 200
  (`thumbs_in_view`, index from the scrolled fraction). Batches replace the finished rows in the store (by `positions`,
  keeping selection). Make All Thumbnails (`make_all_thumbs`) is one disk job
  at a time, paused while a folder job runs, progress in the sidebar's second
  progress box. Neither blocks scans.
- **File ops**: `run_op(closure)` runs `ops::*` in `gio::spawn_blocking`; the
  `ops::Outcome` says which folders to rescan, whether anything changed, and per-item errors. `apply_outcome` acts on it.
  Paste has its own runner with byte progress.
- **History**: `navigate` and entering/leaving a search record a `Place`
  (`State::history`, max 100); `go_history` restores without recording and
  skips places of removed disks; scroll and selection are saved per place.
- **Identical files**: the last phase of every scan from the UI
  (`ScanJob::dupes` = roots of the attached disks; `None` in `ops`, whose
  copies get `db::copy_hashes`). `db::hash_todo` picks unhashed files whose
  size is shared and is the size of a file in the scanned folder, on any
  attached disk, so a pair across disks is found in one scan. Progress is
  `ScanMsg::Hashing` in the scan box; new sets join the scan's toast with
  Review (and a desktop notification when unfocused). Changed operations only
  rerun `update_dupe_sets` (no reading).
- **Disk presence**: a 2 s timer compares `/proc/self/mountinfo`; on change,
  `refresh_volumes` (new `Probe`, `locate` every volume, update `last_path`)
  and toasts attach/remove. Path-identified volumes are rechecked on navigate.

## Invariants

- Every thread opens its own SQLite connection (`db::open`); WAL, busy timeout
  10 s. Write transactions start with `BEGIN IMMEDIATE` (`db::write_tx`, the
  scanner too): a deferred one that read first fails at once with "database
  is locked" when a scan committed meanwhile. The one exception is the loader's reader, shared by its workers one
  at a time behind a mutex. The scanner commits every 2000 rows or every second, whichever first,
  so thumbnail jobs writing meanwhile never wait long.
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
