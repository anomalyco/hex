# Shared shell helpers for Blood Hex scripts (sourced; expects ROOT to be set).
hex_is_windows() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

BLOOD_VER="${BLOOD_VER:-0.0.29}"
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

# Prints PIDs on macOS whose exact executable path (ps `comm`) equals $1.
# Unlike `pgrep -f`, this ignores regex metacharacters, sibling worktrees, and argv mentions.
hex_mac_exe_pids() {
  local target="$1"
  [ -n "$target" ] || return 0
  ps -axww -o pid=,comm= 2>/dev/null | HEX_TARGET_EXE="$target" awk '
    BEGIN { target = ENVIRON["HEX_TARGET_EXE"] }
    {
      line = $0
      sub(/^[[:space:]]+/, "", line)
      sp = index(line, " ")
      if (sp == 0) next
      pid = substr(line, 1, sp - 1)
      comm = substr(line, sp + 1)
      if (comm == target) print pid
    }
  '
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

# Splits a shader-status line on " | companion:" into trimmed HEX_SHADER_HUD and HEX_SHADER_COMP.
hex_split_shader_status() {
  local line="$1"
  case "$line" in
    *" | companion:"*)
      HEX_SHADER_HUD="${line%%" | companion:"*}"
      HEX_SHADER_COMP="${line#*" | companion:"}"
      ;;
    *)
      HEX_SHADER_HUD="$line"
      HEX_SHADER_COMP=""
      ;;
  esac
  HEX_SHADER_HUD="${HEX_SHADER_HUD#"${HEX_SHADER_HUD%%[![:space:]]*}"}"
  HEX_SHADER_HUD="${HEX_SHADER_HUD%"${HEX_SHADER_HUD##*[![:space:]]}"}"
  HEX_SHADER_COMP="${HEX_SHADER_COMP#"${HEX_SHADER_COMP%%[![:space:]]*}"}"
  HEX_SHADER_COMP="${HEX_SHADER_COMP%"${HEX_SHADER_COMP##*[![:space:]]}"}"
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
  local kind b_hud b_comp b_hud_gen="" b_comp_gen="" HEX_SHADER_HUD="" HEX_SHADER_COMP=""
  kind="$(hex_shader_reload_kind "$target")"
  hex_split_shader_status "$before"
  b_hud="$(_hex_parse_shader_part "$HEX_SHADER_HUD")"
  b_comp="$(_hex_parse_shader_part "$HEX_SHADER_COMP")"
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

    local c_hud c_comp c_hud_st="" c_hud_gen="" c_comp_st="" c_comp_gen=""
    hex_split_shader_status "$raw"
    c_hud="$(_hex_parse_shader_part "$HEX_SHADER_HUD")"
    c_comp="$(_hex_parse_shader_part "$HEX_SHADER_COMP")"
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

sh_single_quote() {
  printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

clang_major_version() {
  "$1" -dumpversion 2>/dev/null | cut -d. -f1
}

# pkg/ui/linux/shaders_wgsl.h uses C23 #embed, which requires Clang 19+.
pick_linux_clang() {
  local cand maj
  for cand in clang clang-24 clang-23 clang-22 clang-21 clang-20 clang-19; do
    if command -v "$cand" >/dev/null 2>&1; then
      maj="$(clang_major_version "$cand")"
      case "$maj" in
        ''|*[!0-9]*) ;;
        *)
          if [ "$maj" -ge 19 ]; then
            command -v "$cand"
            return 0
          fi
          ;;
      esac
    fi
  done
  if command -v clang >/dev/null 2>&1; then
    echo "${0##*/}: warning — clang $(clang -dumpversion 2>/dev/null || echo unknown) is older than 19; pkg/ui/linux wgpu shaders require Clang 19+ for C23 #embed (set BLOOD_HEX_NO_WGPU=1 for a headless-test-only build)." >&2
    command -v clang
    return 0
  fi
  echo "${0##*/}: clang 19+ is required to build on Linux" >&2
  return 1
}

# Resolve LLVM clang on Windows: honor BLOOD_CC if set, otherwise check PATH and
# fall back to the default %ProgramFiles%\LLVM\bin install (matching Blood itself).
pick_windows_clang() {
  local caller="${0##*/}" cc resolved="" pf cand
  if [ -n "${BLOOD_CC:-}" ]; then
    cc="$BLOOD_CC"
    case "$cc" in
      [A-Za-z]:*|*\\*) cc="$(cygpath -u "$cc")" ;;
    esac
    resolved="$(command -v "$cc" 2>/dev/null || true)"
    if [ -z "$resolved" ] && [ -x "$cc" ]; then
      resolved="$cc"
    fi
    if [ -n "$resolved" ]; then
      printf '%s\n' "$resolved"
      return 0
    fi
    echo "$caller: clang not found ($cc); put LLVM clang on PATH or set BLOOD_CC." >&2
    return 1
  fi
  if resolved="$(command -v clang 2>/dev/null)" && [ -n "$resolved" ]; then
    printf '%s\n' "$resolved"
    return 0
  fi
  pf="$(printenv 'ProgramFiles' 2>/dev/null || printf 'C:/Program Files')"
  cand="$(cygpath -u "$pf")/LLVM/bin/clang.exe"
  if [ -x "$cand" ]; then
    printf '%s\n' "$cand"
    return 0
  fi
  echo "$caller: clang not found (clang); put LLVM clang on PATH or set BLOOD_CC." >&2
  return 1
}

