# Plan: Open With

Status: **planned, not built.** Asked about by the owner on 2026-12-10; to be
built when the owner says so.

## Today

Double click or Enter on a file opens it in the default app for its type
(`gtk::FileLauncher` in `App::open_row`, browser.rs), on the host and in the
Flatpak (through the OpenURI portal). Folders open inside Catalogger; **Show in
Files** opens the containing folder in Files. There is no way to pick another
app.

## What it adds

- **Open With…** in the item menu, under Open. It shows GNOME's app chooser for
  the file's type: the recommended apps, the others, and the option to make the
  choice the default for that type, as Files does.
- Key: **Ctrl+Enter**? (see open questions).
- Only for files on an attached disk, like Open; for a detached disk the entry
  is disabled.
- With several files selected: enabled only when they are all of one type; the
  chosen app gets each of them.

## Design

- `gtk::FileLauncher::set_always_ask(true)` (GTK 4.12+, available in gtk4-rs
  0.11 with `v4_14`) makes the launcher show the chooser instead of opening
  the default. It goes through the OpenURI portal, so it is the same chooser on
  the host and in the Flatpak, and the portal remembers "always use".
- No app list of Catalogger's own: inside the Flatpak the sandbox cannot list
  the host's apps (`gio::AppInfo` sees only the sandbox), so a self-made
  submenu would work on the host only. The portal chooser covers both.
- Action `win.open-with`, enabled in `update_actions` for one or more files of
  one type, all on attached disks.

## Open questions for the owner

1. A key for Open With: Ctrl+Enter, or none?
2. Should Preferences offer **single click to open** (as some file managers do),
   or stay with double click only?

## Steps

1. `win.open-with` with the always-ask launcher; item menu entry; enabled state.
2. Optional key and preference, as decided.
3. Docs (README, STATUS). A manual check on the host and in the Flatpak (the
   headless shell has no portal dialogs).
