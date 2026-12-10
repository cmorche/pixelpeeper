#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="0.1.0"
BIN="$ROOT/target/release/pixelpeeper"
DIST="$ROOT/dist"

if [ ! -f "$BIN" ]; then
    echo "Release binary not found at $BIN; run 'cargo build --release' first."
    exit 1
fi

rm -rf "$DIST/rpmbuild" "$DIST/deb" "$DIST/AppDir"
mkdir -p "$DIST"

# 1. Build .rpm (Fedora / RHEL / openSUSE)
if command -v rpmbuild >/dev/null 2>&1; then
    RPMTOP="$DIST/rpmbuild"
    mkdir -p "$RPMTOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
    cat > "$RPMTOP/SPECS/pixelpeeper.spec" <<EOF
Name:           pixelpeeper
Version:        ${VERSION}
Release:        1%{?dist}
Summary:        Fast, low-memory, hardware-accelerated image viewer for Wayland/Linux
License:        MIT
URL:            https://github.com/cmorche/pixelpeeper

%global debug_package %{nil}

%description
A fast, minimalist, ImageGlass-inspired Rust image viewer with Vulkan/GL GPU
acceleration, SIMD Lanczos3 downscaling, 5-image pre-caching, Dolphin folder
sort matching, looping GIF/WebP animations, and stacking Ctrl+C clipboard.

%install
install -Dm755 "${BIN}" %{buildroot}/usr/bin/pixelpeeper
install -Dm644 "${ROOT}/pixelpeeper.desktop" %{buildroot}/usr/share/applications/pixelpeeper.desktop
install -Dm644 "${ROOT}/assets/pixelpeeper.svg" %{buildroot}/usr/share/icons/hicolor/scalable/apps/pixelpeeper.svg
install -Dm644 "${ROOT}/LICENSE" %{buildroot}/usr/share/licenses/pixelpeeper/LICENSE
install -Dm644 "${ROOT}/README.md" %{buildroot}/usr/share/doc/pixelpeeper/README.md

%files
/usr/bin/pixelpeeper
/usr/share/applications/pixelpeeper.desktop
/usr/share/icons/hicolor/scalable/apps/pixelpeeper.svg
/usr/share/licenses/pixelpeeper/LICENSE
/usr/share/doc/pixelpeeper/README.md
EOF
    rpmbuild --define "_topdir $RPMTOP" -bb "$RPMTOP/SPECS/pixelpeeper.spec"
    cp "$RPMTOP"/RPMS/x86_64/pixelpeeper-*.rpm "$DIST/pixelpeeper-${VERSION}-1.x86_64.rpm"
    echo "Built RPM: $DIST/pixelpeeper-${VERSION}-1.x86_64.rpm"
fi

# 2. Build .deb (Debian / Ubuntu / Mint / Pop!_OS)
DEBDIR="$DIST/deb"
mkdir -p "$DEBDIR/data/usr/bin" \
         "$DEBDIR/data/usr/share/applications" \
         "$DEBDIR/data/usr/share/icons/hicolor/scalable/apps" \
         "$DEBDIR/data/usr/share/doc/pixelpeeper" \
         "$DEBDIR/control"

install -m755 "$BIN" "$DEBDIR/data/usr/bin/pixelpeeper"
install -m644 "$ROOT/pixelpeeper.desktop" "$DEBDIR/data/usr/share/applications/pixelpeeper.desktop"
install -m644 "$ROOT/assets/pixelpeeper.svg" "$DEBDIR/data/usr/share/icons/hicolor/scalable/apps/pixelpeeper.svg"
install -m644 "$ROOT/LICENSE" "$DEBDIR/data/usr/share/doc/pixelpeeper/copyright"
install -m644 "$ROOT/README.md" "$DEBDIR/data/usr/share/doc/pixelpeeper/README.md"

INSTALLED_KB=$(du -sk "$DEBDIR/data" | awk '{print $1}')
cat > "$DEBDIR/control/control" <<EOF
Package: pixelpeeper
Version: ${VERSION}
Section: graphics
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libwayland-client0, libxkbcommon0
Recommends: libvulkan1
Maintainer: Caleb Morche <caleb@16bit.io>
Homepage: https://github.com/cmorche/pixelpeeper
Description: Fast, low-memory, hardware-accelerated image viewer
 Minimalist, ImageGlass-inspired Rust image viewer with Vulkan/GL GPU
 acceleration, SIMD Lanczos3 scaling, 5-image pre-caching, Dolphin sort
 integration, looping GIF/WebP animations, and stacking Ctrl+C clipboard.
EOF

echo "2.0" > "$DEBDIR/debian-binary"
tar -C "$DEBDIR/control" -czf "$DEBDIR/control.tar.gz" --owner=0 --group=0 .
tar -C "$DEBDIR/data" -cJf "$DEBDIR/data.tar.xz" --owner=0 --group=0 .
rm -f "$DIST/pixelpeeper_${VERSION}_amd64.deb"
(cd "$DEBDIR" && ar rcs "$DIST/pixelpeeper_${VERSION}_amd64.deb" debian-binary control.tar.gz data.tar.xz)
echo "Built DEB: $DIST/pixelpeeper_${VERSION}_amd64.deb"

# 3. Build portable Linux tarball
TARDIR="$DIST/pixelpeeper-${VERSION}-linux-x86_64"
rm -rf "$TARDIR"
mkdir -p "$TARDIR"
cp "$BIN" "$ROOT/pixelpeeper.desktop" "$ROOT/README.md" "$ROOT/LICENSE" "$TARDIR/"
tar -C "$DIST" -czf "$DIST/pixelpeeper-${VERSION}-linux-x86_64.tar.gz" "pixelpeeper-${VERSION}-linux-x86_64"
rm -rf "$TARDIR"
echo "Built TAR.GZ: $DIST/pixelpeeper-${VERSION}-linux-x86_64.tar.gz"

# 4. Build AppImage if appimagetool is available
APPDIR="$DIST/AppDir"
mkdir -p "$APPDIR/usr/bin"
install -m755 "$BIN" "$APPDIR/usr/bin/pixelpeeper"
cp "$ROOT/pixelpeeper.desktop" "$APPDIR/pixelpeeper.desktop"
cp "$ROOT/assets/pixelpeeper.svg" "$APPDIR/pixelpeeper.svg"
sed -i 's/^Icon=.*/Icon=pixelpeeper/' "$APPDIR/pixelpeeper.desktop"
cat > "$APPDIR/AppRun" <<'APPRUN'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/pixelpeeper" "$@"
APPRUN
chmod +x "$APPDIR/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
    ARCH=x86_64 appimagetool --appimage-extract-and-run "$APPDIR" "$DIST/PixelPeeper-${VERSION}-x86_64.AppImage"
    echo "Built AppImage: $DIST/PixelPeeper-${VERSION}-x86_64.AppImage"
fi

rm -rf "$DIST/rpmbuild" "$DIST/deb" "$DIST/AppDir"
ls -lh "$DIST"
