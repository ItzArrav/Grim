#!/usr/bin/env bash
# Builds redistributable Linux packages (.tar.gz, .deb for Ubuntu/Mint, .rpm for Fedora).
set -euo pipefail

VERSION="${1:-0.2.0}"
ARCH_DEB="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
ARCH_RPM="$(uname -m)"
BIN_PATH="target/release/grim"
OUT_DIR="dist/linux"

if [[ ! -f "$BIN_PATH" ]]; then
  cargo build --release
fi

mkdir -p "$OUT_DIR"

# 1) Portable tarball (works on Ubuntu, Linux Mint XFCE, Fedora, Arch, etc.)
STAGE_TAR="$(mktemp -d)"
mkdir -p "$STAGE_TAR/grim-$VERSION"
cp "$BIN_PATH" "$STAGE_TAR/grim-$VERSION/grim"
cp README.md "$STAGE_TAR/grim-$VERSION/" 2>/dev/null || true
if [[ -f grim.example.toml ]]; then
  cp grim.example.toml "$STAGE_TAR/grim-$VERSION/"
fi
tar -czf "$OUT_DIR/grim-${VERSION}-linux-${ARCH_RPM}.tar.gz" -C "$STAGE_TAR" "grim-$VERSION"
rm -rf "$STAGE_TAR"

# 2) Debian / Ubuntu / Linux Mint (.deb)
if command -v dpkg-deb >/dev/null 2>&1; then
  STAGE_DEB="$(mktemp -d)"
  mkdir -p "$STAGE_DEB/DEBIAN" "$STAGE_DEB/usr/local/bin" "$STAGE_DEB/usr/share/applications" "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps"
  cp "$BIN_PATH" "$STAGE_DEB/usr/local/bin/grim"
  chmod 0755 "$STAGE_DEB/usr/local/bin/grim"
  cp assets/grim.png "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps/grim.png" 2>/dev/null || true
  cat > "$STAGE_DEB/usr/share/applications/grim.desktop" <<'EOF'
[Desktop Entry]
Name=Grim
Comment=Fast local dictation (English + Hindi)
Exec=/usr/local/bin/grim
Icon=grim
Terminal=false
Type=Application
Categories=AudioVideo;Utility;
EOF
  cat > "$STAGE_DEB/DEBIAN/control" <<EOF
Package: grim-dictation
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH_DEB}
Depends: libasound2 | libasound2t64, xdotool | wtype
Maintainer: ItzArrav
Description: Low-memory local voice dictation and meeting notes (whisper.cpp + RNNoise)
EOF
  dpkg-deb --build "$STAGE_DEB" "$OUT_DIR/grim_${VERSION}_${ARCH_DEB}.deb"
  rm -rf "$STAGE_DEB"
fi

# 3) Fedora / RHEL (.rpm)
if command -v rpmbuild >/dev/null 2>&1; then
  RPM_TOP="$(mktemp -d)"
  mkdir -p "$RPM_TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  cat > "$RPM_TOP/SPECS/grim.spec" <<EOF
Name: grim-dictation
Version: ${VERSION}
Release: 1
Summary: Low-memory local voice dictation and meeting notes
License: MIT
BuildArch: ${ARCH_RPM}

%description
Low-memory local voice dictation powered by whisper.cpp and pure-Rust RNNoise.

%install
mkdir -p %{buildroot}/usr/local/bin
install -m 0755 "${PWD}/${BIN_PATH}" %{buildroot}/usr/local/bin/grim

%files
/usr/local/bin/grim
EOF
  rpmbuild --define "_topdir $RPM_TOP" -bb "$RPM_TOP/SPECS/grim.spec"
  find "$RPM_TOP/RPMS" -name '*.rpm' -exec cp {} "$OUT_DIR/" \;
  rm -rf "$RPM_TOP"
fi

ls -lh "$OUT_DIR"
