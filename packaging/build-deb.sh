#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

CARGO_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$CARGO_VERSION" ]]; then
    echo "Error: could not determine version from Cargo.toml" >&2
    exit 1
fi

RAW_VERSION="${1:-$CARGO_VERSION}"
if [[ "$RAW_VERSION" =~ ^v([0-9].*)$ ]]; then
    RAW_VERSION="${BASH_REMATCH[1]}"
fi
if [[ "$RAW_VERSION" =~ ^[0-9][A-Za-z0-9.+~:-]*$ ]]; then
    VERSION="$RAW_VERSION"
else
    VERSION="$CARGO_VERSION"
fi

BINARY_PATH="${2:-target/release/aseqpatch}"
OUT_DIR="${3:-target/debian}"

if [[ ! -x "$BINARY_PATH" ]]; then
    echo "Error: release binary not found or not executable at '$BINARY_PATH'" >&2
    echo "Run 'cargo build --release --locked' first." >&2
    exit 1
fi

ARCH="$(dpkg --print-architecture)"
PKG_NAME="aseqpatch"
DEB_FILE="${PKG_NAME}_${VERSION}_${ARCH}.deb"
mkdir -p "$OUT_DIR"
DEB_PATH="$(cd "$OUT_DIR" && pwd)/${DEB_FILE}"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

STAGE_DIR="$WORK_DIR/pkg"
mkdir -p "$STAGE_DIR/DEBIAN"
chmod 0755 "$STAGE_DIR"

install -Dm755 "$BINARY_PATH" "$STAGE_DIR/usr/bin/aseqpatch"
install -Dm644 packaging/aseqpatch.desktop "$STAGE_DIR/usr/share/applications/aseqpatch.desktop"
install -Dm644 README.md "$STAGE_DIR/usr/share/doc/aseqpatch/README.md"
install -Dm644 LICENSE "$STAGE_DIR/usr/share/doc/aseqpatch/copyright"

CHANGELOG_DATE="$(LC_ALL=C date -R -u)"
cat > "$WORK_DIR/changelog" <<EOF
${PKG_NAME} (${VERSION}) unstable; urgency=medium

  * Release ${VERSION}.

 -- Brian McFee <brian.mcfee@nyu.edu>  ${CHANGELOG_DATE}
EOF
gzip -9n -c "$WORK_DIR/changelog" > "$STAGE_DIR/usr/share/doc/aseqpatch/changelog.gz"
chmod 0644 "$STAGE_DIR/usr/share/doc/aseqpatch/changelog.gz"

(
    cd "$STAGE_DIR"
    find usr -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum > DEBIAN/md5sums
    chmod 0644 DEBIAN/md5sums
)

DEPENDS="libasound2t64 | libasound2, libc6"
if command -v dpkg-shlibdeps >/dev/null 2>&1; then
    mkdir -p "$WORK_DIR/debian"
    cat > "$WORK_DIR/debian/control" <<'EOF'
Source: aseqpatch

Package: aseqpatch
Architecture: any
EOF
    if SHLIB_OUT="$(cd "$WORK_DIR" && dpkg-shlibdeps -O "$STAGE_DIR/usr/bin/aseqpatch" 2>/dev/null)"; then
        PARSED_DEPS="${SHLIB_OUT#shlibs:Depends=}"
        if [[ -n "$PARSED_DEPS" && "$PARSED_DEPS" != "$SHLIB_OUT" ]]; then
            DEPENDS="$PARSED_DEPS"
        fi
    fi
fi

INSTALLED_SIZE="$(du -sk "$STAGE_DIR/usr" | awk '{print $1}')"

cat > "$STAGE_DIR/DEBIAN/control" <<EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Architecture: ${ARCH}
Section: sound
Priority: optional
Maintainer: Brian McFee <brian.mcfee@nyu.edu>
Homepage: https://github.com/bmcfee/aseqpatch
Installed-Size: ${INSTALLED_SIZE}
Depends: ${DEPENDS}
Recommends: libgl1 | libegl1, libxkbcommon0
Description: Minimal ALSA MIDI sequencer patchbay
 aseqpatch is a standalone Rust desktop application that replaces
 aconnectgui for plumbing Linux ALSA MIDI sequencer connections.
 .
 It provides a two-column bipartite patchbay with anti-aliased Bezier
 patch cables, event-driven topology updates via System:Announce,
 undo/redo history, live filtering, and name-based presets.
EOF
chmod 0644 "$STAGE_DIR/DEBIAN/control"

dpkg-deb --root-owner-group --build "$STAGE_DIR" "$DEB_PATH" >/dev/null
echo "$DEB_PATH"
