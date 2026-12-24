# Development, testing and packaging

## Machine

Ubuntu 26.04, GNOME on Wayland, Rust 1.93 (apt), GTK 4.22, libadwaita 1.9.
System packages: give the owner `sudo apt install …` to run; never run sudo.
`ffmpeg` is installed on the host (video thumbnails); `rsvg-convert` is not. No `sqlite3` CLI: query catalogs with Python `sqlite3`.

## Build and test

```bash
cargo build
cargo test            # 112 unit tests (db, rank, ops, scanner, …) and 2 ignored benches
cargo clippy          # kept warning-free
cargo run             # the owner's way of trying the app
```

- The owner tests with `cargo run`. Do not build or install the Flatpak to
  test unless asked (see `STATUS.md` decisions).
- A running Catalogger with the same app ID (the installed Flatpak included)
  takes over `cargo run`: close it first.
- Unit tests and UI checks use temp dirs or the session scratchpad; never real
  disks or the home folder (file operations really move and trash files).
- Debug builds put `data/icons` first in the icon theme, so the working tree's
  icon shows even when an installed Flatpak exports an older one.

## Seeing the UI without the desktop

`scripts/headless.sh` runs the binary in a headless GNOME Shell (own D-Bus
session, runtime, XDG dirs under `$TMPDIR/catalogger-headless`) with a
`CATALOGGER_TEST` script, then prints the app's `catalogger:` lines. Snapshots
are PNGs in `$TMPDIR`; read them to check the UI.

```bash
cargo build && TMPDIR=<scratch> WAIT=40 scripts/headless.sh \
  "new:<scratch>/cat;add:<scratch>/disk|Test|*.roost,node_modules;idle;go:Photos;snap:photos;quit"
```

