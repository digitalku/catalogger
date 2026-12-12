#!/bin/sh
# Takes the screenshots in docs/screenshots (the metainfo's) from a demo
# catalog, in a headless GNOME Shell (scripts/headless.sh), dark, blue accent.
# The demo disks go to /tmp/catalogger-demo, a short path that shows in the
# inspector; the catalog and the raw snapshots go to $1 (a scratch folder).
#
#   cargo build && scripts/screenshots.sh <scratch>
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work=${1:?scratch folder}
demo=/tmp/catalogger-demo
cat="$work/My Disks"
rm -rf "${demo:?}" "${cat:?}"
mkdir -p "$work"
python3 -I "$root/scripts/demo-disks.py" "$demo"
export TMPDIR="$work"
cd "$root"

# The headless session's own settings (kept in $work/catalogger-headless).
WAIT=30 scripts/headless.sh "run:gsettings set org.gnome.desktop.interface accent-color blue;run:gsettings set org.gnome.desktop.interface color-scheme prefer-dark;quit"

D=$demo
S="new:$cat;add:$D/Photos 2024|Photos 2024|;idle;add:$D/Archive HDD|Archive HDD|;idle;add:$D/Work SSD|Work SSD|;idle;disk:1;go:Bali;wait:1;select:all;tag:bali"
for i in 0 2 6 9; do S="$S;select:$i;tag:beach"; done
for i in 1 4 5 10; do S="$S;select:$i;tag:sunset"; done
S="$S;select:4;note:Sunset at Jimbaran, the evening before the flight home.\nPrint this one for the hallway.;select:4;tag:print"
S="$S;disk:1;go:Lombok;wait:1;select:all;tag:lombok"
for i in 0 1 4; do S="$S;select:$i;tag:beach"; done
for i in 2 5; do S="$S;select:$i;tag:sunset"; done
S="$S;disk:1;go:Flores;wait:1;select:all;tag:flores;select:all;tag:mountains;disk:1;go:Family;wait:1;select:all;tag:family;disk:2;go:Designs;wait:1;select:all;tag:wip;tagspage;wait:1"
for p in bali:blue beach:yellow sunset:orange lombok:green flores:purple mountains:brown family:red wip:gray print:blue; do S="$S;tagchoose:${p%%:*};tp:color:${p#*:}"; done
WAIT=300 scripts/headless.sh "$S;wait:1;quit"

# Thumbnails of the backup copies first, for the Identical Files dialog.
MONITOR=1440x900 WAIT=200 scripts/headless.sh "open:$cat;idle;disk:0;go:Photo Backups/Bali 2024;idle;wait:1;disk:0;go:Photo Backups/Flores;idle;wait:1;disk:1;go:Bali;wait:1;inspector:1;wait:1;select:4;wait:2;snap:library;unselect;inspector:0;type:tag:sunset OR tag:beach;enter;wait:2;idle;snap:search;tagspage;wait:1;snap:tags;disk:1;go:Bali;wait:2;idle;action:review-dupes;wait:2;idle;snap:identical;quit"

mkdir -p docs/screenshots
for n in library search tags identical; do
  python3 -I -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2], optimize=True)" \
    "$work/catalogger-$n.png" "docs/screenshots/$n.png"
done
ls -l docs/screenshots
