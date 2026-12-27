#!/usr/bin/env bash
# Download, SHA-256-verify, and unpack the Blood Hex toolchain
# (macOS arm64, Linux x86_64, Linux arm64, Windows x86_64):
#   - pinned Blood 0.0.23 compiler + bundled std-store from public anomalyco/blood (v0.0.23)
#   - pinned upstream pkg/{abi,objc,ui,bsqlite,verify,image} from public anomalyco/blood
#     (f3fc22cb0beab5bef698feaf274a7d472deb61af, plus pkg/ui/win and win_shell_tests.blood
#     from 8a9d5c0f0e6086107a55d0ee80148af695d5c8e8 and scripts/patches/blood-pkg-ui-win2.patch),
#     verified against pinned SHA-256 tree digests (no GH_TOKEN required)
#   - (on macOS arm64 and Windows x86_64) pinned transcribe.cpp sidecar static libs, downloaded
#     and SHA-256-verified from BLOOD_HEX_TOOLCHAIN_URL or BLOOD_HEX_TOOLCHAIN_REPO
#     (+ BLOOD_HEX_TOOLCHAIN_TAG, default blood-toolchain) when set; on Windows, falls back to
#     building from public anomalyco/transcribe.cpp via scripts/build-transcribe.sh when
#     VULKAN_SDK and cmake are available (skip with BLOOD_HEX_SKIP_TRANSCRIBE=1)
#   - (on Linux) pinned wgpu-native v29.0.1.1 headers + lib from gfx-rs/wgpu-native (skip with
#     BLOOD_HEX_SKIP_WGPU=1) into .toolchain/wgpu-native-v29.0.1.1/
# into .toolchain/live-f3fc22cb0/ and (on macOS arm64 and Windows x86_64) libs/hex_host/vendor/transcribe/.
# The `release` auto-updater package is vendored directly in vendor/release/.
#
# Usage:
#   bash scripts/install-toolchain.sh [--force] [--tarball FILE] [--print-transcribe-pin] [--print-transcribe-win-pin] [--print-transcribe-source-ref] [--print-wgpu-version]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLOOD_VER="0.0.23"
REV="f3fc22cb0"
BLOOD_REPO="anomalyco/blood"
BLOOD_GIT_URL="${BLOOD_GIT_URL:-https://github.com/${BLOOD_REPO}.git}"
BLOOD_TAG="v${BLOOD_VER}"

# Pinned public anomalyco/blood commits + deterministic SHA-256 tree digests (win2 overlay).
BLOOD_PKG_COMMIT="f3fc22cb0beab5bef698feaf274a7d472deb61af"
BLOOD_PKG_WIN_COMMIT="8a9d5c0f0e6086107a55d0ee80148af695d5c8e8"
BLOOD_PKG_PATCH="$ROOT/scripts/patches/blood-pkg-ui-win2.patch"
PKG_TREE_SHA256="fd52f72c4d96fcbb208f5dad9dc7b31b6d39a4f16832797de2784091c75342ee"
IMAGE_TREE_SHA256="b945b7a6820a9c9524a345fee280c6ef2f4cb726c4810015c76fcc40dc2acfd8"

# Prebuilt transcribe.cpp tarball source (defaults to the public anomalyco/transcribe.cpp release).
# Override with BLOOD_HEX_TOOLCHAIN_URL (base URL) or BLOOD_HEX_TOOLCHAIN_REPO + BLOOD_HEX_TOOLCHAIN_TAG.
TOOLCHAIN_URL="${BLOOD_HEX_TOOLCHAIN_URL:-https://github.com/anomalyco/transcribe.cpp/releases/download/hex-prebuilt-20261226}"
TOOLCHAIN_REPO="${BLOOD_HEX_TOOLCHAIN_REPO:-}"
TOOLCHAIN_TAG="${BLOOD_HEX_TOOLCHAIN_TAG:-blood-toolchain}"