# shellcheck disable=SC2034 # consumed by scripts/build.sh after sourcing lib.sh
WGPU_CC_INJECTED=0
# shellcheck disable=SC2034
WGPU_STAGED_SO=""
setup_linux_wgpu_cc() {
  if [ -n "${BLOOD_CC:-}" ]; then
    return 0
  fi
  local caller="${0##*/}"
  local wgpu_ver="" wgpu_prefix="" use_wgpu=0 has_ggml_vulkan=0
  local real_cc wrapper tmp_wrapper q_cc q_prefix
  if [ "${BLOOD_HEX_NO_WGPU:-0}" != "1" ]; then
    wgpu_ver="$(bash "$ROOT/scripts/install-toolchain.sh" --print-wgpu-version)"
    wgpu_prefix="$ROOT/.toolchain/wgpu-native-${wgpu_ver}"
    if [ -d "$wgpu_prefix/include/webgpu" ]; then
      use_wgpu=1
    fi
  fi
  if [ -f "$ROOT/libs/hex/host/vendor/transcribe/lib/libggml-vulkan.a" ]; then
    has_ggml_vulkan=1
  fi
  if [ "$use_wgpu" -eq 0 ] && [ "$has_ggml_vulkan" -eq 0 ]; then
    return 0
  fi
  if [ "$use_wgpu" -eq 1 ]; then
    real_cc="$(pick_linux_clang)"
  elif ! real_cc="$(pick_linux_clang 2>/dev/null)"; then
    real_cc="${CC:-cc}"
  fi
  q_cc="$(sh_single_quote "$real_cc")"
  q_prefix="$(sh_single_quote "$wgpu_prefix")"
  mkdir -p "$ROOT/.build"
  wrapper="$ROOT/.build/${1:-wgpu-cc}"
  tmp_wrapper="$wrapper.tmp.$$"
  cat > "$tmp_wrapper" <<EOF
#!/bin/sh
set -eu
REAL_CC=${q_cc}
USE_WGPU=${use_wgpu}
WGPU_PREFIX=${q_prefix}
HAS_GGML_VULKAN=${has_ggml_vulkan}
link=1
has_ggml=0
has_ggml_vk=0
for arg in "\$@"; do
  case "\$arg" in
    --version|-dump*|-print-*) exec "\$REAL_CC" "\$@" ;;
    -c|-E|-S|-fsyntax-only|-M|-MM) link=0 ;;
    -lggml|*/libggml.a) has_ggml=1 ;;
    -lggml-vulkan|*/libggml-vulkan.a) has_ggml_vk=1 ;;
  esac
done
if [ "\$#" -eq 1 ] && [ "\$1" = "-v" ]; then
  exec "\$REAL_CC" "\$@"
fi
# Insert -lggml-vulkan -lvulkan right after -lggml (before -lggml-base and -lstdc++) for single-pass GNU ld.
if [ "\$link" -eq 1 ] && [ "\$HAS_GGML_VULKAN" -eq 1 ] && [ "\$has_ggml" -eq 1 ] && [ "\$has_ggml_vk" -eq 0 ]; then
  n=\$#
  i=0
  while [ "\$i" -lt "\$n" ]; do
    arg=\$1
    shift
    case "\$arg" in
      -lggml|*/libggml.a) set -- "\$@" "\$arg" -lggml-vulkan -lvulkan ;;
      *) set -- "\$@" "\$arg" ;;
    esac
    i=\$((i + 1))
  done
fi
if [ "\$USE_WGPU" -eq 1 ]; then
  if [ "\$link" -eq 1 ]; then
    exec "\$REAL_CC" -DUI_LINUX_HAS_WGPU=1 -I"\$WGPU_PREFIX/include" -Wno-unused-command-line-argument \\
      -L"\$WGPU_PREFIX/lib" -Wl,-rpath,'\$ORIGIN' -Wl,-rpath,'\$ORIGIN/../lib' "\$@"
  fi
  exec "\$REAL_CC" -DUI_LINUX_HAS_WGPU=1 -I"\$WGPU_PREFIX/include" -Wno-unused-command-line-argument "\$@"
fi
exec "\$REAL_CC" "\$@"
EOF
  chmod +x "$tmp_wrapper"
  if [ -f "$wrapper" ] && cmp -s "$tmp_wrapper" "$wrapper"; then
    rm -f "$tmp_wrapper"
  else
    mv -f "$tmp_wrapper" "$wrapper"
  fi
  if [ "$use_wgpu" -eq 1 ] && [ -f "$wgpu_prefix/lib/libwgpu_native.so" ]; then
    # shellcheck disable=SC2034 # consumed by scripts/build.sh
    WGPU_STAGED_SO="$wgpu_prefix/lib/libwgpu_native.so"
  fi
  export BLOOD_CC="$wrapper"
  # shellcheck disable=SC2034 # consumed by scripts/build.sh
  WGPU_CC_INJECTED=1
  if [ "$use_wgpu" -eq 1 ] && [ "$has_ggml_vulkan" -eq 1 ]; then
    echo "$caller: using wgpu-native $wgpu_ver + ggml-vulkan via $wrapper ($real_cc)"
  elif [ "$use_wgpu" -eq 1 ]; then
    echo "$caller: using wgpu-native $wgpu_ver via $wrapper ($real_cc)"
  else
    echo "$caller: linking ggml-vulkan via $wrapper ($real_cc)"
  fi
}
