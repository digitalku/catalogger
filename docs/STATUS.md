# Status

Last updated 2026-12-10. Update this file at the end of every session that
changes something.

## Where it stands

Version 0.1.0, first commit `84fed84` on `main`. Not released, no git remote.

Built and verified (unit tests + headless snapshots):
- Catalog chooser at start (new / open / recent); catalog = portable folder.
- Add disk or folder (UUID identity), per-disk and global excludes, scan with
  progress and stop, rescan disk / folder.
- Browse (grid with thumbnails, list), path bar, search across disks (list
  shows Location), offline browsing and search, attach/detach detection.
- Excluded folders listed as "Not indexed"; live listing when attached.
- Thumbnails: pictures and video (ffmpeg); stored as files in the catalog.
- File ops with the catalog kept in step: new folder, rename, copy/cut/paste
  (across disks), trash (with Delete Permanently offer when trash is not
  supported), delete; folder sync on open picks up outside changes.
- Flatpak builds; in the sandbox UUIDs come from UDisks2 and match the host.
- App icon: the owner's "stacked drawers" design (`Catalogger-ikon/`), installed
  2026-12-10. The test Flatpak below still carries the earlier icon.

Not verified: a real USB disk being plugged and unplugged (only simulated by
moving a path-identified folder); very large disks; clipboard and keyboard
shortcuts (headless shell has no keyboard).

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
- **New feature requests are written as a plan in `docs/plans/` first.** Build
  only when the owner explicitly says so ("kerjakan …").

## Next

Nothing is in progress. Planned features, each waiting for the owner's go:
see `plans/README.md`. The most pressing is
`plans/thumbnails-on-browse.md`: today a scan makes every thumbnail of the
disk at once (seen as "Thumbnails: 0 of 15,460" on the owner's disk).
