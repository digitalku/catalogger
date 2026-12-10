# Catalog format and disk identity

## The catalog folder

A catalog is a folder, portable as a whole. The app asks for one at every
start; the last ones opened are listed (`config.rs`, per machine).

```
<catalog>/catalog.db                          SQLite, WAL (+ -wal, -shm beside it)
<catalog>/thumbs/<volume_id>/<id/1000>/<id>.jpg   thumbnail, .png when it has alpha
```

`CatalogDir::is_catalog` = `catalog.db` exists. A new catalog folder must be
empty or new. Thumbnails are written via a `.tmp` file and renamed.

## Schema (`PRAGMA user_version = 1`)

| Table | Columns that matter |
| --- | --- |
| `meta` | `key`, `value`: `created_at`, `thumbs_pictures`, `thumbs_videos` (`"1"`/`"0"`, default on) |
| `volumes` | `id`, `name`, `fs_uuid` (NULL = known by path), `fs_label`, `fs_type`, `capacity`, `root_rel`, `last_path`, `added_at`, `scanned_at` (last complete whole-disk scan), `file_count`, `dir_count`, `total_size`, `scan_gen` |
| `excludes` | `id`, `volume_id` (NULL = every disk), `pattern` |
| `entries` | `id`, `volume_id`, `parent_id` (NULL for root), `name`, `path` (relative, `""` root), `kind`, `size`, `mtime` (unix s), `generation`, `has_thumb`; `UNIQUE(volume_id, path)` |
| `entries_fts` | FTS5 external content on `entries.name`, `tokenize='trigram'`, kept by triggers (insert, delete, update of name) |

- `kind`: 0 file, 1 folder, 2 excluded folder (listed, contents never
  indexed, size 0), 3 symlink (never followed).
- `has_thumb`: 0 not made yet, 1 JPEG, 2 failed (not retried), 3 PNG.
- The upsert (`db::upsert_entry`) keeps `has_thumb` only if kind, size and
  mtime are unchanged; otherwise resets it to 0.
- New catalogs get global excludes `.Trash-*`, `$RECYCLE.BIN`,
  `System Volume Information`, `lost+found`.
- Indexes: `(volume_id, parent_id)`, partial `(volume_id, has_thumb) WHERE kind = 0`.

**Migrations:** `db::migrate` applies steps by `user_version`. A schema change is
a new step with a higher version; never edit an earlier step. A catalog newer
than the code is refused.

## Scans and generations

A scan of folder `sub` (`""` = whole disk) takes `generation = ++scan_gen`,
upserts everything it sees with that generation, then
`delete_stale(volume, sub, generation)` removes rows below `sub` not seen, and
their thumbnail files. A cancelled scan deletes nothing. Folder sizes are set
bottom-up; a folder scan adjusts its ancestors by the size difference.

## Search

Words are ANDed. A word of 3+ characters without wildcards goes to FTS5
trigram (substring, case-insensitive). Shorter words use `LIKE '%w%'`; words
with `*`/`?` are whole-name patterns via `LIKE`. Roots are excluded; limit 2000
in the UI.

## Exclude patterns

`globset` with `literal_separator`. No `/` → matched against the folder name
(`*.roost`, `node_modules`); with `/` → against its path from the volume root
(`Videos/raw`). Global patterns plus the volume's own. Folders only.

## Disk identity (`mounts.rs`)

A volume is a folder on a filesystem:
- `fs_uuid`: filesystem UUID. Read from `/dev/disk/by-uuid` (host) matched by
  device number (mountinfo `maj:min`, or the source device's `rdev` for btrfs);
  if `/dev/disk/by-uuid` is absent (Flatpak sandbox), from UDisks2
  `GetManagedObjects` on the system bus (`Block.IdUUID/IdLabel/IdType/Size`,
  matched by `DeviceNumber` or `Device`). Network/FUSE mounts without a UUID get
  `"<fstype>://<source>"`. Otherwise NULL (e.g. tmpfs) → identified by path.
- `root_rel`: the folder's path **from the filesystem root**, i.e. mountinfo
  `root` of the mount + the path below the mount point. Bind mounts therefore
  give the same `root_rel` as the original mount, which is why a catalog made
  in the Flatpak matches on the host and vice versa (verified).
- `last_path`: absolute path where it was last seen; updated when found
  elsewhere.

`Probe::locate(uuid, root_rel, last_path)`: for each mount whose filesystem
has that UUID (the mount containing `last_path` first), strip the mount's
`root` from `root_rel`, join to the mount point; the first existing directory
wins. No UUID → `last_path` if it is a directory.

Duplicate check on add (`db::find_volume`): same UUID and same `root_rel`, or
same path for NULL UUID. Overlapping volumes (a disk and a folder of it) are
not detected yet: `plans/overlapping-disks.md`.
