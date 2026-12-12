# Development, testing and packaging

## Machine

Ubuntu 26.04, GNOME on Wayland, Rust 1.93 (apt), GTK 4.22, libadwaita 1.9.
System packages: give the owner `sudo apt install …` to run; never run sudo.
`ffmpeg` is installed on the host (video thumbnails); `rsvg-convert` is not. No `sqlite3` CLI: query catalogs with Python `sqlite3`.

## Build and test

```bash
cargo build
cargo test            # 18 unit tests: db, exclude, filetype, mounts, thumbs, thumbjob, scanner, ops, dupes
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
`drop:PATHS>REL` `tag:NAME` `showtag:NAME` `keep:N` `flat:1|0`
`tab:new|close|reopen|N|open:REL`
`filter:KIND|.EXT,.EXT` `scroll:FRACTION`
`type:TEXT` (into the search entry, searching after its pause) `enter`
`scope:0|1|2` (all disks, this disk, this folder) `pattern:all|PAT` or
`pattern:N|PAT` (an exclude pattern as the settings add it) `hidden:1|0`
(Exclude Hidden Folders) `scanexclude` (exclude the top folder being scanned)
`backup:PARENT` `restore:FOLDER` `restorenew:BACKUP>PARENT` (no folder
chooser) `locate:N|FOLDER` `keepall` (Identical Files' all-sets button)
`snapfast:NAME` (40 ms after the step before, for an operation's box)
`select:N|all` `unselect` `inspector:1|0` `itag:NAME` (typed in the
inspector's tag field) `untag:NAME` `note:TEXT` (`\n` for a new line) `action:NAME`
`vaction:NAME:N` `notetype:TEXT` (typed, not yet saved) `pathbar` (prints
whether the path bar is shown) `suggestions` (prints the search field's
offers) `tagspage` `tagchoose:A,B` (tags chosen on the Tags page) `tp:ACTION[:ARG]`
(a Tags page action) `tagtick:NAME` `tagfind:TEXT` (the Tags menu's search,
then Enter) `tagrule:any|all` `tagview` (prints the query, the Tags
button and the rule) `dialogtext:TEXT` (the open dialog's
first entry) `close` `respond:ID` `wait:S` `idle` (also waits for
thumbnail jobs, list loads and pages being read) `snap:NAME` `snapnow:NAME` (250 ms after the
step before, to catch a list still loading) `run:SHELL` `quit`. Every step
but `snapnow` first waits for a list load to finish. Steps are split
on `;`, so `run:` cannot contain one; put such commands in a script file.
`run:mv disk disk-away` simulates detaching a path-identified disk.
`FLATPAK=1` runs the installed Flatpak instead (snapshots go to
`~/.var/app/com.digitalku.catalogger/cache/tmp`; delete afterwards).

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

What is left is GTK building and drawing a new page of grid cells (each
swap binds a few hundred cells); the list view is lighter than the grid.
With lists loaded by pages (614,742 entries, `cargo run` debug build),
opening the 10,295-item folder or flat view of a 276,011-file disk stalls
about 100 ms, and each further page 50–80 ms; before, putting every row in
the list held the window 124 ms (folder), 181 ms (50,000 files) and 518 ms
(200,000 files). Select All over all 276,011 files loads them in about two
seconds with the window answering.

Limits: no keyboard or pointer input (no real drag and drop: `drop:` calls
the drop handling directly; no clipboard), no portal dialogs (file choosers,
Open With); `add:` bypasses the folder chooser. Trash on
tmpfs fails ("not supported"), which exercises the Delete Permanently offer.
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
wayland/x11 fallback/ipc/dri. GLib trash goes through the portal. The runtime
ships `ffmpeg` (h264/hevc/vp9/av1 decoders). Verified in the sandbox: UUID via
UDisks2, video thumbnails, excludes.

## Releasing

Follow `../Linux/digitalku-flatpak/RELEASING.md` (read its `CLAUDE.md` first:
the owner types the GPG passphrase; `upload.sh` only when asked). 0.1.0 went
out 2026-12-12; that repo already has `apps/com.digitalku.catalogger.conf`,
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
