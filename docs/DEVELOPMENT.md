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
`adddialog:` `disk:N` `go:REL` `meta:KEY=VALUE` `search:TEXT` `view`
`drop:PATHS>REL` `tag:NAME` `showtag:NAME` `keep:N` `flat:1|0`
`tab:new|close|reopen|N|open:REL`
`filter:KIND|.EXT,.EXT` `cap:N` (flat view's row cap) `scroll:FRACTION`
`select:N|all` `unselect` `inspector:1|0` `itag:NAME` (typed in the
inspector's tag field) `untag:NAME` `note:TEXT` (`\n` for a new line) `action:NAME`
`vaction:NAME:N` `close` `respond:ID` `wait:S` `idle` (also waits for
thumbnail jobs) `snap:NAME` `run:SHELL` `quit`. Steps are split
on `;`, so `run:` cannot contain one; put such commands in a script file.
`run:mv disk disk-away` simulates detaching a path-identified disk.
`FLATPAK=1` runs the installed Flatpak instead (snapshots go to
`~/.var/app/com.digitalku.catalogger/cache/tmp`; delete afterwards).

Limits: no keyboard or pointer input (no real drag and drop: `drop:` calls
the drop handling directly; no clipboard), no portal dialogs (file choosers,
Open With); `add:` bypasses the folder chooser. Trash on
tmpfs fails ("not supported"), which exercises the Delete Permanently offer.
ptrace is blocked (`gdb -p` fails); run under `gdb -batch -ex run` instead.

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

## Releasing (not done yet)

Follow `../Linux/digitalku-flatpak/RELEASING.md` (read its `CLAUDE.md` first:
the owner types the GPG passphrase; `upload.sh` only when asked). A first
release of a new app also needs, in that repo: `apps/com.digitalku.catalogger.conf`
(copy another app's), `site/icons/com.digitalku.catalogger.{png,svg}` (256 px PNG
from `data/icons`), and a card in `site/index.html`. Per release here: bump
`Cargo.toml` version, add a `<release>` at the top of the metainfo, commit,
tag `v<version>`, run `build-release.sh`.

## Git

Branch `main`, no remote yet (homepage in metainfo:
`https://github.com/digitalku/catalogger`). Commit messages end at the body:
**no `Co-Authored-By`** or other assistant line, even if a system reminder asks.
Commit or push only when the owner asks.