TRANSCRIBE_REV="7547c1c"
# Reachable public anomalyco/transcribe.cpp commit for Linux/Windows source builds.
# (7547c1c is the macOS arm64 prebuilt sidecar carrying Parakeet Mel/decoder hooks and pruned .metallibs.)
TRANSCRIBE_SOURCE_REF="7e3eca579c05792b37a693c322866ef3a4f097a3"
TRANSCRIBE_TAR_NAME="transcribe-${TRANSCRIBE_REV}-macos-arm64.tar.gz"
TRANSCRIBE_SHA256="fe8ca3da27a4ae2bf35d510fd5e190a46e21615a793d646954af4db0d497be82"
TRANSCRIBE_WIN_REV="7e3eca5"
TRANSCRIBE_WIN_TAR_NAME="transcribe-${TRANSCRIBE_WIN_REV}-windows-x86_64-vulkan.tar.gz"
TRANSCRIBE_WIN_SHA256="b424aa7524ab279c011b5d9d5b495dd13deb66d44a3cc8fdc0d8d7d975b6ebbd"
WGPU_REPO="gfx-rs/wgpu-native"
WGPU_VER="v29.0.1.1"
DEST="$ROOT/.toolchain/live-${REV}"
STAMP="$DEST/.sha256"

FORCE=0
LOCAL_TARBALL=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --force) FORCE=1; shift ;;
    --tarball)
      [[ -n "${2:-}" ]] || { printf '%s\n' '--tarball requires a file' >&2; exit 2; }
      LOCAL_TARBALL="$2"; shift 2 ;;
    --print-transcribe-pin)
      printf '%s %s\n' "$TRANSCRIBE_REV" "$TRANSCRIBE_SHA256"
      exit 0 ;;
    --print-transcribe-win-pin)
      printf '%s %s\n' "$TRANSCRIBE_WIN_REV" "$TRANSCRIBE_WIN_SHA256"
      exit 0 ;;
    --print-transcribe-source-ref)
      printf '%s\n' "$TRANSCRIBE_SOURCE_REF"
      exit 0 ;;
    --print-wgpu-version)
      printf '%s\n' "$WGPU_VER"
      exit 0 ;;
    *) printf 'usage: scripts/install-toolchain.sh [--force] [--tarball FILE] [--print-transcribe-pin] [--print-transcribe-win-pin] [--print-transcribe-source-ref] [--print-wgpu-version]\n' >&2; exit 2 ;;
  esac
done

HOST_OS="$(uname -s)"
HOST_ARCH="$(uname -m)"
ARCHIVE_EXT="tar.gz"
COMPILER_DIR="$DEST/bin"
COMPILER_BIN_REL="blood"
COMPILER_SYSROOT_REL="std-store/sysroot.k2"
case "${HOST_OS}/${HOST_ARCH}" in
  Darwin/arm64)
    PLATFORM="macos-arm64"
    EXPECTED_SHA256="f211878a859e2c230a952092a10b07979783afc18d68ab321f4ea927c3e34355"
    WGPU_ZIP_NAME=""
    WGPU_SHA256=""
    ;;
  Linux/x86_64)
    PLATFORM="linux-x86_64"
    EXPECTED_SHA256="22bc7b4896607dfc0d69dab91db54416b94367b81646e77d12054f682866ec9a"
    WGPU_ZIP_NAME="wgpu-linux-x86_64-release.zip"
    WGPU_SHA256="95a4d90c071005a98d03eab348beaa6b07e16eb00d1dcdb9f8348f75eb97ec5a"
    ;;
  Linux/aarch64|Linux/arm64)
    PLATFORM="linux-arm64"
    EXPECTED_SHA256="d91624e00ac7560d213b17b6e0e44bd147710971a15a4fbd6985bf6efb506d7e"
    WGPU_ZIP_NAME="wgpu-linux-aarch64-release.zip"
    WGPU_SHA256="015fcdf1dbae82e614a783cc38017e5399ae0927a889fe9b69c9b664bc61b47a"
    ;;
  MINGW*/x86_64|MSYS*/x86_64|CYGWIN*/x86_64)
    PLATFORM="windows-x86_64"
    ARCHIVE_EXT="zip"
    # The Windows zip stores bin/blood.exe and share/blood/std-store/sysroot.k2
    # (plus root metadata) rather than a flat archive root; keep it intact under $DEST/blood.
    COMPILER_DIR="$DEST/blood"
    COMPILER_BIN_REL="bin/blood.exe"
    COMPILER_SYSROOT_REL="share/blood/std-store/sysroot.k2"
    EXPECTED_SHA256="5db3eb5c56217271f373b0000e5e6f8943a2eb22bf043af9d9da8aa95a2869dc"
    WGPU_ZIP_NAME=""
    WGPU_SHA256=""
    ;;
  *)
    printf 'install-toolchain.sh: unsupported platform %s/%s (supported: Darwin/arm64, Linux/x86_64, Linux/aarch64, Windows/x86_64).\n' "$HOST_OS" "$HOST_ARCH" >&2
    exit 1
    ;;
