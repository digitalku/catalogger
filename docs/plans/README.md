# Plans

Features agreed with the owner but **not built**. Build one only when the
owner says so; then move what is built into the main docs and delete the plan.

None waiting. Built on 2026-12-13: the grid divider, star ratings, custom
thumbnails, folder covers, smoother loading, several windows and Clean Up
Catalog; their open questions are in the table below.

## Open questions left from the built plans

Each was built with the default shown; the owner may still decide otherwise.

| Question | Built as |
| --- | --- |
| Backspace: parent folder or Back? | Parent folder (as before); Back is Alt+Left |
| Duplicates: 1 MB smallest file checked? | 1 MB, adjustable in Preferences |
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
| Tabs: remembered for next time? | Yes, per catalog folder, in `settings.json` on this machine |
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
| Search with more than 2,000 matches: which are listed? | The first 2,000 found, sorted by name |
| Where the loading spinner sits | Header (search bar for search); a spinner page when the place changed |
| Schema v6 (`ext` column) | Yes, migrated on open on a worker with a dialog |
| Stall timer kept in the code | Yes, `CATALOGGER_STALLS=1` |
| Identical Files: a set whose other copies are all away, hidden? | No; shown, the button off with the disk to attach |
| Patterns from the settings: ask first? | Yes, when they match indexed folders |
| Search: pause before searching | 1 s (the owner's choice); Enter at once |
| Search: fewest characters while typing | 2 |
| Search In: default, kept where | All Disks; on this machine (`settings.json`) |
| This Folder includes subfolders? | Yes |
| Preferences layout | Two pages: This Catalog, Application |
| Zoom levels | Grid four (Small, Medium, Large, Extra Large), list three; per machine |
| Long lists: page sizes, when the next | First 1,000, then 2,000; within about two screens of the end |
| Select All in a list not fully loaded | Loads the rest first; asks above 50,000 rows |
| Search results paged too? | No, the first 2,000 |
| Flat view cap (now subfolder contents) | None (replaced streaming and its 200,000 cap) |
| Exclude Hidden Folders in catalogs made before it | Off until switched on (asks first); on in new catalogs |
| Hidden files too? Per disk? | No, folders only, every disk |
| Identical Files: the copy kept unless another is chosen | The newest (the owner's choice; equal times: the one cataloged last) |
| Show Hidden Files: kept where, keys | On this machine; Ctrl+H, the folder menu, Preferences → Application |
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
| Identical Files: sets per page, the all-sets button | 100 sets (the owner's choice); asks first with count and size |
| Exclude from the scan box stops the scan going in | Yes, at once |
| Move to Trash: ask even with no tags or notes; "Don't ask again"; Enter | Always asks; no such switch; Enter is Move to Trash |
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
| Folder covers: list view; switch | Plain icon; Preferences → Application → Folder Covers, on |
| Loading: a line at the top, "Loading more…" pill, thumbnails fade in | Yes, yes (bottom of the list), yes; none with the system's animations off |
| Loading: first rows before the rest (two-step `set_rows`) | Left out after measuring (opening already under 100 ms) |
| Several windows: what a new one shows; the same catalog twice | The welcome page; not allowed (its window comes to the front) |
| Several windows: Open Catalog when this window has one | Opens here, as before; Open in New Window (recent rows) keeps both |
| Several windows: reopen them all next start; scans in two at once | No; allowed |
| Several windows: shared settings | Recent catalogs, tabs, backups, apps, Preferences; view, zoom, inspector, hidden files and size stay per window |
| Several windows: closing one while its operation runs | Asks (Keep Window / Stop and Close) |
| Clean Up Catalog: name, where | Clean Up Catalog (the owner's choice); Preferences → This Catalog → Maintenance, not the main menu |
| Clean Up Catalog: ask first; run by itself | Yes, with the space it needs; never, a toast offers it after Remove Disk or Exclude from Index (≥ 50 MB and a quarter unused) |
| Clean Up Catalog: damage found | Tell, point to Restore; change nothing |
| Clean Up Catalog: remove unused thumbnails; backup first; remember when | Yes; no (the old database stays whole until the swap); yes, in the row's subtitle |

## Ideas mentioned, not planned

- Identical folders (same set of file hashes); verifying a disk against stored
  hashes; similar pictures (perceptual hashes).
- Tags written to the disk as extended attributes (`user.xdg.tags`).
- Bookmarks in the sidebar for quick access to folders.
- Picture and video details in the inspector (dimensions, camera, duration).
