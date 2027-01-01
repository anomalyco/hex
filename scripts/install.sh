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
DST_APP="${BLOOD_HEX_INSTALL_APP:-/Applications/Blood Hex.app}"
LSREGISTER="${LSREGISTER:-/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister}"
if [ ! -d "$SRC_APP" ]; then
  echo "install.sh: expected signed release bundle at $SRC_APP" >&2
  exit 1
fi
verify_entitlements "$SRC_APP"

# Stage beside the destination (same volume) and verify before quitting or swapping.
DST_DIR="$(cd "$(dirname "$DST_APP")" && pwd -P)"
DST_NAME="$(basename "$DST_APP")"
DST_APP="$DST_DIR/$DST_NAME"
STAGE_DIR="$(mktemp -d "$DST_DIR/.blood-hex-install.XXXXXX")"
STAGE_BUNDLE="$STAGE_DIR/$DST_NAME"
BACKUP_APP="$STAGE_DIR/$DST_NAME.prev"
trap 'rm -rf "$STAGE_DIR"' EXIT

ditto "$SRC_APP" "$STAGE_BUNDLE"
codesign --verify --deep --strict "$STAGE_BUNDLE"
verify_entitlements "$STAGE_BUNDLE"

# Gracefully quit a running copy of the exact destination bundle before replacing it.
DST_EXE="$DST_APP/Contents/MacOS/blood-hex"
SOCK="${BLOOD_HEX_SOCKET:-${BLOOD_HEX_HOME:-$HOME/.blood-hex}/ctl.sock}"
if [ -n "$(hex_mac_exe_pids "$DST_EXE")" ]; then
  if [ -S "$SOCK" ]; then
    "$ROOT/scripts/ctl.sh" --socket "$SOCK" quit >/dev/null 2>&1 || true
  else
    for pid in $(hex_mac_exe_pids "$DST_EXE"); do
      kill -TERM "$pid" 2>/dev/null || true
    done
  fi
  for _ in $(seq 1 65); do
    [ -n "$(hex_mac_exe_pids "$DST_EXE")" ] || break
    sleep 0.15
  done
  if [ -n "$(hex_mac_exe_pids "$DST_EXE")" ]; then
    echo "install.sh: $DST_APP did not quit gracefully; aborting before swap" >&2
    exit 1
  fi
fi

# Atomic same-volume rename swap with rollback if the final move fails.
if [ -e "$DST_APP" ] || [ -L "$DST_APP" ]; then
  mv "$DST_APP" "$BACKUP_APP"
fi
if ! mv "$STAGE_BUNDLE" "$DST_APP"; then
  if [ -e "$BACKUP_APP" ] || [ -L "$BACKUP_APP" ]; then
    mv "$BACKUP_APP" "$DST_APP"
  fi
  echo "install.sh: failed to move staged bundle into $DST_APP" >&2
  exit 1
fi
rm -rf "$STAGE_DIR"
trap - EXIT

"$LSREGISTER" -u "$SRC_APP" >/dev/null 2>&1 || true
"$LSREGISTER" -f "$DST_APP"
open -g -a "$DST_APP"
echo "install.sh: installed & verified $DST_APP (state: ~/.blood-hex)"
