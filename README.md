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
- **Each catalog keeps how it is shown** in its folder (`settings.json`):
  the views for folders and for search, the zoom of each view, the list
  columns and their widths, the inspector, hidden files, folder covers,
  Search In and the open tabs. It looks the same on another computer.
- **Any disk or folder** can be added: each is a **location** in the
  sidebar (Add Location…, Ctrl+D), shown with a folder icon when it is a
  folder and a disk icon when it is a whole disk. Drag a location up or
  down the sidebar (or **Move Up** / **Move Down** in its menu) to put the
  list in your own order; the catalog keeps it. Disks are recognised by their filesystem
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
  **Exclude Hidden Folders** (Preferences, on in new catalogs) leaves folders
  whose name starts with a dot (`.git`, `.cache`) out the same way; switching
  it applies at once (asking first when hidden folders are indexed).
  Apart from that, **Show Hidden Files** (Ctrl+H, the folder menu, or
  Preferences → This Catalog → View; off by default) decides
  whether names starting with a dot are listed at all, in folders, subfolder
  contents (with what is inside hidden folders) and search results. A folder one goes
  into on purpose shows what is in it.
  A pattern added in the settings applies at once, as from the menu (after a
  confirmation when it matches indexed folders), and removing one indexes
  those folders again.
  Excluded folders carry a "not indexed" mark (also in the path bar), say in
  a tooltip which pattern excludes them, and inside one the banner names it
  with an **Exclude Settings** button. Preferences can hide them altogether
  (**Show Excluded Folders**, on by default).
  A folder's menu has **Exclude from Index…**: only that folder (a path
  pattern for its disk) or every folder of its name on the disk. After a
  confirmation that says how many items, and how many with tags, notes,
  ratings or sources, the
  catalog forgets what is inside at once; the folder keeps its own tags and
  notes. **Include in Index** undoes it and indexes the folder again (at the
  next scan if the disk is away); a folder kept out by a name pattern or one
  for every disk points to the exclude settings instead.
- **No disk twice.** Adding a whole disk when some of its folders are already
  in the catalog as disks of their own turns them into folders of the new disk,
  keeping their thumbnails, and their excluded folders limited to them. Adding a
  folder of a disk already in the catalog just opens it there.
- **Offline browsing.** A disk that is not attached is browsed from the catalog,
  thumbnails included, under a banner. Opening a file asks for the disk.
- **Type to find** in the list on screen, without searching: a small field at
  the bottom right jumps to the first item whose name matches (names starting
  with the text first) and counts the matches. Nothing is hidden, and it
  closes by itself after five seconds. With an item selected, 0–5 rate it
  instead of starting to find.
