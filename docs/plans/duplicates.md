# Plan: finding identical files

Status: **planned, not built.** Asked for by the owner on 2026-12-10 ("files
that are exactly the same"); the flow (automatic detection, a notice, a window
to resolve each find) set the same day. To be built when the owner says so.

## The idea

Exactly the same means the same bytes, whatever the name or date. Reading
every byte of every disk to compare would take hours, so the work is done in
stages, each one only on what the previous stage could not rule out:

1. **Same size.** Already in the catalog, costs nothing, works with every disk
   detached. Files with a size nobody else has are unique and never read.
2. **Quick fingerprint.** For files that share a size: a hash of the first and
   last 64 KiB (and one block in the middle). Rules out most look-alikes with a
   few reads per file.
3. **Full hash.** For what still matches: a BLAKE3 hash of the whole file.
   Equal full hashes are treated as identical.

The full hash is **stored in the catalog**, so:

- a file is hashed once; it is hashed again only when its size or modification
  time changes (the same rule that keeps thumbnails today);
- duplicates are found **across disks, including detached ones**: "this file is
  already on Backup Disk", even when Backup Disk is in a drawer. For a catalog
  of disks that is the most useful part.

Hashing needs the disk attached. A file that has not been hashed yet, and
whose disk is away, can only be a *possible* duplicate (same size, same name);
the Review window says so.

## When the work happens: automatically, in the background

Detection keeps itself up to date; there is nothing to start by hand.

- **After every scan, folder update and file operation**, the files that are
  new or changed and share their size with another file in the catalog become
  *candidates*. A background job hashes them (quick fingerprint, then full
  hash) on attached disks and records any new set of identical files.
- The job runs at low priority, behind browsing and its thumbnails: it pauses
  while a folder's thumbnails are being made, never holds up a scan or a folder
  update, and stops with the window. Its progress is a small line in the
  sidebar ("Checking for duplicates: 120 of 900"), with Stop. What is left is
  picked up next time.
- A disk added to the catalog for the first time is checked once its first scan
  ends, so existing duplicates on it show up as well.
- **Hash every file during scan** (Preferences, off by default): the scan then
  hashes every file, not only candidates. Slower scans, but every file has its
  hash, which also allows a later "verify this disk" for files that changed
  without their date changing (bit rot) on archive disks.
- Excluded folders are not in the catalog and are left out, as everywhere.
- Default filters: files under 1 MB and empty files are left out (adjustable),
  and names such as `Thumbs.db`, `.DS_Store`, `desktop.ini`.
- Copies made through Catalogger (Copy/Paste, Ctrl+drag) are **not** treated
  specially: they are reported like any other duplicate (owner, 2026-12-10).

## The notice

- When new sets are found, a toast says so ("3 sets of identical files found")
  with a **Review** button.
- The sidebar gets a **Duplicates** row with the number of sets still to
  resolve, so the notice is not lost when the toast goes. It disappears when
  nothing is left to resolve.
- When the window is not focused, a desktop notification as well (one per
  check, not one per set), which opens the Review window.

## The Review window

A window of things to resolve, one set at a time or as a list:

- Each set: a thumbnail, the size, the number of copies, the space the extra
  copies take; sorted by space taken, largest first.
- Each copy: "Disk › folder › name", its date, whether its disk is attached, and
  Open / Show in Folder.
- Two ways to resolve a set:
  - **Keep one, trash the others:** pick the copy to keep (helpers: the oldest,
    the newest, the one on a chosen disk or in a chosen folder); the others go
    to the trash. Before that, each is compared byte for byte with the copy
    being kept, so a stale hash can never cost a file. Copies on detached disks
    cannot be trashed; the set stays open for them, or can be ignored.
  - **Ignore:** the set is marked as accepted and not reported again, unless a
    further copy of it appears later.
- Resolved sets leave the list; the sidebar count goes down.
- In the browser, a small badge on files that have identical copies, and an
  item menu entry **Show Copies**, which opens the set in the Review window.

## Care points

- **Hard links** (the same file under two names on one disk) take no extra
  space and are not duplicates. The scan records the inode number to tell them
  apart.
- Trash goes through the same code as Move to Trash, so the catalog is updated
  at once and a disk without a trash offers Delete Permanently, as today.

## Schema (a new step in `db::migrate`)

- `entries`: `content_hash BLOB` (32 bytes, NULL until hashed),
  `quick_hash BLOB`, `inode INTEGER`; the upsert clears both hashes when size
  or mtime changes, as it does for `has_thumb`.
- `dupe_sets (content_hash BLOB PRIMARY KEY, found_at, state, copies)`: state is
  `open` or `ignored`; an ignored set reopens when its number of copies grows.
- Indexes on `(size) WHERE kind = 0` and on `(content_hash)`.

## Later, if wanted

- **Identical folders** (the same set of file hashes), for spotting whole backup
  copies.
- **Verify a disk** against the stored hashes (needs hash during scan).
- **Similar pictures** (resized, re-encoded): a different problem (perceptual
  hashes), not part of this plan.

## Decided

- **Copies on different disks are reported too** (owner, 2026-12-10), not only
  copies on one disk. A set that spans disks shows each copy's disk, so a
  backup made on purpose is easy to recognise and **Ignore**; ignoring stays
  until a further copy appears.
- **Copies made through Catalogger are reported too**, no exception, including
  copies made by dragging to another disk (which copies by default, as in
  other file managers; `drag-and-drop.md`).

## Open questions for the owner

1. The 1 MB minimum size: a good default?

## Steps

1. Migration, hash columns, `dupe_sets`, inode in the scanner; tests.
2. `dupes.rs`: candidates after scans, syncs and operations; the staged hashing
   job with pause, stop and resume; new sets recorded. Tests on a sample tree
   with copies, look-alikes and hard links.
3. The notice: toast, sidebar row and count, desktop notification.
4. The Review window: sets, keep-one with the byte check and trash, ignore;
   Show Copies and the badge.
5. Hash every file during scan (Preferences).
6. Docs (README, CATALOG.md, STATUS); headless snapshots.
