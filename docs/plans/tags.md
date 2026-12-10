# Plan: tags

Status: **planned, not built.** Agreed in outline with the owner on
2026-12-10; to be built when the owner says so.

## What it is

Tags (a name and a colour) put on files and folders in the catalog. They live
in `catalog.db`, so they travel with the catalog folder and work when a disk is
not attached: files can be tagged and found by tag from the catalog alone.

## Schema (a new step in `db::migrate`, `user_version` 2)

```sql
CREATE TABLE tags (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  color TEXT NOT NULL            -- e.g. "#3584e4", from a fixed palette
);
CREATE TABLE entry_tags (
  entry_id INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  PRIMARY KEY (entry_id, tag_id)
);
CREATE INDEX entry_tags_tag ON entry_tags (tag_id);
```

Catalogs at version 1 are upgraded in place; nothing in step 1 changes.

## UI

- **Tagging:** item menu → **Tags…**, a popover or dialog with a check per tag
  for the selection (mixed state when only some selected items have it), and
  a row to create a tag. Works on several items at once, files and folders.
- **Showing:** coloured dots on items in the grid and in the list's Name column.
- **Sidebar:** a **Tags** section below the disks, each tag with its count.
  Clicking one lists everything with that tag across all disks, like search
  results (Location column, Show in Folder). Tag menu: rename, colour, delete.
- **Search:** `tag:name` terms, combined with name words and patterns
  (`tag:holiday *.jpg`). Several `tag:` terms mean all of them.

## Keeping tags on the right files

Tags hang on `entries.id`, which already survives:

- rescans (the upsert keeps the id while the path is the same);
- rename and move within one disk through Catalogger (`move_subtree` keeps ids).

To add:

- **Copy through Catalogger:** the copy gets the original's tags (map source
  entries to the new ones by relative path after the copied folder is scanned).
- **Move across disks through Catalogger** (copy, then delete): same as copy,
  before the source entries are forgotten.
- **Renames and moves outside Catalogger** look like one file gone and another
  new. Heuristic, in `scanner::walk_phase` and `ops::sync_folder`: before
  deleting stale entries that carry tags, look for new entries of the same
  volume with the same size and mtime (and kind) seen in this pass; if exactly
  one matches, move the tags to it. Ambiguous matches keep nothing rather than
  guess.

## Limits (agreed)

- What is inside an excluded folder is not in the catalog and cannot be tagged;
  the excluded folder itself can.
- Tags stay in the catalog and are not written to the disk. Writing them as
  extended attributes (`user.xdg.tags`) for other apps is a possible later
  option, off by default.

## Steps

1. `db.rs`: migration 2, tag CRUD, `set_tags(entries, tag, on)`, tags per entry
   for a list of ids, entries by tag, `tag:` parsing in `search`. Tests.
2. `ops.rs` / `scanner.rs`: carry tags on copy and cross-disk move, and the
   size+mtime heuristic for outside renames. Tests.
3. `ui/browser.rs`: `Row` gets its tags (one query per listing), dots in the
   grid and list cells.
4. `ui/dialogs.rs` + `ui/actions.rs`: **Tags…** action and its popover; tag
   rename, colour and delete.
5. `ui/sidebar.rs`: the Tags section; a tag listing mode next to Browse and
   Search in `ui/mod.rs`.
6. Docs: README (the feature), CATALOG.md (the schema), STATUS. Headless snapshots of each view.
