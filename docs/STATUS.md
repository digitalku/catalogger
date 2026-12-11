# Status

Last updated 2026-12-11. Update this file at the end of every session that
changes something.

## Where it stands

Version 0.1.0, first commit `84fed84` on `main`. Not released, no git remote.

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
portal); none of 2026-12-10's or 2026-12-11's features in the Flatpak (not rebuilt).

Machine state: a test Flatpak of 0.1.0 is installed for the user from local
remote `catalogger-local` (`flatpak --user uninstall com.digitalku.catalogger`;
`flatpak --user remote-delete catalogger-local` to remove; the owner has not
said whether to keep it).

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

Everything planned is built. Protected catalog folders and notes
(2026-12-11) are checked by tests and headless only. No plan is waiting.
Defaults taken for open questions are listed in `plans/README.md`; the owner
should try them with `cargo run` (drag and drop, Open With, Back/Forward
keys and mouse buttons need a real desktop).
