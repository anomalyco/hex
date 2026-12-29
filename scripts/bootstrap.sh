#!/usr/bin/env bash
# Bootstrap Blood Hex (Blood 0.0.26; macOS, Linux, Windows Git Bash):
#   1. Links pinned Blood 0.0.26 compiler into .toolchain/blood-0.0.26 (or writes .path on Windows
#      so blood.exe stays beside its bundled ../share/blood/std-store/sysroot.k2)
#   2. Removes any legacy ./std directory (0.0.26 ships bundled std-store beside the compiler binary)
#   3. Syncs upstream pkg/{abi,objc,ui,bsqlite,verify,color,gpu,motion,image} (934e3a197f, post-v0.0.26; ui/* sub-packages live under pkg/ui)
#   4. Checks libs/hex_host/vendor/transcribe is present and stamped (owned by install-toolchain.sh / build-transcribe.sh)
#   5. On macOS, verifies a persistent code-signing identity for TCC-safe .app rebuilds
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

source "$ROOT/scripts/lib.sh"
BLOOD_PKG_REF="${BLOOD_PKG_REF:-934e3a197f}"
LIVE_TC_DIR="$ROOT/.toolchain/live-${BLOOD_PKG_REF:0:9}"

BLOOD_SRC="${BLOOD_REPO:-$ROOT/../blood}"

mkdir -p "$ROOT/.toolchain"

has_bundled_std_store() {
  local bin_dir
  bin_dir="$(dirname "$1")"
  [ -s "$bin_dir/../share/blood/std-store/sysroot.k2" ] || [ -s "$bin_dir/std-store/sysroot.k2" ]
}

# 1. Compiler (Blood 0.0.26; must keep sibling bundled std-store reachable)
BLOOD_LINK="$ROOT/.toolchain/blood-${BLOOD_VER}"
BLOOD_PTR="$ROOT/.toolchain/blood-${BLOOD_VER}.path"
if hex_is_windows; then
  # Git Bash `ln -sfn` copies blood.exe by default (MSYS unset), detaching it from
  # ../share/blood/std-store/sysroot.k2. Write a pointer file instead.
  RESOLVED_BLOOD=""
  if [ -s "$BLOOD_PTR" ]; then
    CAND="$(head -n 1 "$BLOOD_PTR" | tr -d '\r')"
    if [ -n "$CAND" ]; then
      CAND="$(cygpath -u "$CAND")"
      if [ -x "$CAND" ] && has_bundled_std_store "$CAND"; then
        RESOLVED_BLOOD="$CAND"
      fi
    fi
  fi
  if [ -z "$RESOLVED_BLOOD" ]; then
    CAND_COMPILER=""
    if [ -n "${BLOOD_HEX_COMPILER:-}" ]; then
      CAND_COMPILER="$(cygpath -u "$BLOOD_HEX_COMPILER")"
    fi
    LOCAL_APP_BLOOD=""
    if [ -n "${LOCALAPPDATA:-}" ]; then
      LOCAL_APP_BLOOD="$(cygpath -u "$LOCALAPPDATA")/Programs/Blood/bin/blood.exe"
    fi
    if [ -n "$CAND_COMPILER" ] && [ -x "$CAND_COMPILER" ]; then
      RESOLVED_BLOOD="$CAND_COMPILER"
    elif [ -x "$LIVE_TC_DIR/blood/bin/blood.exe" ]; then
      RESOLVED_BLOOD="$LIVE_TC_DIR/blood/bin/blood.exe"
    elif [ -x "$LIVE_TC_DIR/bin/blood.exe" ]; then
      RESOLVED_BLOOD="$LIVE_TC_DIR/bin/blood.exe"
    elif [ -n "$LOCAL_APP_BLOOD" ] && [ -x "$LOCAL_APP_BLOOD" ]; then
      RESOLVED_BLOOD="$LOCAL_APP_BLOOD"
    elif [ -x "$HOME/.local/opt/blood-${BLOOD_VER}/bin/blood.exe" ]; then
      RESOLVED_BLOOD="$HOME/.local/opt/blood-${BLOOD_VER}/bin/blood.exe"
    else
      echo "bootstrap.sh: missing Blood ${BLOOD_VER} (run bash scripts/install-toolchain.sh, install into %LOCALAPPDATA%\\Programs\\Blood\\bin\\blood.exe or .toolchain/live-${BLOOD_PKG_REF:0:9}/blood/bin/blood.exe, or set BLOOD_HEX_COMPILER)." >&2
      exit 1
    fi
    BLOOD_DIR="$(cd "$(dirname "$RESOLVED_BLOOD")" && pwd)"
    RESOLVED_BLOOD="$BLOOD_DIR/$(basename "$RESOLVED_BLOOD")"
    if ! has_bundled_std_store "$RESOLVED_BLOOD"; then
      echo "bootstrap.sh: $RESOLVED_BLOOD is missing its bundled std-store/sysroot.k2 (expected ../share/blood/std-store/sysroot.k2 or std-store/sysroot.k2)." >&2
      exit 1
    fi
    printf '%s\n' "$RESOLVED_BLOOD" > "$BLOOD_PTR.tmp"
    mv -f "$BLOOD_PTR.tmp" "$BLOOD_PTR"
  fi
  BLOOD="$RESOLVED_BLOOD"
