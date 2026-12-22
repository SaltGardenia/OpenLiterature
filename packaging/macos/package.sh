#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?version required}"
ARCH="${2:?arch required}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP="$ROOT/dist/OpenLiterature.app"
DMG="$ROOT/dist/OpenLiterature-macos-${ARCH}.dmg"

rm -rf "$APP" "$DMG"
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
hdiutil create -volname "OpenLiterature" -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
echo "built $DMG"
