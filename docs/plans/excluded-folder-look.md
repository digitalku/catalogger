# Plan: a look of their own for excluded folders

Status: **planned, not built.** Asked about by the owner on 2026-12-10; to be
built when the owner says so.

## Today

An excluded folder (`kind = 2`) is listed with the normal folder icon at 55%
opacity (`.excluded` in `style.css`) and "Not indexed" as its size (grid
caption, list Size column). Inside one: a banner "excluded from the catalog,
read from the disk now" when attached, a "Not Indexed" page when not. Nothing
says *why* a folder is excluded.

## What it adds

- **An emblem on the icon:** a small badge in the corner of the folder icon (a
  symbolic "not indexed" mark, e.g. `eye-not-looking-symbolic` or
  `action-unavailable-symbolic`, on a round backdrop) in the grid and the list,
  on top of the dimmed icon. Readable without colour.
- **The reason in a tooltip** and in the list: "Not indexed: matches *.roost
  (every disk)" or "… (this disk)". In the list, the Size column shows "Not
  indexed" in italics and the Name column the pattern on hover.
- **Inside the folder:** the banner names the pattern too, with a button
  **Exclude Settings** that opens Preferences or the disk's properties where
  that pattern lives (to remove it).
- **The path bar:** a crumb that is an excluded folder (and the ones below it)
  gets the same emblem, so live listings are recognisable at a glance.
- **Search results** never contain anything inside excluded folders; the
  excluded folders themselves still show, with their emblem.

## Design

- Which pattern matched is worked out when shown, not stored: build an
  `Excluder` per pattern for the volume (global + own), cached per volume in
  `State` and dropped when patterns change; first match wins.
- The emblem: an `gtk::Overlay` over the icon in the grid cell and the list Name
  cell, with a small `gtk::Image` aligned bottom-end and a CSS class for the
  round backdrop; hidden for other rows.
- `Row` gets `exclude_reason: Option<String>` filled in `load_location` /
  `run_search` for `KIND_EXCLUDED` rows.

## Hiding them (decided 2026-12-10)

- A switch **Show excluded folders** in Preferences, in the "Excluded Folders
  on Every Disk" group. **On by default**: excluded folders are shown unless
  the owner turns it off.
- Stored in the catalog (`meta.show_excluded`, `"1"`/`"0"`), like the other
  Preferences, so it travels with the catalog.
- Off: excluded folders are left out of folder listings and search results.
  Reaching one another way (a path bar crumb, Back once it exists) still
  opens it (live when attached). The item count in the title then counts only
  what is shown.

## Steps

1. Pattern lookup per volume; `Row::exclude_reason`.
2. Emblem in grid and list; tooltip and italic size; path bar emblem.
3. Banner with the pattern and **Exclude Settings**.
4. The Preferences switch (`meta.show_excluded`, default on), applied in
   `load_location` and `run_search`.
5. Docs (README, STATUS); headless snapshots of a folder holding excluded
   folders, inside one, and offline.
