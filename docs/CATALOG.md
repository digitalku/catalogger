# Catalog format and disk identity

## The catalog folder

A catalog is a folder, portable as a whole. The app asks for one at every
start; the last ones opened are listed (`config.rs`, per machine).

```
<catalog>/catalogger.db                       SQLite, WAL (+ -wal, -shm beside it)
<catalog>/thumbs/<volume_id>/<id/1000>/<id>.jpg   thumbnail, .png when it has alpha
<catalog>/settings.json                       how the catalog is shown
```

`settings.json` (`catalog_settings.rs`, written beside and renamed over;
not written where the folder is read-only): `view` and `search_view`
(`grid`/`list`; a missing `search_view` is `view`'s), `grid_zoom` and
`list_zoom` by level name (`Small` … `Giant`, `Compact` … `Large`; an
unknown name is Medium), `columns`, `column_widths` (by title, set by
dragging), `inspector`, `show_hidden`, `hide_code` (Hide Code Files),
`folder_covers`, `search_in`,
`tag_rule_any`, `dupes_attached_only`, `tabs`, `location_order` (the
sidebar's locations by volume id, top first; locations not in it follow by
name), `recent_tags` (the inspector's Recent: tag ids, newest first, eight
at most; deleted ones skipped). Missing keys are a new catalog's; keys it does not
know are kept. A catalog without the file starts from the window's current
values (its locations by name). Backups copy it; a restore leaves the one in use.

`CatalogDir::is_catalog` = `catalogger.db` exists, or an old `catalog.db`
that is Catalogger's (SQLite with `meta`, `volumes`, `entries`; checked
read-only, so another app's `catalog.db` is not a catalog). Opening an old
catalog renames `catalog.db` (and a crash's `-wal`/`-shm`, together) to
`catalogger.db` first (`upgrade_name`); read-only media keep the old name,
which `db_path` still finds. The folder's own name is free. A new catalog
folder must be empty or new. Thumbnails are written via a `.tmp` file and renamed.

## Schema (`PRAGMA user_version = 12`)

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
| `entries` (v6) | adds `ext`: a VIRTUAL generated column, the lowercase text after the last dot of a file's or link's name (`NULL` for folders and names without a dot); index `entries_ext (volume_id, ext) WHERE ext IS NOT NULL` (v7; v6 had
`path` in it too: 134 MB against 18 MB on 1.8 million entries, subfolder contents'
filtered pages as fast, only the filtered total slower, counted after the
first page). Written by nothing; the migration only builds the index (about 2 s for 1.8 million entries, run on a worker with an "Updating Catalog…" dialog) |
| `entries_fts` | FTS5 external content on `entries.name`, `tokenize='trigram'`, kept by triggers (insert, delete, update of name) |
| `ratings` (v8) | `entry_id` (PK) → entries ON DELETE CASCADE, `stars` (1–5, CHECK), `updated_at`; unrated = no row; index `ratings_stars` |
| `entries` (v9) | adds `thumb_custom` (0/1): the thumbnail is one somebody chose (from the clipboard or a file); scans and file changes keep it |
| `sources` (v11) | `entry_id` (PK) → entries ON DELETE CASCADE, `url` (any text; a link when `http(s)://`), `from_file` (1: read from the file's attributes, 0: typed), `updated_at`; no source = no row, but a source cleared by hand stays as an empty `url` with `from_file = 0`, so the file's own is not read into it again |
| `sources_fts` (v11) | FTS5 external content on `sources.url`, `trigram`, kept by triggers |
| `gone` (v12) | items gone from their disk, kept until Clean Up Catalog (below): `id`, `old_id` (its entry id; its thumbnail file keeps that name), `volume_id` → volumes ON DELETE CASCADE, `path`, `name`, `kind`, `size`, `mtime`, `quick_hash`, `content_hash`, `inode`, `has_thumb` (1/3 or 0), `thumb_custom`, `note`, `rating`, `source_url`, `source_from_file`, `gone_at`; indexes `(volume_id, path)`, `(volume_id, name, size)` |
| `gone_tags` (v12) | `gone_id` → gone ON DELETE CASCADE, `tag_id` → tags ON DELETE CASCADE; PK both |
| indexes (v10) | `entries_cover (volume_id, path)` and `entries_cover_parent (parent_id, mtime)`, both `WHERE kind = 0 AND has_thumb IN (1, 3)`: folder covers read a folder's pictures as a short range (400 folders in under 2 ms; 4.7 s for 110 without) |

- `kind`: 0 file, 1 folder, 2 excluded folder (listed, contents never
  indexed, size 0), 3 symlink (never followed), 4 catalog folder (v4: a
  folder holding a catalog, this one too; never indexed inside, shown
  protected, see ARCHITECTURE). v4 only bumped `user_version` so older
  builds refuse catalogs that may hold kind 4; folders turn into it on their
  next scan or sync. `db::catalogs_below` finds them under a path.
- `has_thumb`: 0 not made yet, 1 JPEG, 2 failed (not retried), 3 PNG.
- The upsert (`db::upsert_entry`) keeps `has_thumb` only if kind, size and
  mtime are unchanged, or the thumbnail is custom; otherwise resets it to 0.
- A custom thumbnail is a normal thumbnail file plus `thumb_custom = 1`
  (`db::set_custom_thumb`; removing it sets both back to 0, and the
  entry's own is made again). Folders can have one. Backups copy the custom
  thumbnail files (`CatalogDir::backup_to`: only these, as they cannot be
  made again) and a restore brings them back; a copy through Catalogger
  gives the copies the same picture (`ops::copy_custom_thumbs`).
- New catalogs get global excludes `.Trash-*`, `$RECYCLE.BIN`,
  `System Volume Information`, `lost+found`.
- More `meta` keys: `thumbs_large` (`"1"`: Large Thumbnails, made 512 px;
  Make All Thumbnails then makes again those made at 256 px from bigger
  pictures, read from each thumbnail's header); `last_backup_at` (unix s, set by a backup); `last_cleanup_at` (Clean Up Catalog); `dupes_min_kb` (smallest file checked for identical copies, KB, default 1024; when missing, `dupes_min_mb` × 1024: the whole-MB key up to 1.3.1, left as it was for older versions); `dupes_verify_bytes` (`"1"`: Keep Selected compares every copy byte for byte, not only those changed since the scan; missing = off); `exclude_hidden` (`"1"`:
  folders whose name starts with a dot are excluded on every disk, as the
  pattern `db::HIDDEN_PATTERN` = `.*` that `patterns_for` adds; set in new
  catalogs, missing = off in older ones; `ops::set_exclude_hidden` applies a
  change at once). `hash_all` may exist in
  catalogs from before 2026-12-10 (night); it is no longer read.
- Indexes: `(volume_id, parent_id)`, partial `(volume_id, has_thumb) WHERE kind = 0`,
  `(size) WHERE kind = 0`, `(content_hash) WHERE content_hash IS NOT NULL`.
- Tags, notes, ratings and sources hang on entry ids, so they survive rescans and moves on one disk.
  Copies through Catalogger get the originals' tags (`db::copy_marks`, tags, notes, ratings and sources, after
  the copied folder is scanned at once; a copy keeps what it has, but a source read from its own file
  gives way to the original's). A merge (`ops::Paster`) puts one entry's
  marks on another with `db::merge_marks`: a merged folder joins the
  incoming folder's tags and takes its note, rating and source only where
  it has none; a replaced file keeps the entry there (new size, hashes
  cleared then copied from the original, made thumbnail dropped) and takes
  the incoming file's note, rating, source and custom thumbnail where it
  has them, tags joined; a move on one disk keeps the moved entry instead
  and gives it the old one's marks where it has none. Outside renames: a scan moves the
  marks of a vanished entry to its single new look-alike (kind, size, mtime;
  `db::carry_marks`, tags, notes, ratings and sources; before 2026-12-13 an entry with only a
  rating lost it); folder sync goes further and gives a vanished entry the
  new name in place (`move_subtree`), keeping ids, thumbnails and tags.

**Gone items wait until Clean Up** (v12). When an item leaves its disk, its
rows leave `entries` as before (so nothing lists, counts or finds it), but
each row that carries what a scan cannot read again (tags, note, rating,
source, hashes, a made thumbnail) is copied first into `gone`, with its
tags (`db::park_subtree`, `park_below`, `park_stale`); its thumbnail file
stays. Parked: Move to Trash, items deleted, trashed or moved outside
Catalogger (folder sync, `delete_stale` in scans), a file turned into a
folder, excluded folders (and a folder renamed into an excluded name).
Not parked: Delete Permanently, Remove Disk (its `gone` rows go too), the
old file a merge replaces. After folder sync and at the end of every scan
(cancelled too), `db::unpark` looks up each entry added (`id > max_before`):
a parked row at the same path and kind (files and links: same size and
mtime), else the one parked file of that name, size and mtime elsewhere on
the disk. The entry takes its tags, note, rating (where it has none), its
source (a typed one wins over one read from the file), its hashes (where it
has none) and its thumbnail: the file is renamed from `old_id` to the new
id (`ops::move_thumbs`), unless an entry has the old id now or had it after
(ids are reused when the newest row goes); then a new one is made. The row
leaves `gone`. With nothing parked on that disk it costs one query.
Merging disks moves their `gone` rows along.

**Sources from the files** (`sources.rs`): a scan reads every file's
attributes (one `llistxattr`, then only the names present:
`user.xdg.origin.url`, else `user.xdg.referrer.url`, else `HostUrl=` /
`ReferrerUrl=` of `user.Zone.Identifier`); only `http(s)` links count, cut at
2,048 characters. `db::source_from_file` sets it when there is none or
replaces one read before; a typed or cleared source stays; a file that says
nothing any more keeps what was read. Not read on network and FUSE disks
(`fs_uuid` holding `://`), nor after the filesystem answers `ENOTSUP`. Folder
sync and `record_new` read new and changed files; Catalogger's copies carry
the two `user.xdg.*` attributes along (`copy_attrs`, best effort). Cost: about
0.9 µs a file with none (1.58 million files in 1.4 s, warm cache, release),
so every scan reads all files instead of only new and changed ones.

**WAL:** every connection sets `journal_size_limit` 64 MB; a scan's end and
closing a catalog (or the window) run `wal_checkpoint(TRUNCATE)`
(`db::checkpoint`), so the `-wal` file does not stay hundreds of MB.

**Clean Up Catalog** (`CatalogDir::clean_up`, Preferences → This Catalog
→ Maintenance): SQLite keeps the pages of deleted rows and reuses them but
never gives them back, so a catalog that lost a big disk keeps its size
until cleaned up. With the catalog closed (no other connection) it runs
`quick_check` (damage stops it, nothing changed), FTS5 `optimize` on
`entries_fts`, `notes_fts` and `sources_fts`, forgets every parked item
(`db::clear_gone`, items still in the Trash too), removes thumbnail files no entry uses (and
`.tmp` files, folders of removed disks), sets `meta` `last_cleanup_at`, then
`VACUUM INTO catalogger.db.compacting` beside the database and renames it
over `catalogger.db`: nothing goes through `/tmp` or the `-wal`, and the old
database stays whole until the rename (a left-over `.compacting` is deleted
by the next cleanup). It refuses when the catalog's filesystem lacks the
database's used size plus 16 MB. Never `ANALYZE`: planner statistics made
search slower (`DEVELOPMENT.md`).

**Migrations:** `db::migrate` applies steps by `user_version`. A schema change is
a new step with a higher version; never edit an earlier step. A catalog newer
than the code is refused.

## Scans and generations

A scan of folder `sub` (`""` = whole disk) takes `generation = ++scan_gen`,
upserts everything it sees with that generation, then
`delete_stale(volume, sub, generation)` removes rows below `sub` not seen,
parked first (their thumbnail files stay); then `unpark` gives the entries
added what was parked for them. A cancelled scan deletes nothing. Folder sizes are set
bottom-up; a folder scan adjusts its ancestors by the size difference.

## Search

`query::parse` reads the query (grammar in `src/query.rs`: AND by
juxtaposition, `OR`, parentheses, `-`, `tag:`, `note:`, `is:`); a query
that does not parse is not searched. `db::query_sql` turns the tree into one
`WHERE` condition with bound parameters only. A plain word of 3+ characters
without wildcards matches a name, a note (FTS5 trigram on `entries_fts` or
`notes_fts`: substring, case-insensitive) **or a tag name** (`LIKE`).
Shorter words use `LIKE '%w%'` on names and tag names; words with `*`/`?`
are whole-name patterns via `LIKE`. `tag:NAME` (names are `NOCASE`) and
`note:TEXT` (FTS, or `LIKE` under 3 characters) match tags or notes only.
`is:code` is `db::code_sql`: a file or link whose `ext` is in
`filetype::Category::Code` (`coalesce`, as no extension is NULL), or an item
in a folder of `filetype::CODE_FOLDERS` or such a folder itself
(`in_code_folder(path, kind)`, an SQL function registered by `search_from`).
Hide Code Files (`db::Hide { code }`) appends `NOT` that, on the part of the
path below the folder looked in (as hidden items), after the query's own
condition, so it is tested only on matches. The UI leaves it off for a
query that asks for code (`query::asks_for_code`: `is:code`, a pattern
ending in a code extension) and with typed extensions in the filter.
`rating:4` (exactly), `rating:>=4`, `rating:<=2`, `is:rated`, `is:unrated`
read `ratings`. `source:TEXT` (FTS on `sources_fts`, `LIKE` under 3
characters; the value may hold colons, `source:https://…`), `is:sourced`,
`is:unsourced` read `sources` (an empty, cleared one counts as none); plain
words do not look in sources. The folder's rating filter ("★★★★ and up") is
`db::rated_at_least`, joined to the type filter's condition
(`State::files_cond`); folders stay listed.
`-` is `NOT (…)`, so items with no tags or notes count as "without".
Renaming a tag to another tag's name merges them (`db::merge_tags`: the
items get the other tag, the old one goes).
`db::note_snippets` gives the matching part of each result's note (cut in
Rust from the notes of the rows shown, `[match]`), shown under the location.
`within` limits it to a disk, or to a folder and what is below it (the
path range subfolder contents use). Roots are excluded; limit 2000 in the UI.

**Words in the folders above** (`db::search_from`): with two or more
positive terms, a plain word may also match a whole folder name above the
item (`in_folders(path, word)`, an SQL function registered per query:
case-insensitive, `s`/`es` endings as in ranking), as long as at least one
positive term matches the item itself (`own_sql`). So `pajak kos` finds
`Dokumen/Pajak/Kos` and the files in it named with `kos`, but not every
file under `Pajak`. Under `-` a word always looks in the folders above too:
`-arsip` leaves out what is inside a folder `Arsip`. One-word queries never
look at folders (same speed as before). The disk's name is not a folder.
`db::search_count` counts every match with the same condition; the UI runs
it after the list shows when the limit was reached.

Order (`db::search_ranked`): a query with plain words is ranked by
`rank::Ranker` (rules and examples in `src/rank.rs`), registered for the
query as the SQL function `name_rank(name, kind, path)`: `ORDER BY name_rank,
folders first, name NOCASE LIMIT 2000`, so the best 2000, not the first
found (SQLite keeps only those while it reads every match). `best` counts
the leading exact matches (ranks 1–2), which the UI sets apart with the
"Other Matches" band. When every word is one letter, ranking every match
reads most names (0.7 s for `a` on 1.8 million), so the first 20,000
found are ranked in Rust instead. A query with nothing to rank by
(`tag:x`, `*.jpg`) takes the first 2000 found, sorted by name. The type filter adds `kind IN (0, 3)` and `ext IN (…)`
terms (`filetype::TypeFilter::sql`).

Show Subfolder Contents lists a folder's pages, then (`db::subtree_page`)
the files and links below it, leaving out its own (`not_directly_in`), as a range
of the `(volume_id, path)` index (`path > 'rel/' AND path < 'rel0'`), ordered
by path, one page at a time: the next page starts after the last path held
(keyset paging, so a late page costs what the first does). `subtree_count`
gives the total for the header. A folder pages the same way
(`db::children_page`), after the last `(folders first, name NOCASE, id)`
held (`FolderKey`), with the type filter and hidden excluded folders in SQL
(`ListFilter`, which also hides names starting with a dot while Show Hidden
Files is off) so `children_count` matches. Subfolder contents and search hide hidden
files and what is inside hidden folders with `not_hidden_below`, on the part
of the path below the folder or disk looked in.

## Exclude patterns

`globset` with `literal_separator`. No `/` → matched against the folder name
(`*.roost`, `node_modules`); with `/` → against its path from the volume root
(`Videos/raw`). Global patterns plus the volume's own. Folders only.
`exclude::escape` makes a pattern match one name or path literally (the item
menu's Exclude from Index adds such patterns). `ops::exclude_folders` adds
patterns and turns the matched topmost indexed folders into kind 2 in place
(same id, so their own tags and notes stay; everything below is deleted);
`ops::include_folders` removes patterns and turns folders no other pattern
matches back into kind 1, to be scanned. Patterns added in the settings go
through `ops::add_excludes` (one disk or every disk, applied to the disks
concerned at once); removing one calls `ops::include_unmatched`.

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
