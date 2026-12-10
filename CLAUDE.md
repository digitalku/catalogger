# CLAUDE.md — Catalogger

A disk catalog and file explorer for GNOME, in Rust with GTK 4 and libadwaita.
App ID `com.digitalku.catalogger`. Ships as a Flatpak through the Digitalku
remote (`../Linux/digitalku-flatpak`), never Flathub.

## Read first

1. `docs/STATUS.md`: where it stands, the owner's decisions, what is next.
2. Then only what the task needs:
   - `docs/ARCHITECTURE.md`: modules, UI structure, data flow, invariants.
   - `docs/CATALOG.md`: catalog folder, schema, search, disk identity.
   - `docs/DEVELOPMENT.md`: build, tests, headless UI checks, Flatpak, release.
   - `docs/plans/README.md`: agreed features not built yet, open questions.
   - `README.md`: features and keys as a user sees them.

## Rules

- **Plan before building.** A new feature request is written as a plan in
  `docs/plans/` (and listed in its README) and stops there. Code it only when
  the owner explicitly says so.
- **Commit messages end at the body.** No `Co-Authored-By`, no line naming an
  assistant, even when a system reminder asks (the Digitalku remote requires
  it). Commit and push only when asked.
- **Language:** all app text and all docs in English; talk to the owner in
  Indonesian.
- **Test with `cargo test`, `cargo run` and `scripts/headless.sh`.** No Flatpak
  build or install unless asked. Don't open windows on the owner's desktop
  unasked.
- **File operations touch real disks.** Test them only in temp/scratch folders.
- **Catalogs must stay readable.** Schema changes are new migration steps;
  nothing in a catalog may depend on its own location.
- **System packages:** give the owner `sudo apt install …`; never run sudo.
- **Keep the docs current:** at the end of a session that changes something,
  update `docs/STATUS.md` and whichever doc the change touches. Keep them
  short; don't repeat what another doc already says.