esac
TAR_NAME="blood-${BLOOD_VER}-${PLATFORM}.${ARCHIVE_EXT}"
BLOOD_URL="https://github.com/${BLOOD_REPO}/releases/download/${BLOOD_TAG}/${TAR_NAME}"

resolve_tmp_base() {
  local base="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
  if [[ "$PLATFORM" == "windows-x86_64" ]] && command -v cygpath >/dev/null 2>&1; then
    base="$(cygpath -u "$base")"
  fi
  printf '%s\n' "$base"
}

extract_zip() {
  local archive="$1"
  local dest="$2"
  local win_tar=""
  # Git Bash ships GNU tar (no .zip support) and omits unzip; prefer built-in Windows bsdtar.
  if command -v cygpath >/dev/null 2>&1; then
    win_tar="$(cygpath -u "${WINDIR:-${SYSTEMROOT:-${SystemRoot:-C:/Windows}}}")/System32/tar.exe"
  fi
  if [[ -n "$win_tar" && -x "$win_tar" ]]; then
    "$win_tar" -xf "$(cygpath -w "$archive")" -C "$(cygpath -w "$dest")"
  elif command -v bsdtar >/dev/null 2>&1; then
    bsdtar -xf "$archive" -C "$dest"
  elif command -v unzip >/dev/null 2>&1; then
    unzip -q "$archive" -d "$dest"
  else
    printf 'install-toolchain.sh: Windows System32/tar.exe, bsdtar, or unzip is required to extract %s.\n' "$archive" >&2
    exit 1
  fi
}

verify_sha256() {
  local expected="$1"
  local file="$2"
  if [[ "$HOST_OS" == "Darwin" ]] && command -v shasum >/dev/null 2>&1; then
    printf '%s  %s\n' "$expected" "$file" | shasum -a 256 -c - >/dev/null
  elif command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$expected" "$file" | sha256sum -c - >/dev/null
  elif command -v shasum >/dev/null 2>&1; then
    printf '%s  %s\n' "$expected" "$file" | shasum -a 256 -c - >/dev/null
  else
    printf 'install-toolchain.sh: sha256sum or shasum is required to verify %s.\n' "$file" >&2
    exit 1
  fi
}

# Deterministic SHA-256 over the sorted `<sha256>  <relpath>` manifest of regular files.
# Rejects symlinks so an archive cannot smuggle links outside the verified tree.
compute_tree_sha256() {
  local base="$1"
  shift
  (
    cd "$base"
    if [[ -n "$(LC_ALL=C find "$@" -type l -print -quit)" ]]; then
      printf 'install-toolchain.sh: unexpected symlink in %s (%s).\n' "$base" "$*" >&2
      exit 1
    fi
    local hasher=()
    if [[ "$HOST_OS" == "Darwin" ]] && command -v shasum >/dev/null 2>&1; then
      hasher=(shasum -a 256)
    elif command -v sha256sum >/dev/null 2>&1; then
      hasher=(sha256sum -b)
    elif command -v shasum >/dev/null 2>&1; then
      hasher=(shasum -a 256)
    else
      printf 'install-toolchain.sh: sha256sum or shasum is required to verify %s.\n' "$base" >&2
      exit 1
    fi
    LC_ALL=C find "$@" -type f | LC_ALL=C sort | tr '\n' '\0' \
      | xargs -0 "${hasher[@]}" \
      | tr -d '\r' \
      | sed 's/^\([0-9a-f]\{64\}\) [ *]/\1  /' \
      | "${hasher[@]}" \
      | awk '{print $1}'
  )
}

rm_tree_writable() {
  local target="$1"
  if [[ -e "$target" && ! -L "$target" && -d "$target" ]]; then
    find -P "$target" -type d -exec chmod u+w {} + 2>/dev/null || true
  fi
  rm -rf "$target"
}

