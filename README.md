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
  Excluded folders carry a "not indexed" mark (also in the path bar), say in
  a tooltip which pattern excludes them, and inside one the banner names it
  with an **Exclude Settings** button. Preferences can hide them altogether
  (**Show Excluded Folders**, on by default).
- **No disk twice.** Adding a whole disk when some of its folders are already
  in the catalog as disks of their own turns them into folders of the new disk,
  keeping their thumbnails, and their excluded folders limited to them. Adding a
  folder of a disk already in the catalog just opens it there.
- **Offline browsing.** A disk that is not attached is browsed from the catalog,
  thumbnails included, under a banner. Opening a file asks for the disk.
- **Search** every disk at once, or only the current one. Words of three or more
  letters use an FTS5 trigram index (substring, case-insensitive); `*` and `?`
  match whole names (`*.mkv`, `IMG_????.jpg`).
- **Tabs**, as in Files: each with its own Back/Forward history, flat view
  and filter. Middle click (or **Open in New Tab**, Ctrl+Enter) opens a
  folder, a disk or a path crumb in a new tab; files dropped on a tab go into
  its folder. The tabs left open are reopened with the catalog next time.
- **Flat View** (Ctrl+B, header button): every file below the folder on
  screen in one list, with a Folder column saying where each one is; from the
  catalog, so it works with the disk away. Up to 50,000 files, with a banner
  beyond that. **Show in Folder** opens a file's own folder.
- **Show only a kind of file** (filter button): Pictures, Videos, Audio,
  Documents, Archives, or extensions typed in (`jpg, cr2`). It applies to the
  folder (subfolders stay listed), to Flat View and to search results. Flat
  View with `.jpg` at a disk's root lists every JPEG on the disk. Both stay on
  while moving between folders, and Back/Forward remembers them; a chip
  beside the path turns each off.
- **Thumbnails** of pictures (JPEG, PNG, WebP, GIF, TIFF, BMP, through the
  `image` crate, EXIF orientation applied) and of videos, HEIC and AVIF
  (through `ffmpeg`, when it is there). They are stored as files in the catalog.
  A scan only indexes; the folder you open gets its thumbnails in the
  background, filling in as they are made. **Make All Thumbnails** (disk menu
  or Properties) makes every missing one of a disk, for browsing it with
  pictures while it is away; the folder on screen still goes first.
- **A file explorer that keeps the catalog up to date.** New Folder, Rename,
  Cut/Copy/Paste (also between disks), Move to Trash and Delete, done in
  Catalogger, change the disk and the catalog together. Files changed outside
  Catalogger are caught up with in two ways: every folder of an attached disk is
  compared with the disk when it is opened (new, changed and removed files are
  recorded; changed subfolders are rescanned), and **Update This Folder** (F5) or
  **Scan Disk** rescans a folder or a whole disk.
- **Identical files** are found at the end of each scan, in the scan's own
  progress: files sharing a size (picked from the catalog) are compared by a
  quick fingerprint, then by their whole contents (BLAKE3). The result is kept
  in the catalog, so unchanged files are never read again and copies on
  detached disks count too; copies made in Catalogger take their originals'
  fingerprints. The scan's notice and the sidebar's **Identical Files** row
  open a Review window: keep one copy and trash the others (each checked byte
  for byte first), or ignore a set (until a further copy appears). Files with
  copies carry a small mark; **Show Identical Copies** in the item menu.
  Preferences: smallest file checked (1 MB).
- **Inspector** (Ctrl+I, or the button at the right of the header): a pane
  beside the files showing the selection, or the folder on screen when nothing
  is selected. It shows a preview, size, items inside, date, location, the disk
  and whether it is attached, why a folder is not indexed, and identical
  copies. Several items selected show their count and total size.
- **Tags**: coloured tags on files and folders, set in the inspector. Type a
  name and press Enter to add a tag (it is made if new). Click an offered tag
  to add it, or × to take one off. With several items selected, a tag on only
  some of them shows "1 of 4", and + puts it on the rest. Tags are kept
  in the catalog, so they work with the disk away. Tagged items show dots; the
  sidebar lists the tags, and a click lists everything with one, on every disk.
  Search understands `tag:name` (`tag:"two words"`), alone or with names.
  Tags follow files moved, renamed or copied through Catalogger, and files
  renamed outside it when they can be recognised (same size and date).
- **Notes**: a free-text note on any file or folder, written in the
  inspector (saved as you type). Notes live in the catalog like tags and follow
  files the same way. Items with a note show a small pencil, and the tooltip
  shows its first line. Search looks in notes as well as names: each word
  must match one or the other. Results found by a note show the matching
  part under their location. `note:word` searches notes only. With several
  items selected, one note can be written for all of them; if their notes
  differ, **Replace for All…** asks first.
- **Catalog folders on a disk are protected.** A catalog is the folder
  holding `catalogger.db`, whatever its name. When a cataloged disk holds one
  (the catalog in use too), its contents are never indexed. It shows with
  Catalogger's icon and a lock. Catalogger does not open it as a folder: a
  toast offers **Open Catalog** instead. Catalogger does not rename, move,
  copy, drag or delete it, and does not add it as a disk. A folder holding a
  catalog cannot be deleted, and the folder holding the open catalog cannot
  be moved or renamed. Older catalogs' `catalog.db` is renamed to
  `catalogger.db` when opened.
- **Drag and drop**: drag items onto a folder, the empty space of the folder on
  screen, a path bar crumb or a disk; drag them out to other apps; drop files
  from Files into Catalogger. Same filesystem moves, another copies; Ctrl
  copies, Shift moves. Holding a drag over a folder opens it.
- Grid of thumbnails or a list with size and date; the disk list shows which
  disks are attached, and notices when one comes or goes.

### Keys

| Key | Does |
| --- | --- |
| Ctrl+F, or just type | Search |
| Enter, double click | Open |
| (item menu) Open With… | Pick the app, as in Files; it can become the default |
| Backspace, Alt+Up | Parent folder |
| Alt+Left, Alt+Right, mouse side buttons | Back, forward (right click or long press on the buttons lists the places) |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| F2 | Rename |
| Delete / Shift+Delete | Move to trash / delete permanently |
| Ctrl+Shift+N | New folder |
| F5 | Update this folder |
| Ctrl+Shift+C | Copy path |
| Ctrl+1 | Grid or list |
| Ctrl+B | Flat View |
| Ctrl+I | Inspector (shows it with the tag field focused; Escape in it, in the tag field or the note, goes back to the files) |
| Ctrl+T, Ctrl+W | New tab (a copy of this one), close tab |
| Ctrl+Shift+T | Reopen the tab closed last |
| Ctrl+Enter, middle click | Open a folder in a new tab |
| Ctrl+Tab, Ctrl+PgUp/PgDn, Alt+1…9 | Switch tabs (Ctrl+Shift+PgUp/PgDn moves one) |
| Ctrl+D | Add disk |
| Ctrl+O | Open catalog |

The file keys only act while the file view has the focus, so they keep their
usual meaning in the search entry.

## Documentation

| Doc | For |
| --- | --- |
| [docs/STATUS.md](docs/STATUS.md) | Where it stands, the owner's decisions, what is next |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Modules, UI structure, data flow, invariants |
| [docs/CATALOG.md](docs/CATALOG.md) | The catalog folder, the schema, search, disk identity |
| [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) | Build, tests, headless UI checks, Flatpak, releasing |
| [docs/plans/](docs/plans/README.md) | Features agreed but not built yet |

```bash
cargo test
cargo run
```
