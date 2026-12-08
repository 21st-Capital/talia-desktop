#!/usr/bin/env bash
# Opens the installed Talia Desktop the way a client would, on a screen with no
# display hardware (Xvfb): it must show its window and keep running. Also
# checks the app-list entry, the icon and the signing-device rules are where
# Linux looks for them. Screenshots and the program's output go to <dir>.
# Used by the workflow "Talia Desktop for Linux"; needs xvfb, xdotool,
# imagemagick and desktop-file-utils.
# Usage: contrib/talia/linux/start-test.sh <dir>
set -euo pipefail
OUT="${1:?usage: $0 <dir>}"
mkdir -p "$OUT"

desktop-file-validate /usr/share/applications/talia-desktop.desktop
test -f /usr/share/icons/hicolor/256x256/apps/talia-desktop.png
test -f /usr/lib/udev/rules.d/60-talia-desktop.rules
if udevadm verify --help >/dev/null 2>&1; then
    udevadm verify /usr/lib/udev/rules.d/60-talia-desktop.rules
fi

Xvfb :99 -screen 0 1440x900x24 >"$OUT/xvfb.txt" 2>&1 &
export DISPLAY=:99
sleep 3

talia-desktop >"$OUT/stdout.txt" 2>"$OUT/stderr.txt" &
PID=$!
sleep 10
import -window root "$OUT/after-10s.png"
sleep 20
import -window root "$OUT/after-30s.png"

if ! kill -0 "$PID" 2>/dev/null; then
    echo "::error::Talia Desktop closed by itself"
    tail -n 40 "$OUT/stderr.txt" || true
    exit 1
fi
# The window's class is the name the dock matches to talia-desktop.desktop.
WIN="$(xdotool search --class talia-desktop | head -n 1 || true)"
TITLE=""
[ -z "$WIN" ] || TITLE="$(xdotool getwindowname "$WIN")"
echo "Window title: '$TITLE'"
echo "Data folder:"
find "$HOME/.liana" -maxdepth 3 2>/dev/null | head -n 20 || true
kill "$PID" || true
if [ -z "$TITLE" ]; then
    echo "::error::Talia Desktop is running but shows no window named talia-desktop"
    exit 1
fi
