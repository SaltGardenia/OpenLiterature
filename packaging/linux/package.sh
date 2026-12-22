#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?version required}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PKG_ROOT="$ROOT/dist/pkg"
PKG="$PKG_ROOT/OpenLiterature"
DEB="$ROOT/dist/OpenLiterature-linux-x64.deb"
TARBALL="$ROOT/dist/OpenLiterature-linux-x64.tar.gz"

rm -rf "$PKG_ROOT"
mkdir -p "$PKG/DEBIAN" "$PKG/usr/bin" "$PKG/usr/share/applications" "$PKG/usr/share/icons/hicolor/scalable/apps" "$PKG/usr/share/icons/hicolor/256x256/apps" "$ROOT/dist"
cp "$ROOT/target/release/openliterature" "$PKG/usr/bin/openliterature"
chmod 755 "$PKG/usr/bin/openliterature"
cp "$ROOT/packaging/linux/openliterature.desktop" "$PKG/usr/share/applications/openliterature.desktop"
cp "$ROOT/assets/branding/icon.svg" "$PKG/usr/share/icons/hicolor/scalable/apps/openliterature.svg"
cp "$ROOT/assets/branding/icon-256.png" "$PKG/usr/share/icons/hicolor/256x256/apps/openliterature.png"

cat > "$PKG/DEBIAN/control" <<CONTROL
Package: openliterature
Version: ${VERSION}
Section: office
Priority: optional
Architecture: amd64
Maintainer: SaltGardenia
Description: Local-first literature manager and writing workspace
 A native literature manager built with Rust and GPUI. It keeps papers,
 Markdown notes, PDFs and an agent sidebar in one local workspace.
Depends: libc6, libgcc-s1, libx11-6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libvulkan1, libfontconfig1
CONTROL

dpkg-deb --build "$PKG" "$DEB" >/dev/null
tar -czf "$TARBALL" -C "$ROOT/target/release" openliterature
rm -rf "$PKG_ROOT"
echo "built $DEB and $TARBALL"
