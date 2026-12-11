# Catalog format and disk identity

## The catalog folder

A catalog is a folder, portable as a whole. The app asks for one at every
start; the last ones opened are listed (`config.rs`, per machine).

```
<catalog>/catalogger.db                       SQLite, WAL (+ -wal, -shm beside it)
<catalog>/thumbs/<volume_id>/<id/1000>/<id>.jpg   thumbnail, .png when it has alpha
```

`CatalogDir::is_catalog` = `catalogger.db` exists, or an old `catalog.db`
that is Catalogger's (SQLite with `meta`, `volumes`, `entries`; checked
read-only, so another app's `catalog.db` is not a catalog). Opening an old
catalog renames `catalog.db` (and a crash's `-wal`/`-shm`, together) to
`catalogger.db` first (`upgrade_name`); read-only media keep the old name,
which `db_path` still finds. The folder's own name is free. A new catalog
folder must be empty or new. Thumbnails are written via a `.tmp` file and renamed.

## Schema (`PRAGMA user_version = 5`)

| Table | Columns that matter |
| --- | --- |
| `meta` | `key`, `value`: `created_at`, `thumbs_pictures`, `thumbs_videos`, `show_excluded` (`"1"`/`"0"`, default on) |
| `volumes` | `id`, `name`, `fs_uuid` (NULL = known by path), `fs_label`, `fs_type`, `capacity`, `root_rel`, `last_path`, `added_at`, `scanned_at` (last complete whole-disk scan), `file_count`, `dir_count`, `total_size`, `scan_gen` |
| `excludes` | `id`, `volume_id` (NULL = every disk), `pattern` |
| `entries` | `id`, `volume_id`, `parent_id` (NULL for root), `name`, `path` (relative, `""` root), `kind`, `size`, `mtime` (unix s), `generation`, `has_thumb`; `UNIQUE(volume_id, path)` |
| `tags` (v2) | `id`, `name` (UNIQUE, NOCASE), `color` (one of `db::TAG_COLORS`, a CSS class `tag-<color>`) |
| `entry_tags` (v2) | `entry_id` → entries ON DELETE CASCADE, `tag_id` → tags ON DELETE CASCADE; PK both; index on `tag_id` |
| `notes` (v5) | `entry_id` (PK) → entries ON DELETE CASCADE, `text`, `updated_at`; a blank note is deleted, never stored (`db::set_note`) |
| `notes_fts` (v5) | FTS5 external content on `notes.text`, `trigram`, kept by triggers |
| `entries` (v3) | adds `quick_hash` (BLAKE3 of first/middle/last 64 KiB + size), `content_hash` (BLAKE3 of the file), `inode` (set when hashed, to tell hard links); the upsert clears both hashes when kind, size or mtime change |
| `dupe_sets` (v3) | `content_hash` PK, `found_at`, `state` (`open`/`ignored`), `copies` (distinct volume+inode); an ignored set reopens when `copies` grows; rows below 2 copies are deleted (`db::update_dupe_sets`) |
| `entries_fts` | FTS5 external content on `entries.name`, `tokenize='trigram'`, kept by triggers (insert, delete, update of name) |

- `kind`: 0 file, 1 folder, 2 excluded folder (listed, contents never
  indexed, size 0), 3 symlink (never followed), 4 catalog folder (v4: a
  folder holding a catalog, this one too; never indexed inside, shown
  protected, see ARCHITECTURE). v4 only bumped `user_version` so older
  builds refuse catalogs that may hold kind 4; folders turn into it on their
  next scan or sync. `db::catalogs_below` finds them under a path.
- `has_thumb`: 0 not made yet, 1 JPEG, 2 failed (not retried), 3 PNG.
- The upsert (`db::upsert_entry`) keeps `has_thumb` only if kind, size and
  mtime are unchanged; otherwise resets it to 0.
- New catalogs get global excludes `.Trash-*`, `$RECYCLE.BIN`,
  `System Volume Information`, `lost+found`.
- More `meta` keys: `dupes_min_mb` (default 1). `hash_all` may exist in
  catalogs from before 2026-12-10 (night); it is no longer read.
- Indexes: `(volume_id, parent_id)`, partial `(volume_id, has_thumb) WHERE kind = 0`,
  `(size) WHERE kind = 0`, `(content_hash) WHERE content_hash IS NOT NULL`.
- Tags and notes hang on entry ids, so they survive rescans and moves on one disk.
  Copies through Catalogger get the originals' tags (`db::copy_marks`, tags and notes, after
  the copied folder is scanned at once). Outside renames: a scan moves the
  tags of a vanished entry to its single new look-alike (kind, size, mtime;
  `db::carry_marks`, tags and notes); folder sync goes further and gives a vanished entry the
  new name in place (`move_subtree`), keeping ids, thumbnails and tags.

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

Words are ANDed; each is one condition. A word of 3+ characters without
wildcards matches a name **or a note** (FTS5 trigram on `entries_fts` or
`notes_fts`: substring, case-insensitive). Shorter words use `LIKE '%w%'` on
names; words with `*`/`?` are whole-name patterns via `LIKE`. `tag:NAME` and
`note:TEXT` (FTS, or `LIKE` under 3 characters) match tags or notes only.
`db::note_snippets` gives the matching part of each result's note (FTS5
`snippet`, `[match]`), shown under the location. Roots are excluded; limit 2000
in the UI. The type filter adds `kind IN (0, 3)` and `lower(name) LIKE '%.ext'`
terms (`filetype::TypeFilter::sql`).

Flat view (`db::subtree_files`) reads files and links below a folder as a range
of the `(volume_id, path)` index (`path > 'rel/' AND path < 'rel0'`), ordered
by path, capped (50,000 in the UI); only a capped list costs a `COUNT(*)`.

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
same path for NULL UUID. Overlaps (`db::overlapping_volumes`, same UUID with
one `root_rel` below the other, or `last_path` for NULL UUID): adding a folder
inside a known volume opens it there; adding a volume that contains known ones
folds each in with `db::absorb_volume` (entries move with their ids under the
folder's path, own patterns become `prefix/**/p` or `prefix/p`, the volume row
goes) and `CatalogDir::move_volume_thumbs`, before its first scan.
