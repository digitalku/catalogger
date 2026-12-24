# Plans

Features agreed with the owner but **not built**. Build one only when the
owner says so; then move what is built into the main docs and delete the plan.

Waiting for the owner's word: none.

Built on 2026-12-24 after 1.5.0: a new folder selected and in view; typing
finds among the items on screen (as Directory Opus, the owner's idea) and no
longer opens the search; a redrawn row keeps the focus and the scroll.

Built on 2026-12-20 for 1.5.0: the location's real name in the search
scope ("In “Projects”" for This Location; This Folder stays, the owner's
wish), and **This Folder, Including Not Indexed**: This Folder's search
plus the not-indexed matches read from the disk, with the defaults below.

Built on 2026-12-20 after 1.4.0: Exclude Code Files from Index, by
extension only (the owner's choice), replacing Hide Code Files from Search
(1.4.0: code files hidden in search, asked as Alfred on macOS leaves
developer files out; moved to Preferences, then replaced the same day, as
the owner wanted them out of the catalog to keep it small).

Built on 2026-12-17 after 1.3.3: desktop notifications withdrawn once seen
(the window active again, Identical Files opened, the catalog or window
closed), so the dock's badge goes; the "Done" of long operations too.

Built on 2026-12-17 after 1.3.2: Identical Files remembers the copy chosen
in each set while the window is open (Show in Folder then Back kept the
scroll but lost the choices).

Built on 2026-12-17 after 1.3.1: Identical Files' smallest file checked in
KB (64 KB steps, Page Up/Down 1024 KB, no MB shown beside it).

Built on 2026-12-16 after 1.2.1: Import File Properties imports the files
found and lists the rest (defaults below); then the inspector's tags: a
chip's name searches its tag (right click: more searches), and the Add list
gave way to the tag field's list (Recent on focus, matches while typing).

Built on 2026-12-16 after 1.1.0: locations in any order by dragging, and
Undo/Redo of file operations (Ctrl+Z), both with the answers the owner
agreed (below).
Built on 2026-12-16 after 1.0.0: Identical Files' Attached Locations Only,
the Tags menu following the scope, and locations instead of disks (with
their icons).
Built on 2026-12-16 (last): the view follows file operations again (a
regression of that day, fixed) and Open Catalog in a new window. Built on 2026-12-16 (later): each catalog keeps its own settings
(`settings.json`), search keeps its own view, a bigger grid and smaller
list (with Large Thumbnails), the Location column as wide as its text, and
Identical Files as a page. Built on 2026-12-16: words in the folders above in search, more telling
search results (type chips left for later), Copy Path easier to find,
right-click menus at their full size, and nothing forgotten until Clean Up
Catalog (with Move to Trash at once and Undo). Built on 2026-12-15: faster Keep Selected. Built on 2026-12-14: search results by relevance. Built on 2026-12-13: the grid divider, star ratings, custom
thumbnails, folder covers, smoother loading, several windows, Clean Up
Catalog, New File, Copy/Paste with other apps, Source, merging folders and
Import File Properties (temporary, with Roost Electron's export); their open
questions are in the table below.

## Open questions left from the built plans

Each was built with the default shown; the owner may still decide otherwise.

| Question | Built as |
| --- | --- |
| Backspace: parent folder or Back? | Parent folder (as before); Back is Alt+Left |
| Duplicates: 1 MB smallest file checked? | 1 MB, adjustable in Preferences, in KB since 2026-12-17 |
| Identical Files: Ctrl+click or middle click on Show in Folder opens a new tab? | Not built |
| Identical Files: the chosen copies kept after the app closes? | No, in memory only (the owner's choice, 2026-12-17) |
| Duplicates: keep "Hash Every File"? | Dropped (it would make every scan read every file) |
| Adding a folder of a disk already in the catalog | Nothing is added; a toast, and the folder opens inside that disk |
| Open With: a key (Ctrl+Enter)? | No key; item menu only |
| Single click to open (Preferences)? | Not built; double click only |
| Show Subfolder Contents (replaced Flat View 2026-12-13): key | Ctrl+B |
| Show Subfolder Contents and filter after leaving the folder | Stay on, saved per history place and tab; reset when a catalog opens without saved tabs |
| Show Subfolder Contents: marking where subfolder files start in the grid | A divider across the whole grid width, "In Subfolders · 5,626" (built 2026-12-13); the line under each such file naming its subfolder stays |
| Show Subfolder Contents: one band or a heading per subfolder (list) | One band, as Roost; the Folder column names the subfolder |
| Keep Flat View (files only) too? | No; replaced |
| Subfolder files: path order or by name across subfolders? | Path order (each subfolder's files together; by name over a disk needs a new index) |
| Thumbnails of long lists | First 300, then the rows in view (+200) when scrolling stops |
| A `type:` search term | No; the filter button applies to search |
| Tabs: remembered for next time? | Yes, in the catalog folder's `settings.json` (on this machine until 2026-12-16) |
| Tabs: what Ctrl+T opens | A copy of the current place |
| Ctrl+Enter | Open in New Tab (not Open With) |
| Closing the last tab | Not possible |
| Inspector: shown at first start? | Hidden; Ctrl+I or the header button |
| Inspector: key | Ctrl+I |
| Keep the Tags… dialog too? | No; "Tags…" opens the inspector with the tag field focused |
| Copy a catalog folder from Catalogger (a backup)? | Not allowed; copy it with Files while it is closed |
| Show in Files on a catalog folder | Allowed |
| Move/rename a folder holding a catalog that is not open | Allowed |
| Plain search also looks in notes? | Yes; `note:` for notes only |
| Several items with different notes | Shown as differing; "Replace for All…" asks first |
| Notes: formatting, or written to the disk? | Plain text, in the catalog only |
| Inspector width remembered? | No (`AdwOverlaySplitView` has no handle); 260–340 px |
| Exclude from the menu: default scope | Only this folder (path pattern); every folder of its name is the other choice |
| Exclude: an "every disk" scope, Undo, inspector button, key? | None of them; Preferences has every-disk patterns |
| Search with more than 2,000 matches: which are listed? | The best 2,000 by rank (relevance, 2026-12-14); the first 2,000 found when there is nothing to rank by |
| Search order: `Wallpapers` as the word `wallpaper` | Yes (trailing `s` / `es`), from rank 3 on |
| Search order: folders before files | At every rank |
| Search order: bands | One, "Other Matches · N", after the exact matches |
| Search order: a switch back to name order | No |
| Search order: one-letter words | The first 20,000 found, ranked (ranking all took 0.7 s) |
| Where the loading spinner sits | Header (search bar for search); a spinner page when the place changed |
| Schema v6 (`ext` column) | Yes, migrated on open on a worker with a dialog |
| Stall timer kept in the code | Yes, `CATALOGGER_STALLS=1` |
| Identical Files: a set whose other copies are all away, hidden? | No by default; Attached Disks Only (2026-12-16) hides the sets with nothing to trash now |
| Attached Locations Only: whole sets or rows of copies away? | Whole sets with fewer than two attached copies; a set shown still lists its copies away |
| Attached Locations Only: default, where kept, the sidebar count | Off; per catalog (`settings.json`); the sidebar counts all open sets |
| Tags menu: This Location too, or This Folder only? | Both |
| Tags menu: a ticked tag with none there | Listed with 0 |
| Tags menu: items in hidden folders when Show Hidden Files is off | Not counted, as the search |
| Import File Properties: a different file where a subtitle goes | Only the subtitle is skipped; its file's properties are imported |
| Import File Properties: disk away with subtitles | Tags, sources and notes imported; the subtitles wait for the disk |
| Import File Properties: result with skips | A dialog with the list and Copy List (a toast when nothing was skipped) |
| Inspector tag chip: scope of its search | All Locations, as other tag links |
| Inspector tag chip: a right-click menu besides the click | Yes (Search for, Add to Search, Search Without, Search in New Tab, Take Off) |
| Tag field: how many recent tags, kept where | Eight, per catalog (`settings.json`), filled up with the most used |
| Tag field: what counts as used | Put on from the field or a chip's + / Put on All; not copies, merges or imports |
| Tag field: Enter with no row chosen | As before: the tag of that name, or a new one |
| The word for what the catalog holds | Location (Source is the download address) |
| Locations: attached / not attached | Kept |
| The search column Location, the inspector's Location and Disk rows | Folder; Folder and Location (the inspector's Location row showed the folder an item is in, not a full path) |
| A folder location's icon | The folder, whatever disk it is on |
| Attached Locations Only on by default, or the switch turned around? | No (the owner, 2026-12-16): every disk shows, attached or not, as the catalog's idea; only the all-sets button's words say it acts on attached disks |
| Patterns from the settings: ask first? | Yes, when they match indexed folders |
| Search: pause before searching | 1 s (the owner's choice); Enter at once |
| Search: fewest characters while typing | 2 |
| Search In: default, kept where | All Disks; with the catalog (its `settings.json`) |
| This Folder includes subfolders? | Yes |
| Preferences layout | Two pages: This Catalog, Application |
| Zoom levels | Grid six (Small, Medium, Large, Extra Large, Huge, Giant), list four (Compact, Small, Medium, Large); per catalog, saved by name |
| Long lists: page sizes, when the next | First 1,000, then 2,000; within about two screens of the end |
| Select All in a list not fully loaded | Loads the rest first; asks above 50,000 rows |
| Search results paged too? | No, the first 2,000 |
| Flat view cap (now subfolder contents) | None (replaced streaming and its 200,000 cap) |
| Exclude Hidden Folders in catalogs made before it | Off until switched on (asks first); on in new catalogs |
| Hidden files too? Per disk? | No, folders only, every disk |
| Identical Files: the copy kept unless another is chosen | The one modified longest ago (the owner's choice, 2026-12-13; it was the newest before; equal times: the one cataloged first) |
| Show Hidden Files: kept where, keys | With the catalog; Ctrl+H, the folder menu, Preferences → This Catalog → View |
| Search and subfolder contents hide hidden files too? | Yes, and what is inside hidden folders |
| Open With: the Flatpak permission | Added (`--talk-name=org.freedesktop.Flatpak`, `host-os:ro`, `host-etc:ro`) |
| Open With: Always use at first, defaults per type, kept where | Off; per content type; on this machine; the system's defaults untouched |
| Removing a disk: keep tags and notes for when it comes back? | No; a backup is the way back |
| Backup: a folder or a file, compressed, thumbnails on restore | A folder (opens as a catalog); not compressed; thumbnails emptied on restore |
| Remind when no backup for a while? | No, Last Backup in Preferences |
| Add dialog: system folders off, top level only | Yes, when present; top level only |
| Locate: sample, the "few match" line, suggest by itself, scan after | 50 files; under half asks with Use It Anyway; no; offered in the toast |
| WAL limit; the slimmer ext index | 64 MB; replaced (schema v7) after measuring |
| Replaced databases kept on restore | The last three, dated |
| Operations started while one runs; time left; notification | Wait in line; after 3 s; when it took over 10 s and the window is not focused |
| Keep Selected: a switch to compare every copy byte for byte | Yes, Preferences → This Catalog → Identical Files, off |
| Keep Selected: the stored inode in the check | Yes, where stored (copies made by Catalogger have none: size and mtime only) |
| Keep Selected: copies on network disks | Always compared byte for byte |
| Identical Files: sets per page, the all-sets button | 100 sets (the owner's choice); asks first with count and size |
| Exclude from the scan box stops the scan going in | Yes, at once |
| Move to Trash: ask first? | No, at once with a toast and Undo (the owner's choice, 2026-12-16), even for many items or big folders; Delete Permanently still asks |
| Note: Escape saves or throws away what was typed? | Saves and leaves (nothing typed is lost) |
| Note on several items: ask first, or Undo? | A toast with Undo (8 s) |
| Inspector: offered tags before "Show All" | 12 |
| Tag dots in a row before "+N" | 5 |
| Search: plain words also match tag names? | Yes, as Roost |
| Tags button: the rule at first | All |
| Tags button: counts under All | The whole catalog's (not narrowed to the results) |
| Tags button: a key | None |
| Tags page: tag groups (Roost's left column) | No; one flat list |
| Tags page: a key to open it | None; the sidebar row |
| Search: `ext:`, `size:`, `modified:`, `disk:` fields | Not built; a plan of its own if wanted |
| Ratings: stars on grid tiles? | No (as Roost); list column and inspector |
| Ratings: keys 0–5; folders rated too? | Yes, on the file views only; yes |
| Ratings: where they are found | The sidebar's Ratings group (exact, all disks, no Unrated row) and the filter button's "★★★★ and up" for the folder, folders still listed (the owner's choice); `is:unrated` in search |
| Ratings: Undo for several items; sort by rating | A toast with Undo; no sort (a plan of its own) |
| Custom thumbnails: folders too; in backups | Yes; yes (only the custom ones are copied) |
| Custom thumbnails: clipboard item with no picture there | Greyed out (also takes a picture file copied in Files) |
| Custom thumbnails: drag a picture onto the inspector; a key | Neither |
| Folder covers: look | Pictures over the folder icon's front (as Dolphin); one fills it, two to four in a 2×2; one at the smallest zoom |
| Folder covers: which pictures; make missing ones | Own newest first, then subfolders in path order; yes, after the folder's own, for up to 200 folders on screen |
| Folder covers: list view; switch | Plain icon; Preferences → This Catalog → View → Folder Covers, on |
| Loading: a line at the top, "Loading more…" pill, thumbnails fade in | Yes, yes (bottom of the list), yes; none with the system's animations off |
| Loading: first rows before the rest (two-step `set_rows`) | Left out after measuring (opening already under 100 ms) |
| Several windows: what a new one shows; the same catalog twice | The welcome page; not allowed (its window comes to the front) |
| Several windows: Open Catalog when this window has one | A new window (the owner's wish, 2026-12-16); New Catalog… and the toast's Open Catalog too; on the start page it opens there |
| Open Catalog: another catalog in this window | Close Catalog first, then the start page; no extra item |
| Open Catalog: reopen every window's catalog at the next start | No; one window with the start page |
| A panic in a callback: caught so the window carries on? | No; it stays loud, the tests catch it |
| Several windows: reopen them all next start; scans in two at once | No; allowed |
| Several windows: shared settings | Recent catalogs, backups, apps, Search While Typing; what belongs to the catalog (views, zoom, columns, inspector, hidden files, covers, Search In, tabs) goes with its window's catalog; size per window |
| Several windows: closing one while its operation runs | Asks (Keep Window / Stop and Close) |
| Clean Up Catalog: name, where | Clean Up Catalog (the owner's choice); Preferences → This Catalog → Maintenance, not the main menu |
| Clean Up Catalog: ask first; run by itself | Yes, with the space it needs; never, a toast offers it after Remove Disk or Exclude from Index (≥ 50 MB and a quarter unused) |
| Clean Up Catalog: damage found | Tell, point to Restore; change nothing |
| Clean Up Catalog: remove unused thumbnails; backup first; remember when | Yes; no (the old database stays whole until the swap); yes, in the row's subtitle |
| New File: a key | Ctrl+Alt+N |
| New File: starting name | `New File.txt` |
| New File: templates from `~/Templates` | Not built; empty file only |
| New File: open the new file at once? | No; selected only |
| Copy/Cut in Catalogger usable in Files? | Yes (desktop clipboard too) |
| After pasting files cut in Files, empty the clipboard? | Yes, as Files does |
| Source: name | Source |
| Source: the list column at first | Hidden; the Columns menu (list header right click, folder menu) turns it and the others on, per catalog |
| Source: what the cell shows | The site (`example.com`) as a link that opens with a click; the whole address in the tooltip; other text as it is |
| Source: filled from the file's attributes | Yes, by every scan (measured cheap: 0.9 µs a file), folder sync and Catalogger's file operations; not on network/FUSE disks |
| Source: origin or the page (referrer) | The origin, the page when there is none; then Windows' `HostUrl` / `ReferrerUrl` |
| Source: a second “Page” field | No, one source |
| Source: written into the file's attributes when typed | No, catalog only (as notes) |
| Source: attributes copied along by Catalogger's copies | Yes, best effort |
| Source: only links, or any text | Any text; only `http(s)://` is a link (Roost's rule) |
| Source: search (Roost has none) | `source:` and `is:sourced` / `is:unsourced`; plain words do not look in sources |
| Source: folders; several items | Yes; as notes (Replace for All…, a toast with Undo), not Roost's question |
| Source: drop a link from the browser onto a file; sort by source | Neither (plans of their own if wanted) |
| Merge: merge without asking, or ask? | Ask (Cancel / Keep Both / Merge), as Files |
| Merge: one question for all clashes, or one per item with “Apply to all”? | One for all |
| Merge: files of one name | Rename (the default, the owner's choice), Replace, Skip, by name only, no check for identical files (the owner's choice) |
| Merge: files alone (no folder) clashing: ask too, or “(2)” as before? | Ask (Cancel / Skip / Replace / Rename) |
| Merge: replaced files overwritten or to the Trash? | Overwritten, as Files (written beside first, renamed over) |
| Merge: marks of a replaced file | Tags joined; note, rating, source and custom thumbnail from the incoming file where it has them |
| Merge: remember the last answer? | No |
| Merge: a catalog folder of that name in the target | Never merged into (nor a catalog folder taken apart): kept with “(2)” |
| Merge: moving marked items into an excluded folder loses their marks (also before); catalog folders inside a copied folder are copied | Unchanged; plans of their own if wanted |
| File properties from Roost: how the files reached the disk | Roost's Export folder… (paths match); files renamed or moved since are found by BLAKE3 when the export has a hash |
| File properties: matching | Relative path + size; then size + BLAKE3 under the folder |
| File properties: comments without a moment | In the note, under “Comments” |
| File properties: what a file already has | Tags joined; Roost's source wins where it has one; Roost's note below a different note, nothing when already there |
| File properties: subtitle names, a different one there, Roost's own copy | `film.srt`, `film.<lang>.srt` / `film.2.srt` for more; the import stops; Export folder…'s copy under its Roost name is left |
| File properties: rating | Not imported |
| File properties: files with nothing to import | Still counted as not found |
| File properties: disk away | Tags, notes and sources only when the export has no subtitles; otherwise stops and names the disk |
| File properties: an ADR in Roost | ADR-0081, marked temporary, not parity |
| Words in folders above: always on, or a switch / `name:` field? | Always on with two words or more; no switch |
| Words in folders above: the disk's name counts? | No (a `disk:` field would be a plan of its own) |
| Words in folders above: `-word` leaves out what is inside such a folder? | Yes |
| Words in folders above: "kos in Pajak" before the Other Matches band? | Yes (rank 3) |
| Words in folders above: the matching folder bold in Location? | Yes (with the results look) |
| Search results: grid line | Where it is (folders; the disk at the top) instead of the size |
| Search results: bold matches in folder views when filtered? | No, search only |
| Search results: Location second, even if columns were moved? | Second when the window opens; moving it by hand holds |
| Search results: disks away | Drive emblem only, not dimmed |
| Search results: count every match past the limit | Yes, after the list shows ("Best 2,000 of 48,213") |
| Search results: type chips | Not built; the filter button covers it |
| Copy Path: where in the item menu; inspector button | With Cut and Copy; yes, beside Location |
| Ctrl+Shift+C with nothing selected | The open folder's path |
| Copy Path of a disk away | Its last path; the toast says "(disk not attached)" |
| Path bar crumbs: right-click menu | Open in New Tab, Copy Path, Show in Files |
| Right-click menus: where | Beside the click, top at the click |
| Gone items: Clean Up forgets those still in the Trash too? | Yes |
| Gone items: Delete Permanently parks? | No |
| Gone items: a file moved outside found elsewhere on the disk | Yes, by name, size and mtime when exactly one parked file matches |
| Gone items: Clean Up offered past how many? | 20,000 |
| Gone items: found by search? | No; nothing lists them |
| Move to Trash: Undo | In the toast (8 s), puts the items back from the Trash |
| Gone items: renamed outside within one scan | `carry_marks` kept (it matches by kind, size and mtime, any name); parking catches the rest |
| Catalog settings: a file or `meta` rows? | A file, `settings.json` (the owner's wish) |
| Catalog settings: which | Views, zoom, columns and widths, inspector, hidden files, covers, Search In, the Tags rule, tabs; Search While Typing, window size, backup folders and apps stay on the machine |
| Catalog settings: Show Hidden Files, Folder Covers, Search In in Preferences | Moved to This Catalog → View |
| Catalog settings: a restore brings back the backup's? | No; the backup holds a copy |
| Catalog settings: "use these for all catalogs" | No |
| Search view: Show Subfolder Contents counts as folders? | Yes |
| Search view: its own zoom? | No, one zoom per view type |
| Search view: items of tags chosen on the Tags page | The search view (it is a search) |
| Zoom: sizes above Extra Large; below Small | Huge 380 px and Giant 520 px; Compact (small text, tight rows) |
| Zoom: Large Thumbnails | A catalog switch, off (512 px, about four times the space); Make All Thumbnails makes the 256 px ones again (not those of pictures no bigger) |
| Zoom: a slider? | No, steps |
| Location column: fitted up to; Name too | 1,500 px; Name up to 600 px |
| Location column: cut where | At the start ("… › Pajak › Kos") |
| Location column: dragged widths | Kept per catalog; Reset Column Widths in the Columns menu |
| Location column: folder views | Name fills the width, as before |
| Identical Files: a page, a window of its own too? | A page like Tags, a history place; no window |
| Identical Files: a set kept | Leaves at once; the view stays, the next set takes its place |
| Identical Files: the sidebar row while it shows | Selected, as the Tags row |
| Location order: kept where | `settings.json` (the owner, 2026-12-16; no schema step, 1.1.0 still opens the catalog) |
| Location order: back to name order, keys for Move Up / Move Down | No; menu only (agreed) |
| Location order: where a new location goes; a disk taking over a folder | At the end; the folder's place |
| Dragging a location out (to Files, or to copy it whole); groups in the list | No; no (agreed) |
| Undo: steps back | 5 (the owner, 2026-12-16; Files keeps one) |
| Undo: Redo; undo of a copy | Ctrl+Shift+Z; the copies to the Trash (Redo puts them back from it) |
| Undo: ask before a big undo; marks in the same history; kept after closing | No; no (tags, notes, ratings, sources keep their toast Undo); no |
| Undo / Redo in the main menu | No; the folder's right-click menu and keys |
| Undo: a location removed or taken over | The whole history is emptied |
| Undo: Identical Files' Keep Selected | Not in the history (its own page and flow) |
| Code files: hidden from search, or left out of the catalog? | Left out of the catalog (the owner, 2026-12-20); Hide Code Files from Search (1.4.0) is gone |
| Exclude Code Files: by extension, or also folders such as `node_modules`? | By extension only (the owner: a `readme.md` inside stays findable; a pattern can still exclude such a folder) |
| Exclude Code Files: name, place, at first | "Exclude Code Files from Index", Preferences → This Catalog beside Exclude Hidden Folders, `meta` `exclude_code`; off, new catalogs too |
| Exclude Code Files: switched on with code in the catalog | Asks with the count; parked (marks back if turned off before Clean Up); a toast offers Clean Up |
| Exclude Code Files: switched off | Nothing at once; a toast offers Scan Now for the attached locations |
| Exclude Code Files: their sizes in folder sizes | Not counted, as excluded folders' contents (counting them was planned; scans that recount sizes from the catalog would drop them) |
| Exclude Code Files: links named like code (`libfoo.so`) | Left out too, as `is:code` counts them |
| Exclude Code Files: `json`, `yaml`, `xml`, `html`; lists editable | `json`/`yaml` are code, `xml`/`html` not; fixed in `filetype.rs` |
| Exclude Code Files: browsing an attached location | Code files still listed, read from the disk, dimmed as not indexed (the owner, 2026-12-20, after trying it) |
| Scope menu: "This Location" or the name | "In “Projects”" (cut at 24 characters, whole in the tooltip), with the sidebar's icon; This Folder stays (the owner); greyed out with no folder open |
| Scope menu: at a location's top folder | All items stay; In “Projects” and This Folder search the same there |
| Preferences → Search In | Unchanged: All Locations, This Location, This Folder |
| Including Not Indexed: a fourth scope or a check | A fourth scope, "This Folder, Including Not Indexed"; the button says "This Folder +" (the owner agreed) |
| Including Not Indexed: what is read from the disk | Only what the catalog cannot answer: the inside of excluded folders, and code names everywhere with Exclude Code Files on; nothing to walk, then it searches as This Folder |
| Including Not Indexed: order | Among the catalog's results by the same rank, inserted as batches arrive (100 ms or 200 at a time); at most 2,000 from the disk, all counted |
| Including Not Indexed: terms the disk cannot answer | `tag:`, `note:`, `rating:`, `source:`, `is:tagged`… never match a not-indexed item; their negations always do; a rating filter skips the disk |
| Including Not Indexed: where | An attached location on this computer; not network ones, not planned (the owner: file managers do not search there either); not a default in Preferences (the owner agreed) |
| Including Not Indexed: a cache of the walk between searches | Not built: a walk of `/usr` (314,000 names) took under half a second warm |
| `is:code` kept | Yes, by extension (code files in a catalog that keeps them) |

## Ideas mentioned, not planned

- Identical folders (same set of file hashes); verifying a disk against stored
  hashes; similar pictures (perceptual hashes).
- Tags written to the disk as extended attributes (`user.xdg.tags`).
- Bookmarks in the sidebar for quick access to folders.
- Picture and video details in the inspector (dimensions, camera, duration).
