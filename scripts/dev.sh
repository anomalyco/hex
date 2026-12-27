#!/usr/bin/env bash
# Blood Hex fast dev watcher:
#   - `shaders/*.metal` edits -> 0 ms render-hitch off-thread Metal shader reload (`ctl reload-shaders`, Parakeet stays warm!)
#   - `.blood` / `.m` / `.h` edits -> incremental rebuild + persistent codesign + relaunch
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
source "$ROOT/scripts/lib.sh"

# `--hot` hands off to the resident Blood watcher (instant shader reload, incremental rebuild).
if [ "${1:-}" = "--hot" ]; then
  shift
  DB="${BLOOD_DB:-${B2_DB:-$ROOT/.blood/store}}"
  BRANCH="${BLOOD_BRANCH:-main}"
  [ -x "$BLOOD" ] || { echo "dev.sh: run ./scripts/bootstrap.sh first" >&2; exit 1; }
  HOT_BIN="$ROOT/.build/hot-dev"
  if [ ! -x "$HOT_BIN" ] || [ "$ROOT/tools/hot_dev/main.blood" -nt "$HOT_BIN" ] || [ "$ROOT/tools/hot_dev/package.blood" -nt "$HOT_BIN" ]; then
    mkdir -p "$ROOT/.build"
    if [ ! -d "$DB" ]; then
      "$BLOOD" --db "$DB" --store-branch "$BRANCH" load "$ROOT"
    fi
    "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hot_dev.main -o "$HOT_BIN"
  fi
  exec "$HOT_BIN" --root "$ROOT" "$@"
fi

SOCK="${BLOOD_HEX_SOCKET:-$HOME/.blood-hex-dev/ctl.sock}"
SHADERS=("${HEX_WATCHED_SHADERS[@]}")
# Keep in exact sync with `watched_roots()` in tools/hot_dev/main.blood (checked by test).
WATCH_ROOTS=(cmd/hex src libs/hex_dsp libs/hex_asr libs/hex_net libs/hex_host)

if [ "$(uname -s)" = "Darwin" ]; then
  STAT_MTIME_ARGS=(-f '%Fm')
else
  STAT_MTIME_ARGS=(-c '%.9Y')
fi

snapshot_state() {
  local dirs=() d blood_m="0" out rel mt
  for d in "${WATCH_ROOTS[@]}"; do
    [ -d "$ROOT/$d" ] && dirs+=("$ROOT/$d")
  done
  if [ "${#dirs[@]}" -gt 0 ]; then
    # BSD `stat -f %Fm` and GNU `stat -c %.9Y` both emit `<sec>.<9-digit-nsec>`.
    # Prefixing "s" forces string comparison in POSIX awk so nanoseconds aren't rounded as floats.
    blood_m="$(find "${dirs[@]}" -type f \( -name '*.blood' -o -name '*.m' -o -name '*.c' -o -name '*.h' \) \
      -exec stat "${STAT_MTIME_ARGS[@]}" {} + \
      | LC_ALL=C awk 'length($0) > length(m) || (length($0) == length(m) && ("s" $0) > ("s" m)) { m = $0 } END { print (m == "" ? "0" : m) }')"
  fi
  out="$blood_m"
  for rel in "${SHADERS[@]}"; do
    mt="$(stat "${STAT_MTIME_ARGS[@]}" "$ROOT/$rel" 2>/dev/null || printf '0')"
    out="$out $mt"
  done
  printf '%s\n' "$out"
}

echo "[dev] building & launching Blood Hex Dev.app..."
./scripts/build.sh --dev
./scripts/run.sh

read -r -a snap_arr <<< "$(snapshot_state)"
last_blood="${snap_arr[0]}"
last_shaders=("${snap_arr[@]:1}")
echo "[dev] watching ${WATCH_ROOTS[*]} and ${SHADERS[*]} (Ctrl-C to stop)..."

while true; do
  sleep 0.4
  read -r -a snap_arr <<< "$(snapshot_state)"
  cur_blood="${snap_arr[0]}"
  cur_shaders=("${snap_arr[@]:1}")
  changed_shaders=()
  changed_labels=""
  i=0
  while [ "$i" -lt "${#SHADERS[@]}" ]; do
    if [ "${cur_shaders[$i]}" != "${last_shaders[$i]}" ]; then
      last_shaders[$i]="${cur_shaders[$i]}"
      rel="${SHADERS[$i]}"
      changed_shaders+=("$rel")
      if [ -z "$changed_labels" ]; then
        changed_labels="$rel"
      else
        changed_labels="$changed_labels, $rel"
      fi
    fi
    i=$((i + 1))
  done
  if [ "${#changed_shaders[@]}" -gt 0 ]; then
    routed="$(hex_route_shader_edits "${changed_shaders[@]}")"
    if [ -n "$routed" ]; then
      while IFS= read -r target; do
        [ -n "$target" ] || continue
        kind="$(hex_shader_reload_kind "$target")"
        echo "[dev] $changed_labels changed -> hot-reloading $kind Metal shaders (zero restart)..."
        if ! hex_reload_shader_and_wait "$SOCK" "$ROOT/$target"; then
          echo "[dev] error: shader reload failed for $target; waiting for next edit..." >&2
        fi
      done <<< "$routed"
    fi
  fi
  if [ "$cur_blood" != "$last_blood" ]; then
    last_blood="$cur_blood"
    echo "[dev] source changed -> incremental rebuild & restart..."
    if ./scripts/build.sh --dev; then
      ./scripts/run.sh
    else
      echo "[dev] build failed; waiting for next edit..."
    fi
  fi
done