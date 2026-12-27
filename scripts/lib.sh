# Shared shell helpers for Blood Hex scripts (sourced; expects ROOT to be set).
hex_is_windows() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

BLOOD_VER="${BLOOD_VER:-0.0.23}"
if [ -n "${BLOOD_HEX_BLOOD:-}" ]; then
  BLOOD="$BLOOD_HEX_BLOOD"
elif [ -s "$ROOT/.toolchain/blood-$BLOOD_VER.path" ]; then
  # Pointer file keeps blood.exe beside ../share/blood/std-store on Windows (no ln -sfn copy).
  BLOOD="$(head -n 1 "$ROOT/.toolchain/blood-$BLOOD_VER.path" | tr -d '\r')"
  [ -n "$BLOOD" ] || BLOOD="$ROOT/.toolchain/blood-$BLOOD_VER"
else
  BLOOD="$ROOT/.toolchain/blood-$BLOOD_VER"
fi
case "$BLOOD" in
  [A-Za-z]:*|*\\*)
    if hex_is_windows && command -v cygpath >/dev/null 2>&1; then
      BLOOD="$(cygpath -u "$BLOOD")"
    fi
    ;;
esac

# Current wall-clock time in integer milliseconds (stock macOS BSD + Linux GNU, bash 3.2+).
hex_now_ms() {
  local ms
  ms="$(date +%s%3N 2>/dev/null || true)"
  case "$ms" in
    ''|*[!0-9]*)
      perl -MTime::HiRes=time -e 'printf "%d\n", int(time() * 1000)' 2>/dev/null \
        || printf '%s000\n' "$(date +%s)"
      ;;
    *) printf '%s\n' "$ms" ;;
  esac
}

# Reads the entitlements back out of the signature itself, so a bundle signed from the wrong
# file (or re-signed later) fails here instead of silently losing the microphone or paste.
verify_entitlements() {
  local app="$1"
  local sealed
  local caller="${0##*/}"
  sealed="$(codesign -d --entitlements - --xml "$app" 2>/dev/null || true)"
  # plutil reads a dot as a key-path separator, so each entitlement's dots are escaped.
  local ent
  for ent in \
    com.apple.security.device.audio-input \
    com.apple.security.automation.apple-events \
    com.apple.security.personal-information.calendars \
    com.apple.security.device.camera; do
    if [ "$(printf '%s' "$sealed" | plutil -extract "${ent//./\\.}" raw -o - - 2>/dev/null)" != "true" ]; then
      echo "$caller: $app is missing entitlement $ent (sealed: ${sealed:-none})" >&2
      return 1
    fi
  done
  if printf '%s' "$sealed" | plutil -extract 'com\.apple\.security\.app-sandbox' raw -o - - >/dev/null 2>&1; then
    echo "$caller: $app is sandboxed; Blood Hex captures audio and pastes, so it must not be" >&2
    return 1
  fi
}

# Canonical Metal shader watch list in reload-precedence order (shared by dev.sh and tools/hot_dev).
# `hex_hud.metal` is spliced in-memory by `reload_hud_shader` and also reloads the companion,
# so it supersedes companion-only fragments when multiple shaders change together.
# `app_icon.metal` and `keycap.metal` are companion-only fragments; concurrent companion edits
# coalesce to the highest-precedence match.
HEX_WATCHED_SHADERS=("shaders/hex_hud.metal" "shaders/app_icon.metal" "shaders/keycap.metal")

hex_shader_reload_kind() {
  local norm="$1"
  if [ -n "${ROOT:-}" ]; then
    norm="${norm#"$ROOT"/}"
  fi
  norm="${norm#./}"
  case "$norm" in
    shaders/hex_hud.metal) printf '%s' "HUD + companion" ;;
    *) printf '%s' "companion" ;;
  esac
}