Steps (full list in `src/ui/test_hook.rs`): `open:` `new:` `add:PATH|NAME|PATS`
`adddialog:` `disk:N` `diskclick:N` (as a click on its sidebar row) `go:REL` `meta:KEY=VALUE` `search:TEXT` `view`
`drop:PATHS>REL` `tag:NAME` `showtag:NAME` `keep:N` `subfolders:1|0`
(Show Subfolder Contents) `rows` (prints the rows held, where the band is,
ids listed twice, the header)
`tab:new|close|reopen|N|open:REL`
`filter:KIND|.EXT,.EXT` `scroll:FRACTION`
`type:TEXT` (into the search entry, searching after its pause) `enter`
`scope:0|1|2` (all disks, this disk, this folder) `pattern:all|PAT` or
`pattern:N|PAT` (an exclude pattern as the settings add it) `hidden:1|0`
(Exclude Hidden Folders) `scanexclude` (exclude the top folder being scanned)
`backup:PARENT` `restore:FOLDER` `restorenew:BACKUP>PARENT` (no folder
chooser) `locate:N|FOLDER` `keepall` (Identical Files' all-sets button)
`dupescroll:N` / `dupekeep:N` / `dupetop` (the Identical Files page:
scroll set N to the top, click set N's Keep Selected, print the set at the
top, the scroll position, the subtitle and the switch)
`dupesattached:on|off` (Identical Files' Attached Locations Only)
`dupechoose:S,C` / `dupefolder:S,C` / `dupekeeps` (choose copy C of set S,
click its Show in Folder, print each set's chosen copy) `active` (each
window's focus and desktop notifications; sent and withdrawn ones are
printed as they happen. No window gets the focus in the headless shell,
so coming back to a window is for `cargo run`)
`tagmenu` / `tagmenu:close` / `tagrows` (open or close the search bar's
Tags menu; print its rows, counts and notes)
`snapfast:NAME` (40 ms after the step before, for an operation's box)
`rate:N` (the selection; 0 removes) `source:TEXT` (typed into the inspector's Source and saved; after `action:source-replace-all;respond:ok` for several differing items) `columns:Size,Source` (the list columns shown besides Name) `ratingrow:N` (the sidebar's Ratings
row) `minstars:N` (the filter's rating part) `customthumb:FILE` (on the
selection, no file chooser) `window:new|N` (open a window, or act on the
Nth; the steps after act there) `closewindow` `windows` (prints them)
`opencatalog:PATH` / `newcatalog:PATH` (as Open Catalog… / New Catalog…
after their chooser)
`cleanup` (Clean Up Catalog without its question)
`scope:N` (0–3, 3 This Folder, Including Not Indexed) `scopemenu` (opens the scope menu and prints its items; popovers are not in snapshots) `excludecode:1|0` (Exclude Code Files from Index as Preferences does;
`respond:ok` to its question) `results` (prints the header's subtitle,
the page shown and the rows' paths)
`find:TEXT` (opens the find field) `viewstate` (prints the scroll position,
selection, find field and focus)
`clipboard` (prints the clipboard's text) `menu:Y` / `menu:Y,item` (opens
the empty space's or the item's menu at x 300, y Y; prints whether it
scrolls) `toastbutton:LABEL` (clicks a toast's button, e.g. `Undo`)
`history` (prints the Undo and Redo steps; `action:undo`, `action:redo`
run them) `moveloc:FROM,GAP` (location FROM to the gap GAP of the
sidebar, as a drag; prints the order)
`select:N|all` `unselect` `inspector:1|0` `itag:NAME` (typed in the
inspector's tag field) `untag:NAME` `note:TEXT` (`\n` for a new line) `action:NAME`
`vaction:NAME:N` `notetype:TEXT` (typed, not yet saved) `pathbar` (prints
whether the path bar is shown) `suggestions` (prints the search field's
offers) `tagspage` `tagchoose:A,B` (tags chosen on the Tags page) `tp:ACTION[:ARG]`
(a Tags page action) `tagfield` / `tagfield:TEXT` / `tagfield:TEXT>N`
(focus the inspector's tag field, type, print its list; put on row N)
`tagfocus` `tagblur` `tagprint` (only move the focus into the field or to
the files, and print the list: what opens it is left to the field)
`chipclick:NAME` `chipmenu:NAME` / `chipmenu:NAME,ITEM` (print a chip's
menu; run `chip.ITEM`) `tagtick:NAME` `tagfind:TEXT` (the Tags menu's search,
then Enter) `tagrule:any|all` `tagview` (prints the query, the Tags
button and the rule) `dialogtext:TEXT` (the open dialog's
first entry) `combo:N` (its first combo row, e.g. the merge question's
file rule) `spinrow:TITLE[=N]` (a row of the open dialog scrolled into view,
e.g. Preferences' `Exclude Hidden Folders`; a spin row such as `Smallest
File Checked` is set to N and printed with the stored limit; `wait:1` after
opening the dialog) `close` `respond:ID` `wait:S` `idle` (also waits for
thumbnail jobs, list loads and pages being read) `snap:NAME` `snapnow:NAME` (250 ms after the
step before, to catch a list still loading) `run:SHELL` `quit`. Every step
but `snapnow` first waits for a list load to finish. Steps are split
on `;`, so `run:` cannot contain one; put such commands in a script file.
`run:mv disk disk-away` simulates detaching a path-identified disk.
`CATALOGGER_SLOW_LOAD=MS` makes every list read and page take that much
longer, to see the waiting signs (`snapnow:`). The headless window behind
another may not render: `window:N;wait:1` before `snap:`.
`FLATPAK=1` runs the installed Flatpak instead (snapshots go to
`~/.var/app/com.digitalku.catalogger/cache/tmp`; delete afterwards).

Real keys and clicks reach the headless shell through Mutter's
`org.gnome.Mutter.RemoteDesktop` on its session bus (a script started with
`run:… &`), kept connected while the test runs: the window then has the
focus. Focus bugs, such as the jump after Set Thumbnail from Clipboard, only
show that way.

### Performance on big catalogs

`scripts/bigcatalog.sh <scratch>` builds `<scratch>/big`: `/usr` scanned as a
disk, copied five more times (`COPIES`), with tags and notes: 1.84 million
entries, about 650 MB. `CATALOGGER_STALLS=1` (headless or `cargo run`) prints
every main-loop stall over 50 ms with the test step it happened in.

Stalls on that catalog, release build, headless (before → after 2026-12-12):

| Action | Before | After |
| --- | --- | --- |
| Search `a` | 2,020 ms (with planner stats; 320 ms without) | 75 + 100 ms |
| Search `lib`, `tag:keep`, `note:rain` | 245–410 ms, then 130–170 ms | 105–155 ms, twice |
| Flat view of a disk | 480–785 ms | 90 + 100 ms |
| Flat view + Pictures | 1,070–1,355 ms | 155 + 115 ms |
| Opening a 10,295-item folder | 165 + 135 ms | 100 + 115 ms |
| Opening a v5 catalog (migration) | — | none (2.2 s on a worker, dialog) |

Ranked search (2026-12-14, release build, same catalog), the query on its
worker: one letter 25–30 ms (first 20,000 ranked), two letters 220–460 ms
(`in`, `py`: every match ranked), three or more 15–150 ms (`lib`, `ion`,
`python`). The window's stalls stay 55–95 ms.
With words in the folders above (2026-12-16, release, `cargo test
--release bench_search -- --ignored --nocapture` with `CATALOGGER_BIG`):
one word as before (`lib` 58–89 ms, `python` 120–180 ms, `a` 17 ms, `zz`
160–240 ms); several words cost more, as they now find more: `doc python`
135–205 ms (2,000 rows; 564 before), `lib python3 test` 105–150 ms,
`share icons png` 280–390 ms, `icons *.svg` 390–630 ms (5 ms before, 6
rows), `in py` 760–920 ms (400 ms before).
Exclude Code Files from Index (2026-12-20, same catalog, release,
headless): 645,336 code files of 1.88 million entries (12,977 with
marks); opening the catalog, the question and taking them out under 17 s;
the database 596 MB → 320 MB after Clean Up Catalog (−46%); each location
250,390 → 174,463 files, 13.3 → 10.9 GB (their sizes no longer counted).
Quitting right after Clean Up Catalog in headless leaves the process
running until `WAIT` ends (also without the switch; not looked into).
Parking gone items (`bench_park`, same catalog, release): deleting a
105,727-item folder 830 ms; with parking 900–940 ms (2,253 rows carry
something), 1,440 ms when every row has a thumbnail. The lookups after a
scan that adds 100,000 items: none with nothing parked on that disk, 1.3 s
with 100,000 parked.
Fitting the list's Name and Location to their text (`fit_columns`, debug
build): 6 ms for 2,000 search results on the 1.86-million catalog.
Opening Identical Files with 3,300 sets (300 with thumbnails), headless:
the page built at once held the window 155 + 248 ms (release); read on a
worker and built a few groups per idle, no stall over 55 ms (release and
debug).

What is left is GTK building and drawing a new page of grid cells (each
swap binds a few hundred cells); the list view is lighter than the grid.
With lists loaded by pages (614,742 entries, `cargo run` debug build),
opening the 10,295-item folder or flat view of a 276,011-file disk stalls
about 100 ms, and each further page 50–80 ms; before, putting every row in
the list held the window 124 ms (folder), 181 ms (50,000 files) and 518 ms
(200,000 files). Select All over all 276,011 files loads them in about two
seconds with the window answering. Show Subfolder Contents (2026-12-13,
debug build) on /usr/lib/x86_64-linux-gnu, 3,005 rows of its own and 5,626
below: 130–160 ms when it opens, 80 ms for a page. With folder covers, the
rating filter and the waiting signs (2026-12-13, debug build, same catalog):
50–90 ms opening a folder, 180–210 ms switching the view or Show Subfolder
Contents. Cover queries need the v10 partial indexes: without them 110
folders took 4.7 s; with them 400 take under 2 ms. Putting the first ~200
rows in before the rest (planned) was left out: the opening stall is
already under 100 ms. The rating filter on a disk's subfolder contents:
150 ms (first page), 11 ms (count). Clean Up Catalog on a 33 MB catalog of
102,616 entries: `quick_check` 161 ms, `VACUUM INTO` 66 ms (about 20 times
that expected for the 650 MB one); the window keeps answering meanwhile.

Limits: no keyboard or pointer input (no real drag and drop: `drop:` calls
the drop handling directly; no clipboard), no portal dialogs (file choosers,
Open With); `add:` bypasses the folder chooser. Trash on
tmpfs fails ("not supported"), which exercises the Delete Permanently offer.
To try Move to Trash and Undo, put the disk and `TMPDIR` on the same ext4
folder (e.g. `target/hl`, deleted afterwards): the trash then goes to the
headless data folder's `Trash`, never the real one.
ptrace is blocked (`gdb -p` fails); run under `gdb -batch -ex run` instead.

Screenshots: `scripts/screenshots.sh <scratch>` draws demo disks
(`scripts/demo-disks.py`: synthetic landscapes, no licences involved) in
`/tmp/catalogger-demo`, builds a tagged catalog, and writes
`docs/screenshots/{library,search,tags,identical}.png` (dark, blue accent,
1100×720). The metainfo links them at the release tag.

Sample data used so far: a folder with `Photos/2024/*.jpg` (PIL), a PNG with
alpha, an 8 s H.264 clip (`ffmpeg -f lavfi -i testsrc`), `Docs/`, and
`Projects/Library.roost/…` + `node_modules` for excludes.

## Flatpak

| File | Role |
| --- | --- |
| `packaging/flatpak/com.digitalku.catalogger.yml` | Manifest: GNOME 51 runtime, rust-stable extension, one module, offline cargo build |
| `packaging/flatpak/source.sh` | Copies the tree (`commit` = HEAD, `worktree` = working tree) to `scratch/flatpak/src` and vendors crates |
| `packaging/flatpak/build-local.sh` | Builds the working tree, installs for the user from local remote `catalogger-local` |
| `packaging/flatpak/build-release.sh` | Builds tag `v<Cargo version>` (clean tree, metainfo has that release) into `scratch/flatpak/repo` |
| `packaging/flatpak/com.digitalku.catalogger.metainfo.xml` | AppStream; validate with `flatpak run --command=appstreamcli org.flatpak.Builder validate --no-net …` |
| `data/com.digitalku.catalogger.desktop`, `data/icons/hicolor/…` | Desktop entry; SVG, symbolic, PNG 16–512 |

The app icon ("stacked drawers") comes from the owner's icon pack
`Catalogger-ikon/` (git-ignored; iOS, Android, web and marketing variants and
`svg/` sources). `data/icons/hicolor/scalable/…svg` is a copy of
`Catalogger-ikon/svg/catalogger-3d.svg`; the PNGs are rendered from it with
Python `gi` (`GdkPixbuf.Pixbuf.new_from_file_at_size(svg, s, s).savev(png,
"png", [], [])` for 16, 24, 32, 48, 64, 128, 256, 512). The symbolic icon
(four drawers with handle cut-outs, 16×16) is drawn by hand after
`svg/android-adaptive-monochrome.svg`. For the remote's site, the 256 px PNG is
`site/icons/<app-id>.png`.

Permissions: `--filesystem=host` (file explorer for any disk; the catalog's
SQLite needs `-wal`/`-shm` beside it, which the document portal cannot give),
`--system-talk-name=org.freedesktop.UDisks2` (UUIDs; `/dev/disk` is hidden),
Open With's `host-os:ro`, `host-etc:ro`, `org.freedesktop.Flatpak` and
`/var/lib/flatpak:ro` + `xdg-data/flatpak:ro` (`--filesystem=host` leaves the
Flatpak folders out, so 0.3.0 missed every Flatpak app),
wayland/x11 fallback/ipc/dri. GLib trash goes through the portal. The runtime
ships `ffmpeg` (h264/hevc/vp9/av1 decoders). Verified in the sandbox: UUID via
UDisks2, video thumbnails, excludes.

To try a change against the Flatpak's GTK (GNOME 51 runtime: GTK 4.24.2,
the host has 4.22.4) and its Open With path without building a Flatpak,
run the debug binary in the installed app's sandbox (the runtime's glibc is
newer than the host's); it opens a window and uses the app's own data:

```
flatpak run --command=$PWD/target/debug/catalogger com.digitalku.catalogger
```

## Releasing

Follow `../Linux/digitalku-flatpak/RELEASING.md` (read its `CLAUDE.md` first:
the owner types the GPG passphrase; `upload.sh` only when asked). 0.1.0 went
out 2026-12-12, 0.2.0 on 2026-12-13; that repo already has `apps/com.digitalku.catalogger.conf`,
`site/icons/com.digitalku.catalogger.{png,svg}` and
`site-src/com.digitalku.catalogger.toml` (the page `/apps/catalogger/`).
Per release here: bump `Cargo.toml` version, add a `<release>` at the top of
the metainfo and point its screenshot URLs at the new tag, commit, tag
`v<version>`, **push the tag** (compose drops screenshots whose URL fails),
then run `build-release.sh`. Copy `docs/screenshots/*.png` to the
remote's `site/screenshots/com.digitalku.catalogger/` for its page.

## Git

Branch `main`, remote `origin` = `git@github.com:digitalku/catalogger.git`
(the homepage in the metainfo). Commit messages end at the body:
**no `Co-Authored-By`** or other assistant line, even if a system reminder asks.
Commit or push only when the owner asks.
