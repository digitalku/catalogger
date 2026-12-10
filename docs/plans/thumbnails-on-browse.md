# Plan: thumbnails made while browsing

Status: **planned, not built.** Asked for by the owner on 2026-12-10; to be
built when the owner says so.

## Why

Today a scan makes every missing thumbnail of the disk straight after the walk
(`scanner::thumb_phase`). On a real disk that meant "Thumbnails: 0 of 15,460"
in the sidebar: a long job that holds the scan slot (no other scan or folder
update runs meanwhile), reads the whole disk a second time, and makes
thumbnails for folders nobody may ever look at.

## What changes

- **A scan only indexes.** No thumbnail phase after the walk; the scan ends,
  and the next queued scan or folder update can start.
- **The folder on screen gets its thumbnails.** When a folder of an attached
  disk is opened, the pictures and videos in it that lack a thumbnail are made
  in the background, in listing order (the top of the folder first).
- **They appear as they are made.** Results come back in small batches (every
  quarter second or so); each finished item is redrawn in the grid or list, so
  the folder fills in gradually instead of all at once at the end.
- **Leaving the folder stops its job**, and the new folder's starts. Coming back
  later picks up what is still missing.
- **Search results** of attached disks get the same treatment, for the first few
  hundred results.
- Files added through Catalogger (paste, rename to a picture name) and by the
  folder sync no longer queue a disk-wide thumbnail job; the folder's own job
  covers them, since the folder is reloaded after the change.

## Make All Thumbnails (agreed 2026-12-10)

A folder that was never opened while its disk was attached would have no
thumbnails when the disk is away. So the disk menu (and the disk's properties)
gets **Make All Thumbnails**, for when the owner wants a disk ready for offline
browsing:

- Run only when asked, never after a scan by itself. Disabled while the disk is
  not attached.
- Makes every missing thumbnail of the disk (`db::thumb_todo`), skipping
  excluded folders as now.
- Progress in the sidebar, where scans show theirs ("Thumbnails for “Disk”:
  120 of 15,460"), with the Stop button. Stopping keeps what is made; asking
  again carries on from there.
- Browsing comes first: while it runs, opening a folder pauses it, makes that
  folder's thumbnails, then lets it carry on. It never blocks scans or folder
  updates.

## Design

- New `src/thumbjob.rs`, separate from the scanner and from its queue:
  - `ThumbJob { catalog, items: Vec<ThumbItem>, pictures, videos, cancel }`,
    where `ThumbItem { volume_id, entry_id, path, name }` (search results can
    span disks).
  - Runs on its own thread with up to 4 readers (spinning disks), in chunks of
    one item per reader, so a cancel takes effect quickly. After each chunk it
    writes the files and `has_thumb` in one transaction and sends
    `Vec<(entry_id, has_thumb)>` to the UI.
  - Uses the existing `thumbs::make` and `CatalogDir::write_thumb`; a failure is
    stored as `THUMB_FAILED` as now, so it is not retried every visit.
- Two kinds of job: the **folder job** (the folder or search results on
  screen) and the **disk job** (Make All Thumbnails). At most one of each,
  owned by the window state. `load_location` and `run_search` cancel the old
  folder job and start one for the rows they list. The disk job has a pause
  flag besides its cancel flag; it pauses while a folder job runs and resumes
  when that ends.
- A disk job's batches also update the list store when the finished items are
  on screen.
- In the UI, each batch replaces the finished rows in the list store with
  updated `Row`s (keeping their selection), which redraws them with the new
  thumbnail.
- It may run during a scan. Both write to `catalog.db` (WAL, one writer at a
  time), so the scanner also commits every second, not only every 2000 rows,
  so that a slow disk never holds the write lock long enough to time a
  thumbnail job out.
- Removed: `scanner::thumb_phase`, `ScanMsg::Thumbs`, `Summary::thumbs`,
  `ScanJob::{pictures, videos}`, scans with `sub: None`, and `Outcome::thumbs`
  in `ops.rs`. `ScanJob::sub` becomes a plain `String`.

## Steps

1. `thumbjob.rs` with tests: a folder's thumbnails made, cancel honoured,
   failures stored.
2. `scanner.rs`: drop the thumbnail phase, commit by time as well as by count;
   adapt its test.
3. `ops.rs`, `ui/jobs.rs`: drop disk-wide thumbnail queueing.
4. `ui/browser.rs`, `ui/mod.rs`: start/cancel the job from `load_location` and
   `run_search`; apply batches to the list store.
5. **Make All Thumbnails**: the disk job, its pause while a folder job runs,
   the menu items, the sidebar progress and Stop.
6. Docs (README, ARCHITECTURE, STATUS); headless snapshots of a folder filling in.
