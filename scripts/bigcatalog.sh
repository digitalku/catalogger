#!/bin/sh
# Builds a big test catalog for performance checks: /usr scanned as a disk
# (headless, scripts/headless.sh), then its entries copied COPIES more times
# as other disks (default 5: about 1.8 million entries), with a tag on 1 in
# 50 entries and a note on 1 in 200. Only reads /usr.
#
#   scripts/bigcatalog.sh <scratch folder>       → <scratch folder>/big
#
# Then, for example:
#   CATALOGGER_STALLS=1 TMPDIR=<scratch> WAIT=60 scripts/headless.sh \
#     "open:<scratch>/big;disk:0;search:a;wait:3;quit"
set -eu

dir=${1:?usage: scripts/bigcatalog.sh <scratch folder>}
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$dir"
rm -rf "$dir/big"
cd "$root"
cargo build --release
CATALOGGER_BIN=target/release/catalogger TMPDIR="$dir" WAIT=600 scripts/headless.sh \
  "new:$dir/big;add:/usr|Usr;idle;quit"
python3 - "$dir/big/catalogger.db" "${COPIES:-5}" <<'PY'
import sqlite3, sys
db, copies = sys.argv[1], int(sys.argv[2])
c = sqlite3.connect(db)
c.execute("PRAGMA foreign_keys = ON")
cols = [r[1] for r in c.execute("PRAGMA table_info(entries)") if r[1] not in ("id", "volume_id", "parent_id")]
top = c.execute("SELECT max(id) FROM entries").fetchone()[0] + 1
src = c.execute("SELECT min(id) FROM volumes").fetchone()[0]
with c:
    for k in range(1, copies + 1):
        c.execute("INSERT INTO volumes (name, root_rel, last_path, added_at, scanned_at) VALUES (?, '/', '/nowhere', 0, 0)", (f"Copy {k}",))
        v = c.execute("SELECT last_insert_rowid()").fetchone()[0]
        names = ", ".join(cols)
        c.execute(f"INSERT INTO entries (id, volume_id, parent_id, {names}) SELECT id + ?1, ?2, parent_id + ?1, {names} FROM entries WHERE volume_id = ?3", (k * top, v, src))
        c.execute("""UPDATE volumes SET file_count = (SELECT count(*) FROM entries WHERE volume_id = ?1 AND kind = 0),
                     dir_count = (SELECT count(*) FROM entries WHERE volume_id = ?1 AND kind IN (1, 2, 4)),
                     total_size = (SELECT coalesce(sum(size), 0) FROM entries WHERE volume_id = ?1 AND kind = 0) WHERE id = ?1""", (v,))
    c.execute("INSERT OR IGNORE INTO tags (name, color) VALUES ('keep', 'blue')")
    t = c.execute("SELECT id FROM tags WHERE name = 'keep'").fetchone()[0]
    c.execute("INSERT OR IGNORE INTO entry_tags SELECT id, ? FROM entries WHERE id % 50 = 0", (t,))
    c.execute("INSERT OR IGNORE INTO notes (entry_id, text, updated_at) SELECT id, 'rain in kuta ' || name, 0 FROM entries WHERE id % 200 = 0")
c.execute("PRAGMA wal_checkpoint(TRUNCATE)")
print(c.execute("SELECT count(*) FROM entries").fetchone()[0], "entries in", db)
PY
