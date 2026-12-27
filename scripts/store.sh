#!/usr/bin/env bash
# Store-first Blood wrapper against .blood/store on $BLOOD_BRANCH (default main).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

source "$ROOT/scripts/lib.sh"
if [ ! -x "$BLOOD" ]; then
  echo "store.sh: missing compiler ($BLOOD). Run ./scripts/bootstrap.sh first." >&2
  exit 1
fi
DB="${BLOOD_DB:-${B2_DB:-$ROOT/.blood/store}}"
BLOOD_BRANCH="${BLOOD_BRANCH:-main}"

START_MS="$(hex_now_ms)"
VERB="${1:-check}"
log_run() {
  local rc="$1"
  local end_ms elapsed kind
  end_ms="$(hex_now_ms)"
  elapsed=$((end_ms - START_MS))
  if [ "$rc" -ne 0 ]; then
    kind="refusal"
  elif [ "$elapsed" -ge 5000 ]; then
    kind="slow"
  else
    kind="run"
  fi
  "$ROOT/scripts/blood-feedback.sh" log "$kind" "$elapsed" "store.sh $VERB (exit=$rc)" >/dev/null 2>&1 || true
}
trap 'rc=$?; log_run "$rc"' EXIT

exec_blood() {
  if [ "${1:-}" = "test" ]; then
    "$BLOOD" --db "$DB" "$@"
  else
    "$BLOOD" --db "$DB" --store-branch "$BLOOD_BRANCH" "$@"
  fi
}

if [ $# -eq 0 ]; then
  exec_blood check
else
  exec_blood "$@"
fi