download_toolchain_asset() {
  local asset="$1"
  local dest_dir="$2"
  local out="$dest_dir/$asset"
  if [[ -n "$TOOLCHAIN_URL" ]]; then
    command -v curl >/dev/null 2>&1 || {
      printf 'install-toolchain.sh: curl is required to fetch %s from BLOOD_HEX_TOOLCHAIN_URL.\n' "$asset" >&2
      exit 1
    }
    local base="${TOOLCHAIN_URL%/}"
    printf 'Downloading %s from %s...\n' "$asset" "$base" >&2
    curl -fsSL --retry 3 --retry-delay 2 "${base}/${asset}" -o "$out"
    return 0
  fi
  if [[ -n "$TOOLCHAIN_REPO" ]]; then
    local rel_url="https://github.com/${TOOLCHAIN_REPO}/releases/download/${TOOLCHAIN_TAG}/${asset}"
    printf 'Downloading %s from %s (%s)...\n' "$asset" "$TOOLCHAIN_REPO" "$TOOLCHAIN_TAG" >&2
    if command -v curl >/dev/null 2>&1 && curl -fsSL --retry 3 --retry-delay 2 "$rel_url" -o "$out"; then
      return 0
    fi
    rm -f "$out"
    if command -v gh >/dev/null 2>&1; then
      gh release download "$TOOLCHAIN_TAG" -R "$TOOLCHAIN_REPO" -p "$asset" -D "$dest_dir"
      return 0
    fi
    printf 'install-toolchain.sh: failed to download %s from %s (%s).\n' "$asset" "$TOOLCHAIN_REPO" "$TOOLCHAIN_TAG" >&2
    exit 1
  fi
  return 1
}

install_pkg_bundle() {
  local pkg_dest="$DEST/pkg"
  local pkg_stamp="$pkg_dest/.sha256"
  local img_dest="$pkg_dest/image"
  local img_stamp="$img_dest/.sha256"
  local need_pkg=1
  local need_img=1
  if [[ "$FORCE" -eq 0 && -f "$pkg_dest/abi/package.blood" && -f "$pkg_dest/objc/package.blood" \
        && -d "$pkg_dest/ui/tokens" && -f "$pkg_dest/bsqlite/fts5/fts5.blood" \
        && -f "$pkg_dest/verify/package.blood" \
        && -f "$pkg_stamp" && "$(tr -d '\r' < "$pkg_stamp")" == "$PKG_TREE_SHA256" ]]; then
    need_pkg=0
  fi
  if [[ "$FORCE" -eq 0 && -f "$img_dest/package.blood" \
        && -f "$img_stamp" && "$(tr -d '\r' < "$img_stamp")" == "$IMAGE_TREE_SHA256" ]]; then
    need_img=0
  fi
  if [[ "$need_pkg" -eq 0 && "$need_img" -eq 0 ]]; then
    return 0
  fi
  command -v git >/dev/null 2>&1 || {
    printf 'install-toolchain.sh: git is required to fetch pinned pkg/* from %s.\n' "$BLOOD_GIT_URL" >&2
    exit 1
  }
  [[ -f "$BLOOD_PKG_PATCH" ]] || {
    printf 'install-toolchain.sh: missing patch %s.\n' "$BLOOD_PKG_PATCH" >&2
    exit 1
  }
  (
    tmp_base="$(resolve_tmp_base)"
    mkdir -p "$tmp_base"
    tmp_dl="$(mktemp -d "$tmp_base/blood-pkg.XXXXXX")"
    trap 'rm_tree_writable "$tmp_dl"' EXIT
    repo_dir="$tmp_dl/blood.git"
    unpack="$tmp_dl/unpack"
    mkdir -p "$repo_dir" "$unpack" "$pkg_dest"

    printf 'Fetching pinned pkg/* from %s (%s + %s)...\n' "$BLOOD_GIT_URL" "${BLOOD_PKG_COMMIT:0:10}" "${BLOOD_PKG_WIN_COMMIT:0:10}" >&2
    git -C "$repo_dir" init -q --bare
    git -C "$repo_dir" config core.autocrlf false
    git -C "$repo_dir" remote add origin "$BLOOD_GIT_URL"
    fetch_refs=("$BLOOD_PKG_COMMIT")
    if [[ "$need_pkg" -eq 1 ]]; then
      fetch_refs+=("$BLOOD_PKG_WIN_COMMIT")
    fi
    GIT_TERMINAL_PROMPT=0 git -C "$repo_dir" -c credential.helper= \
      fetch -q --depth 1 --filter=blob:none --no-tags origin "${fetch_refs[@]}"

    if [[ "$need_pkg" -eq 1 ]]; then
      GIT_TERMINAL_PROMPT=0 git -C "$repo_dir" -c credential.helper= \
        archive "$BLOOD_PKG_COMMIT" pkg/abi pkg/objc pkg/ui pkg/bsqlite pkg/verify \
        | tar -x -C "$unpack"
      rm -rf "$unpack/pkg/ui/win"
      GIT_TERMINAL_PROMPT=0 git -C "$repo_dir" -c credential.helper= \
        archive "$BLOOD_PKG_WIN_COMMIT" pkg/ui/win pkg/ui/win_shell_tests.blood \
        | tar -x -C "$unpack"
      (cd "$unpack" && git -c core.autocrlf=false apply --whitespace=nowarn -p1 "$BLOOD_PKG_PATCH")
      for p in abi objc ui bsqlite verify; do
        if [[ ! -f "$unpack/pkg/$p/package.blood" ]]; then
          printf 'install-toolchain.sh: fetched archive is missing pkg/%s/package.blood.\n' "$p" >&2
          exit 1
        fi
      done
      actual_pkg_sha="$(compute_tree_sha256 "$unpack/pkg" abi objc ui bsqlite verify)"
      if [[ "$actual_pkg_sha" != "$PKG_TREE_SHA256" ]]; then
        printf 'install-toolchain.sh: pkg/* tree SHA-256 mismatch (expected %s, got %s).\n' "$PKG_TREE_SHA256" "$actual_pkg_sha" >&2
        exit 1
      fi
      rm -f "$pkg_stamp"
      for p in abi objc ui bsqlite verify; do
        rm_tree_writable "$pkg_dest/$p"
        mv "$unpack/pkg/$p" "$pkg_dest/$p"
      done
      printf '%s\n' "$PKG_TREE_SHA256" > "$pkg_stamp.tmp"
      mv -f "$pkg_stamp.tmp" "$pkg_stamp"
      printf 'Installed Blood pkg snapshot (%s, win2 %s) into %s\n' "$REV" "${BLOOD_PKG_WIN_COMMIT:0:9}" "$pkg_dest" >&2
    fi

    if [[ "$need_img" -eq 1 ]]; then
      GIT_TERMINAL_PROMPT=0 git -C "$repo_dir" -c credential.helper= \
        archive "$BLOOD_PKG_COMMIT" pkg/image \
        | tar -x -C "$unpack"
      if [[ ! -f "$unpack/pkg/image/package.blood" ]]; then
        printf 'install-toolchain.sh: fetched archive is missing pkg/image/package.blood.\n' >&2
        exit 1
      fi
      actual_img_sha="$(compute_tree_sha256 "$unpack/pkg" image)"
      if [[ "$actual_img_sha" != "$IMAGE_TREE_SHA256" ]]; then
        printf 'install-toolchain.sh: pkg/image tree SHA-256 mismatch (expected %s, got %s).\n' "$IMAGE_TREE_SHA256" "$actual_img_sha" >&2
        exit 1
      fi
      printf '%s\n' "$IMAGE_TREE_SHA256" > "$unpack/pkg/image/.sha256"
      rm_tree_writable "$img_dest"
      mv "$unpack/pkg/image" "$img_dest"
      printf 'Installed Blood pkg/image snapshot (%s) into %s\n' "${BLOOD_PKG_COMMIT:0:8}" "$img_dest" >&2
    fi
  )
}

