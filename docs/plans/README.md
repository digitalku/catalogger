# Plans

Features agreed with the owner but **not built**. Build one only when the
owner says so; then move what is built into the main docs and delete the plan.

No plan is waiting: everything planned up to 2026-12-11 is built (see
`../STATUS.md`), notes last.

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

## Ideas mentioned, not planned

- Identical folders (same set of file hashes); verifying a disk against stored
  hashes; similar pictures (perceptual hashes).
- Tags written to the disk as extended attributes (`user.xdg.tags`).
- Bookmarks in the sidebar for quick access to folders.
- Picture and video details in the inspector (dimensions, camera, duration).
