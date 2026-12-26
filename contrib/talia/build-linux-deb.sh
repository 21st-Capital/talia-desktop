#!/usr/bin/env bash
# Build talia-desktop-<version>-linux.deb, for Debian, Ubuntu, Linux Mint and the
# systems built on them (decided 2026-12-08). Runs on Linux, as the GitHub
# workflow "Talia Desktop for Linux" does; needs cargo, dpkg-deb and
# dpkg-shlibdeps (package dpkg-dev).
# Usage: contrib/talia/build-linux-deb.sh <output dir>
#
# The package installs:
#   /usr/bin/talia-desktop                         the program
#   /usr/share/applications/talia-desktop.desktop  its entry in the app list
#   /usr/share/icons/hicolor/*/apps/               its icon
#   /usr/lib/udev/rules.d/60-talia-desktop.rules   signing devices over USB
#                                                  work with no setup step
set -euo pipefail
umask 022

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${1:?usage: $0 <output dir>}"
VERSION="$(grep -m1 '^version' "$ROOT/liana-gui/Cargo.toml" | sed -E 's/.*"([0-9]+\.[0-9]+)\.0".*/\1/; s/.*"([0-9.]+)".*/\1/')"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
LINUX="$ROOT/contrib/talia/linux"

cd "$ROOT"
# Without the default `debugger` feature, as the Mac build (decided 2026-12-01).
cargo build --release --locked --no-default-features -p liana-gui --bin liana-gui
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/release/liana-gui"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PKG="$WORK/talia-desktop"
install -Dm755 "$BIN" "$PKG/usr/bin/talia-desktop"
install -Dm644 "$LINUX/talia-desktop.desktop" "$PKG/usr/share/applications/talia-desktop.desktop"
for SIZE in 64 128 256 512; do
    install -Dm644 "$LINUX/icons/talia-desktop-$SIZE.png" \
        "$PKG/usr/share/icons/hicolor/${SIZE}x${SIZE}/apps/talia-desktop.png"
done
install -Dm644 "$LINUX/60-talia-desktop.rules" "$PKG/usr/lib/udev/rules.d/60-talia-desktop.rules"
install -Dm644 "$ROOT/LICENCE" "$PKG/usr/share/doc/talia-desktop/copyright"
install -d "$PKG/DEBIAN"
install -m755 "$LINUX/postinst" "$LINUX/postrm" "$PKG/DEBIAN/"

# The libraries the program links, as Debian packages with their lowest
# versions. dpkg-shlibdeps only runs beside a debian/control file.
mkdir -p "$WORK/shlibs/debian"
printf 'Source: talia-desktop\n\nPackage: talia-desktop\nArchitecture: amd64\n' >"$WORK/shlibs/debian/control"
DEPENDS="$(cd "$WORK/shlibs" && dpkg-shlibdeps -O "$PKG/usr/bin/talia-desktop" | sed -n 's/^shlibs:Depends=//p')"
[ -n "$DEPENDS" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }
# Loaded while running, not linked, so dpkg-shlibdeps cannot see them: the
# window and keyboard under X11 and Wayland. Every desktop has them already.
DEPENDS="$DEPENDS, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0"
INSTALLED_SIZE="$(du -sk --exclude=DEBIAN "$PKG" | cut -f1)"
sed -e "s#VERSION#$VERSION#" -e "s#SIZE#$INSTALLED_SIZE#" -e "s#DEPENDS#$DEPENDS#" \
    "$LINUX/control" >"$PKG/DEBIAN/control"

DEB="$OUT/talia-desktop-$VERSION-linux.deb"
dpkg-deb --root-owner-group -Zxz --build "$PKG" "$DEB"
dpkg-deb --info "$DEB"
dpkg-deb --contents "$DEB"
(cd "$OUT" && sha256sum "$(basename "$DEB")" | tee SHA256SUMS.txt)