install_transcribe_pkg() {
  local tc_dest="$ROOT/libs/hex_host/vendor/transcribe"
  local tc_stamp="$tc_dest/.sha256"
  local tc_rev=""
  local tc_tar=""
  local tc_sha=""
  local tc_req=()
  local tc_local_req=()
  case "$PLATFORM" in
    macos-arm64)
      tc_rev="$TRANSCRIBE_REV"
      tc_tar="$TRANSCRIBE_TAR_NAME"
      tc_sha="$TRANSCRIBE_SHA256"
      tc_local_req=(
        "lib/libtranscribe.a"
        "include/transcribe.h"
      )
      tc_req=(
        "lib/libtranscribe.a"
        "include/transcribe.h"
        "metallib/default.metallib"
        "metallib/ggml-tensor.metallib"
      )
      ;;
    windows-x86_64)
      tc_rev="$TRANSCRIBE_WIN_REV"
      tc_tar="$TRANSCRIBE_WIN_TAR_NAME"
      tc_sha="$TRANSCRIBE_WIN_SHA256"
      tc_local_req=(
        "lib/transcribe.lib"
        "lib/ggml.lib"
        "lib/ggml-base.lib"
        "lib/ggml-cpu.lib"
        "lib/ggml-vulkan.lib"
        "lib/vulkan-1.lib"
        "include/transcribe.h"
      )
      tc_req=("${tc_local_req[@]}")
      ;;
    *)
      if [[ ! -f "$tc_dest/lib/libtranscribe.a" || ! -s "$tc_stamp" || -L "$tc_stamp" ]]; then
        printf 'install-toolchain.sh: no prebuilt transcribe.cpp for %s; run ./scripts/build-transcribe.sh %s --install\n' "$PLATFORM" "$PLATFORM" >&2
      fi
      return 0
      ;;
  esac
  if [[ "$FORCE" -eq 0 && ! -L "$tc_dest" && -f "$tc_stamp" && ! -L "$tc_stamp" ]]; then
    local tc_cur tc_ok=1 rel
    tc_cur="$(tr -d '\r' < "$tc_stamp")"
    if [[ "$tc_cur" == "$tc_sha" ]]; then
      for rel in "${tc_req[@]}"; do
        [[ -f "$tc_dest/$rel" ]] || { tc_ok=0; break; }
      done
      [[ "$tc_ok" -eq 1 ]] && return 0
    elif [[ "$tc_cur" == "local:${PLATFORM}:"* ]]; then
      for rel in "${tc_local_req[@]}"; do
        [[ -f "$tc_dest/$rel" ]] || { tc_ok=0; break; }
      done
      if [[ "$tc_ok" -eq 1 ]]; then
        printf 'install-toolchain.sh: keeping local transcribe.cpp build in %s (pass --force to replace with pinned %s).\n' "$tc_dest" "$tc_rev" >&2
        return 0
      fi
    fi
  fi
  if [[ "${BLOOD_HEX_SKIP_TRANSCRIBE:-0}" == "1" ]]; then
    printf 'install-toolchain.sh: skipping transcribe.cpp install (BLOOD_HEX_SKIP_TRANSCRIBE=1).\n' >&2
    return 0
  fi
  if [[ -z "$TOOLCHAIN_URL" && -z "$TOOLCHAIN_REPO" ]]; then
    if [[ "$PLATFORM" == "windows-x86_64" ]]; then
      if [[ -n "${VULKAN_SDK:-}" ]] && command -v cmake >/dev/null 2>&1; then
        printf 'install-toolchain.sh: building transcribe.cpp (%s) from source for windows-x86_64...\n' "${TRANSCRIBE_SOURCE_REF:0:7}" >&2
        bash "$ROOT/scripts/build-transcribe.sh" windows-x86_64 --vulkan --install
        return 0
      fi
      printf 'install-toolchain.sh: no prebuilt transcribe.cpp source configured for windows-x86_64.\n' >&2
      printf '  Either install CMake + the Vulkan SDK (set VULKAN_SDK) and run:\n' >&2
      printf '    ./scripts/build-transcribe.sh windows-x86_64 --vulkan --install\n' >&2
      printf '  or set BLOOD_HEX_TOOLCHAIN_URL (or BLOOD_HEX_TOOLCHAIN_REPO + BLOOD_HEX_TOOLCHAIN_TAG) for %s,\n' "$tc_tar" >&2
      printf '  or pass BLOOD_HEX_SKIP_TRANSCRIBE=1 to install only the Blood toolchain.\n' >&2
      exit 1
    fi
    printf 'install-toolchain.sh: no prebuilt transcribe.cpp source configured for macos-arm64.\n' >&2
    printf '  The macOS build requires %s (Parakeet Mel/decoder hooks + pruned .metallibs, SHA-256 %s).\n' "$tc_tar" "$tc_sha" >&2
    printf '  Set BLOOD_HEX_TOOLCHAIN_URL (or BLOOD_HEX_TOOLCHAIN_REPO + BLOOD_HEX_TOOLCHAIN_TAG),\n' >&2
    printf '  build from a transcribe.cpp checkout containing those hooks via:\n' >&2
    printf '    ./scripts/build-transcribe.sh macos-arm64 --src <dir> --install\n' >&2
    printf '  or pass BLOOD_HEX_SKIP_TRANSCRIBE=1 to install only the Blood toolchain.\n' >&2
    exit 1
  fi
  # Unpack in a subshell with an EXIT trap (safe under bash 3.2 set -u) and never mutate $DEST,
  # which may be symlinked across worktrees.
  (
    tmp_base="$(resolve_tmp_base)"
    mkdir -p "$tmp_base"
    tmp_dl="$(mktemp -d "$tmp_base/blood-tc.XXXXXX")"
    trap 'rm -rf "$tmp_dl" "$tc_dest.new"' EXIT
    download_toolchain_asset "$tc_tar" "$tmp_dl"
    verify_sha256 "$tc_sha" "$tmp_dl/$tc_tar"
    mkdir -p "$tmp_dl/unpack" "$ROOT/libs/hex_host/vendor"
    tar -xzf "$tmp_dl/$tc_tar" -C "$tmp_dl/unpack"
    for rel in "${tc_req[@]}"; do
      if [[ ! -f "$tmp_dl/unpack/transcribe/$rel" ]]; then
        printf 'install-toolchain.sh: %s is missing transcribe/%s.\n' "$tc_tar" "$rel" >&2
        exit 1
      fi
    done
    rm -f "$tmp_dl/unpack/transcribe/.sha256"
    printf '%s\n' "$tc_sha" > "$tmp_dl/unpack/transcribe/.sha256"
    rm -rf "$tc_dest.new"
    mv "$tmp_dl/unpack/transcribe" "$tc_dest.new"
    rm -rf "$tc_dest"
    mv "$tc_dest.new" "$tc_dest"
  )
  printf 'Installed transcribe.cpp sidecar (%s) into %s\n' "$tc_rev" "$tc_dest" >&2
}

