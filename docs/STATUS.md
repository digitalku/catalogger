# Status

Last updated 2026-12-12. Update this file at the end of every session that
changes something.

## Where it stands

Version 0.1.1, released 2026-12-12 on the Digitalku remote (tag `v0.1.1`,
commit `fc40e6a`, pushed; stable `aa1ba511…`), after 0.1.0 the same day
(tag `v0.1.0`). 0.1.1 fixes the inspector's tag box: with
the inspector open, selecting an item with more tags than the one before left
it at its old height (the field drawn over the tags) and could abort the app
in libadwaita 1.9's wrap layout (`box_allocate: extra_space >= 0`); the boxes
are now measured again after filling. It also adds four screenshots
(`docs/screenshots`, from `scripts/screenshots.sh`) to the metainfo.

Built and verified (unit tests + headless snapshots):
- Catalog chooser at start (new / open / recent); catalog = portable folder.
- Add disk or folder (UUID identity), per-disk and global excludes, scan with
  progress and stop, rescan disk / folder. Adding a disk folds in its folders
  already in the catalog as disks; adding a folder of a known disk opens it.
- Browse (grid with thumbnails, list), path bar, Back/Forward with history,
  search across disks (list shows Location, `tag:` terms), offline browsing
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
  every folder of its name, contents forgotten at once after a confirmation
  with counts; include rescans (or waits for the disk).
- Big catalogs (2026-12-12, measured on 1.84 million entries): lists load on
  a worker with a second connection and spinners, search limits before
  sorting, the type filter uses the `ext` column (schema v6, migrated on a
  worker), only the view in use holds the model, thumbnails decode on a
  worker. Numbers in `DEVELOPMENT.md`.
- 2026-12-12: search waits 1 s after the last key (Enter at once, 2
  characters), This Folder scope and Preferences → Application (Search In,
  Search While Typing); Identical Files shows its own messages, says which
  disk to attach and follows changes; settings patterns apply at once; zoom
  (Ctrl++/−/0, Ctrl + scroll); folders and flat view load by pages as one
  scrolls (keyset paging as Roost, no cap; Ctrl+A and Show in Folder load
  what they need).
- Exclude Hidden Folders (Preferences; on in new catalogs, off in older
  ones until switched on): dot folders stay listed, not indexed.
- Show Hidden Files (off by default; Ctrl+H, folder menu, Preferences →
  Application): dot names hidden from folders, flat view and search.
- Identical Files chooses the newest copy to keep by default.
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
  Cancel) and says what loses tags or notes; Identical Files has a pill for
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
- Tabs: own history per tab, open in new tab (middle click, Ctrl+Enter,
  menus), drops on tabs, reopen closed, remembered per catalog.
- Flat view (Ctrl+B) and the file type filter (folders, flat view, search),
  chips, kept per history place; long lists get thumbnails by scroll position.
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
the same day; its popover is checked through `tagview` only. Nothing waits
in `plans/`.
Open With in the Flatpak (host apps via flatpak-spawn and /run/host) is
untested: only `cargo run` and headless were tried.
Defaults taken for open questions are listed in `plans/README.md`; the owner
should try them with `cargo run` (drag and drop, Open With, Back/Forward
keys and mouse buttons need a real desktop).
