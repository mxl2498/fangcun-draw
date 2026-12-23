#!/usr/bin/env bash
# Build an AppImage. Usage: build-appimage.sh <version> <release-dir> [x86_64|arm64]
set -euo pipefail
VERSION="$1"; BIN="$2"; ARCH="${3:-x86_64}"
# linuxdeploy names the machine its own way. The x86_64 file is named
# amd64 so that it sorts before arm64 in a release's file list: updaters
# of 0.19.8 and earlier take the first AppImage listed (#1038).
case "$ARCH" in arm64) TOOL_ARCH=aarch64; NAME=arm64 ;; *) TOOL_ARCH=x86_64; NAME=amd64 ;; esac
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIR="$ROOT/dist/AppDir"; rm -rf "$DIR"
mkdir -p "$DIR/usr/bin" "$DIR/usr/share/applications" "$DIR/usr/share/icons/hicolor/256x256/apps"
cp "$BIN/tracedraw" "$BIN/tracedraw-cli" "$DIR/usr/bin/"
cp "$ROOT/packaging/linux/tracedraw.desktop" "$DIR/usr/share/applications/"
cp "$ROOT/assets/icon/tracedraw-256.png" "$DIR/usr/share/icons/hicolor/256x256/apps/tracedraw.png"
# The drawing type (#5161), as the .deb and the Flatpak carry it: desktop
# integration tools that add an AppImage to the menu register it, so file
# managers show .tdraw files as TraceDraw drawings with its picture, not
# as archives.
mkdir -p "$DIR/usr/share/mime/packages"
cp "$ROOT/packaging/linux/tracedraw-mime.xml" "$DIR/usr/share/mime/packages/tracedraw.xml"
# The keyboard library for X11 windows: the window library loads it
# while it runs, so linuxdeploy does not see it among the program's
# libraries and left it out. Systems without it (minimal installs, test
# machines) closed at start with "libxkbcommon-x11.so could not be
# loaded" before any window showed.
XKB_X11="$(ldconfig -p | awk '/libxkbcommon-x11\.so\.0 / {print $NF; exit}')"
[ -n "$XKB_X11" ] || { echo "libxkbcommon-x11.so.0 not found (install libxkbcommon-x11-0)" >&2; exit 1; }
TOOL="$ROOT/dist/linuxdeploy.AppImage"
[ -f "$TOOL" ] || curl -sSL -o "$TOOL" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$TOOL_ARCH.AppImage
chmod +x "$TOOL"
cd "$ROOT/dist"
OUT="tracedraw-$VERSION-linux-$NAME.AppImage"
# The update information inside the AppImage (#2341): AppImageUpdate,
# Gear Lever and other updaters find the newest release's .zsync file
# (the nightly is a pre-release, so it is never taken) and download only
# the parts that changed. The .zsync is written beside the AppImage.
UPDATE_INFO="gh-releases-zsync|tracedraw|tracedraw|latest|tracedraw-*-linux-$NAME.AppImage.zsync"
VERSION="$VERSION" ARCH="$TOOL_ARCH" OUTPUT="$OUT" LDAI_UPDATE_INFORMATION="$UPDATE_INFO" \
  "$TOOL" --appimage-extract-and-run \
  --appdir "$DIR" --library "$XKB_X11" --desktop-file "$DIR/usr/share/applications/tracedraw.desktop" \
  --icon-file "$DIR/usr/share/icons/hicolor/256x256/apps/tracedraw.png" --output appimage
# Older appimage plugins leave the .zsync out: make it with zsyncmake.
if [ ! -f "$OUT.zsync" ]; then
  command -v zsyncmake >/dev/null || { echo "zsyncmake not found" >&2; exit 1; }
  zsyncmake -u "$OUT" -o "$OUT.zsync" "$OUT"
fi
rm -rf "$DIR"