install_wgpu_native() {
  if [[ "$HOST_OS" != "Linux" || -z "$WGPU_ZIP_NAME" ]]; then
    return 0
  fi
  if [[ "${BLOOD_HEX_SKIP_WGPU:-0}" == "1" ]]; then
    return 0
  fi
  local wgpu_dest="$ROOT/.toolchain/wgpu-native-${WGPU_VER}"
  local wgpu_stamp="$wgpu_dest/.sha256"
  if [[ "$FORCE" -eq 0 && ! -L "$wgpu_dest" \
        && -f "$wgpu_dest/include/webgpu/webgpu.h" \
        && -f "$wgpu_dest/include/webgpu/wgpu.h" \
        && ( -f "$wgpu_dest/lib/libwgpu_native.so" || -f "$wgpu_dest/lib/libwgpu_native.a" ) \
        && -f "$wgpu_stamp" && ! -L "$wgpu_stamp" && "$(cat "$wgpu_stamp")" == "$WGPU_SHA256" ]]; then
    return 0
  fi
  local wgpu_url="https://github.com/${WGPU_REPO}/releases/download/${WGPU_VER}/${WGPU_ZIP_NAME}"
  (
    tmp_base="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
    mkdir -p "$tmp_base" "$ROOT/.toolchain"
    tmp_dl="$(mktemp -d "$tmp_base/blood-wgpu.XXXXXX")"
    trap 'rm -rf "$tmp_dl" "$wgpu_dest.new"' EXIT
    zip_path="$tmp_dl/$WGPU_ZIP_NAME"
    if command -v curl >/dev/null 2>&1; then
      printf 'Downloading %s from %s (%s)...\n' "$WGPU_ZIP_NAME" "$WGPU_REPO" "$WGPU_VER" >&2
      curl -fsSL --retry 3 --retry-delay 2 "$wgpu_url" -o "$zip_path"
    elif command -v gh >/dev/null 2>&1; then
      printf 'Downloading %s from %s (%s)...\n' "$WGPU_ZIP_NAME" "$WGPU_REPO" "$WGPU_VER" >&2
      gh release download "$WGPU_VER" -R "$WGPU_REPO" -p "$WGPU_ZIP_NAME" -D "$tmp_dl"
    else
      printf 'install-toolchain.sh: curl or GitHub CLI (`gh`) is required to fetch %s.\n' "$WGPU_ZIP_NAME" >&2
      exit 1
    fi
    verify_sha256 "$WGPU_SHA256" "$zip_path"
    mkdir -p "$tmp_dl/unpack"
    if command -v unzip >/dev/null 2>&1; then
      unzip -q "$zip_path" -d "$tmp_dl/unpack"
    elif command -v python3 >/dev/null 2>&1; then
      python3 -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$zip_path" "$tmp_dl/unpack"
    else
      printf 'install-toolchain.sh: unzip or python3 is required to unpack %s.\n' "$WGPU_ZIP_NAME" >&2
      exit 1
    fi
    if [[ ! -f "$tmp_dl/unpack/include/webgpu/webgpu.h" \
          || ! -f "$tmp_dl/unpack/include/webgpu/wgpu.h" \
          || ( ! -f "$tmp_dl/unpack/lib/libwgpu_native.so" && ! -f "$tmp_dl/unpack/lib/libwgpu_native.a" ) ]]; then
      printf 'install-toolchain.sh: %s is missing expected include/webgpu or lib/libwgpu_native files.\n' "$WGPU_ZIP_NAME" >&2
      exit 1
    fi
    rm -f "$tmp_dl/unpack/.sha256"
    printf '%s\n' "$WGPU_SHA256" > "$tmp_dl/unpack/.sha256"
    rm -rf "$wgpu_dest.new"
    mv "$tmp_dl/unpack" "$wgpu_dest.new"
    rm -rf "$wgpu_dest"
    mv "$wgpu_dest.new" "$wgpu_dest"
  )
  printf 'Installed wgpu-native (%s) into %s\n' "$WGPU_VER" "$wgpu_dest" >&2
}