else
  if [ ! -x "$BLOOD_LINK" ]; then
    if [ -n "${BLOOD_HEX_COMPILER:-}" ] && [ -x "$BLOOD_HEX_COMPILER" ]; then
      ln -sfn "$BLOOD_HEX_COMPILER" "$BLOOD_LINK"
    elif [ -x "$LIVE_TC_DIR/bin/blood" ]; then
      ln -sfn "$LIVE_TC_DIR/bin/blood" "$BLOOD_LINK"
    elif [ -x "$HOME/.local/opt/blood-${BLOOD_VER}/blood" ]; then
      ln -sfn "$HOME/.local/opt/blood-${BLOOD_VER}/blood" "$BLOOD_LINK"
    elif [ -x "$HOME/.local/share/blood/${BLOOD_VER}/blood" ]; then
      ln -sfn "$HOME/.local/share/blood/${BLOOD_VER}/blood" "$BLOOD_LINK"
    elif [ -x "$HOME/.local/bin/blood-${BLOOD_VER}" ]; then
      ln -sfn "$HOME/.local/bin/blood-${BLOOD_VER}" "$BLOOD_LINK"
    else
      echo "bootstrap.sh: missing Blood ${BLOOD_VER} (run bash scripts/install-toolchain.sh, or install into ~/.local/opt/blood-${BLOOD_VER}/blood, ~/.local/share/blood/${BLOOD_VER}/blood, .toolchain/live-${BLOOD_PKG_REF:0:9}/bin/blood, or set BLOOD_HEX_COMPILER)." >&2
      exit 1
    fi
  fi
  BLOOD="$BLOOD_LINK"
fi

# 1b. Drop stale .blood/store if the compiler's store vintage changed (e.g. 0.0.25 -> 0.0.26)
CUR_VINTAGE="$(BLOOD_TOOLCHAIN=local "$BLOOD" --version 2>/dev/null | head -n 1 | tr -d '\r' || true)"
if [ -n "$CUR_VINTAGE" ] && [ -d "$ROOT/.blood/store" ] && [ "$(cat "$ROOT/.blood/.store-version" 2>/dev/null || true)" != "$CUR_VINTAGE" ]; then
  echo "bootstrap.sh: compiler/store vintage changed; clearing stale .blood/store for clean reload..."
  rm -rf "$ROOT/.blood/store"
fi
mkdir -p "$ROOT/.blood"
if [ -n "$CUR_VINTAGE" ]; then
  printf '%s\n' "$CUR_VINTAGE" > "$ROOT/.blood/.store-version"
fi