- **Search** every location at once (**All Locations**), only the open
  folder's location (the menu says its name: **In “Projects”**), or only
  the folder on screen and what is below it (**This Folder**); where a new
  search looks is set in Preferences → This Catalog → View (**Search In**).
  **This Folder, Including Not Indexed** (the button says **This Folder +**)
  also finds what the catalog does not hold, read from the disk: code files
  (Exclude Code Files from Index) and what is inside excluded folders. Those
  results come in as the disk is read, dimmed as not indexed, among the
  others where they rank; the subtitle counts them, and a stop button ends
  the disk's part. By name only: `tag:`, `note:` and `rating:` never find
  them. Only for an attached location on this computer, not a network one. A search starts a second
  after the last key (from two characters on), or at once with Enter; with
  **Search While Typing** off, only Enter searches. A word finds names, notes
  and tag names holding it (substring, case-insensitive); `*` and `?` match
  whole names (`*.mkv`, `IMG_????.jpg`). Words side by side must all match;
  `OR`, parentheses and a leading `-` combine them, as in Roost:
  `(tag:bali OR tag:lombok) -tag:wip`. `tag:NAME` (`tag:"two words"`),
  `note:TEXT`, `source:TEXT`, `is:tagged`, `is:untagged`, `is:noted`,
  `is:sourced`, `is:unsourced` and `is:code` (code files, in a catalog that
  keeps them) narrow it. Results come best first:
  folders named exactly the words, then files named so (extension or
  not), then the rest under an **Other Matches** band: names starting
  with the words, names holding them as whole words (`hd-wallpaper-4k`,
  `MyWallpaper`; `Wallpapers` counts), names holding them inside other
  words, and last what matched only by a tag or a note. Folders come
  before files at each step. With two words or more, a word may also be
  the name of a folder the item is in: `pajak kos` finds the folder `Kos`
  inside `Pajak` (and `kos` files in it), right after the exact matches;
  `-arsip` leaves out what is inside a folder `Arsip`. Results show the
  matching words in bold; in the grid the line under a name says where it
  is, in the list **Folder** is the second column; an item in a location
  that is not attached has a drive emblem; one found by a tag says which.
  Search results keep a view of their own: a list for search while folders
  stay a grid (or the other way), switched with the view button while
  searching. In the list, Name and Location are as wide as their longest
  text, and the list scrolls sideways when they do not fit; a location still
  too long is cut at its start, so the folder an item is in stays seen. A
  column dragged wider keeps its width; **Reset Column Widths** (the list
  header's right-click menu) fits them again.
  The header counts results, folders, files and disks. While
  typing, a list under the field offers the tags (after `tag:` or `-tag:`)
  and the fields; Up/Down, then Enter or Tab, takes one. The **Tags** button
  beside the scope ticks several tags at once: **All** finds only items
  with every ticked tag (`tag:liburan tag:kerja`), **Any** items with one of
  them (`(tag:liburan OR tag:kerja)`). A search field at the top of its
  menu finds a tag; Enter ticks the first one found. With the location or
  **This Folder**, it lists only the tags found there, with their counts
  there (a ticked tag stays, with 0). It reads the query, so tags typed by
  hand show ticked, and it rewrites only the tag part of it; the rule is
  remembered. A query with a
  mistake (`tga:bali`, an open quote) is not searched: a line under the field
  says what is wrong. At most 2,000 results are listed: with more matches,
  the best 2,000, and the header says how many match in all ("Best 2,000
  of 48,213").
- **Smooth on big catalogs.** Folders, search results and
  excluded folders read from a disk are loaded in the background. Long
  folders (with their subfolder contents) load by pages as you scroll: the first 1,000 rows at
  once, the next ones as the end comes near ("13,000 of 276,011 files" in the
  header), with no limit; Ctrl+A loads the rest before selecting all (asking
  first above 50,000), and Show in Folder pages towards its item. Anything
  taking longer than a moment shows a spinner (in the header or the search
  bar) instead of freezing the window, and typing on in search drops the
  search before. Thumbnails are decoded in the background too. A catalog from
  an earlier Catalogger is updated once, with a dialog, when it opens.
- **Tabs**, as in Files: each with its own Back/Forward history, Show
  Subfolder Contents and filter. Middle click (or **Open in New Tab**, Ctrl+Enter) opens a
  folder, a disk or a path crumb in a new tab; files dropped on a tab go into
  its folder. The tabs left open are reopened with the catalog next time.
- **Show Subfolder Contents** (Ctrl+B, header button, folder menu; as in
  Roost): a folder lists its subfolders and its own files as usual, then
  every file in its subfolders, under **In Subfolders · 412** (a band in the
  list, a divider across the grid); the Folder column (in the grid, the line under the name) says which
  subfolder each comes from, and the header counts both ("12 here · 412 in
  subfolders"). From the catalog, so it works with the disk away; however
  many files there are, loaded by pages as you scroll. **Show in Folder**
  opens a subfolder file's own folder.
- **Exclude Code Files from Index** (Preferences → This Catalog, beside
  Exclude Hidden Folders; off at first): source code, build output and
  project data (`.js`, `.py`, `.rs`, `.json`, `.o`, `.css`, …, by extension)
  are not cataloged, to keep the catalog small and search free of them.
  Folders stay, and so does everything else in them: a `readme.md` inside
  `node_modules` is still found. `.html`, `.xml`, `.md`, `.txt` and `.svg`
  are not code. Turned on in a catalog that has code, it asks first, takes
  them out (their tags and notes come back if it is turned off before Clean
  Up Catalog) and offers **Clean Up** to give the space back. Turned off,
  they come back at each location's next scan (**Scan Now** in the toast).
  While a location is attached, its folders still list their code files,
  read from the disk and dimmed as not indexed (no tags, notes or ratings;
  search does not find them; not in Show Subfolder Contents). Folder sizes
  count only what is cataloged, as for excluded folders. A whole folder
  such as `node_modules` can still be excluded with a pattern.
- **Show only a kind of file** (filter button): Pictures, Videos, Audio,
  Documents, Archives, or extensions typed in (`jpg, cr2`), and a **Rating**
  part ("★★★★ and up"). It applies to the
  folder (subfolders stay listed), to its subfolder contents and to search
  results. Show Subfolder Contents with `.jpg` at a disk's root lists every
  JPEG on the disk. Both stay on
  while moving between folders, and Back/Forward remembers them; a chip
  beside the path turns each off.
- **Thumbnails** of pictures (JPEG, PNG, WebP, GIF, TIFF, BMP, through the
  `image` crate, EXIF orientation applied) and of videos, HEIC and AVIF
  (through `ffmpeg`, when it is there). They are stored as files in the catalog.
  A scan only indexes; the folder you open gets its thumbnails in the
  background, filling in as they are made. **Make All Thumbnails** (disk menu
  or Properties) makes every missing one of a disk, for browsing it with
  pictures while it is away; the folder on screen still goes first.
  **Large Thumbnails** (Preferences → This Catalog → Thumbnails, off) makes
  them 512 px instead of 256, sharp at the grid's biggest sizes, for about
  four times the space; Make All Thumbnails then makes the smaller ones
  again.
- **Custom thumbnails** (as Roost): **Set Thumbnail from Clipboard** (a
  picture copied in a browser or editor, or a picture file copied in Files),
  **Set Thumbnail from File…** and **Remove Custom Thumbnail** in the item
  menu, for files and folders. Kept through scans and changes of the file,
  copied with the file, and kept in backups.
- **Folder covers**: in the grid, a folder shows up to four of its pictures
  inside its icon (its own newest first, then from its subfolders), from the
  catalog, so with the disk away too. With the disk attached, the
  thumbnails a cover lacks are made. Preferences → Application → Folder
  Covers turns them off.
- **Star ratings** (1–5, as Roost): the stars in the inspector, keys 0–5 on
  the files, or **Rating** in the item menu; a Rating column in the list.
  The sidebar's **Ratings** group lists the catalog's items by rating; the
  filter button narrows a folder to "★★★★ and up"; search knows
  `rating:4`, `rating:>=4`, `is:rated`, `is:unrated`. Rating several items
  shows a toast with **Undo**.
- **Source**: where an item came from, a link or any text (“Budi's
  phone”), as Roost. Written in the inspector's **Source** field (saved when
  left or with Enter; several items as notes, with **Undo**); a link gets an
  **Open in Browser** button there, and **Open Source** / **Copy Source
  Address** in the item menu. Files downloaded with Chrome, Brave or Edge,
  `wget --xattr`, `curl --xattr` or `yt-dlp --xattrs` carry their address
  with them (`user.xdg.origin.url`, else the page in
  `user.xdg.referrer.url`; Windows' `Zone.Identifier` on NTFS): scans and
  Catalogger's own file operations read it into the catalog, where it stays
  even when a program saves the file again without it. Firefox writes none.
  A typed source is never replaced by the file's; one cleared by hand does
  not come back. The list has a **Source** column (hidden at first: the
  **Columns** menu, a right click on the list header or the folder menu,
  shows it and hides the others) with the site's name, which opens the link
  with a click. `source:pinterest` finds them; plain words do not look in
  sources. Copies made in Catalogger keep the file's address too.
- **Import File Properties…** (temporary, to be removed): in a folder's
  menu, reads what Roost's **Export file properties…** wrote for that folder
  and gives each file its tags, source and note, with Roost's timeline under
  the note, and puts its subtitles beside it (`film.srt`). Files not found
  under the folder are skipped and listed (Copy List); importing again once
  they are back fills in only what was missing. With the disk away, the
  tags, sources and notes are imported and the subtitles wait for it.
- **Several windows** (Ctrl+N, the main menu, or the desktop icon's menu):
  each with a catalog of its own, so two catalogs are open at once. A
  catalog open in one window is brought to the front instead of opening
  twice. **Open Catalog…** and **New Catalog…** in a window showing a
  catalog open a new window, so that one stays as it is (to change a
  window's catalog: Close Catalog, then the start page); on the start page
  they open there. **Open in New Window** on a recent catalog (right
  click). Copy in
  one window, paste in another; a change made in one shows in the other.
  Closing a window while it copies or moves asks first.
- **Waiting is shown**: a thin line over the files the moment a folder is
  clicked, "Loading…" (or "Reading from “Disk”…" for a slow disk) when it
  takes a while, "Loading more…" at the end of a long list still being
  read, and lists and thumbnails fade in.
- **Opening files, as in Files.** A double click opens a file with the app
  chosen for its kind; the first time (none chosen yet) Catalogger asks, with
  its own list of apps (recommended ones first, the system's default on top)
  and **Always use for “PDF document”**, which makes that choice the
  default. **Open With…** in the item menu always asks, and changes the
  default. The inspector says which app Open uses; Preferences → Application
  → Default Apps lists them, each with a way to ask again. The system's own
  defaults are not changed.
- **Backups.** Preferences → This Catalog → Backup: **Back Up Now…** copies the catalog's database
  (disks, files, tags, notes, exclude patterns, identical files, settings)
  into a new folder, without the thumbnails (they are made again). A backup
  is a catalog folder itself: Open Catalog opens it as it is. **Restore…**
  beside it puts one back (asking first; the database it replaces is kept as
  `catalogger.db.before-restore <date>`, the last three). **Restore a
  Backup…** on the start page makes a new catalog from a backup, for when the
  catalog itself is lost. The group shows when the last one was made.
  Removing a disk says how many items, and how many with tags, notes,
  ratings or sources, are
  lost with it.
- **Clean Up Catalog** (Preferences → This Catalog → Maintenance): the
  database does not shrink by itself when items are removed; this gives the
  space back, tidies the search, forgets what is kept for items that are
  gone (below), removes thumbnails nothing uses and checks the catalog for
  damage. It shows how much can be freed and how many gone items are kept,
  asks first, and takes a few seconds while the catalog closes and opens
  again. After removing a big disk, or once more than 20,000 gone items are
  kept, a toast offers it.
- **Nothing is forgotten until Clean Up.** An item moved to the Trash, or
  deleted, trashed or moved outside Catalogger, or excluded from the index,
  leaves the catalog's lists and search at once, but its tags, note,
  rating, source, hashes and thumbnail are kept. If it comes back (restored
  from the Trash, put back, included again, or moved elsewhere on the disk
  and found there) it gets them back: "Tags and notes of 3 items came
  back". Delete Permanently and Remove Disk forget at once.
- **A disk not found any more** (formatted again and filled back, a folder
  added as a disk that was renamed, a share mounted elsewhere): **Locate…**
  in its menu or on its banner points Catalogger at where it is now. The
  folder is compared with the catalog first ("48 of 50 sampled files are
  there"); tags, notes and thumbnails stay.
- **Progress for file operations.** Copying, moving, moving to the Trash and
  deleting show in their own box in the sidebar: a real bar, "1,234 of 5,000"
  or "1.2 GB of 4.5 GB · 35 MB/s · about 2 minutes left" (a moving bar for a
  single item), and a × to stop (what is done stays done). An operation
  started meanwhile waits its turn. In Identical Files, **Keep Selected…**
  at the top handles every set shown (100 at a time) in one go, each set has
  its own **Keep Selected** beside Ignore (the other copies go to the
  Trash), and each shows where it stands while it is handled.
- **Move to Trash at once,** as in Files: a toast says what went, with
  **Undo**, which puts the items back from the Trash with their tags and
  notes.
- **Undo and Redo** (Ctrl+Z, Ctrl+Shift+Z, or the folder's right-click
  menu), as in Files, five steps back: a move or a rename goes back, copies
  and new items go to the Trash, items moved to the Trash come back. Items
  changed since are left alone, and nothing is put over something new.
  Delete Permanently and merging folders cannot be undone, and empty the
  history. Delete Permanently (Shift+Delete) asks first, saying how many
  items the folders hold and how many have tags, notes, ratings or
  sources, which are lost with them.
- **Copy Path** sits beside Cut and Copy in an item's menu, as a button
  beside the inspector's Folder, in the folder menu and the menu of the
  empty space (the open folder's path), and in a right-click menu on the
  path bar's folders (with Open in New Tab and Show in Files). Ctrl+Shift+C
  copies the selected items' paths, or the open folder's with nothing
  selected. A disk that is not attached gives its last path, and the toast
  says so.
- **Excluding while scanning.** Exclude from Index… on a folder during a
  scan skips it at once while the scan goes on. Adding a disk lists its top
  folders with switches (system folders such as `Windows`, `Program Files`
  and `node_modules` start off) so they are never scanned at all.
- **A file explorer that keeps the catalog up to date.** New Folder, New
  File (an empty file, `New File.txt` to start with), Rename (the name is
  selected without its extension), Cut/Copy/Paste (also between disks, and
  with Files or any app that copies files, both ways), Move to Trash and
  Delete, done in Catalogger, change the disk and the catalog together.
  When a pasted or dropped item's name is taken there, Catalogger asks
  first: folders of one name can be **merged** (or both kept, the incoming
  one as “Name (2)”), with a rule for files of one name inside them:
  **Rename** (the default, “a (2).jpg”), **Replace** or **Skip**; files
  alone get Skip / Rename / Replace. Merged items keep their tags, notes,
  ratings, sources and thumbnails; a merged move removes the source folder
  only once it is empty. Files changed outside
  Catalogger are caught up with in two ways: every folder of an attached disk is
  compared with the disk when it is opened (new, changed and removed files are
  recorded; changed subfolders are rescanned), and **Update This Folder** (F5) or
  **Scan Location** rescans a folder or a whole location.
- **Identical files** are found at the end of each scan, in the scan's own
  progress: files sharing a size (picked from the catalog) are compared by a
  quick fingerprint, then by their whole contents (BLAKE3). The result is kept
  in the catalog, so unchanged files are never read again and copies on
  detached disks count too; copies made in Catalogger take their originals'
  fingerprints. When the window is not in front, a desktop notification
  tells of them too; it goes (with the dock's badge) once you are back in
  the window. The scan's notice and the sidebar's **Identical Files** row
  open the Identical Files page in the window, as the Tags page (Back
  leaves it, and Back from a folder opened with Show in Folder comes back
  to it where it was): keep one copy (the one modified longest ago is chosen
  until you pick another; the copy you pick stays picked while the window is
  open, also after Show in Folder and Back) and trash the others (each checked first: one changed since the last scan, by size, date or inode, is compared byte for byte with the kept copy and left alone if it differs; unchanged ones are not read again), or ignore a set (until a further copy appears). Files with
  copies carry a small mark; **Show Identical Copies** in the item menu,
  and the inspector lists the other copies under the details, before tags.
  Preferences: smallest file checked, in KB (1024 KB = 1 MB, the default), and Compare Every Copy Before Trashing (off; slower, reads every copy). Copies on network disks are always compared. Only copies on attached disks
  can be trashed: when the others are all away, the button says which disk to
  attach. **Attached Locations Only** at the top of the page (kept per catalog)
  shows only the sets with a copy to trash on the disks attached now, and
  follows disks as they come and go. With copies on disks away, the
  all-sets button reads **Keep Selected in Attached Locations…**: the copies
  in locations that are not attached are skipped. The page opens at once and fills in as the sets are read. It
  follows changes in place: after Keep Selected on a set far down, the
  sets below move up and the view stays where it was.
- **Inspector** (Ctrl+I, or the button at the right of the header): a pane
  beside the files showing the selection, or the folder on screen when nothing
  is selected. It shows a preview, size, items inside, date, location, the disk
  and whether it is attached, why a folder is not indexed, and identical
  copies. Several items selected show their count and total size.
- **Tags**: coloured tags on files and folders, set in the inspector's
  **Add a tag** field. Clicking it lists the tags used last (Recent, kept per
  catalog); typing lists the tags whose name has the text, and **Create
  “…”** when none has that name. Click one, or Down/Up and Enter; Enter alone
  puts on the tag typed (made if new); Escape closes the list. × takes a tag
  off. Click a tag's name to search for it; right click it for Add to
  Search, Search Without, Search in New Tab and Take Off. With several items
  selected, a tag on only some of them shows "1 of 4", and + puts it on the
  rest. Tags are kept in the catalog, so they work with the disk away.
  Tagged items show up to five dots, then "+N".
- **Tags page**: the sidebar's **Tags** row opens a page listing every tag
  with its colour and how many items carry it, filtered by name and sorted by
  name or use. Tags are chosen as files are; their menu (right click or ⋮)
  has **Show Items** (also double click), **Add to Search** (joined by the
  Tags button's rule), **Search Without**, **Rename…** (F2; a name another
  tag has merges the two), **Colour** and **Delete…** (the Delete key).
  **New Tag…** makes one with no items. The page is a place of its own for
  Back, Forward and tabs.
  Tags follow files moved, renamed or copied through Catalogger, and files
  renamed outside it when they can be recognised (same size and date).
- **Notes**: a free-text note on any file or folder, written in the
  inspector, saved when the note is left (another selection, the files, Escape
  or Ctrl+Enter); a line under it says so. A note written for several items
  shows a toast with **Undo**. Notes live in the catalog like tags and follow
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
  disks are attached, and notices when one comes or goes. A click on a disk
  opens its top folder, also from a folder inside it.

### Keys

| Key | Does |
| --- | --- |
| Ctrl+F | Search |
| Just type | Find in the list on screen: Down/Up or F3/Shift+F3 next and previous, Enter opens, Escape closes |
| Enter, double click | Open |
| (item menu) Open With… | Pick the app, as in Files; it can become the default |
| Backspace, Alt+Up | Parent folder |
| Alt+Left, Alt+Right, mouse side buttons | Back, forward (right click or long press on the buttons lists the places) |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo (file operations) |
| F2 | Rename |
| Delete / Shift+Delete | Move to trash / delete permanently |
| Ctrl+Shift+N | New folder |
| Ctrl+Alt+N | New file |
| F5 | Update this folder |
| Ctrl+Shift+C | Copy path (the open folder's when nothing is selected) |
| Ctrl+1 | Grid or list |
| Ctrl++, Ctrl+−, Ctrl+0; Ctrl + scroll wheel; pinch | Zoom in, out, back to Medium (grid: six sizes, Small to Giant; list: four, Compact to Large; also in the view button's menu) |
| Ctrl+B | Show Subfolder Contents |
| Ctrl+H | Show or hide hidden files (also in the folder menu and Preferences) |
| Ctrl+I | Inspector (shows it with the tag field focused; Escape in it, in the tag field or the note, goes back to the files) |
| Escape, Ctrl+Enter in the note | Save the note and go back to the files |
| F2, Delete on the Tags page | Rename, delete the chosen tags |
| Ctrl+T, Ctrl+W | New tab (a copy of this one), close tab |
| Ctrl+Shift+T | Reopen the tab closed last |
| Ctrl+Enter, middle click | Open a folder in a new tab |
| Ctrl+Tab, Ctrl+PgUp/PgDn, Alt+1…9 | Switch tabs (Ctrl+Shift+PgUp/PgDn moves one) |
| Ctrl+D | Add disk |
| Ctrl+N | New window |
| 1–5, 0 | Rate the selection, remove its rating |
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
