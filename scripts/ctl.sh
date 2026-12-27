#!/usr/bin/env bash
# Zero-CUA control client for Blood Hex headless daemon or live dev app.
# Usage: ./scripts/ctl.sh [--socket PATH] <state|mode M|level F|scope STYLE|screenshot PNG|transcribe WAV|history [Q]|delete ID|toggle|reload-shaders MSL|shader-status|take-48k [off]|quit>
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/scripts/lib.sh"

IS_WIN=0
if hex_is_windows; then
  IS_WIN=1
fi

if [ -n "${BLOOD_HEX_SOCKET:-}" ]; then
  SOCK="$BLOOD_HEX_SOCKET"
elif [ "$IS_WIN" -eq 1 ] && [ -f "$HOME/.blood-hex-dev/ctl.sock" ] && [ ! -L "$HOME/.blood-hex-dev/ctl.sock" ]; then
  SOCK="$HOME/.blood-hex-dev/ctl.sock"
elif [ "$IS_WIN" -eq 0 ] && [ -S "$HOME/.blood-hex-dev/ctl.sock" ]; then
  SOCK="$HOME/.blood-hex-dev/ctl.sock"
else
  SOCK="$HOME/.blood-hex/ctl.sock"
fi
if [ "${1:-}" = "--socket" ] && [ $# -ge 2 ]; then
  SOCK="$2"
  shift 2
fi
[ $# -ge 1 ] || { echo "usage: scripts/ctl.sh [--socket PATH] <command...>" >&2; exit 2; }
# LaunchServices doesn't inherit the checkout's working directory.
if [ "$1" = reload-shaders ] && [ $# -eq 2 ]; then
  if [ "$IS_WIN" -eq 1 ]; then
    shader_arg="$2"
    if [[ "$shader_arg" != /* && "$shader_arg" != [A-Za-z]:[\\/]* && "$shader_arg" != \\\\* ]]; then
      shader_arg="$PWD/$shader_arg"
    fi
    if command -v cygpath >/dev/null 2>&1; then
      shader_arg="$(cygpath -m "$shader_arg")"
    fi
    set -- "$1" "$shader_arg"
  elif [[ "$2" != /* ]]; then
    set -- "$1" "$PWD/$2"
  fi
fi

TIMEOUT_S="${BLOOD_HEX_CTL_TIMEOUT:-10}"
case "$TIMEOUT_S" in
  ''|0|*[!0-9]*) TIMEOUT_S=10 ;;
esac

# Checks HUD and optional ` | companion: ` shader-status segments so a companion error
# exits nonzero without false-matching `status=error` inside a trailing `msg=` string.
ctl_shader_status_ok() {
  local line="$1" hud comp=""
  case "$line" in
    *" | companion:"*)
      hud="${line%%" | companion:"*}"
      comp="${line#*" | companion:"}"
      comp="${comp#"${comp%%[![:space:]]*}"}"
      ;;
    *) hud="$line" ;;
  esac
  hud="${hud#"${hud%%[![:space:]]*}"}"
  case "$hud" in
    status=error|"status=error "*) return 1 ;;
    status=*) ;;
    *) return 1 ;;
  esac
  if [ -n "$comp" ] && [ "$comp" != "closed" ]; then
    case "$comp" in
      status=error|"status=error "*) return 1 ;;
      status=*) ;;
      *) return 1 ;;
    esac
  fi
  return 0
}

# Reads a Windows `blood-hex-ctl 1` endpoint file and exchanges one authenticated command over
# loopback TCP via bash `/dev/tcp` (raw bytes, no CRLF translation). The token is piped over stdin
# so it never appears on a child process command line.
ctl_send_win_tcp() {
  local sock="$1" cmd="$2" timeout_s="$3" out_f="$4" err_f="$5"
  if [ ! -e "$sock" ] && [ ! -L "$sock" ]; then
    printf 'ctl.sh: %s: No such file or directory\n' "$sock" >&2
    return 1
  fi
  if [ -L "$sock" ] || [ ! -f "$sock" ]; then
    printf 'ctl.sh: %s: Not a control endpoint file\n' "$sock" >&2
    return 1
  fi
  local sz=""
  sz="$(wc -c < "$sock" | tr -d '[:space:]')"
  case "$sz" in
    ''|*[!0-9]*) sz=0 ;;
  esac
  if [ "$sz" -eq 0 ] || [ "$sz" -gt 256 ]; then
    printf 'ctl.sh: %s: Invalid control endpoint file\n' "$sock" >&2
    return 1
  fi

  local hdr="" port_line="" pid_line="" tok_line="" extra=""
  local parsed=1
  {
    IFS= read -r hdr || parsed=0
    IFS= read -r port_line || parsed=0
    IFS= read -r pid_line || parsed=0
    IFS= read -r tok_line || parsed=0
    if IFS= read -r extra || [ -n "$extra" ]; then
      parsed=0
    fi
  } < "$sock"

  local ep_port="" ep_pid="" ep_token=""
  if [ "$parsed" -eq 1 ] && [ "$hdr" = "blood-hex-ctl 1" ] \
    && [[ "$port_line" =~ ^port=([1-9][0-9]{0,4})$ ]]; then
    ep_port="${BASH_REMATCH[1]}"
  else
    parsed=0
  fi
  if [ "$parsed" -eq 1 ] && [ "$ep_port" -le 65535 ] \
    && [[ "$pid_line" =~ ^pid=([1-9][0-9]{0,9})$ ]]; then
    ep_pid="${BASH_REMATCH[1]}"
  else
    parsed=0
  fi
  if [ "$parsed" -eq 1 ] && [ "$ep_pid" -le 2147483647 ] \
    && [[ "$tok_line" =~ ^token=([0-9a-f]{64})$ ]]; then
    ep_token="${BASH_REMATCH[1]}"
  else
    parsed=0
  fi
  unset tok_line
  if [ "$parsed" -ne 1 ]; then
    unset ep_token
    printf 'ctl.sh: %s: Invalid control endpoint file\n' "$sock" >&2
    return 1
  fi

  local tcp_rc=0
  set +e
  printf 'AUTH %s\n%s\n' "$ep_token" "$cmd" \
    | timeout -k 1 "$timeout_s" bash -c '
        exec 3<>"/dev/tcp/127.0.0.1/$1" || exit 1
        cat >&3 || exit 1
        cat <&3
        rc=$?
        exec 3>&-
        exit "$rc"
      ' _ "$ep_port" >"$out_f" 2>"$err_f"
  tcp_rc=$?
  set -e
  unset ep_token

  if [ "$tcp_rc" -eq 124 ] || [ "$tcp_rc" -eq 137 ]; then
    printf 'ctl.sh: %s: timed out\n' "$sock" >&2
    return 1
  fi
  if [ "$tcp_rc" -ne 0 ]; then
    local msg="Connection refused"
    if [ -s "$err_f" ]; then
      msg="$(head -n 1 "$err_f")"
      msg="${msg#*: connect: }"
      msg="${msg#*: /dev/tcp/127.0.0.1/$ep_port: }"
    fi
    printf 'ctl.sh: %s: %s\n' "$sock" "$msg" >&2
    return 1
  fi
  return 0
}

CMD="$*"
verb=""
inner_verb=""
read -r verb inner_verb _ <<< "$CMD" || true
is_framed=0
wire_cmd="$CMD"
case "$verb" in
  get|diff) is_framed=1; inner_verb="$verb"; wire_cmd="framed $CMD" ;;
  framed)   is_framed=1 ;;
  *)        inner_verb="$verb" ;;
esac

tmp_base="${TMPDIR:-/tmp}"
if [ "$IS_WIN" -eq 1 ] && command -v cygpath >/dev/null 2>&1; then
  tmp_base="$(cygpath -u "$tmp_base")"
fi
out_file="$(mktemp "$tmp_base/blood-hex-ctl.XXXXXX")"
err_file="$(mktemp "$tmp_base/blood-hex-ctl.XXXXXX")"
trap 'rm -f "$out_file" "$err_file"' EXIT

t0="$(hex_now_ms)"
use_nc=1
if [ "$IS_WIN" -eq 1 ] && [ -z "${BLOOD_HEX_CTL_NC:-}" ]; then
  if [ -e "$SOCK" ] || [ -L "$SOCK" ] || ! command -v nc >/dev/null 2>&1; then
    use_nc=0
  fi
fi
if [ "$use_nc" -eq 1 ]; then
  if ! nc -U -w "$TIMEOUT_S" "$SOCK" <<< "$wire_cmd" >"$out_file" 2>"$err_file"; then
    if [ ! -e "$SOCK" ]; then
      msg="No such file or directory"
    elif [ ! -S "$SOCK" ]; then
      msg="Not a socket"
    elif [ -s "$err_file" ]; then
      msg="$(head -n 1 "$err_file")"
      msg="${msg#nc: }"
      msg="${msg#"$SOCK": }"
    else
      msg="Connection refused"
    fi
    printf 'ctl.sh: %s: %s\n' "$SOCK" "$msg" >&2
    exit 1
  fi
else
  ctl_send_win_tcp "$SOCK" "$wire_cmd" "$TIMEOUT_S" "$out_file" "$err_file" || exit 1
fi
t1="$(hex_now_ms)"

# Both Apple and OpenBSD `nc -w` return 0 on a read timeout; treat an empty reply
# after the full timeout window as a timeout rather than a clean server EOF.
if [ ! -s "$out_file" ] && [ $((t1 - t0)) -ge $((TIMEOUT_S * 1000)) ]; then
  printf 'ctl.sh: %s: timed out\n' "$SOCK" >&2
  exit 1
fi

if [ "$is_framed" -eq 1 ]; then
  if [ ! -s "$out_file" ]; then
    printf 'ctl.sh: empty reply for framed %s\n' "$verb" >&2
    exit 1
  fi
  # `IFS= read -r` returns 0 iff a newline terminated the status line; `tail -c`
  # emits the body byte-for-byte, preserving empty bodies and trailing newlines.
  status_line=""
  if IFS= read -r status_line < "$out_file"; then
    case "$status_line" in
      ok)
        tail -c +4 "$out_file"
        if [ "$inner_verb" = "shader-status" ]; then
          body="$(tail -c +4 "$out_file")"
          body="${body%$'\r'}"
          ctl_shader_status_ok "$body" || exit 1
        fi
        exit 0
        ;;
      err) tail -c +5 "$out_file"; exit 1 ;;
    esac
  fi
  bad="$(cat "$out_file")"
  bad="${bad#"${bad%%[![:space:]]*}"}"
  bad="${bad%"${bad##*[![:space:]]}"}"
  printf 'ctl.sh: malformed framed reply: %s\n' "$bad" >&2
  exit 1
fi

cat "$out_file"
trimmed="$(cat "$out_file")"
while true; do
  case "$trimmed" in
    *$'\r') trimmed="${trimmed%$'\r'}" ;;
    *$'\n') trimmed="${trimmed%$'\n'}" ;;
    *) break ;;
  esac
done
if [ "$trimmed" = "err" ] || [[ "$trimmed" == "err "* ]]; then
  exit 1
fi
if [ "$verb" = "shader-status" ]; then
  ctl_shader_status_ok "$trimmed" || exit 1
fi