# 2. Drop legacy ./std checkout (Blood 0.0.26 reads its bundled std-store)
rm -rf "$ROOT/std"

# 3. Upstream pkg/* (never forked or committed in this repo)
SYNC_PKGS="${BLOOD_SYNC_PKGS:-0}"
WANT_PKG_SHA=""
if [ -n "${BLOOD_PKG_SRC:-}" ]; then
  PKG_SRC_CHECK="$BLOOD_PKG_SRC"
  if hex_is_windows; then
    PKG_SRC_CHECK="$(cygpath -u "$PKG_SRC_CHECK")"
  fi
  if [ -f "$PKG_SRC_CHECK/.sha256" ]; then
    WANT_PKG_SHA="$(tr -d '\r' < "$PKG_SRC_CHECK/.sha256")"
  fi
elif [ -f "$LIVE_TC_DIR/pkg/.sha256" ]; then
  WANT_PKG_SHA="$(tr -d '\r' < "$LIVE_TC_DIR/pkg/.sha256")"
fi
CUR_PKG_SHA=""
if [ -f "$ROOT/pkg/.pkg-sha256" ]; then
  CUR_PKG_SHA="$(tr -d '\r' < "$ROOT/pkg/.pkg-sha256")"
fi
if [ "$SYNC_PKGS" = "1" ] \
  || [ ! -f "$ROOT/pkg/abi/package.blood" ] \
  || [ ! -f "$ROOT/pkg/objc/package.blood" ] \
  || [ ! -f "$ROOT/pkg/ui/tokens/package.blood" ] \
  || [ ! -f "$ROOT/pkg/ui/window/shell.blood" ] \
  || [ ! -f "$ROOT/pkg/bsqlite/fts5/fts5.blood" ] \
  || [ ! -f "$ROOT/pkg/verify/package.blood" ] \
  || [ ! -f "$ROOT/pkg/color/package.blood" ] \
  || [ ! -f "$ROOT/pkg/gpu/package.blood" ] \
  || [ ! -f "$ROOT/pkg/motion/package.blood" ] \
  || [ "$(cat "$ROOT/pkg/.pkg-revision" 2>/dev/null || true)" != "$BLOOD_PKG_REF" ] \
  || { [ -n "$WANT_PKG_SHA" ] && [ "$CUR_PKG_SHA" != "$WANT_PKG_SHA" ]; }; then
  (
    stage="$(mktemp -d "$ROOT/.toolchain/packages.XXXXXX")"
    trap 'rm -rf "$stage"' EXIT
    PKG_SRC="${BLOOD_PKG_SRC:-}"
    if [ -n "$PKG_SRC" ] && hex_is_windows; then
      PKG_SRC="$(cygpath -u "$PKG_SRC")"
    fi
    if [ -z "$PKG_SRC" ] && [ -f "$LIVE_TC_DIR/pkg/objc/package.blood" ] && [ -d "$LIVE_TC_DIR/pkg/ui/tokens" ] && [ -f "$LIVE_TC_DIR/pkg/bsqlite/fts5/fts5.blood" ] && [ -d "$LIVE_TC_DIR/pkg/verify" ] && [ -d "$LIVE_TC_DIR/pkg/color" ] && [ -d "$LIVE_TC_DIR/pkg/gpu" ] && [ -d "$LIVE_TC_DIR/pkg/motion" ]; then
      PKG_SRC="$LIVE_TC_DIR/pkg"
    fi
    if [ -n "$PKG_SRC" ]; then
      echo "bootstrap.sh: syncing staged pkg/* from $PKG_SRC..."
      mkdir -p "$stage/pkg"
      for p in abi objc ui bsqlite verify color gpu motion; do
        cp -RL "$PKG_SRC/$p" "$stage/pkg/$p"
      done
      if [ -f "$PKG_SRC/.sha256" ]; then
        tr -d '\r' < "$PKG_SRC/.sha256" > "$stage/pkg/.pkg-sha256"
      fi
    elif [ -e "$BLOOD_SRC/.git" ]; then
      echo "bootstrap.sh: archiving upstream pkg/* ($BLOOD_PKG_REF) from $BLOOD_SRC..."
      git -C "$BLOOD_SRC" archive "$BLOOD_PKG_REF" \
        pkg/abi pkg/objc pkg/ui pkg/bsqlite pkg/verify pkg/color pkg/gpu pkg/motion | tar -x -C "$stage"
    else
      echo "bootstrap.sh: missing $BLOOD_SRC git checkout (or BLOOD_PKG_SRC / $LIVE_TC_DIR/pkg) for pkg/*." >&2
      exit 1
    fi
    printf '%s\n' "$BLOOD_PKG_REF" > "$stage/pkg/.pkg-revision"
    rm -rf "$ROOT/pkg"
    mv "$stage/pkg" "$ROOT/pkg"
  )
