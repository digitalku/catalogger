# Plans

Features agreed with the owner but **not built**. Build one only when the
owner says so; then move what is built into the main docs and delete or mark
the plan.

| Plan | What | Open questions |
| --- | --- | --- |
| [thumbnails-on-browse.md](thumbnails-on-browse.md) | Scans stop making thumbnails; the folder on screen gets them gradually; **Make All Thumbnails** per disk (agreed) | none |
| [tags.md](tags.md) | Coloured tags in the catalog, sidebar section, `tag:` search, tags kept across moves | none |
| [back-forward.md](back-forward.md) | Back/Forward with history, Alt+Left/Right, mouse side buttons | Backspace: parent (today) or Back? |
| [duplicates.md](duplicates.md) | Identical files by size → quick hash → BLAKE3, automatic, notice + Review window (keep one / ignore); cross-disk copies and copies made in Catalogger reported (agreed) | 1 MB minimum size OK? |
| [drag-and-drop.md](drag-and-drop.md) | Drag inside, out to other apps, in from Files; move on the same disk, copy across (agreed); Ctrl copies, Shift moves | none |
| [excluded-folder-look.md](excluded-folder-look.md) | Excluded folders get an emblem, the matching pattern in a tooltip and banner, and a shortcut to the setting | none (hide switch in Preferences, shown by default: agreed) |
| [open-with.md](open-with.md) | **Open With…** in the item menu through the portal app chooser (host and Flatpak alike) | Key Ctrl+Enter? Single-click-to-open preference? |
| [overlapping-disks.md](overlapping-disks.md) | Adding a disk replaces folders of it already in the catalog (agreed), carrying rows and thumbnails | Adding a folder of a disk already there: just open it there? |

Shared groundwork worth doing once: a background job runner with pause/stop
used by thumbnails, Make All Thumbnails and duplicate hashing.
