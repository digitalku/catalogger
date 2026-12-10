#!/bin/sh
# Runs Catalogger in a headless GNOME Shell, away from the desktop, with a
# CATALOGGER_TEST script (src/ui/test_hook.rs), then prints Catalogger's own
# lines. Snapshots land in $TMPDIR as catalogger-<name>.png.
#
#   scripts/headless.sh 'open:/path/to/catalog;snap:main'
#
# FLATPAK=1 runs the installed Flatpak instead (snapshots then land in
# ~/.var/app/com.digitalku.catalogger/cache/tmp).
# WAIT (seconds, default 10) is how long it runs at most; the script's `quit`
# step ends it sooner. CATALOGGER_BIN is the binary (default
# target/debug/catalogger). It has its own D-Bus session, runtime, config and
# data folders, kept in $TMPDIR/catalogger-headless.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=${TMPDIR:-/tmp}/catalogger-headless
runtime=/run/user/$(id -u)/catalogger-headless
if [ -z "${INSIDE_HEADLESS:-}" ]; then
  mkdir -p "$work/config" "$work/data" "$work/cache" "$work/state" "$runtime"
  chmod 700 "$runtime"
  : >"$work/app.log"
  export XDG_RUNTIME_DIR="$runtime" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
    XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state"
  unset DBUS_SESSION_BUS_ADDRESS DISPLAY WAYLAND_DISPLAY
  INSIDE_HEADLESS=1 dbus-run-session -- "$0" "$@" >"$work/session.log" 2>&1 || true
  for m in doc gvfs; do fusermount3 -u -z "$runtime/$m" 2>/dev/null || true; done
  rm -rf "$runtime" 2>/dev/null || true
  grep -E '^catalogger:|panicked|Gtk-CRITICAL|Gtk-WARNING|Adwaita-WARNING' "$work/app.log" || true
  exit 0
fi

gnome-shell --headless --wayland --no-x11 --virtual-monitor "${MONITOR:-1280x800}" >"$work/shell.log" 2>&1 &
shell=$!
i=0
while [ ! -S "$runtime/wayland-0" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
export WAYLAND_DISPLAY=wayland-0 GDK_BACKEND=wayland

if [ -n "${FLATPAK:-}" ]; then
  # The installed Flatpak. Its /tmp is its own, so snapshots go to its cache.
  snaps="$HOME/.var/app/com.digitalku.catalogger/cache/tmp"
  mkdir -p "$snaps"
  FLATPAK_USER_DIR="$HOME/.local/share/flatpak" flatpak run --user \
    --env=CATALOGGER_TEST="$1" --env=TMPDIR="$snaps" com.digitalku.catalogger >"$work/app.log" 2>&1 &
else
  CATALOGGER_TEST="$1" "${CATALOGGER_BIN:-$root/target/debug/catalogger}" >"$work/app.log" 2>&1 &
fi
app=$!
i=0
while kill -0 "$app" 2>/dev/null && [ $i -lt $((${WAIT:-10} * 5)) ]; do sleep 0.2; i=$((i + 1)); done
kill "$app" 2>/dev/null || true
sleep 0.3
kill "$shell" 2>/dev/null || true
wait 2>/dev/null || true
