#!/usr/bin/env bash
set -Eeuo pipefail

# Build TermX and assemble a native Debian package in releases/.
# Usage: ./scripts/build/package-deb.sh [--no-build]
# Optional: CARGO_TARGET_DIR=/path/to/target PACKAGE_VERSION=1.2.3

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

NO_BUILD=0
if [[ "${1:-}" == "--no-build" ]]; then
    NO_BUILD=1
elif [[ $# -gt 0 ]]; then
    echo "Usage: $0 [--no-build]" >&2
    exit 2
fi

command -v cargo >/dev/null || { echo "error: cargo is required (install Rust per rust-toolchain.toml)" >&2; exit 1; }
command -v dpkg-deb >/dev/null || { echo "error: dpkg-deb is required (install dpkg-dev)" >&2; exit 1; }
command -v dpkg >/dev/null || { echo "error: dpkg is required" >&2; exit 1; }

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
if [[ "$TARGET_DIR" != /* ]]; then TARGET_DIR="$ROOT_DIR/$TARGET_DIR"; fi
BIN="$TARGET_DIR/release/termx"

if (( ! NO_BUILD )); then
    cargo build --release --package term-app --bin termx
fi
[[ -x "$BIN" ]] || { echo "error: release executable not found: $BIN (run without --no-build)" >&2; exit 1; }

VERSION="${PACKAGE_VERSION:-$(sed -n 's/^version = "\([^"]*\)"$/\1/p' Cargo.toml | head -n1)}"
ARCH="$(dpkg --print-architecture)"
[[ -n "$VERSION" ]] || { echo "error: could not determine package version" >&2; exit 1; }
# Debian versions may not contain whitespace or a slash.
if [[ ! "$VERSION" =~ ^[0-9][A-Za-z0-9.+:~_-]*$ ]]; then
    echo "error: invalid Debian package version: $VERSION" >&2
    exit 1
fi

OUT_DIR="$ROOT_DIR/releases"
PKG_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/termx-deb.XXXXXX")"
trap 'rm -rf "$PKG_ROOT"' EXIT
mkdir -p "$PKG_ROOT/DEBIAN" \
    "$PKG_ROOT/usr/bin" \
    "$PKG_ROOT/usr/share/applications" \
    "$PKG_ROOT/usr/share/icons/hicolor/scalable/apps" \
    "$PKG_ROOT/usr/share/doc/termx/term-ui" \
    "$PKG_ROOT/usr/share/doc/termx/dejavu-fonts" \
    "$PKG_ROOT/usr/share/doc/termx/roboto-mono-nerd-font" \
    "$PKG_ROOT/usr/share/doc/termx/term-mcp" \
    "$PKG_ROOT/usr/share/doc/termx/gpui-pre-linux" \
    "$PKG_ROOT/usr/share/doc/termx/gpui-pre"

install -m 0755 "$BIN" "$PKG_ROOT/usr/bin/termx"
install -m 0644 packaging/deb/termx.desktop "$PKG_ROOT/usr/share/applications/termx.desktop"
install -m 0644 packaging/deb/termx.svg "$PKG_ROOT/usr/share/icons/hicolor/scalable/apps/termx.svg"
install -m 0644 packaging/deb/copyright "$PKG_ROOT/usr/share/doc/termx/copyright"
install -m 0644 crates/term-ui/ZERON-MIT-LICENSE "$PKG_ROOT/usr/share/doc/termx/term-ui/ZERON-MIT-LICENSE"
install -m 0644 crates/term-terminal/assets/fonts/dejavu-sans-mono/LICENSE.txt "$PKG_ROOT/usr/share/doc/termx/dejavu-fonts/LICENSE.txt"
install -m 0644 crates/term-terminal/assets/fonts/roboto-mono-nerd-font-mono/LICENSE.txt "$PKG_ROOT/usr/share/doc/termx/roboto-mono-nerd-font/LICENSE.txt"
install -m 0644 crates/term-mcp/UPSTREAM-LICENSE "$PKG_ROOT/usr/share/doc/termx/term-mcp/UPSTREAM-LICENSE"
install -m 0644 packaging/deb/licenses/gpui-pre/LICENSE-APACHE "$PKG_ROOT/usr/share/doc/termx/gpui-pre/LICENSE-APACHE"
install -m 0644 packaging/deb/licenses/gpui-pre-linux/LICENSE-APACHE "$PKG_ROOT/usr/share/doc/termx/gpui-pre-linux/LICENSE-APACHE"

# These are the runtime libraries used by the X11/Wayland GPUI backends.
# Runtime shader support uses the system Vulkan loader; other transitives are
# provided by the graphics stack and Debian's normal library dependencies.
#
# This package takes over /usr/bin/termx from the Tauri edition (termx-term) and
# succeeds the earlier termx-gpui package, so installing it removes both.
cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: termx
Version: $VERSION
Section: x11
Priority: optional
Architecture: $ARCH
Maintainer: TermX Contributors
Depends: libc6, libgcc-s1, libfontconfig1, libfreetype6, libx11-6, libx11-xcb1, libxcb1, libxkbcommon0, libwayland-client0, libwayland-cursor0, libwayland-egl1, libvulkan1
Conflicts: termx-term, termx-gpui
Replaces: termx-term, termx-gpui
Homepage: https://github.com/bincooo/TermX
Description: High-performance terminal workbench built with Rust and GPUI
 TermX is a desktop terminal workbench with terminal, session, and
 workspace features, built using GPUI.
EOF

mkdir -p "$OUT_DIR"
OUTPUT="$OUT_DIR/termx_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG_ROOT" "$OUTPUT"
echo "Debian package created: $OUTPUT"
