# Architecture

Rust 2024, GTK 4 (gtk4-rs 0.11, `v4_14`), libadwaita 0.9 (`v1_7`), rusqlite
(bundled SQLite, FTS5), `image`, `rayon`, `globset`, `async-channel`. One
binary, no build script, no GObject subclasses, no `.ui` files.

## Modules

| File | Role | Depends on GTK? |
| --- | --- | --- |
| `catalog.rs` | `CatalogDir`: paths inside a catalog folder; thumbnail files (write, remove); `backup_to` / `restore_from` (`VACUUM INTO`, thumbnails left out but for custom ones); `clean_up` (check, FTS optimize, unused thumbnails, compact) | gio (free space) |
| `apps.rs` | The computer's apps for Open With: `gio::AppInfo` outside the Flatpak; inside it the host's `.desktop` files (`/run/host`, Flatpak and Snap exports) and `mimeapps.list`, launched through `flatpak-spawn --host`: `gdbus call` of `org.freedesktop.Application.Open` (waited for) for D-Bus activatable apps, else `gio launch`, both with an activation token | gio |
| `rank.rs` | Search order: how well a name matches the plain words of a query (1 exact folder … 6 not in the name), name splitting into words | no |
| `diskfind.rs` | This Folder, Including Not Indexed: `Walk` reads only what the catalog does not hold (inside excluded folders; code names everywhere with Exclude Code Files on), names first, same device, not into catalogs; `name_matches` answers the query as far as a name can | no |
| `query.rs` | The search language (Roost's grammar): parser to a `Node` tree, errors with their place, `last_word` for suggestions, `tag_view` / `with_tags` for the Tags button, `tag_term` quoting | no |
| `db.rs` | Schema + migrations, all SQL: volumes (overlaps, absorb), excludes, entries, search (`query_sql` from a `query::Node`), subtree ops, tags (rename, `merge_tags`), hashes and duplicate sets | no |
| `sources.rs` | Where a file came from, read from its extended attributes (`libc` `llistxattr`/`lgetxattr`: `user.xdg.origin.url`, `user.xdg.referrer.url`, `user.Zone.Identifier`), `copy_attrs` for Catalogger's copies, `is_link`, `site_of`, `short` | no |
| `roostprops.rs` | **Temporary** (roost-props): Import File Properties from Roost Electron's `roost-properties.json` (format below): `read`, `import` (the files found; the rest skipped and listed; subtitles then marks in one transaction), `note_text` / `combined_note` | glib (sizes) |
| `exclude.rs` | `Excluder` (glob patterns; `skips_file` for Exclude Code Files, built by `db::excluder`), `validate`, `escape` | no |
| `filetype.rs` | `TypeFilter` (all, a `Category` of extensions, typed extensions): `matches(name)`, `sql(col)`, `id`/`from_id` (the `win.filter` state); `Category::Code` (not a filter kind) for Exclude Code Files from Index and `is:code` (`is_code_ext`) | no |
| `thumbs.rs` | `kind_for(name)`, `make(path, kind, size)`: `image` for pictures, `ffmpeg` CLI for video/HEIC/AVIF, at most `SIZE` (256) or `LARGE` (512, the catalog's Large Thumbnails); `from_picture_file` / `from_bytes` for custom thumbnails; `needs_bigger` | no |
| `mounts.rs` | mountinfo parsing, `Probe` (UUID/label via `/dev/disk/by-*` or UDisks2 D-Bus), `identify`, `locate` | gio only |
| `scanner.rs` | `ScanJob` on its own thread: walk + upsert (no thumbnails), then the duplicate phase (`dupes::hash_files`). Reloads exclude patterns when `exclude::changes()` moves, leaves a folder excluded meanwhile, and at the end clears below excluded folders and recounts sizes | no |
| `thumbjob.rs` | `ThumbJob` on its own thread: make thumbnails for a list of `ThumbItem`s, up to 4 readers, cancel + pause flags, batches to the UI every 250 ms; then what the covers of `covers` (folders on screen) lack (`cover_items`, found on that thread) | no |
| `dupes.rs` | `hash_files` (run by the scanner): quick hash then BLAKE3 of the files `db::hash_todo` picks, `update_dupe_sets`; `same_bytes`, `full_hash` | no |
| `ops.rs` | File ops that update disk and catalog together (copies scanned at once and given the originals' tags), `paste`/`paste_external` (drops from other apps) with `OnClash` (keep both, or merge with a `FileRule`; `clashes` for the question, `Paster` for the work), `sync_folder` (follows outside renames, gives back what was parked), `exclude_preview`/`exclude_folders`/`include_folders`, `untrash` (Undo after Move to Trash); every item put somewhere is in `Outcome::done` (from, to, device and inode), a merge or a replaced file sets `Outcome::lossy`; `move_back` and `trash_made` for Undo | gio (trash) |
| `config.rs` | Per-machine settings JSON (recent catalogs, window size, apps, backup folders, and the last view values used); the window works on its `Config`, `Config::catalog` the folder whose settings every `save` writes too; `on_save` hook and `adopt` (what windows share) | glib dir |
| `catalog_settings.rs` | `settings.json` in the catalog folder: views (folders, search), zoom by level name, columns and widths, inspector, hidden files, covers, Search In, the Tags rule, tabs. `apply_to` fills a window's `Config` on open, `save_for` writes it back (keys of other builds kept) | no |
| `ui/mod.rs` | `App`, `State`, `run()`, open/create/close catalog | yes |
| `ui/welcome.rs` | Catalog chooser page; Open in New Window on a recent row (right click); `open_catalog_from_menu` / `create_catalog_from_menu` (a new window when this one shows a catalog) | yes |
| `ui/windows.rs` | Several windows: `new_window` (Ctrl+N, `--new-window`), `window_with_catalog` (one catalog, one window), the app-wide file clipboard (paths), `share_config`, `tell_other_windows` after a file operation, asking before closing during one | yes |
| `ui/sidebar.rs` | Location list ("disks" in the code; `location_icon`: folder, whole disk, removable, network), Identical Files row, Tags row (`tags_row_list`, the count), progress boxes (scan, thumbnails), `refresh_volumes`; the locations' order (`Config::location_order`, kept in `settings.json`; dragging a row: a private `LocationDrag` value, one drop target on the list drawing a line, scrolling near its edges; Move Up / Move Down) | yes |
| `ui/browser.rs` | `Row`, grid/list factories, `replace_row` (every redraw of a row goes through it: a replaced row loses the focus, and the view would jump to the top), `focus_item`, `navigate`/history (Back/Forward), `load_location`, exclude reasons, path bar, search, the scope menu (`SCOPE_*`; its items written by `fill_scope_item` from `scope_here`, again on `refresh_scope`: the location's name, greyed out where it cannot search), open/Open With | yes |
| `ui/subfolders.rs` | Show Subfolder Contents (`win.subfolders`, `below_part`: what follows a folder, `mark_band`, the header's `subtitle`), the type filter (`set_filter`) and rating filter (`win.rating-filter`, `set_min_stars`), chips, thumbnails of long lists by scroll position | yes |
| `ui/divider.rs` | The grid's subfolder divider: the grid shows `FlattenListModel[Slice(store, 0, band), divider items, Slice(store, band, …)]` with its own selection kept equal to the store's (`grid_to_store`/`store_to_grid`, `selection_to_grid`/`selection_from_grid`); columns fixed from the scroller width (`fit_grid_columns`) so the divider fills its row | yes |
| `ui/ratings.rs` | Stars: `win.rate` (keys 0–5 on the views, item menu, inspector buttons), Undo for several items, the sidebar's Ratings group (`refresh_ratings`, a row searches `rating:N`), `stars_markup` | yes |
| `ui/customthumbs.rs` | Set Thumbnail from Clipboard (a picture, or a picture file copied in Files) / from File…, Remove Custom Thumbnail; redraws rows and covers | yes |
| `ui/covers.rs` | Folder covers in the grid: `cover_of` (read for the folders drawn, batched at idle, `State::covers`), `fill_cover`/`place_cover` (pictures over the folder icon's front), `cover_folders` for the folder job | yes |
| `ui/tabs.rs` | Tabs: `AdwTabView` pages with empty boxes, the one `body` moved into the selected page; per-tab history swapped in and out of `State::history`; new/close/reopen, drops on tabs, remembered tabs | yes |
| `ui/clipboard.rs` | Copy/Cut/Paste with the desktop clipboard: `files_to_desktop`, `paste_clipboard` (own `CLIPBOARD` or another app's files; GNOME and KDE cut marks), `clipboard_has_files` for Paste's state, `watch_clipboard` | yes |
| `ui/dblclick.rs` | Double click counted by the grid/list view (capture-phase gesture), not by the item widget that `redraw_row` replaces, and matched by event times (GTK's count ends on a main-loop timer, lost while the window is busy); claims the press so GTK's own activation does not run too (Enter still uses `activate`) | yes |
| `ui/dnd.rs` | Drag sources on cells, drop targets (folder cells, view background, crumbs, disks), move/copy rule, spring-loaded folders | yes |
| `ui/tags.rs` | Tag dots (five, then "+N"), `refresh_tags` (the count, `tag_list`, the Tags page), tag rename (merge)/colour/delete, `redraw_selected_tags` | yes |
| `ui/tagspage.rs` | The Tags page (`pages` stack page `tags`, `Mode::Tags`, history `PlaceKind::Tags`): filter, sort, multiple selection, the `tp.*` actions, New Tag; hides the inspector while shown (`inspector_away`) | yes |
| `ui/diskscope.rs` | The disk part of `SCOPE_DISK`: `DiskPrep` (excluded folders, read with the search), the walk on a thread, batches put among the results by rank (`insert_ranked`), the subtitle (`search_base` + the disk's count), `disk_stop`; `cancel_load` stops it | yes |
| `ui/tagpick.rs` | The search bar's Tags button: tick tags, Any / All rule; a view of the query (`query::tag_view`, `with_tags`), the rule in `config.tag_rule_any`; a search field on top (Enter ticks the first match); with the location, This Folder or This Folder + only the tags there (`db::tag_counts_within` on a worker) | yes |
| `ui/find.rs` | Typing in the files: the find field over them (`br.find`), a key controller on the window after everything else had the key, `matches` over the rows held, further pages while none matches (`find_again` from `more_rows` and `load_rows`) | yes |
| `ui/suggest.rs` | The search field's error line and offers popover (tags, fields, `is:` values) | yes |
| `ui/tagfield.rs` | The inspector's tag field list (`offers`: Recent from `config.recent_tags` filled up with the most used, or the tags holding what is typed and Create; Up/Down/Enter/Escape; `note_recent_tag`) and the chips' right-click menu (search, Add to Search, Search Without, Search in New Tab, Take Off) | yes |
| `ui/protect.rs` | Catalog folders (`KIND_CATALOG`): `rows_allowed`/`paths_allowed` (refuse copy, move or delete of a catalog, delete of a folder holding one, any change to the folder holding the open catalog), `refuse_open` (toast with Open Catalog). Detection is `CatalogDir::is_catalog` in the scanner, `ops::folder_kind` and `live_rows`; `load_location` sends places inside a catalog to its parent | yes |
| `ui/sources.rs` | The inspector's Source group (`EntryRow`, saved when left as the note, several items with Replace for All and Undo), `win.open-source`, `win.copy-source` | yes |
| `ui/columns.rs` | The list's Columns menu (header menu of every column and the folder menu; `win.column-<name>`, kept with the catalog in `Config::columns`; Reset Column Widths), widths (`fit_columns`: with Location shown, Name and Location fit the longest of the first rows' texts, 40 measured, up to 600 / 1,500 px; a width dragged by hand, `watch_width`, kept in `column_widths`), the Source column's cells (site name as a link, `open_link` through `gtk::UriLauncher`) | yes |
| `ui/inspector.rs` | The right pane (`AdwOverlaySplitView` around the tabs, `br.inspector_split`, collapsed below 900sp): the selection or the folder on screen, its details, identical copies (under the details, before tags, since 2026-12-16), tags set in place (`apply_tag`, `target` ids; a chip's name searches its tag, the field's list is `tagfield.rs`), the note (`note_ids`, saved when left: focus out, Escape, Ctrl+Enter, and before the selection or catalog changes: `save_note`, `drop_note`; several items get a toast with Undo), the source; filled 80 ms after selection changes, only while shown | yes |
| `ui/opbox.rs` | The operations box: `run_op_boxed` (worker, progress `Report`, Stop flag, desktop notification when long and unfocused), `queue_if_busy`/`pump_ops` (one operation at a time, the rest wait), `State::op_listener` for Identical Files' groups |
| `ui/locate.rs` | Locate…: refusals (catalog folder, another disk's folder), `ops::likeness` on a worker, then `db::set_volume_identity` |
| `ui/loader.rs` | `Reader` (second connection), `load_rows`/`after_load`/`cancel_load`, the waiting signs (line, spinners, "Loading…" / "Reading from …") |
| `ui/paging.rs` | Long lists by pages: `Source` (a folder, on into the files below it with Show Subfolder Contents, in the same page; keyset cursors), `start_paging`, `check_more` (near the end), `more_rows`, `select_entry` (Show in Folder pages towards an item), `select_all_rows` (Ctrl+A loads the rest first) |
| `ui/zoom.rs` | Grid levels (`GRID`: Small … Giant) and list levels (`LIST`: Compact, the `compact` class, … Large), saved by name; `zoom`, Ctrl++/−/0, Ctrl + scroll, pinch; cells read the level in `bind`, a change re-sets the factory |
| `ui/indexing.rs` | Exclude from Index… (confirmation with scope and counts) and Include in Index (only a folder's own path pattern goes; otherwise points to the exclude settings) | yes |
| `ui/backup.rs` | Back Up Now… / Restore… from Preferences → Backup (folder choosers, worker, `last_backup_at`) |
| `ui/cleanup.rs` | Clean Up Catalog: the Maintenance group (size, what can be freed), `win.clean-up` (asks first; off while a scan, file operation or Make All Thumbnails runs), closes the catalog, `clean_up` on a worker with a dialog naming the step, opens it again; `offer_clean_up` after Remove Disk and Exclude from Index (≥ 50 MB and a quarter unused) |
| `ui/openwith.rs` | Open and Open With: `Config::default_apps` per content type, the app chooser (Always use), the portal as fallback when no app list |
| `ui/review.rs` | The Identical Files page (`pages` stack page `dupes`, `Mode::Dupes`, history `PlaceKind::Dupes`): shown at once with a spinner; `fill_review` reads the sets on a worker (the reader connection, `ReviewWindow::seq` drops a late reading), then changes the groups in place (each starts on the copy chosen before, `State::dupe_keeps`: set hash → entry id, in memory, cleared with the catalog) (gone ones leave, new ones come in at their place, built six then eight per idle, thumbnails decoded on a worker) so the view stays, a focused button that goes hands the focus on; Back restores the scroll once the last group is built (`restore`); keep one (`trash_sets`: a copy unchanged since the scan by `dupes::unchanged`, the kept one too, keeps its stored hash; others get a byte check; then trash or delete), ignore | yes |
| `ui/actions.rs` | All `win.*` actions, shortcuts, `update_actions` (enabled states) | yes |
| `ui/undo.rs` | Undo/Redo of file operations (`App::history`, five steps): a step is items moved, items made or items trashed; undoing one runs the other way and gives the redo step. Recorded by paste and drops, rename, New Folder/File, Move to Trash; emptied by Delete Permanently, a lossy paste, another catalog, a location removed or taken over | yes |
| `ui/jobs.rs` | Scan queue (with the duplicate phase's progress and notice), thumbnail jobs, mount watch, folder sync, `run_op`/`run_paste` (asks about taken names, then `run_paste_with`), `apply_outcome` | yes |
| `ui/merge.rs` | `ask_clash`: the question when a paste's names are taken (Cancel / Keep Both / Merge with a “Files with the same name” combo row; files alone: Skip / Replace / Rename) | yes |
| `ui/dialogs.rs` | Add disk, remove disk, disk properties, preferences, name prompt, confirm, about | yes |
| `ui/roostprops.rs` | **Temporary** (roost-props): `win.import-properties` (folder on screen) and `win.import-properties-selected` (one folder selected), the chooser, the result dialog when something was skipped or nothing found (Copy List) | yes |
| `ui/test_hook.rs` | `CATALOGGER_TEST` script runner + window snapshots | yes |

The non-GTK modules carry the unit tests (`cargo test`, 57 tests, temp dirs; the attribute tests need a filesystem
with user attributes: `/tmp`'s tmpfs and `target/` on ext4 have them).

## UI structure

- `App` (one per window) holds all widgets and `state: RefCell<State>`. Methods
  are split across `ui/*.rs` as `impl App` blocks. Each window has its own
  catalog (never the same one twice), tabs, scans and operations
  (`ui/windows.rs`); the settings and the file clipboard are shared.
- **Ownership:** every signal handler captures `Rc::downgrade(&app)`. The only
  strong `Rc<App>` lives in the thread-local `WINDOWS` (ui/mod.rs), removed
  when the window closes (its close handler; the App holds its window, so
  "destroy" alone would not come). Dropping it kills every handler silently
  (this was a real bug once: the window showed but nothing responded).
- **Settings between windows:** `Config::save` runs `share_config`, which
  gives every other window what is shared (`Config::adopt`); what belongs
  to a window's catalog (`catalog_settings`) and its size stay its own.
- **Views:** folders and search each have one (`State::shows_list`);
  `follow_view` swaps the view when the mode changes, `toggle_view`
  switches the one in use.
- **RefCell discipline:** never hold a `state` borrow while calling GTK code
  that can call back (list store splice, selection, dialogs): grid/list `bind`
  calls `thumb_for`, which borrows `state` mutably. Collect data, drop the
  borrow, then touch widgets. Never call an `App` method inside a `match` or `if
  let` on a `state` borrow: its `Ref` lives to the end (a panic after every
  file operation on 2026-12-16); read the value into a variable first.
  Clippy's `significant_drop_in_scrutinee` does not catch a `Ref`.
- `State` key fields: `catalog: Option<Catalog>` (dir, main-thread
  `Connection`, and `reader`: a second, query-only connection for lists), `volumes: Vec<VolumeState>` (volume + `root: Option<PathBuf>`
  = where attached now), `location: Location::{Nothing, Folder{volume_id, rel}}`,
  `listing: Listing::{Catalog, Live, None}`, `mode: Mode::{Browse, Search, Tags}`,
  `scan` + `queue` (scans), `thumbs` (texture cache, oldest
  dropped past 4000, `thumb_order`), `positions` (entry id → list store position, set in `set_rows`),
  `folder_thumbs` / `disk_thumbs` (thumbnail jobs), `subfolders` + `filter`
  (also saved in each history `Place`, restored by Back/Forward;
  reset when a catalog opens), `tabs` (the other tabs' histories; the tab on
  screen, `tab`, keeps its own in `history`), `closed_tabs` (last 10), `busy` (one file op at a time), `rebuilding` (ignore sidebar
  selection signal while rebuilding).
- Views: one `gio::ListStore<BoxedAnyObject(Row)>` → `MultiSelection`, shown
  by a `GridView` or a `ColumnView` (stack pages `grid`/`list`/`status`).
  Only the view in use has the model (`apply_view`): the hidden one would
  build and drop its own rows on every list change (most of a list swap's
  time). Scroll with `scroll_view_to`.
- **Lists load off the UI thread** (`ui/loader.rs`): `load_rows(place, work,
  show)` runs `work` (children with their subfolder contents, search, `live_rows`, with
  `tags::fill_marks`) on a `gio::spawn_blocking` worker with the reader
  connection, then `show` on the UI thread. `load_seq` numbers loads; a newer
  one interrupts the reader (`InterruptHandle`) and an older answer is
  dropped; `load_location` starts with `cancel_load`. A thin line
  (`load_line`, pulsed) shows over the files at once and fades in, so a quick
  load hardly shows it (not with the system's animations off). Past 150 ms a
  spinner shows (header or search bar), kept at least 300 ms; the old rows
  stay, dimmed (`stack.loading`), if `place` is the one on screen
  (`shown_place`), else a spinner page; the new list crossfades in. Past
  500 ms the subtitle says "Loading…", or "Reading from “Disk”…" for a folder
  read from the disk (`State::loading_from`). A page still being read when
  the view reaches the end shows a "Loading more…" pill (`more_pill`).
  Meanwhile the stack takes no clicks. Code that needs the new rows (select an
  item, restore a history place's selection) goes through `after_load`.
  With Exclude Code Files from Index on and the location attached, a
  folder's code files are read from the disk with it (`live_code_rows`,
  marked by `CODE_REASON`, drawn dimmed by `Row::not_indexed`, without the
  excluded folders' emblem), and
  `Source::Folder.live` puts each among the catalog's rows where it sorts
  (`merge_live`, `list_key`).
  Folders load **by pages** (`ui/paging.rs`, as Roost): the
  first page (1,000 rows, with the total counted) through `load_rows`, then
  `State::paging` holds the keyset cursor (`db::FolderKey` or the last
  path); when the view comes within about two screens of the end
  (`check_more`, on the scroll adjustment's changes) the next 2,000 are read
  on the reader and appended (`append_rows`). One page in flight; `set_rows`
  and `cancel_load` drop the paging; an answer for an older load is ignored.
  No cap: subfolder contents scroll to the last file of a disk. Their total
  (`subtree_count`) is counted after the first page (`count_paged`,
  `set_paged_total`); until then `Paging::total` is `i64::MAX`.
- **Show Subfolder Contents**: rows from below carry `Row::beneath`; the
  first of them `Row::band` (`State::band_id`), over which every list cell
  draws the band (`banded`/`bind_band`; the Name column with words). GTK's
  section headers were tried and dropped: a 4.22 column view with two
  sections warns and crashes when its rows or model change, with our model
  and with GTK's own `SortListModel` sections alike. The grid gets a divider
  of its own (`ui/divider.rs`): spacer items end the last row of the
  folder's own items, then one item whose band label (an overlay placed by
  `get_child_position`) reaches across the grid; a subfolder file's second
  line still says where it is.
- **Toasts** go to Preferences when they are open (their own toasts), else
  to the main window. While the Identical Files page shows,
  `refresh_dupe_count` refills it in place at the next idle; the scroll
  position is saved per history place, as a folder's.
- **Thumbnails in the views** are decoded on a worker (`thumb_in_view`,
  `thumb_by_id`); the cell shows its icon until `redraw_row` binds it again,
  and a picture decoded just now fades in once (`thumbs_fresh`). A redraw
  gives the row a new widget, so a double click is counted by the view
  (`ui/dblclick.rs`), never on the cell. `thumb_for`
  (UI thread) stays for single pictures (inspector, review). A folder without
  a thumbnail of its own shows up to four of its pictures in the grid
  (`ui/covers.rs`, read for the folders drawn; Preferences → Folder Covers).
  `Row.id == None` means a live row (read from disk, not in the catalog).
- Item context menu: per-cell `GestureClick` (button 3) selects the item and
  pops a `PopoverMenu` parented to the cell; background right-click on the
  scrolled window gives the folder menu; a path bar crumb has its own
  (`crumb_menu`: Open in New Tab, Copy Path, Show in Files). Every such
  popover opens through `ui::popup_at`: beside the click (`Right`, top at
  the click) and **on the next idle**. A popover shown in the same tick it
  was built measures its content 26 px short and gets a scroll bar, however
  much room there is; one shown at `Bottom` cannot slide up, so a long menu
  low in the window scrolled too.
- **Search results** (`ui/browser.rs`): matched words in bold
  (`rank::mark_ranges` on the query's plain words, `State::search_words`)
  in names and, when folders count (`State::search_folders`: two or more
  terms), in the Location; the grid's second line is where the item is
  (folders, or the disk's name at the top); Location is the second list
  column; a disk away shows a drive emblem; when no word is in the name,
  folders or note, the Location cell says which tag matched. The subtitle
  counts folders, files and disks; at the limit `count_search` counts
  every match on the reader afterwards ("Best 2,000 of 48,213").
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
  histories, move `body` into the page, `show_history(pos)` (restores Show Subfolder Contents,
  filter, scroll, selection). Titles follow each tab's current place
  (`refresh_tab_titles`, after every listing). The last tab cannot be closed;
  tear-off is refused. Removing a disk closes its other tabs; absorbing a disk
  remaps every place (`remap_volume_in_tabs`). Open tabs are saved in the
  catalog folder's `settings.json` on close and restored by `open_catalog`.
- **Scans**: `queue_scan(volume, rel)` (`""` = whole disk). One at a time (`pump_scans`); progress over `async_channel` to
  the sidebar box; on finish: refresh volumes, reload current folder, next.
  A whole-disk scan supersedes queued folder scans of that disk.
- **Thumbnails**: `set_rows` (every folder listing and search) cancels the
  previous folder job and starts one for its rows lacking a thumbnail, then
  (on the job's thread) the pictures the listed folders' covers lack. Long
  lists (search, subfolder contents: `long_list`) start with the first 300; when
  scrolling stops (300 ms) a job starts for the rows in view plus 200
  (`thumbs_in_view`, index from the scrolled fraction). Batches replace the finished rows in the store (by `positions`,
  keeping selection). Make All Thumbnails (`make_all_thumbs`) is one disk job
  at a time, paused while a folder job runs, progress in the sidebar's second
  progress box. Neither blocks scans.
- **File ops**: `run_op(closure)` runs `ops::*` in `gio::spawn_blocking`; the
  `ops::Outcome` says which folders to rescan, whether anything changed, and per-item errors. `apply_outcome` acts on it.
  Paste has its own runner with byte progress; taken names are asked about
  before it starts or waits in line (`ops::clashes`, `ui/merge.rs`), and the
  answer (`ops::OnClash`) goes with it. A merge (`Paster::merge_dir`) walks
  the source folder: free names are placed as before (moves on one disk
  keep ids), two folders merge in turn, two files follow the `FileRule`,
  anything else (file and folder, links, catalog folders, a folder and one
  inside it) keeps both. Replace writes `.NAME.catalogger-part` beside the
  file and renames it over, so a stop leaves the old file whole. A merged
  move removes source folders with `remove_dir` only (never with anything
  left in them). After either, the other
  windows sync the folder they show if it is on an attached disk
  (`tell_other_windows`). Copy/Cut keep paths (`windows::CLIPBOARD`) and put
  the files on the desktop clipboard too (`ui/clipboard.rs`: file list +
  `x-special/gnome-copied-files`); Paste takes `CLIPBOARD` while the desktop
  clipboard is Catalogger's own (`is_local`), else the files another app
  copied (Cut there: a move). Either way it sorts them like a drop: this
  catalog's own items, or files from outside. Files moved by Files after a
  Cut here are caught up with by the folder sync, as any outside change.
- **History**: `navigate` and entering/leaving a search record a `Place`
  (`State::history`, max 100); `go_history` restores without recording and
  skips places of removed disks; scroll and selection are saved per place.
- **Identical files**: the last phase of every scan from the UI
  (`ScanJob::dupes` = roots of the attached disks; `None` in `ops`, whose
  copies get `db::copy_hashes`). `db::hash_todo` picks unhashed files whose
  size is shared and is the size of a file in the scanned folder, on any
  attached disk, so a pair across disks is found in one scan. Progress is
  `ScanMsg::Hashing` in the scan box; new sets join the scan's toast with
  Review (and a desktop notification when unfocused; see below). Changed operations only
  rerun `update_dupe_sets` (no reading).
- **Desktop notifications** (identical files found, a long operation
  done) go out only while the window is not active, through
  `App::notify_desktop`: the id is `<kind>:<catalog path>` (one catalog,
  one window), kept in `State::notifications`. `withdraw_notifications`
  takes them back, with the dock's badge, when the window is active again,
  Identical Files opens, the catalog closes or another opens, or the window
  closes.
- **Gone items** (`CATALOG.md`): Move to Trash, folder sync, scans and
  excludes park what they delete; folder sync and scans give it back
  (`Outcome::restored`, `Summary::restored`: a toast "Tags and notes of N
  items came back"). Move to Trash does not ask; its toast's Undo (the
  same step as Ctrl+Z, `undo.rs`) runs `ops::untrash`: for each item the `.trashinfo` with its original path and
  a `DeletionDate` from this operation (`trash_stamp`, 2 s early), in the
  home Trash (the user data folder's, and `~/.local/share`'s, the host's
  when sandboxed) or a `.Trash-<uid>` / `.Trash/<uid>` above it; renamed
  back, then the parents synced. A name taken meanwhile leaves the item in
  the Trash.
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
  excluded) through sync, rename or move, which park or queue its contents.
- Nothing about an item is forgotten when it leaves a disk, except by
  Delete Permanently and Remove Disk: deletes of `entries` rows go through
  a `db::park_*` first, and thumbnail files are removed only by Clean Up
  Catalog (and Delete Permanently).
- Nothing in the catalog may depend on the catalog's own location.

## Temporary: file properties from Roost

Asked 2026-12-13, to be removed later: delete `roostprops.rs`,
`ui/roostprops.rs` and every line marked `roost-props`; no schema, setting
or catalog depends on it. Roost Electron's **Export file properties…** on a
folder (its ADR-0081) writes a directory `<Folder> properties` holding
`roost-properties.json` and the subtitle files, laid out as the files are:

```json
{ "format": "roost-file-properties", "version": 1, "exported": "…", "folder": "Bali",
  "files": [ { "path": "Day 1/film.mp4", "size": 734003200, "content_hash": "9f2c…" | null,
               "tags": ["beach"], "source": "https://…" | null, "note": "…" | null,
               "timeline": [ { "at_ms": 91500 | null, "text": "…" } ],
               "subtitles": ["Day 1/film.srt"] } ] }
```

`path` is what Roost's Export folder… names the file, relative to the
folder's directory; every live file of the subtree is listed. A file matches
the catalog entry at that path with the same size (not if both hashes are
known and differ), else a file of that size under the folder whose BLAKE3
equals `content_hash` (hashed now when not stored; its subtitles then take
its name). The folders named are synced first when the disk is attached.
A file not found is skipped; a subtitle missing from the export or a different
file where it goes skips only that subtitle; with the disk away subtitles wait
(`Summary::waiting`) and the marks are still written. All are listed in
**Properties Imported**; when no file is found, **Nothing Imported** and
nothing changes. Importing again changes only what is still missing. Subtitles are copied to a hidden name and hard-linked to
theirs (never over a file; all taken back if one fails), their folders
synced; then tags (joined, made with the next colour), sources (Roost's
wins) and notes (Roost's note, `Timeline` lines `m:ss.t  text`, `Comments`
for those without a moment; appended under a different note, unchanged when
already there) in one transaction.

## Known limits

- Non-UTF-8 file names are stored lossily; such files cannot be opened.
- Scans do not cross into other filesystems mounted inside a volume.
- `sync_folder` is one level deep; deeper outside changes are found when those
  folders are opened (changed subfolder mtimes queue a rescan) or by a scan.
