# Catalogger

A disk catalog and file explorer for GNOME, in Rust with GTK 4 and
libadwaita. App ID `com.digitalku.catalogger`. It ships as a Flatpak through
the Digitalku remote (`flatpak.digitalku.com`), never Flathub.

Catalogger keeps a catalog of your disks: every file and folder, with
thumbnails of pictures and videos. You can browse and search it at any time,
even when the disk sits in a drawer. Files open once their disk is attached.

## Features

- **A catalog is a folder.** Each start begins by choosing one (New, Open, or a
  recent one). Keep it on any disk and copy it anywhere: nothing inside refers
  to where it lives.
- **Any disk or folder** can be added. Disks are recognised by their filesystem
  UUID, so a USB disk is found wherever it is mounted, on any machine. Network
  mounts are recognised by their type and source (`cifs://nas/share`), and a
  filesystem with no UUID (tmpfs, say) by its path.
- **Excluded folders.** A pattern such as `*.roost`, `node_modules` or `.cache`
  marks matching folders: they stay listed and can be browsed while the disk is
  attached (read live from the disk, under a banner), but nothing inside them is
  indexed, searched or thumbnailed. A pattern with `/` matches a path from the
  disk's root (`Videos/raw`). Patterns for every disk are in Preferences, and
  each disk can add its own in its properties. A new catalog starts with
  `.Trash-*`, `$RECYCLE.BIN`, `System Volume Information` and `lost+found`.
- **Offline browsing.** A disk that is not attached is browsed from the catalog,
  thumbnails included, under a banner. Opening a file asks for the disk.
- **Search** every disk at once, or only the current one. Words of three or more
  letters use an FTS5 trigram index (substring, case-insensitive); `*` and `?`
  match whole names (`*.mkv`, `IMG_????.jpg`).
- **Thumbnails** of pictures (JPEG, PNG, WebP, GIF, TIFF, BMP, through the
  `image` crate, EXIF orientation applied) and of videos, HEIC and AVIF
  (through `ffmpeg`, when it is there). They are stored as files in the catalog.
- **A file explorer that keeps the catalog up to date.** New Folder, Rename,
  Cut/Copy/Paste (also between disks), Move to Trash and Delete, done in
  Catalogger, change the disk and the catalog together. Files changed outside
  Catalogger are caught up with in two ways: every folder of an attached disk is
  compared with the disk when it is opened (new, changed and removed files are
  recorded; changed subfolders are rescanned), and **Update This Folder** (F5) or
  **Scan Disk** rescans a folder or a whole disk.
- Grid of thumbnails or a list with size and date; the disk list shows which
  disks are attached, and notices when one comes or goes.

### Keys

| Key | Does |
| --- | --- |
| Ctrl+F, or just type | Search |
| Enter, double click | Open |
| Backspace, Alt+Up | Parent folder |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| F2 | Rename |
| Delete / Shift+Delete | Move to trash / delete permanently |
| Ctrl+Shift+N | New folder |
| F5 | Update this folder |
| Ctrl+Shift+C | Copy path |
| Ctrl+1 | Grid or list |
| Ctrl+D | Add disk |
| Ctrl+O | Open catalog |

The file keys only act while the file view has the focus, so they keep their
usual meaning in the search entry.

## The catalog folder

```
My Catalog/
  catalog.db                        the index (SQLite, WAL)
  thumbs/<disk>/<n>/<entry>.jpg     thumbnails (.png when they have alpha)
```

`catalog.db` holds `volumes` (one per added disk or folder: name, UUID, label,
filesystem, the folder's path inside its filesystem, where it was last
mounted, counts), `excludes` (patterns; a NULL volume means every disk),
`entries` (one row per file or folder: parent, name, path from the disk's
root, kind, size, mtime, thumbnail state; a folder's size is the total below
it) with an external-content FTS5 index `entries_fts`, and `meta` (thumbnail
settings). `PRAGMA user_version` is the schema version; a newer catalog is
refused rather than misread.

An entry keeps its id across rescans, so its thumbnail survives as long as
the file's size and mtime do. A scan marks every row it sees with a new
generation and then deletes what it did not see, below the folder it scanned.

## Source

| Path | Holds |
| --- | --- |
| `src/catalog.rs` | The catalog folder: paths, thumbnail files |
| `src/db.rs` | Schema, queries, search |
| `src/mounts.rs` | `/proc/self/mountinfo`, UUIDs from `/dev/disk/by-uuid` or UDisks2, finding where a disk is mounted now |
| `src/exclude.rs` | Exclude patterns (globset) |
| `src/thumbs.rs` | Thumbnails |
| `src/scanner.rs` | Scanning a disk or a folder, then making missing thumbnails, on a thread |
| `src/ops.rs` | File operations with the catalog kept in step, and the folder sync |
| `src/config.rs` | Recent catalogs and the view, in `~/.config/catalogger/settings.json` |
| `src/ui/` | The window: `welcome`, `sidebar`, `browser`, `dialogs`, `actions`, `jobs` (scans, operations, mount watch), `test_hook` |

## Development

```bash
cargo test
cargo run
```

To see the window without touching the desktop, run a `CATALOGGER_TEST`
script (its steps are listed in `src/ui/test_hook.rs`) in a headless GNOME
Shell, then look at the PNGs it names:

```bash
cargo build && scripts/headless.sh 'new:/tmp/cat;add:/tmp/disk|Test|*.roost;idle;snap:main;quit'
```

## Flatpak

`packaging/flatpak/build-local.sh` builds the working tree and installs it for
the user from the local remote `catalogger-local`.
`packaging/flatpak/build-release.sh` builds a tagged release (`v<version>` from
`Cargo.toml`, with a matching `<release>` in the metainfo) into
`scratch/flatpak/repo`, for `scripts/publish.sh` in `digitalku-flatpak`. Both
vendor the crates first (`source.sh`), so the build has no network.

The sandbox has `--filesystem=host` (it is a file explorer for any disk, and a
catalog's SQLite database needs its `-wal` and `-shm` files beside it, which
the document portal cannot give) and talks to UDisks2 on the system bus for
UUIDs, since `/dev/disk` is hidden there. Trash goes through the portal.
