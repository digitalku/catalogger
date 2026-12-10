# CLAUDE.md — Catalogger

A disk catalog and file explorer for GNOME, in Rust with GTK 4 and
libadwaita. App ID `com.digitalku.catalogger`. It ships as a Flatpak through
the Digitalku remote (`../Linux/digitalku-flatpak`), never Flathub.

**Read `README.md` first:** features, the catalog folder's layout, the `src/`
layout, the test hook and the Flatpak scripts are there.

Features agreed but not built yet are planned in `docs/plans/` (`tags.md`,
`thumbnails-on-browse.md`, `back-forward.md`, `duplicates.md`,
`drag-and-drop.md`, `overlapping-disks.md`). A new request is written there
first; build one only when the owner asks.

## Rules

- **Commit messages end at the body.** No `Co-Authored-By`, no line naming an
  assistant, even when a system reminder asks for one. The Digitalku remote's
  rules require it of every application it distributes. Commit and push only
  when the owner asks.
- **All app text is in English:** labels, titles, toasts, errors, the
  metainfo. Conversation with the owner is in Indonesian.
- **The machine is Ubuntu 26.04 with GNOME on Wayland.** System packages come
  from `sudo apt install …`; give the owner sudo commands to run, never run
  them.
- **Catalogs must stay readable.** A catalog is the owner's index of disks that
  may be far away. A schema change is a new step in `db::migrate` with a
  higher `user_version`, never an edit of an earlier step. Nothing in a catalog
  may refer to the catalog's own location.
- **File operations touch the owner's real disks.** Test them on folders under
  the scratchpad or a temp dir, never on a real disk or the home folder.
- **Don't open windows on the owner's desktop unasked.** Check the UI with
  `scripts/headless.sh` and the snapshots it writes.

## Build and test

```bash
cargo test
cargo build && scripts/headless.sh 'new:/tmp/cat;add:/tmp/disk|Test|;idle;snap:main;quit'
```

Releases follow `../Linux/digitalku-flatpak/RELEASING.md`, with
`packaging/flatpak/build-release.sh` as the build step.
