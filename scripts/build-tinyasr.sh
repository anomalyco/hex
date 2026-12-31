#!/usr/bin/env bash
# Build the pinned TinyASR static library (Apache-2.0, https://github.com/dkaraush/tinyasr) and stage it with its
# header and Silero VAD model (MIT) into libs/hex/host/vendor/tinyasr/. macOS only; needs cargo (Rust 1.85+).
#
# Usage: scripts/build-tinyasr.sh [--force] [--arch arm64|x86_64]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

TINYASR_GIT_URL="${TINYASR_GIT_URL:-https://github.com/dkaraush/tinyasr.git}"
TINYASR_COMMIT="c2e03f26442ab2e4b9e14c3919a85eede2f86d84"
VAD_GZ_SHA256="4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13"

FORCE=0
ARCH="$(uname -m)"
while [ $# -gt 0 ]; do
  case "$1" in
    --force) FORCE=1; shift ;;
    --arch) ARCH="${2:?--arch requires arm64 or x86_64}"; shift 2 ;;
    *) echo "usage: scripts/build-tinyasr.sh [--force] [--arch arm64|x86_64]" >&2; exit 2 ;;
  esac
done
[ "$(uname -s)" = Darwin ] || { echo "build-tinyasr.sh: TinyASR is macOS-only for now; nothing to do."; exit 0; }
case "$ARCH" in
  arm64) TARGET=aarch64-apple-darwin ;;
  x86_64) TARGET=x86_64-apple-darwin ;;
  *) echo "build-tinyasr.sh: unsupported arch '$ARCH'" >&2; exit 2 ;;
esac

DEST="$ROOT/libs/hex/host/vendor/tinyasr"
STAMP="$TINYASR_COMMIT $TARGET"
if [ "$FORCE" = 0 ] && [ -f "$DEST/lib/libtinyasr.a" ] && [ "$(cat "$DEST/.stamp" 2>/dev/null || true)" = "$STAMP" ]; then
  echo "build-tinyasr.sh: up to date ($STAMP)"
  exit 0
fi
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "build-tinyasr.sh: cargo not found; install Rust from https://rustup.rs" >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/tinyasr-build.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
# The repository carries over 1 GB of model packs: fetch only the pinned commit, and only the files we need.
git init -q "$WORK/src"
cd "$WORK/src"
git remote add origin "$TINYASR_GIT_URL"
git config remote.origin.promisor true
git config remote.origin.partialclonefilter blob:none
git sparse-checkout set --no-cone /Cargo.toml /LICENSE /src/ /include/ /models/silero_vad.onnx.gz
git fetch -q --depth 1 --filter=blob:none origin "$TINYASR_COMMIT"
git checkout -q --detach FETCH_HEAD
[ "$(git rev-parse HEAD)" = "$TINYASR_COMMIT" ] || { echo "build-tinyasr.sh: commit mismatch" >&2; exit 1; }
echo "$VAD_GZ_SHA256  models/silero_vad.onnx.gz" | shasum -a 256 -c - >/dev/null

MACOSX_DEPLOYMENT_TARGET=15.0 cargo build -q --release --features c-api --target "$TARGET" --target-dir "$WORK/target"

mkdir -p "$DEST/lib" "$DEST/include"
rm -f "$DEST/.stamp"
cp "$WORK/target/$TARGET/release/libtinyasr.a" "$DEST/lib/libtinyasr.a"
# Drop debug info: above 16 MB, Blood stops caching test verdicts for every package that links this archive.
strip -S "$DEST/lib/libtinyasr.a" 2>/dev/null
cp include/tinyasr.h LICENSE "$DEST/include/"
gunzip -c models/silero_vad.onnx.gz > "$DEST/include/silero_vad.onnx"
printf '%s\n' "$STAMP" > "$DEST/.stamp"
echo "build-tinyasr.sh: installed TinyASR ($STAMP) into $DEST"