if [[ "$FORCE" -eq 0 && -x "$COMPILER_DIR/$COMPILER_BIN_REL" \
      && -s "$COMPILER_DIR/$COMPILER_SYSROOT_REL" \
      && -f "$STAMP" && "$(tr -d '\r' < "$STAMP")" == "$EXPECTED_SHA256" ]]; then
  install_pkg_bundle
  install_transcribe_pkg
  install_wgpu_native
  exit 0
fi

TMP_BASE="$(resolve_tmp_base)"
mkdir -p "$TMP_BASE" "$DEST"
TMP_DL="$(mktemp -d "$TMP_BASE/blood-hex-tc.XXXXXX")"
trap 'rm_tree_writable "$TMP_DL"; rm_tree_writable "$COMPILER_DIR.new"' EXIT

TAR_PATH="$TMP_DL/$TAR_NAME"
if [[ -n "$LOCAL_TARBALL" ]]; then
  LOCAL_SRC="$LOCAL_TARBALL"
  if [[ "$PLATFORM" == "windows-x86_64" ]] && command -v cygpath >/dev/null 2>&1; then
    LOCAL_SRC="$(cygpath -u "$LOCAL_TARBALL")"
  fi
  cp "$LOCAL_SRC" "$TAR_PATH"
elif command -v curl >/dev/null 2>&1; then
  printf 'Downloading %s from %s (%s)...\n' "$TAR_NAME" "$BLOOD_REPO" "$BLOOD_TAG" >&2
  curl -fsSL --retry 3 --retry-delay 2 "$BLOOD_URL" -o "$TAR_PATH"
