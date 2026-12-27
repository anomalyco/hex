#!/usr/bin/env bash
# Build, persistently sign, and install Blood Hex.app into /Applications.
# Release state lives in ~/.blood-hex; Blood Hex Dev.app keeps ~/.blood-hex-dev and daily-driver
# Hex keeps ~/Library/Application Support/hex, so the three never share history or a control socket.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

source "$ROOT/scripts/lib.sh"

if [ "$(uname -s)" = "Linux" ]; then
  SRC_BIN="$ROOT/.build/blood-hex"
  if [ ! -f "$SRC_BIN" ]; then
    echo "install.sh: $SRC_BIN not found; run ./scripts/build.sh --release first" >&2
    exit 1
  fi
  PREFIX="${PREFIX:-$HOME/.local}"
  BIN_DIR="$PREFIX/bin"
  LIB_DIR="$PREFIX/lib"
  SHARE_DIR="$PREFIX/share/blood-hex"

  install -d -m 0755 "$BIN_DIR"
  install -m 0755 "$SRC_BIN" "$BIN_DIR/blood-hex"

  for so in libhex_dsp.so libwgpu_native.so; do
    if [ -f "$ROOT/.build/$so" ]; then
      install -d -m 0755 "$LIB_DIR"
      install -m 0755 "$ROOT/.build/$so" "$LIB_DIR/$so"
    fi
  done

  if [ -d "$ROOT/.build/resources" ]; then
    rm -rf "$SHARE_DIR"
    install -d -m 0755 "$SHARE_DIR"
    cp -R "$ROOT/.build/resources/." "$SHARE_DIR/"
    find "$SHARE_DIR" -type d -exec chmod 0755 {} +
    find "$SHARE_DIR" -type f -exec chmod 0644 {} +
  fi

  echo "install.sh: installed $BIN_DIR/blood-hex (resources: $SHARE_DIR)"
  exit 0
fi

./scripts/build.sh --release
SRC_APP="$ROOT/.build/Blood Hex.app"
DST_APP="/Applications/Blood Hex.app"
if [ ! -d "$SRC_APP" ]; then
  echo "install.sh: expected signed release bundle at $SRC_APP" >&2
  exit 1
fi
verify_entitlements "$SRC_APP"

rm -rf "$DST_APP"
ditto "$SRC_APP" "$DST_APP"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DST_APP"
codesign --verify --deep --strict "$DST_APP"
verify_entitlements "$DST_APP"
echo "install.sh: installed & verified $DST_APP (state: ~/.blood-hex)"
