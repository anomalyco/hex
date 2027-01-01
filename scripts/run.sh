#!/usr/bin/env bash
# Launch isolated Blood Hex Dev without disturbing daily-driver Hex (anomaly.hex).
# Explicitly forwards --db, --socket, --hotkey (and optional --model) because
# macOS LaunchServices (`open -a`) does not inherit arbitrary shell environment variables.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/scripts/lib.sh"

if hex_is_windows; then
  APP_DIR="$ROOT/.build/blood-hex-dev-windows-x86_64"
  EXE="$APP_DIR/blood-hex.exe"
  [ -f "$EXE" ] || "$ROOT/scripts/build.sh" --dev --fast

  HOME_DIR="${BLOOD_HEX_HOME:-$HOME/.blood-hex-dev}"
  case "$HOME_DIR" in
    [A-Za-z]:*|*\\*) HOME_DIR="$(cygpath -u "$HOME_DIR")" ;;
  esac
  SOCK="$HOME_DIR/ctl.sock"
  DB_PATH="$HOME_DIR/history.sqlite"
  LOG_PATH="$HOME_DIR/live.log"
  mkdir -p "$HOME_DIR"

  # Gracefully stop any running dev instance before replacing its control endpoint file.
  if [ -f "$SOCK" ] && [ ! -L "$SOCK" ]; then
    "$ROOT/scripts/ctl.sh" --socket "$SOCK" quit >/dev/null 2>&1 || true
  fi

  # Wait for (and if needed stop) ONLY a prior process whose exact ExecutablePath matches
  # this staged blood-hex.exe. Never match hex.exe or bare blood-hex.exe.
  PS_BIN="$(command -v pwsh 2>/dev/null || command -v powershell.exe 2>/dev/null || true)"
  if [ -n "$PS_BIN" ]; then
    HEX_TARGET_EXE="$(cygpath -w "$EXE")" "$PS_BIN" -NoProfile -NonInteractive -Command '
      $target = $env:HEX_TARGET_EXE
      if (-not $target) { exit 0 }
      function Get-ExactDevProcs {
        Get-CimInstance Win32_Process -Filter "Name = '\''blood-hex.exe'\''" -ErrorAction SilentlyContinue |
          Where-Object { $_.ExecutablePath -and [string]::Equals($_.ExecutablePath, $target, [System.StringComparison]::OrdinalIgnoreCase) }
      }
      for ($i = 0; $i -lt 65; $i++) {
        if (-not (Get-ExactDevProcs)) { exit 0 }
        Start-Sleep -Milliseconds 150
      }
      Get-ExactDevProcs | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    ' >/dev/null 2>&1 || true
  fi
  rm -f "$SOCK"

  HOME_DIR_M="$(cygpath -m "$HOME_DIR")"
  ARGS=(--socket "$(cygpath -m "$SOCK")" --db "$(cygpath -m "$DB_PATH")" --hotkey "${BLOOD_HEX_DEV_HOTKEY:-custom:ctrl+shift}")
  if [ -n "${BLOOD_HEX_MODEL:-}" ]; then
    ARGS+=(--model "$(cygpath -m "$BLOOD_HEX_MODEL")")
  fi
  BLOOD_HEX_HOME="$HOME_DIR_M" nohup "$EXE" "${ARGS[@]}" "$@" </dev/null >>"$LOG_PATH" 2>&1 &
  disown 2>/dev/null || true
  exit 0
fi

if [ "$(uname -s)" = "Linux" ]; then
  BIN="$ROOT/.build/blood-hex"
  if [ ! -x "$BIN" ]; then
    echo "run.sh: $BIN not found (or not executable); run ./scripts/build.sh --dev --fast first" >&2
    exit 1
  fi

  HOME_DIR="${BLOOD_HEX_HOME:-$HOME/.blood-hex-dev}"
  SOCK="$HOME_DIR/ctl.sock"
  DB_PATH="$HOME_DIR/history.sqlite"
  LOG_PATH="$HOME_DIR/live.log"
  mkdir -p "$HOME_DIR"

  # Gracefully stop any running dev instance and wait for full exit so it never unlinks the new ctl.sock.
  if [ -S "$SOCK" ]; then
    "$ROOT/scripts/ctl.sh" --socket "$SOCK" quit >/dev/null 2>&1 || true
  fi
  BIN_REAL="$(readlink -f "$BIN" 2>/dev/null || printf '%s' "$BIN")"
  for _ in $(seq 1 65); do
    running=0
    for pid in $(pgrep -x blood-hex 2>/dev/null || true); do
      exe_link="$(readlink "/proc/$pid/exe" 2>/dev/null || true)"
      if [ "$exe_link" = "$BIN_REAL" ] || [ "$exe_link" = "$BIN_REAL (deleted)" ]; then
        running=1
        break
      fi
    done
    [ "$running" -eq 0 ] && break
    sleep 0.15
  done
  for pid in $(pgrep -x blood-hex 2>/dev/null || true); do
    exe_link="$(readlink "/proc/$pid/exe" 2>/dev/null || true)"
    if [ "$exe_link" = "$BIN_REAL" ] || [ "$exe_link" = "$BIN_REAL (deleted)" ]; then
      kill -KILL "$pid" 2>/dev/null || true
    fi
  done
  rm -f "$SOCK"

  ARGS=(--socket "$SOCK" --db "$DB_PATH" --hotkey "${BLOOD_HEX_DEV_HOTKEY:-custom:ctrl+shift}")
  if [ -n "${BLOOD_HEX_MODEL:-}" ]; then
    ARGS+=(--model "$BLOOD_HEX_MODEL")
  fi
  BLOOD_HEX_HOME="$HOME_DIR" nohup "$BIN" "${ARGS[@]}" "$@" </dev/null >>"$LOG_PATH" 2>&1 &
  disown 2>/dev/null || true
  exit 0
fi

APP_DIR="$ROOT/.build/Blood Hex Dev.app"
[ -d "$APP_DIR" ] || "$ROOT/scripts/build.sh" --dev --fast

HOME_DIR="${BLOOD_HEX_HOME:-$HOME/.blood-hex-dev}"
SOCK="$HOME_DIR/ctl.sock"
DB_PATH="$HOME_DIR/history.sqlite"
mkdir -p "$HOME_DIR"

# Gracefully stop any running dev instance and wait for full exit so it never unlinks the new ctl.sock.
if [ -S "$SOCK" ]; then
  "$ROOT/scripts/ctl.sh" --socket "$SOCK" quit >/dev/null 2>&1 || true
fi
APP_EXE="$(cd "$APP_DIR/Contents/MacOS" && pwd -P)/blood-hex"
for _ in $(seq 1 65); do
  [ -n "$(hex_mac_exe_pids "$APP_EXE")" ] || break
  sleep 0.15
done
for pid in $(hex_mac_exe_pids "$APP_EXE"); do
  kill -KILL "$pid" 2>/dev/null || true
done
rm -f "$SOCK"

ARGS=(--socket "$SOCK" --db "$DB_PATH" --hotkey "${BLOOD_HEX_DEV_HOTKEY:-cmd-shift}")
if [ -n "${BLOOD_HEX_MODEL:-}" ]; then
  ARGS+=(--model "$BLOOD_HEX_MODEL")
fi
LOG_PATH="$HOME_DIR/live.log"
open -n -a "$APP_DIR" --stderr "$LOG_PATH" --args "${ARGS[@]}" "$@"