else
  command -v gh >/dev/null 2>&1 || {
    printf 'install-toolchain.sh: curl or GitHub CLI (`gh`) is required to fetch %s.\n' "$TAR_NAME" >&2
    exit 1
  }
  printf 'Downloading %s from %s (%s)...\n' "$TAR_NAME" "$BLOOD_REPO" "$BLOOD_TAG" >&2
  gh release download "$BLOOD_TAG" -R "$BLOOD_REPO" -p "$TAR_NAME" -D "$TMP_DL"
fi

verify_sha256 "$EXPECTED_SHA256" "$TAR_PATH"

rm_tree_writable "$COMPILER_DIR.new"
mkdir -p "$COMPILER_DIR.new"
if [[ "$ARCHIVE_EXT" == "zip" ]]; then
  extract_zip "$TAR_PATH" "$COMPILER_DIR.new"
else
  tar -xzf "$TAR_PATH" -C "$COMPILER_DIR.new"
fi
if [[ ! -x "$COMPILER_DIR.new/$COMPILER_BIN_REL" || ! -s "$COMPILER_DIR.new/$COMPILER_SYSROOT_REL" ]]; then
  printf 'install-toolchain.sh: %s is missing %s or %s at archive root.\n' "$TAR_NAME" "$COMPILER_BIN_REL" "$COMPILER_SYSROOT_REL" >&2
  exit 1
fi
if [[ "$PLATFORM" != "windows-x86_64" ]]; then
  chmod +x "$COMPILER_DIR.new/$COMPILER_BIN_REL"
fi
rm -f "$STAMP"
rm_tree_writable "$COMPILER_DIR"
mv "$COMPILER_DIR.new" "$COMPILER_DIR"
printf '%s\n' "$EXPECTED_SHA256" > "$STAMP.tmp"
mv -f "$STAMP.tmp" "$STAMP"

install_pkg_bundle
install_transcribe_pkg
install_wgpu_native
printf 'Installed Blood Hex toolchain (Blood %s, pkg %s) into %s\n' "$BLOOD_VER" "$REV" "$DEST" >&2
