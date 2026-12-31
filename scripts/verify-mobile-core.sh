#!/usr/bin/env bash
# Verifies the mobile core as a linked static library: banned imports and strings (private and
# unavailable Apple APIs, research identifiers, runtime knobs), stripped size budget,
# a self-test of the whole core surface and its size limit, differential replay, and memory
# retention. See tools/verify_mobile_core/README.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
abspath() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s/%s' "$PWD" "$1" ;; esac; }
source "$ROOT/scripts/lib.sh"

usage() {
  cat <<'USAGE'
usage: scripts/verify-mobile-core.sh [--allow-known-upstream] [--max-bytes N] [--cases FILE]
                                     [--reference FILE] [--reuse] [--no-mem]
  --allow-known-upstream  tolerate known findings in the Blood runtime itself (development only);
                          private imports such as getentropy and __getdirentries64 still fail
  --max-bytes N           budget for the stripped size delta (default 2000000)
  --cases FILE            JSONL cases to replay instead of the built-in set
  --reference FILE        JSONL answers from another implementation to compare against
  --reuse                 reuse the libraries from the last run instead of rebuilding
  --no-mem                skip the memory check
USAGE
}

DIR="$ROOT/tools/verify_mobile_core"
OUT="$ROOT/.build/mobile-core"
SCAN=() SIZE=() REPLAY=()
REUSE=0 MEM=1
while [ $# -gt 0 ]; do
  case "$1" in
    --allow-known-upstream) SCAN+=("$1"); shift ;;
    --max-bytes) SIZE+=("$1" "${2:?}"); shift 2 ;;
    --cases|--reference) REPLAY+=("$1" "$(abspath "${2:?}")"); shift 2 ;;
    --reuse) REUSE=1; shift ;;
    --no-mem) MEM=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "verify-mobile-core.sh: unknown option $1" >&2; usage >&2; exit 4 ;;
  esac
done

cd "$ROOT"
command -v bun >/dev/null 2>&1 || { echo "verify-mobile-core.sh: bun is required" >&2; exit 5; }
CC="${CC:-cc}"
command -v "$CC" >/dev/null 2>&1 || { echo "verify-mobile-core.sh: C compiler $CC not found" >&2; exit 5; }
OS="$(uname -s)"
case "$OS" in
  Darwin|Linux) ;;
  *) echo "verify-mobile-core.sh: unsupported host $OS" >&2; exit 5 ;;
esac
mkdir -p "$OUT"

build() { # target-flag out-lib
  if [ "$REUSE" = 1 ] && [ -f "$2" ] && [ -f "$OUT/probe.h" ]; then return 0; fi
  [ -x "$BLOOD" ] || { echo "verify-mobile-core.sh: run ./scripts/bootstrap.sh first" >&2; exit 5; }
  # shellcheck disable=SC2086
  "$BLOOD" build mobile_probe --emit staticlib --release --opt z $1 --emit-header "$OUT/probe.h" -o "$2" || exit 5
}

LIB="$OUT/libprobe.a"
build "" "$LIB"

RC=0
gate() { # run one gate and keep the first failure
  local rc=0
  bun "$DIR/main.ts" "$@" || rc=$?
  if [ "$rc" -ne 0 ] && [ "$RC" -eq 0 ]; then RC=$rc; fi
}

CFLAGS=(-std=c11 -O2 -Wall -Wextra -Werror -I"$OUT")
if [ "$OS" = Darwin ]; then
  "$CC" "${CFLAGS[@]}" "$DIR/host.c" "$LIB" -o "$OUT/host" || exit 5
  SIZE_LIB="$OUT/libprobe-ios.a"
  build "--target ios-arm64" "$SIZE_LIB"
  SDK="$(xcrun --sdk iphoneos --show-sdk-path)" || exit 5
  link() { # out define [lib]
    local out="$1" def="$2"; shift 2
    "$CC" -target arm64-apple-ios18.0 -isysroot "$SDK" -Os -fapplication-extension -I"$OUT" "$def" "$DIR/appex.c" "$@" \
      -Xlinker -application_extension -Xlinker -dead_strip -e _NSExtensionMain -Wl,-u,_main \
      -framework Foundation -o "$out" || exit 5
    strip -x "$out" || exit 5
  }
  link "$OUT/base.bin" -DBASELINE
  link "$OUT/core.bin" -DWITH_CORE "$SIZE_LIB"
else
  SIZE_LIB="$LIB"
  "$CC" "${CFLAGS[@]}" "$DIR/host.c" "$LIB" -lm -ldl -lpthread -o "$OUT/host" || exit 5
  link() { # out define [lib]
    local out="$1" def="$2"; shift 2
    "$CC" -Os -I"$OUT" "$def" "$DIR/appex.c" "$@" -Wl,--gc-sections -lm -ldl -lpthread -o "$out" || exit 5
    strip "$out" || exit 5
  }
  link "$OUT/base.bin" -DBASELINE
  link "$OUT/core.bin" -DWITH_CORE "$LIB"
fi

gate scan "$SIZE_LIB" ${SCAN[@]+"${SCAN[@]}"}
gate size "$OUT/core.bin" --baseline "$OUT/base.bin" ${SIZE[@]+"${SIZE[@]}"}
gate surface --host "$OUT/host"
gate limits --host "$OUT/host"
gate replay --host "$OUT/host" --out "$OUT/trials.jsonl" ${REPLAY[@]+"${REPLAY[@]}"}
if [ "$MEM" = 1 ]; then gate mem --host "$OUT/host"; fi
exit "$RC"
