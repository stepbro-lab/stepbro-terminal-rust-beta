#!/bin/sh
# Builds a .tar.gz and a .deb from the release binary: scripts/package-linux.sh
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture 2>/dev/null || echo amd64)
# dpkg sorts 0.2.0~beta.1 before 0.2.0; a hyphen would read as a Debian revision.
debversion=$(printf %s "$version" | sed 's/-/~/')
cargo build --release
out=target/release/package
rm -rf "$out"
root="$out/stepbro-terminal_${version}_${arch}"
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/icons/hicolor/512x512/apps"
cp target/release/stepbro-terminal "$root/usr/bin/"
cp packaging/stepbro-terminal.desktop "$root/usr/share/applications/"
cp packaging/icon.png "$root/usr/share/icons/hicolor/512x512/apps/stepbro-terminal.png"
cat > "$root/DEBIAN/control" <<CONTROL
Package: stepbro-terminal
Version: $debversion
Section: devel
Priority: optional
Architecture: $arch
Depends: libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libvulkan1, libfontconfig1, libgtk-3-0, libwebkit2gtk-4.1-0
Maintainer: stepbro lab
Description: A terminal for your coding agents
 Runs Claude Code, Codex and other agents side by side, shows which one needs you,
 and keeps every session alive when the window closes.
CONTROL
dpkg-deb -Zxz --build --root-owner-group "$root" "$out/StepbroTerminal-${version}-linux-${arch}.deb"
tar -C "$root/usr" -czf "$out/StepbroTerminal-${version}-linux-${arch}.tar.gz" bin share
ls -la "$out"
