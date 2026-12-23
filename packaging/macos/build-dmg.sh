#!/usr/bin/env bash
# Build TraceDraw.app and a DMG. Usage: build-dmg.sh <version> <release-dir> <arch-label>
# Signed ad hoc (free, no developer account), not notarized: the first
# launch needs right-click > Open (macOS 15+: System Settings > Privacy &
# Security > Open Anyway), or xattr -dr com.apple.quarantine on the app.
set -euo pipefail
VERSION="$1"; BIN="$2"; ARCH="$3"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP="$ROOT/dist/TraceDraw.app"
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
sed "s/__VERSION__/$VERSION/g" "$ROOT/packaging/macos/Info.plist" > "$APP/Contents/Info.plist"
cp "$BIN/tracedraw" "$BIN/tracedraw-cli" "$APP/Contents/MacOS/"
chmod +x "$APP/Contents/MacOS/"*

# Icon: build .icns from the PNG set.
ICONSET="$ROOT/dist/tracedraw.iconset"; rm -rf "$ICONSET"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  cp "$ROOT/assets/icon/tracedraw-$s.png" "$ICONSET/icon_${s}x${s}.png"
  d=$((s*2)); cp "$ROOT/assets/icon/tracedraw-$d.png" "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/tracedraw.icns"

# Quick Look thumbnails in Finder (#5501): a thumbnail extension linked
# with tracedraw-thumbnailer built as a static library (the workflow
# builds libtracedraw_thumbnailer.a beside the binaries and writes the
# system libraries it needs to tracedraw_ql_libs.txt). A failure leaves
# the extension out and is reported as a build annotation; the DMG is
# still made.
QL="$ROOT/packaging/macos/quicklook"
APPEX="$APP/Contents/PlugIns/TraceDrawThumbnail.appex"
if [ -f "$BIN/libtracedraw_thumbnailer.a" ]; then
  mkdir -p "$APPEX/Contents/MacOS"
  sed "s/__VERSION__/$VERSION/g" "$QL/Info.plist" > "$APPEX/Contents/Info.plist"
  SWIFT_ARCH=$([[ "$ARCH" == arm64 ]] && echo arm64 || echo x86_64)
  NATIVE=$(cat "$BIN/tracedraw_ql_libs.txt" 2>/dev/null || echo "-lSystem -lc -lm -liconv -framework CoreFoundation -framework Security")
  # The compiler's own words go to the log and, cut short, to the
  # annotation of a failure, which shows without the job's log (#6846).
  QL_LOG="$ROOT/dist/quicklook-build.log"
  # shellcheck disable=SC2086
  if xcrun swiftc -module-name TraceDrawThumbnail -target "$SWIFT_ARCH-apple-macos11.0" \
      -O -parse-as-library -application-extension \
      -import-objc-header "$QL/tracedraw_ql.h" "$QL/ThumbnailProvider.swift" \
      "$BIN/libtracedraw_thumbnailer.a" $NATIVE \
      -framework QuickLookThumbnailing -framework CoreGraphics -framework Foundation \
      -Xlinker -e -Xlinker _NSExtensionMain \
      -o "$APPEX/Contents/MacOS/TraceDrawThumbnail" >"$QL_LOG" 2>&1; then
    cat "$QL_LOG"
    codesign --force --sign - --entitlements "$QL/thumbnail.entitlements" "$APPEX"
    echo "Quick Look thumbnail extension built"
  else
    cat "$QL_LOG" >&2
    rm -rf "$APP/Contents/PlugIns"
    WHY=$(grep -E "error|undefined|ld:" "$QL_LOG" | head -n 6 | tr '\n' ' ' | cut -c1-900 || true)
    echo "::error::the Quick Look thumbnail extension did not build; the app ships without it (#5501): $WHY"
  fi
else
  echo "::warning::libtracedraw_thumbnailer.a not found: no Quick Look thumbnails (#5501)"
fi

# Ad-hoc signature so Gatekeeper reports a consistent bundle: the helper
# and the extension first (each keeps its own signature and
# entitlements), then the app around them.
codesign --force --sign - "$APP/Contents/MacOS/tracedraw-cli"
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP" || echo "::warning::the app bundle's signature does not verify"
if [ -d "$APPEX" ]; then
  plutil -lint "$APPEX/Contents/Info.plist"
  codesign -d --entitlements - "$APPEX" 2>&1 | grep -q app-sandbox \
    && echo "Quick Look extension signed with its sandbox" \
    || echo "::error::the Quick Look extension lost its sandbox entitlement (#5501)"
fi

DMG="$ROOT/dist/tracedraw-$VERSION-macos-$ARCH.dmg"
rm -f "$DMG"
STAGE="$ROOT/dist/dmg-stage"; rm -rf "$STAGE"; mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"; ln -s /Applications "$STAGE/Applications"
# hdiutil on the build machines now and then fails with "Resource busy"
# while the system still scans the staged files: try again a few times,
# waiting longer each time. A last failure is reported as a build
# annotation, which shows without the job's log.
for attempt in 1 2 3 4 5 6 7; do
  if out=$(hdiutil create -volname "TraceDraw" -srcfolder "$STAGE" -ov -format UDZO "$DMG" 2>&1); then
    echo "$out"
    break
  fi
  echo "$out" >&2
  if [ "$attempt" = 7 ]; then
    echo "::error::hdiutil create failed $attempt times: $(echo "$out" | tr '\n' ' ' | cut -c1-400)"
    exit 1
  fi
  sleep $((attempt * 15))
done
rm -rf "$STAGE" "$ICONSET"
echo "built $DMG"
