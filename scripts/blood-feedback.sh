#!/usr/bin/env bash
# Local Blood friction & timing tracker -> .blood/feedback.jsonl (gitignored).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOG="$ROOT/.blood/feedback.jsonl"
mkdir -p "$ROOT/.blood"

verb="${1:-audit}"
[ $# -gt 0 ] && shift

case "$verb" in
  log)
    command -v jq >/dev/null 2>&1 || { echo "blood-feedback.sh: jq is required" >&2; exit 1; }
    kind="${1:-note}"
    ms="${2:-0}"
    if [ $# -ge 2 ]; then shift 2; else set --; fi
    msg="${*:-}"
    ms_re='^-?[0-9]+$'
    if [[ "$ms" =~ $ms_re ]]; then
      if [[ "$ms" == -* ]]; then
        ms=$(( -10#${ms#-} ))
      else
        ms=$(( 10#$ms ))
      fi
    else
      ms=0
    fi
    jq -cn --argjson ts "$(date +%s)" --arg kind "$kind" --argjson ms "$ms" --arg msg "$msg" \
      '{ts: $ts, kind: $kind, ms: $ms, msg: $msg}' >> "$LOG"
    ;;
  audit)
    if [ ! -f "$LOG" ] || [ ! -s "$LOG" ]; then
      echo "blood-feedback: no local entries yet (.blood/feedback.jsonl)."
      exit 0
    fi
    command -v jq >/dev/null 2>&1 || { echo "blood-feedback.sh: jq is required" >&2; exit 1; }
    jq -Rrs '
      [split("\n")[] | select(length > 0) | try fromjson catch empty | select(type == "object")] as $rows
      | "counts: " + ($rows | map(.kind // "note") | group_by(.) | map({(.[0]): length}) | add // {} | tostring),
        ([$rows[] | select((.ms | if type == "number" then . else 0 end) > 0)] | sort_by(-.ms) | .[:5] |
          if length > 0 then
            "slowest:",
            (.[] | "  " + ((.ms | tostring) | if length < 6 then ("      "[:6 - length] + .) else . end)
                 + " ms  [" + (.kind // "note") + "] " + (.msg // ""))
          else empty end),
        ([$rows[] | select(.kind == "refusal" or .kind == "bug" or .kind == "ergonomics")] | .[-15:] |
          if length > 0 then
            "snags:",
            (.[] | "  [" + .kind + "] " + (.msg // ""))
          else empty end)
    ' "$LOG"
    ;;
  clear)
    rm -f "$LOG"
    echo "blood-feedback: cleared $LOG"
    ;;
  *)
    echo "usage: scripts/blood-feedback.sh {log <kind> <ms> <summary> | audit | clear}" >&2
    exit 2
    ;;
esac