fi

# 3b. The standalone auto-updater package is vendored in vendor/release; drop any stale pkg/release.
rm -rf "$ROOT/pkg/release"

# 3c. Pinned upstream pure-Blood image codec package (`pkg/image`, `anomalyco/blood` snapshot)
WANT_IMG_SHA=""
IMG_SRC_CHECK="${BLOOD_IMAGE_SRC:-}"
if [ -n "$IMG_SRC_CHECK" ] && hex_is_windows; then
  IMG_SRC_CHECK="$(cygpath -u "$IMG_SRC_CHECK")"
fi
if [ -n "$IMG_SRC_CHECK" ] && [ -f "$IMG_SRC_CHECK/.sha256" ]; then
  WANT_IMG_SHA="$(tr -d '\r' < "$IMG_SRC_CHECK/.sha256")"
elif [ -f "$LIVE_TC_DIR/pkg/image/.sha256" ]; then
  WANT_IMG_SHA="$(tr -d '\r' < "$LIVE_TC_DIR/pkg/image/.sha256")"
fi
CUR_IMG_SHA=""
if [ -f "$ROOT/pkg/image/.sha256" ]; then
  CUR_IMG_SHA="$(tr -d '\r' < "$ROOT/pkg/image/.sha256")"
fi
if [ "$SYNC_PKGS" = "1" ] \
  || [ ! -f "$ROOT/pkg/image/package.blood" ] \
  || [ "$(cat "$ROOT/pkg/image/.pkg-revision" 2>/dev/null || true)" != "$BLOOD_PKG_REF" ] \
  || { [ -n "$WANT_IMG_SHA" ] && [ "$CUR_IMG_SHA" != "$WANT_IMG_SHA" ]; }; then
  (
    stage="$(mktemp -d "$ROOT/.toolchain/image-pkg.XXXXXX")"
    trap 'rm -rf "$stage"' EXIT
    IMG_SRC="${BLOOD_IMAGE_SRC:-}"
    if [ -n "$IMG_SRC" ] && hex_is_windows; then
      IMG_SRC="$(cygpath -u "$IMG_SRC")"
    fi
    PKG_SRC_IMG="${BLOOD_PKG_SRC:-}"
    if [ -n "$PKG_SRC_IMG" ] && hex_is_windows; then
      PKG_SRC_IMG="$(cygpath -u "$PKG_SRC_IMG")"
    fi
    if [ -z "$IMG_SRC" ] && [ -f "$LIVE_TC_DIR/pkg/image/package.blood" ]; then
      IMG_SRC="$LIVE_TC_DIR/pkg/image"
    elif [ -z "$IMG_SRC" ] && [ -n "$PKG_SRC_IMG" ] && [ -f "$PKG_SRC_IMG/image/package.blood" ]; then
      IMG_SRC="$PKG_SRC_IMG/image"
    fi
    if [ -n "$IMG_SRC" ]; then
      echo "bootstrap.sh: syncing staged pkg/image from $IMG_SRC..."
      cp -RL "$IMG_SRC" "$stage/image"
    elif [ -e "$BLOOD_SRC/.git" ]; then
      echo "bootstrap.sh: archiving upstream pkg/image ($BLOOD_PKG_REF) from $BLOOD_SRC..."
      git -C "$BLOOD_SRC" archive "$BLOOD_PKG_REF" pkg/image | tar -x -C "$stage"
      mv "$stage/pkg/image" "$stage/image"
    else
      echo "bootstrap.sh: missing pkg/image snapshot (run bash scripts/install-toolchain.sh or set BLOOD_REPO / BLOOD_IMAGE_SRC)." >&2
      exit 1
    fi
    printf '%s\n' "$BLOOD_PKG_REF" > "$stage/image/.pkg-revision"
    mkdir -p "$ROOT/pkg"
    rm -rf "$ROOT/pkg/image"
    mv "$stage/image" "$ROOT/pkg/image"
  )
