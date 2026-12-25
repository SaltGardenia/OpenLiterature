#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?version required}"
ARCH="${2:?arch required}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP="$ROOT/dist/OpenLiterature.app"
STAGE="$ROOT/dist/dmg-stage"
DMG="$ROOT/dist/OpenLiterature-macos-${ARCH}.dmg"

rm -rf "$APP" "$STAGE" "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ROOT/dist"
cp "$ROOT/target/release/openliterature" "$APP/Contents/MacOS/OpenLiterature"
chmod +x "$APP/Contents/MacOS/OpenLiterature"
cp "$ROOT/assets/branding/icon.icns" "$APP/Contents/Resources/icon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>OpenLiterature</string>
  <key>CFBundleDisplayName</key><string>OpenLiterature</string>
  <key>CFBundleIdentifier</key><string>com.saltgardenia.openliterature</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>OpenLiterature</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true

# A DMG made from the .app bundle alone has no drag target. Stage the app with
# an /Applications symlink so the mounted image matches the standard macOS
# drag-to-install layout.
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$TMP_DIR"' EXIT
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/OpenLiterature.app"
ln -s /Applications "$STAGE/Applications"

# Intel runners occasionally report "Resource busy" when a previous
# OpenLiterature volume is still mounted. Detach it, build into a temp file and
# retry, so a transient DiskImages failure does not fail the whole release.
for volume in /Volumes/OpenLiterature*; do
  if [ -d "$volume" ]; then
    hdiutil detach "$volume" -force >/dev/null 2>&1 || true
  fi
done

tmp_dmg="$TMP_DIR/OpenLiterature-macos-${ARCH}.dmg"
for attempt in 1 2 3; do
  rm -f "$tmp_dmg"
  if hdiutil create \
    -volname "OpenLiterature" \
    -srcfolder "$STAGE" \
    -ov \
    -format UDZO \
    "$tmp_dmg" >/dev/null; then
    mv "$tmp_dmg" "$DMG"
    echo "built $DMG"
    exit 0
  fi
  echo "hdiutil create failed (attempt ${attempt}/3), retrying..." >&2
  sleep 3
done
echo "failed to create $DMG" >&2
exit 1
