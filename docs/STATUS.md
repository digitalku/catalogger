# Status

Last updated 2026-12-24. Update this file at the end of every session that
changes something.

## Where it stands

Version 1.6.0, released 2026-12-24 on the Digitalku remote (tag `v1.6.0`
at `116e409`, pushed; stable `f7c347fb…`, 4.3 MB download, 0.67 MB from
1.5.0, 9.5 MB installed; the Flatpak itself not opened): New Folder selects the
folder and scrolls to it, with the keyboard on it (New File too); typing in
the files opens a small find field that jumps among the items on screen
(`ui/find.rs`), and only Ctrl+F or the button search; setting a thumbnail,
tag or rating no longer jumps to the top (`replace_row`; reproduced with a
real right click, then fixed). Checked by tests (114) and headless with real
keys and clicks, grid and list. Keys 0–5 still rate a selected item, so
finding a name that starts with one needs nothing selected.

Version 1.5.0, released 2026-12-20 on the Digitalku remote (tag `v1.5.0`
at `8307886`, pushed; stable `5ab7b1c9…`, 4.3 MB download, 9.5 MB
installed). The tag was first at `3d35c9f` and built, never published;
the owner then asked for more in 1.5.0, so it moved. Added since: code files dimmed only, without
the not-indexed emblem (the owner's wish), and not listed twice when the
catalog still holds them; the search scope menu names the location ("In
“Projects”"; This Folder stays); and **This Folder, Including Not
Indexed** (button "This Folder +"): This Folder's results plus what the
catalog does not hold, read from the disk (`diskfind.rs`,
`ui/diskscope.rs`), only for attached local locations. Checked by tests
(112) and headless (`scope:3`, `scopemenu`, `results`, Show in Folder and
Back; `/usr` walked in under 0.5 s warm). The scope menu's popover is not
in headless snapshots: its look is for the owner with `cargo run`.

**Exclude Code
Files from Index** replaces Hide Code Files from Search (the owner wanted
code out of the catalog to keep it small): Preferences → This Catalog,
beside Exclude Hidden Folders, off at first, `meta` `exclude_code`. By
extension only (the owner's choice: folders such as `node_modules` stay,
with their other files); scans, folder sync and Catalogger's own copies,
new files and renames leave code files and links out; switched on, it asks
with the count, parks them and offers Clean Up; switched off, Scan Now.
Browsing an attached location still lists a folder's code files, read
from the disk, dimmed as not indexed (the owner's wish after trying it).
Folder sizes count only what is cataloged. Also fixed: a scan whose
exclude patterns changed while it ran counted the rows it was about to
drop in the folder sizes (`recompute_sizes` now after `delete_stale`), and
folder sync sets a folder's size from what it holds. Checked by tests
(110, `code_files_left_out`), headless (`excludecode:`, question, toasts,
search) and on the 1.88-million-entry catalog (596 → 320 MB after Clean Up;
`DEVELOPMENT.md`); the Preferences row seen headless (`spinrow:` now
scrolls to any row). Quitting right after Clean Up Catalog keeps the
headless process alive (also before this change; not looked into).
Version 1.4.0, released 2026-12-20 on the Digitalku remote (tag `v1.4.0`,
commit `d35bf08`, pushed; stable `f530a760…`, 4.2 MB download): **Hide Code Files**,
a check item in the filter popover (per catalog, off at first): search
leaves out source code, build output, project data and what is in folders
such as `node_modules`; `is:code` finds them, and the switch steps aside
for `is:code`, `*.py` or typed extensions. Checked by unit tests and
headless (`hidecode:`, `results`); the popover itself is not in headless
snapshots, so its look is for the owner with `cargo run`. Speed on the
1.88-million-entry scratch catalog (since replaced). Also in 1.4.0
(committed 2026-12-17): Catalogger's desktop
notifications are withdrawn once seen, so the Ubuntu Dock's badge on its
icon goes: when the window is active again, Identical Files opens, the
catalog closes or another opens, or the window closes. Checked headless
(`active`; sent while another window was in front, withdrawn on Identical
Files, Close Catalog and quit). Coming back to the window is not shown
headless (no window gets the focus there): for the owner with `cargo run`.
Before it 1.3.3, released 2026-12-17 on the Digitalku remote (tag `v1.3.3`,
commit `91a6237`, pushed; stable `8981010a…`, 4.1 MB download): Identical Files
remembers the copy chosen in each set while the window is open (it fell
back to the oldest after Show in Folder and Back). Checked headless
(`dupechoose`, `dupefolder`, `dupekeeps`; the old code loses the choices).
Before it 1.3.2, released 2026-12-17 on the Digitalku remote (tag `v1.3.2`,
commit `eef5246`, pushed; stable `912a2a1c…`, 4.1 MB download): Identical Files' Smallest File
Checked is set in KB (default 1024 = 1 MB), so limits under 1 MB such as
100 KB work; a catalog's old MB value is read × 1024 as KB. Checked by
unit tests and headless (`spinrow:`).
Before it 1.3.1, released 2026-12-17 on the Digitalku remote (tag `v1.3.1`,
commit `443af12`, pushed; stable `dd12ddfe…`, 4.2 MB download): the window no longer sticks
after a note or source on many selected items (below).
Before it 1.3.0, released 2026-12-17 on the Digitalku remote (tag `v1.3.0`,
commit `a3119a0`, pushed; stable `2dfbd8df…`, 4.1 MB download): the inspector's tag field
lists recent and matching tags, a chip's name searches its tag, and Import
File Properties imports the files it finds (below).
Before it 1.2.1, released 2026-12-16 on the Digitalku remote (tag `v1.2.1`,
commit `55c05f4`, pushed; stable `8f78f2a4…`, delta from 1.2.0 612 KB):
files open the first time from the Flatpak.
Before it 1.2.0, released 2026-12-16 on the Digitalku remote (tag `v1.2.0`,
commit `f83104e`, pushed; stable `3c9c1faa…`, 4.2 MB download): Undo/Redo
of file operations, locations in any order by dragging, quick drags from
items.
Before it 1.1.0, released 2026-12-16 on the Digitalku remote (tag `v1.1.0`,
commit `613c6a1`, pushed; stable `c118aec4…`, 4.1 MB download): locations instead of disks
with their icons, the Tags menu following the scope, Attached Locations
Only and the clearer all-sets button in Identical Files, identical copies
before tags in the inspector. Before it 1.0.0, released 2026-12-16 on the Digitalku remote (tag `v1.0.0`,
commit `91ecd24`, pushed; stable `78b28c7d…`, 4.0 MB download):
search by relevance, per-catalog settings, the Identical Files page, bigger
grid sizes and a compact list, Open Catalog in a new window, items gone kept
until Clean Up, Open With for Flatpak apps, and the fix for the view not
following file operations. Before it 0.3.0, released 2026-12-14 on the Digitalku remote (tag `v0.3.0`,
commit `e230756`, pushed; stable `de0f008e…`, delta from 0.2.0 840 KB): Source, merging folders, New File,
copy and paste with other apps, Import File Properties (temporary), and the
rename and double-click fixes. Before it 0.2.0 (2026-12-13, tag `v0.2.0`,
stable `653d5725…`, delta from 0.1.1 1.1 MB): star ratings, custom
thumbnails, folder covers, smoother loading, several windows, the grid's
subfolder divider and Clean Up Catalog; 0.1.1 and 0.1.0 on 2026-12-12.

In 1.2.0: a quick drag from a grid or list item drew a selection box (GTK
lets a drag start only 100 ms after the press; the rubberband took it
first): the drag source now claims the press. Locations in any order by
dragging them in the sidebar (Move Up / Move Down too, kept in
`settings.json`), and Undo/Redo of file operations (Ctrl+Z, Ctrl+Shift+Z,
the folder menu; five steps). Checked by unit tests and headless runs on
an ext4 scratch folder (move, copy, rename, new folder, trash, toast Undo,
redo); real mouse drags and keys are for the owner to try.

In 1.2.1: in the Flatpak about 60%
of double clicks on a picture opened nothing and the next one worked. The
click log added for it (`CATALOGGER_CLICKS=1`, removed after) showed every
double click counted: the open failed. `flatpak-spawn --host gio launch`
sends a D-Bus activatable app (Loupe) `Open` and exits without waiting; when
the app was not running, the call was lost and it started with no window.
Now such an app gets `org.freedesktop.Application.Open` by `gdbus call`
on the host, waited for on a worker (`apps.rs`, `HostLaunch`), `gio launch`
for the others and as the fallback, both with the window's activation
token; a failure shows a toast. Checked headless in the Flatpak's sandbox
(debug binary, GNOME 51 runtime, Loupe not running): 1.1.0 left Loupe with
no window 2 of 2, the fix opened it 3 of 3. The owner tried it on the
desktop (debug binary in the Flatpak's sandbox): every picture opens.

Built and verified (unit tests + headless snapshots):
- Catalog chooser at start (new / open / recent); catalog = portable folder.
- Add disk or folder (UUID identity), per-disk and global excludes, scan with
  progress and stop, rescan disk / folder. Adding a disk folds in its folders
  already in the catalog as disks; adding a folder of a known disk opens it.
- Browse (grid with thumbnails, list), path bar, Back/Forward with history,
  search across disks (list shows Location, `tag:` terms, best matches
  first), offline browsing
  and search, attach/detach detection.
- Excluded folders: "not indexed" emblem, matching pattern in tooltip and
  banner (Exclude Settings button), live listing when attached, hide switch in
  Preferences (shown by default).
- Thumbnails made while browsing (folder on screen, first 300 search results);
  Make All Thumbnails per disk. Scans only index.
- File ops with the catalog kept in step: new folder, rename, copy/cut/paste
  (across disks), trash (with Delete Permanently offer), delete, drag and drop
  (inside, out to other apps, in from Files), Open With (portal chooser);
  folder sync on open picks up outside changes and follows outside renames.
- Tags (catalog schema v2): dialog, dots, sidebar section, `tag:` search, kept
  across moves, copies and recognisable outside renames.
- Inspector (Ctrl+I): right pane with details, tags set in place (the Tags…
  dialog is gone), identical copies; follows the selection or the folder.
- Catalog folders on a disk (schema v4, `catalogger.db`, old `catalog.db`
  renamed on open): never indexed, shown with a lock, protected from open,
  rename, move, copy, delete.
- Notes (schema v5): written in the inspector, pencil mark, searched with
  names (`note:` for notes only), snippets in results, kept like tags.
- Exclude from Index… / Include in Index in the item menu: this folder or
  every folder of its name, contents out of the index at once after a
  confirmation with counts (their marks kept until Clean Up, since
  2026-12-16); include rescans (or waits for the disk) and gives them back.
- Big catalogs (2026-12-12, measured on 1.84 million entries): lists load on
  a worker with a second connection and spinners, search limits before
  sorting, the type filter uses the `ext` column (schema v6, migrated on a
  worker), only the view in use holds the model, thumbnails decode on a
  worker. Numbers in `DEVELOPMENT.md`.
- 2026-12-12: search waits 1 s after the last key (Enter at once, 2
  characters), This Folder scope and Preferences → Application (Search In,
  Search While Typing); Identical Files shows its own messages, says which
  disk to attach and follows changes; settings patterns apply at once; zoom
  (Ctrl++/−/0, Ctrl + scroll); folders and flat view (now subfolder contents) load by pages as one
  scrolls (keyset paging as Roost, no cap; Ctrl+A and Show in Folder load
  what they need).
- Exclude Hidden Folders (Preferences; on in new catalogs, off in older
  ones until switched on): dot folders stay listed, not indexed.
- Show Hidden Files (off by default; Ctrl+H, folder menu, Preferences →
  Application): dot names hidden from folders, subfolder contents and search.
- Identical Files chooses the copy modified longest ago to keep by default
  (the owner's choice 2026-12-13; it was the newest before).
- 2026-12-12: writes during a scan wait for its commit (BEGIN IMMEDIATE; no
  more "database is locked"); a running scan follows new excludes; the scan
  can exclude a folder at once; the Add dialog lists top folders
  with switches (system folders off); removing a disk counts what is lost
  and refreshes Identical Files; Back Up / Restore (database only); Open
  With as in Files (own chooser, Always use, defaults per type; Flatpak
  permission `--talk-name=org.freedesktop.Flatpak`).
- 2026-12-12: Locate… for a disk not found; WAL kept small (64 MB limit,
  checkpoints); schema v7 slims the ext index; Restore a Backup… from the
  start page, dated replaced databases (last three); the operations box
  (copy, move, trash, delete: bar, speed, time left, Stop, queue); Identical
  Files' per-set progress and one button for the 100 sets shown; errors
  summed up by reason.
- 2026-12-12: Move to Trash asks (Move to Trash / Delete Permanently /
  Cancel) and says what loses tags or notes (since 2026-12-16 it no longer
  asks: a toast with Undo); Identical Files has a pill for
  all sets and a button per set in its header; Stop is a × with tooltips;
  the scan box's exclude button is gone (the owner found it confusing);
  Back Up / Restore moved from the main menu to Preferences → Backup.
- 2026-12-12 (later): notes saved when left, with Undo for several items;
  the path bar no longer goes missing after a search; inspector tags flow
  side by side ("Show All" past 12), rows show "+N" past five dots; a Tags
  page replaces the sidebar tag list (rename with merge, colour, delete,
  new, Add to Search / Search Without); Roost's query language in search
  (`OR`, `-`, parentheses, `is:`, tag names by plain words) with an error
  line and tag suggestions while typing; a Tags button in the search bar
  ticks several tags joined by Any or All, with a search field for tags;
  a click on the disk already chosen opens its top folder; Identical
  Files' buttons read Keep Selected.
- 2026-12-15 (not released): **Keep Selected is faster.** A copy whose
  size, mtime and inode are still as cataloged (`dupes::unchanged`), with
  the kept copy as cataloged too, keeps its stored BLAKE3 hash and goes
  without being read; the rest are compared byte for byte as before. Network
  disks are always compared; Preferences → Identical Files → Compare Every
  Copy Before Trashing (off) brings back the full check. What it no longer
  catches: an edit that keeps size, mtime (whole seconds) and inode. Checked
  by a unit test and headless (two copies trashed without reading).
- Tabs: own history per tab, open in new tab (middle click, Ctrl+Enter,
  menus), drops on tabs, reopen closed, remembered per catalog.
- Show Subfolder Contents (Ctrl+B, 2026-12-13, as Roost; it replaced Flat
  View): subfolders, the folder's own files, then the files below under an
  "In Subfolders · N" band (list view) or with their subfolder under the
  name (grid). The file type filter (folders, subfolder contents, search),
  chips, kept per history place; long lists get thumbnails by scroll position.
- 2026-12-13, the six plans of the day built (tests, headless snapshots;
  released in 0.2.0): a divider across the grid for subfolder contents; star
  ratings (schema v8: inspector, keys 0–5, item menu, list column, sidebar
  Ratings group, "★★★★ and up" in the filter, `rating:` / `is:rated`
  search, Undo); custom thumbnails (schema v9: from the clipboard or a file,
  files and folders, kept in backups and copies); folder covers in the grid
  (schema v10 indexes, made for folders on screen, Preferences switch);
  waiting signs (line, "Loading…" / "Reading from …", 300 ms minimum
  spinner, crossfade, "Loading more…", thumbnails fade in); several windows
  (Ctrl+N, one catalog per window, shared settings and clipboard, other
  windows sync after a file operation, asks before closing during one,
  desktop action `--new-window`); Clean Up Catalog (Preferences →
  Maintenance: check, search index tidy, unused thumbnails, compact; offered
  after a big removal).
- 2026-12-13 (released in 0.3.0): a double click that sometimes
  did nothing (the row was redrawn between the presses, e.g. a thumbnail or
  cover just read, and GTK lost the count) is now counted by the view
  (`ui/dblclick.rs`), by event times, so a busy window no longer loses it
  either. The owner tried it with `cargo run`: normal clicks work; the busy
  case is not tried yet. Rename selects the name without its extension
  again (the dialog's focus selected all of it; `ask_name`), checked in a
  headless snapshot. New File… (Ctrl+Alt+N, folder menus: empty file,
  `New File.txt`, selected after) and Copy/Cut/Paste with other apps
  (`ui/clipboard.rs`) built with the plans' defaults; checked headless
  (another GTK app's copy and cut pasted in, Catalogger's cut read by it),
  not yet with the real Files.
- 2026-12-13 (released in 0.3.0): **Source** built from its plan
  with the proposed defaults (the owner: "kerjakan rencana source dengan
  default yang diusulkan"): schema v11 (`sources`, `sources_fts`), the
  inspector's Source field (several items, Undo), Open Source / Copy Source
  Address, a Source list column hidden at first with a new Columns menu
  (header right click, folder menu), `source:` / `is:sourced` search, kept
  through copies and outside renames, and filled from files' own
  `user.xdg.origin.url` (Chrome, wget, yt-dlp; Firefox writes none) by
  scans, folder sync and Catalogger's copies, which carry the attribute
  along. Checked by unit tests (attributes on tmpfs and ext4) and headless
  snapshots; opening a link (portal / browser) and the header right-click
  menu need a real desktop. `carry_marks` now also carries an item with
  only a rating (it lost it before); delete and remove questions count
  ratings and sources as marks. Not one file on this machine carries the
  attribute today (Firefox).
- 2026-12-13 (released in 0.3.0): **merging folders** built from
  its plan with the defaults (the owner: "kerjakan semua dengan jawaban
  bawaan"). A paste or drop whose names are taken asks first: Cancel /
  Keep Both / Merge, with “Files with the same name”: Rename (default),
  Replace, Skip; files alone: Skip / Replace / Rename. Merged items keep
  tags, notes, ratings, sources, thumbnails and hashes; a merged move
  removes the source folder only once empty; Replace writes beside and
  renames over. Unit tests (copy, move, another disk, from outside, Skip,
  a stopped Replace, catalog folders) and headless (both questions, Merge
  with Skip, Replace, Keep Both, Cancel); not yet with a real mouse drag.
- 2026-12-13 (released in 0.3.0): **Import File Properties…**,
  temporary (the owner: "ikut semua jawaban bawaan, kerjakan"): a folder's
  menus read Roost Electron's new **Export file properties…** (tags, source,
  note, timeline into the note, subtitles written beside their files); every
  file must be found or nothing changes (Import Stopped lists them; since
  2026-12-16 the files found are imported and the rest listed, below). Format
  and removal in `ARCHITECTURE.md`; the Roost half is in `../roost-electron`
  (ADR-0081, committed and pushed there). Checked by unit tests and a headless run
  (the stop dialog, tags, note, `film.srt` written and cataloged); the file
  chooser needs a real desktop.
- Identical files (schema v3): staged hashing as the last phase of a scan (no
  job of its own), notice with the scan's toast, sidebar row, Review window
  (keep one with byte check / ignore), badge, smallest size in Preferences.
- Flatpak builds; in the sandbox UUIDs come from UDisks2 and match the host.
- App icon: the owner's "stacked drawers" design (`Catalogger-ikon/`).

Not verified: a real USB disk being plugged and unplugged (only simulated by
moving a path-identified folder); very large disks; clipboard and keyboard
shortcuts; real mouse drag and drop (only the drop handling, via the test
hook); Open With's chooser and the desktop notification (headless has no
portal); the released Flatpak itself (built and published, not run).

Machine state: an older test Flatpak of 0.1.0 (before the 2026-12-10
features) is still installed for the user from local remote
`catalogger-local`, not the released one (`flatpak --user uninstall
com.digitalku.catalogger`; `flatpak --user remote-delete catalogger-local`
to remove, then install from `digitalku`; the owner has not said).

## Owner decisions (2026-12-10)

- The catalog is a folder (index + thumbnails + anything needed), portable;
  every start asks which catalog to open. No auto-open.
- Excluded folders stay visible and browsable; their contents are never
  indexed.
- Files are searchable with thumbnails when the disk is away; opening needs it.
- Catalogger should be used as the file explorer so changes are recorded at
  once; scans cover changes made elsewhere.
- Distribution: the Digitalku Flatpak remote only, never Flathub.
- Testing: `cargo run`; no Flatpak builds until release time unless asked.
- Catalog folders are recognised by their contents (`catalogger.db`), never
  by a name suffix; their names are free. On a disk they are shown but
  protected: never indexed, opened, renamed, moved or deleted (2026-12-11).
- **New feature requests are written as a plan in `docs/plans/` first.** Build
  only when the owner explicitly says so ("kerjakan …").

## Next

Protected catalog folders, notes, exclude from the menu and the big-catalog
work (2026-12-11/12) are checked by tests and headless only; all of it is
committed and pushed to github.com:digitalku/catalogger (main). The later
2026-12-12 work (notes, path bar, tag layout, Tags page, query search, Tags button) is
checked by tests and headless only, committed and pushed too; the
suggestions popover is checked by its printed offers only (headless
snapshots do not show popovers). The Tags page was taken out for the
sidebar list and put back the same day: with the Tags button in the search
bar, the owner wants no tag list in the sidebar.
The search bar's Tags button (several tags, Any / All, as Roost) is built
the same day; its popover is checked through `tagview` only.
On 2026-12-13 Show Subfolder Contents replaced Flat View (tests, headless
snapshots of both views, paging checked on /usr/lib's 3,005 + 5,626 rows).
The owner tried it with `cargo run`: the list view was right. The grid fit
one column because a long subfolder line widened every cell; that line is
now cut at the start. GTK's column view section headers were
tried for its band and dropped: they crash GTK 4.22 when the rows change
(`ARCHITECTURE.md`). The six plans written the same day were built on the
owner's word ("kerjakan semua perencanaan tadi"), in this order: grid
divider, ratings, custom thumbnails, folder covers, smoother loading,
several windows, all released in 0.2.0. Needs a real desktop
(`cargo run`): keys 0–5, Set Thumbnail from Clipboard and from File… (the
headless check sets a file directly), Open in New Window on a recent row,
the desktop icon's New Window, dragging between windows, closing a window
while a copy runs. The two-step `set_rows` of the loading plan was left
out after measuring (`DEVELOPMENT.md`). Clean Up Catalog was planned
and built the same day (the database never shrinks by itself after
deletions): test of the whole cleanup, headless run on a 102,616-entry
catalog; not tried on the 1.84-million-entry one (not built on this machine
now), and not yet with a catalog SQLite finds damaged or a full disk.
Open With in the Flatpak (host apps via flatpak-spawn and /run/host) is
untested: only `cargo run` and headless were tried.
On 2026-12-16 the owner found Open With in 0.3.0 (Flatpak) lists no Flatpak
app (TuxPlayer, Shotter, HandBrake…): the sandbox hides /var/lib/flatpak even
with `--filesystem=host`. The manifest now adds `/var/lib/flatpak:ro` and
`xdg-data/flatpak:ro` (not released); checked only with `flatpak run
--filesystem=…` reading the .desktop files, not in a rebuilt app.
On 2026-12-14 search results by relevance were planned and built on the
owner's word (`rank.rs`, `CATALOG.md` → Search): unit tests, headless
snapshots of grid and list, timings on the 1.86-million-entry catalog
(`DEVELOPMENT.md`); not yet tried by the owner with `cargo run`.
On 2026-12-16 five plans were written and built on the owner's word
("kerjakan semua"), not committed: words in the folders above in search
(`pajak kos` → `Pajak/Kos`, `CATALOG.md` → Search), more telling search
results (bold matches, where each result is, Location second, disks away
marked, "Best 2,000 of 48,213"; type chips left for later), Copy Path
easier to find (item menu beside Cut/Copy, inspector button, the open
folder's path, path bar crumb menu), right-click menus at their full size
(shown on the next idle, beside the click), and nothing forgotten until
Clean Up Catalog (schema v12 `gone`: items gone from a disk keep their
tags, notes, hashes and thumbnails and get them back if they return; Move
to Trash without a question, its toast with Undo). Checked by unit tests
(85), headless snapshots (search grid and list, a disk away, the tag line,
trash without a question, Undo with the tag back, the Maintenance row),
menu sizes printed by the `menu:` step, and timings on the 1.86-million
catalog (`DEVELOPMENT.md`). Not tried: `cargo run` by the owner, a real
restore from Files' Trash, Undo on a USB disk and in the Flatpak (it
trashes through the portal there; Undo looks in the host's
`~/.local/share/Trash`), the "disk not attached" Copy Path toast.
Later the same day five more were planned and built on the owner's word
("kerjakan semua yang tadi"), not committed: each catalog keeps how it is
shown in its folder (`settings.json`, `CATALOG.md`; Show Hidden Files,
Folder Covers and Search In moved to Preferences → This Catalog → View),
search keeps its own view, the grid gets Huge and Giant and the list
Compact (zoom saved by name; Large Thumbnails makes 512 px ones), the
list's Name and Location fit their text with a sideways scroll and
Location cut at its start (widths dragged by hand kept, Reset Column
Widths), and Identical Files is a page in the window that keeps its place
after Keep Selected (the jump to the top came from the focused button
being hidden and the dialog being rebuilt). Checked by unit tests (89),
headless snapshots (search list beside a browse grid, Giant with 512 px
thumbnails, Compact, a kept width, two catalogs with their own settings,
the page's tab restored, Keep Selected on set 21 with the view still,
Show in Folder and Back to the same place, one set, the all-sets button),
and the fitting's time on the 1.86-million catalog (6 ms). Not tried:
dragging a column border (no headless drag), `cargo run` by the owner,
a catalog folder on read-only media.
After the owner asked the same day, the Identical Files page opens at once
(a spinner) and reads its sets on a worker, building their groups a few at
a time: with 3,300 sets no stall over 55 ms instead of 155 + 248 ms
(`DEVELOPMENT.md`).
Trying it with `cargo run`, the owner found a file moved to the Trash stays
listed until the folder is loaded again: a regression of this work
(`apply_outcome` panicked on a state borrow held across a `match`), fixed
on the owner's word and checked headless (Move to Trash and Undo, Delete
Permanently, New Folder, Rename, Paste in grid and list, Move to Trash
from search results; no panic). The owner also asked for Open Catalog… to
open a new window instead of replacing the catalog shown: built (New
Catalog… and the toast's Open Catalog too; on the start page they open
there), checked headless with four catalogs (`opencatalog:`,
`newcatalog:`, `windows`); the file chooser itself not tried.
After 1.0.0 (not released): Identical Files has **Attached Locations Only**
(per catalog, off by default), showing only the sets with a copy to trash
on the disks attached now; the subtitle says "1 of 3 sets", the page says
when none is left, and it follows disks coming and going (mounts, and a
disk known by its path when the view reloads). The Tags and Identical
Files pages no longer select a disk in the sidebar when it is rebuilt.
Checked by a unit test (90) and headless (two disks, one or both away,
back again, the switch kept in `settings.json`); not tried with a real
USB disk being plugged in. With copies shown on disks away, the all-sets
button reads **Keep Selected in Attached Locations…**, and the line under it
and its question say the copies on disks that are not attached are
skipped (nothing is trashed later by itself; the owner chose this over
turning the switch on by default, 2026-12-16; checked headless).
Built the same day on the owner's word: the search bar's Tags menu
follows the scope (This Location, This Folder: only the tags there, with
their counts there, read on a worker each time it opens with
`db::tag_counts_within`; 4–41 ms on the 1.86-million catalog), and what the
catalog holds is called a **location** (Add Location…, Locations, All
Locations / This Location, Location Menu, Attached Locations Only…; the
physical disk keeps its name in its sentences), each with the icon of
what it is (`sidebar::location_icon`: a folder, a whole disk, removable
under /media, a network folder) in the sidebar, path bar, tabs and status
pages. The search column Location is now **Folder**, as in subfolder
contents, and the inspector's Location row Folder, its Disk row Location;
the location properties' Location row is Path. Checked by unit tests (92)
and headless (the menu in each scope, a ticked tag outside the folder, an
empty folder; /dev/shm as a whole disk beside a folder location, search
columns, inspector, tabs, properties); not tried by the owner. The
inspector's Identical Copies moved up, under the details and before Tags
(the owner's word; checked headless).
The inspector's Notes box grows with its text, from 72 px up to three
times that (216 px) before it scrolls (`fit_note_soon`), at the owner's
word the same day.
In 1.3.0: **Import File Properties
imports what is found** (planned and built on the owner's word, defaults
taken): files not found are skipped and listed in **Properties Imported**
(Copy List), a subtitle that is missing or would land on a different file
skips only that subtitle, with the disk away the marks are imported and the
subtitles wait; nothing found → **Nothing Imported**, nothing changed.
Checked by unit tests (103) and headless (both dialogs, tag, note and
`film.srt` of the file found; no tag made for files skipped); the owner
has not tried it with a real Roost export.
Also in 1.3.0, planned and built on the owner's word: **the inspector's
tags**. A click on a chip's name searches its
tag (All Locations); its right click offers Search for, Add to Search and
Search Without (while searching), Search in New Tab, Take Off / Put on All.
The **Add** list of offered tags is gone: the **Add a tag** field opens a
list on focus, Recent (eight, per catalog in `settings.json`
`recent_tags`, filled up with the most used), and while typing the tags
holding the text with Create “…” (`ui/tagfield.rs`). Checked by unit tests
(104) and headless (the list printed for Recent, typing, a row taken,
chip click, menu items in and out of a search, Search Without, a new tab,
Take Off, `recent_tags` written); the popover itself is not in headless
snapshots, and a real mouse, long press and the look of the list are for
the owner to try with `cargo run`. Trying it, the owner found a click on the
field opened nothing: the focus `enter` ran before the window named the
field as its focus (headless had filled the list directly). Now it opens a
turn later, and a click (capture phase) opens it again after Escape;
checked headless with the focus moved away and back (`tagblur`,
`tagfocus`).
In 1.3.1: the owner found
the window often stuck after writing a note on many selected items (12).
Saving on leaving the note redraws the items' rows; with the focus moving
into the files, the row taking it was replaced mid-move and GTK looped on
`gtk_widget_get_parent` criticals (64 MB of them in a headless run; gdb
put the first in `grab_focus` of the grid). The note and the source now
save a turn after the focus has left (`fill_inspector` still saves first,
so nothing typed is lost). Checked headless on 12 pictures: four notes and
a source on all of them, a note left for the tag field, and three rounds of
tags put on, made and taken off, with no critical.
Defaults taken for open questions are listed in `plans/README.md`; the owner
should try them with `cargo run` (drag and drop, Open With, Back/Forward
keys and mouse buttons need a real desktop).
