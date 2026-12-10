# Plan: adding a disk that holds folders already in the catalog

Status: **planned, not built.** Raised by the owner on 2026-12-10; the
behaviour below is the owner's decision. To be built when the owner says so.

## The problem today

`db::find_volume` only refuses the very same folder twice (same UUID and same
path inside the disk). Add the folder `traveling` of WD Black, later add all
of WD Black, and the catalog has two separate entries: everything in
`traveling` is indexed twice, appears twice in search, has two thumbnails,
counts double, and an operation done through one entry leaves the other stale.

## Decided behaviour

**Adding a disk (or folder) that contains folders already in the catalog
replaces them.** `traveling` disappears from the disk list; from then on it is
simply the folder `traveling` inside WD Black.

- The Add dialog says so before anything happens: "“traveling” is already in
  the catalog. It becomes part of WD Black." (one line per folder replaced).
- Every such folder is replaced at once, e.g. both `traveling` and `photos` of
  WD Black.
- If the folder being replaced is open on screen, the view moves to the same
  folder inside the new disk.

### Kept, though the entry goes away

What the owner put into the old entry is not thrown away, only moved:

- **Thumbnails** (and **tags**, once they exist): the old entry's rows are moved
  into the new disk with their path prefixed (`traveling/…`), keeping their
  ids, so nothing has to be made again and no tag is lost. The scan of WD Black
  then only adds what is outside `traveling`, and updates `traveling` like any
  rescan.
- **Its own excluded-folder patterns** become patterns of WD Black limited to
  that folder (`*.roost` of `traveling` becomes `traveling/**/*.roost`; a path
  pattern `raw` becomes `traveling/raw`), and the Add dialog lists them. Global
  patterns are unaffected.
- Its name is not kept: WD Black has its own.

## The other way round (proposed, not yet decided)

Adding a folder of a disk that is already in the catalog (`traveling` when WD
Black is there) adds nothing: a toast says it is already in the catalog, and
the view opens `WD Black › traveling`. If quick access is what was wanted,
that is a job for bookmarks in the sidebar, a separate idea.

## Detecting the overlap

- Same disk: same `fs_uuid`, and one `root_rel` is the other or a folder below
  it (`/traveling` lies below `/`).
- Disks known by path (no UUID): the same test on `last_path`.
- Network mounts: the same test on their identity (`cifs://nas/share`) and
  `root_rel`.

## Design

- `db::overlapping_volumes(uuid, root_rel, last_path) -> (below, above)`:
  volumes inside the new one, and a volume that already contains it.
- `db::absorb_volume(new_id, old_id, prefix)`, in one transaction:
  1. make sure the folder chain down to `prefix` exists in the new volume;
  2. move the old volume's entries: `volume_id = new`, `path = prefix/path`
     (`prefix` itself for the old root), `parent_id` of the old root set to
     its new parent; the old root row becomes the folder `prefix`;
  3. convert and move the old volume's exclude patterns;
  4. delete the old volume row.
  Thumbnail files are moved from `thumbs/<old>/` to `thumbs/<new>/` (same
  entry ids, so the same file names).
- Then the usual first scan of the new volume. Its upsert finds the moved rows
  by path and keeps them, ids, thumbnails and all.

## Steps

1. Overlap detection and `absorb_volume`, with tests: rows, ids, thumbnails
   and patterns carried over; search shows each file once; sizes add up.
2. The Add dialog's notice; moving the view; the toast and redirect for the
   other way round (once decided).
3. Docs (README, CATALOG.md, STATUS).