# Prints the coalesced reload path(s) in deterministic precedence order for 1+ edited shader paths.
hex_route_shader_edits() {
  [ $# -gt 0 ] || return 0
  local candidate edited norm
  for candidate in "${HEX_WATCHED_SHADERS[@]}"; do
    for edited in "$@"; do
      norm="$edited"
      if [ -n "${ROOT:-}" ]; then
        norm="${norm#"$ROOT"/}"
      fi
      norm="${norm#./}"
      if [ "$norm" = "$candidate" ]; then
        printf '%s\n' "$candidate"
        return 0
      fi
    done
  done
}

# Parses one shader-status segment into "<status> <gen>", or empty when absent/closed.
_hex_parse_shader_part() {
  local part="$1"
  part="${part#"${part%%[![:space:]]*}"}"
  part="${part%"${part##*[![:space:]]}"}"
  [ -n "$part" ] && [ "$part" != "closed" ] || return 0
  local st_re='status=([A-Za-z0-9_]+)'
  local gen_re='gen=([0-9]+)'
  local st="" gen=""
  if [[ "$part" =~ $st_re ]]; then st="${BASH_REMATCH[1]}"; fi
  if [[ "$part" =~ $gen_re ]]; then gen="${BASH_REMATCH[1]}"; fi
  if [ -n "$st" ] && [ -n "$gen" ]; then
    printf '%s %s' "$st" "$((10#$gen))"
  fi
}

# Enqueues a shader reload via ctl.sh and waits for the async Metal compile (HUD + companion)
# to finish. Prints the final status line and returns nonzero on enqueue failure, error, or timeout.
hex_reload_shader_and_wait() {
  local sock="$1"
  local target="$2"
  local timeout_s="${3:-15}"
  local before reply
  before="$("$ROOT/scripts/ctl.sh" --socket "$sock" shader-status 2>/dev/null || true)"
  reply="$("$ROOT/scripts/ctl.sh" --socket "$sock" reload-shaders "$target" 2>&1)" || {
    printf '%s\n' "$reply" >&2
    return 1
  }
  case "$reply" in
    *"companion closed"*)
      printf '%s\n' "$reply"
      return 0
      ;;
  esac
  local kind b_hud_s b_comp_s="" b_hud b_comp b_hud_gen="" b_comp_gen=""
  kind="$(hex_shader_reload_kind "$target")"
  case "$before" in
    *" | companion:"*)
      b_hud_s="${before%%" | companion:"*}"
      b_comp_s="${before#*" | companion:"}"
      ;;
    *) b_hud_s="$before" ;;
  esac
  b_hud="$(_hex_parse_shader_part "$b_hud_s")"
  b_comp="$(_hex_parse_shader_part "$b_comp_s")"
  [ -n "$b_hud" ] && b_hud_gen="${b_hud#* }"
  [ -n "$b_comp" ] && b_comp_gen="${b_comp#* }"

  local watch_hud=1 watch_comp=0
  [ "$kind" = "companion" ] && watch_hud=0
  if [ "$kind" = "companion" ] || [ -n "$b_comp" ]; then watch_comp=1; fi
  local seen_hud=$((1 - watch_hud)) seen_comp=$((1 - watch_comp))

  local timeout_ms deadline_ms rem_ms rem_s last="" err_file raw err
  timeout_ms="$(awk -v t="$timeout_s" 'BEGIN { printf "%d", t * 1000 }')"
  deadline_ms=$(( $(hex_now_ms) + timeout_ms ))
  err_file="$(mktemp "${TMPDIR:-/tmp}/blood-hex-shader.XXXXXX")"

  while true; do
    rem_ms=$(( deadline_ms - $(hex_now_ms) ))
    [ "$rem_ms" -gt 0 ] || break
    rem_s=$(( (rem_ms + 999) / 1000 ))
    raw="$(BLOOD_HEX_CTL_TIMEOUT="$rem_s" "$ROOT/scripts/ctl.sh" --socket "$sock" shader-status 2>"$err_file" || true)"
    err="$(cat "$err_file")"
    raw="${raw#"${raw%%[![:space:]]*}"}"
    raw="${raw%"${raw##*[![:space:]]}"}"
    err="${err#"${err%%[![:space:]]*}"}"
    err="${err%"${err##*[![:space:]]}"}"
    if [ -z "$raw" ] && [[ "$err" == *"timed out" ]]; then
      break
    fi
    if [ -z "$raw" ] || [[ "$raw" != *status=* ]]; then
      rm -f "$err_file"
      printf 'shader-status failed: %s\n' "${err:-empty reply}" >&2
      return 1
    fi
    last="$raw"

    local c_hud_s c_comp_s="" c_hud c_comp c_hud_st="" c_hud_gen="" c_comp_st="" c_comp_gen=""
    case "$raw" in
      *" | companion:"*)
        c_hud_s="${raw%%" | companion:"*}"
        c_comp_s="${raw#*" | companion:"}"
        ;;
      *) c_hud_s="$raw" ;;
    esac
    c_hud="$(_hex_parse_shader_part "$c_hud_s")"
    c_comp="$(_hex_parse_shader_part "$c_comp_s")"
    if [ -n "$c_hud" ]; then c_hud_st="${c_hud%% *}"; c_hud_gen="${c_hud#* }"; fi
    if [ -n "$c_comp" ]; then c_comp_st="${c_comp%% *}"; c_comp_gen="${c_comp#* }"; fi

    if [ "$watch_hud" -eq 1 ] && [ -n "$c_hud" ]; then
      if [ -z "$b_hud" ] || [ "$c_hud_gen" != "$b_hud_gen" ] || [ "$c_hud_st" = "busy" ]; then
        seen_hud=1
      fi
    fi
    if [ "$watch_comp" -eq 1 ]; then
      if [ -z "$c_comp" ] || [ -z "$b_comp" ] || [ "$c_comp_gen" != "$b_comp_gen" ] || [ "$c_comp_st" = "busy" ]; then
        seen_comp=1
      fi
    fi

    local hud_done=0 comp_done=0
    if [ "$watch_hud" -eq 0 ]; then
      hud_done=1
    elif [ "$seen_hud" -eq 1 ] && { [ "$c_hud_st" = "ok" ] || [ "$c_hud_st" = "error" ]; }; then
      hud_done=1
    fi
    if [ "$watch_comp" -eq 0 ]; then
      comp_done=1
    elif [ "$seen_comp" -eq 1 ] && { [ -z "$c_comp" ] || [ "$c_comp_st" = "ok" ] || [ "$c_comp_st" = "error" ]; }; then
      comp_done=1
    fi

    if [ "$hud_done" -eq 1 ] && [ "$comp_done" -eq 1 ]; then
      rm -f "$err_file"
      if { [ "$watch_hud" -eq 1 ] && [ "$c_hud_st" = "error" ]; } \
        || { [ "$watch_comp" -eq 1 ] && [ "$c_comp_st" = "error" ]; }; then
        printf '%s\n' "$last" >&2
        return 1
      fi
      printf '%s\n' "$last"
      return 0
    fi

    rem_ms=$(( deadline_ms - $(hex_now_ms) ))
    [ "$rem_ms" -gt 0 ] || break
    if [ "$rem_ms" -ge 50 ]; then
      sleep 0.05
    else
      sleep "$(awk -v m="$rem_ms" 'BEGIN { printf "%.3f", m / 1000 }')"
    fi
  done

  rm -f "$err_file"
  printf 'shader reload timed out after %gs (last: %s)\n' "$timeout_s" "${last:-none}" >&2
  return 1
}