fi
# 4. Read-only check for transcribe.cpp static libs (never copy unstamped .toolchain/transcribe;
#    install-toolchain.sh owns the pinned macOS arm64 and Windows x86_64 sidecars; build-transcribe.sh --install handles local and Linux builds).
TC_VENDOR="$ROOT/libs/hex_host/vendor/transcribe"
TC_LIB="libtranscribe.a"
if hex_is_windows; then
  TC_LIB="transcribe.lib"
fi
if [ -L "$TC_VENDOR" ]; then
  echo "bootstrap.sh: warning — $TC_VENDOR is a symlink; run bash scripts/install-toolchain.sh to install regular files." >&2
elif [ ! -f "$TC_VENDOR/lib/$TC_LIB" ]; then
  if [ "$(uname -s)" = "Darwin" ] && [ "$(uname -m)" = "arm64" ]; then
    echo "bootstrap.sh: warning — $TC_VENDOR missing (run bash scripts/install-toolchain.sh)." >&2
  elif hex_is_windows; then
    echo "bootstrap.sh: warning: $TC_VENDOR missing (run bash scripts/install-toolchain.sh, or ./scripts/build-transcribe.sh windows-x86_64 --vulkan --install)." >&2
  else
    echo "bootstrap.sh: warning — $TC_VENDOR missing (run ./scripts/build-transcribe.sh <target> --install)." >&2
  fi
elif [ ! -s "$TC_VENDOR/.sha256" ] || [ -L "$TC_VENDOR/.sha256" ]; then
  echo "bootstrap.sh: warning — $TC_VENDOR is missing its .sha256 stamp (run bash scripts/install-toolchain.sh, or ./scripts/build-transcribe.sh <target> --install for local builds)." >&2
fi

# 5. Check persistent codesign identity (TCC grants must survive rebuilds)
if [ "$(uname -s)" = "Darwin" ]; then
  SIGN_ID="${BLOOD_HEX_CODESIGN_ID:-${BLOOD_HEX_SIGN_IDENTITY:-${CODESIGN_IDENTITY:-}}}"
  IDENTITIES="$(security find-identity -v -p codesigning 2>/dev/null || true)"
  if [ -n "$SIGN_ID" ] && grep -Fq "$SIGN_ID" <<< "$IDENTITIES"; then
    echo "bootstrap.sh: persistent codesign identity present ($SIGN_ID)."
  elif [ -z "$SIGN_ID" ] && grep -Eq '("Blood Hex Local Dev"|"Developer ID Application:)' <<< "$IDENTITIES"; then
    echo "bootstrap.sh: persistent codesign identity present."
  else
    echo "bootstrap.sh: warning — no persistent codesign identity found (set BLOOD_HEX_CODESIGN_ID or create a \"Blood Hex Local Dev\" certificate before launching .app locally)." >&2
  fi
fi

echo "bootstrap.sh: ready ($(BLOOD_TOOLCHAIN=local "$BLOOD" --version 2>/dev/null | head -n 1 | tr -d '\r'), pkg=$BLOOD_PKG_REF)."