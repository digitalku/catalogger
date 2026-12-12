# Plans

Features agreed with the owner but **not built**. Build one only when the
owner says so; then move what is built into the main docs and delete the plan.

Waiting: none.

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
| Flat view: key, folders listed, row cap | Ctrl+B; files only; 50,000 with a banner |
| Flat view and filter after leaving the folder | Stay on, saved per history place; reset when a catalog opens |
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
| Flat view cap | None (replaced streaming and its 200,000 cap) |
| Exclude Hidden Folders in catalogs made before it | Off until switched on (asks first); on in new catalogs |
| Hidden files too? Per disk? | No, folders only, every disk |
| Identical Files: the copy kept unless another is chosen | The newest (the owner's choice; equal times: the one cataloged last) |
| Show Hidden Files: kept where, keys | On this machine; Ctrl+H, the folder menu, Preferences → Application |
| Search and flat view hide hidden files too? | Yes, and what is inside hidden folders |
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

## Ideas mentioned, not planned

- Identical folders (same set of file hashes); verifying a disk against stored
  hashes; similar pictures (perceptual hashes).
- Tags written to the disk as extended attributes (`user.xdg.tags`).
- Bookmarks in the sidebar for quick access to folders.
- Picture and video details in the inspector (dimensions, camera, duration).
