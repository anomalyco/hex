#!/usr/bin/env bash
# Full verification & benchmark suite for pure-Blood `libs/hex_dsp` (`caps: [.Scheduler]`, 0 unsafe):
#   1. Warm unit tests + 0-finding lint + line-budget (<= 800)
#   2. Freed-memory poison & no-cache stress run (`BLOOD_RT_POISON=1 BLOOD_RT_NOCACHE=1`)
#   3. 128-seed deterministic simulation (`blood test --seeds 128`)
#   4. Standalone C11 shared library build (`./scripts/build.sh --cdylib --fast`)
#   5. `clang -std=c11 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined` C11 ABI torture test
#      (plus real local GGUF model header verification when passed `--models`)
#   6. Native `-O3` log-Mel spectrogram benchmark (`dsp_bench.main`)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

source "$ROOT/scripts/lib.sh"
DB="${BLOOD_DB:-${B2_DB:-$ROOT/.blood/store}}"
BRANCH="${BLOOD_BRANCH:-main}"
CHECK_MODELS=0
for arg in "$@"; do
  [ "$arg" = "--models" ] && CHECK_MODELS=1
done

[ -x "$BLOOD" ] || { echo "verify-dsp.sh: run ./scripts/bootstrap.sh first" >&2; exit 1; }

if hex_is_windows; then
  export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1700000000}"
  # Keep verify-dsp.sh fast and independent of transcribe.lib on Windows by running
  # the hex_dsp line-budget, unit-test, and lint gates directly (full suite: scripts/test.sh).
  OVER=0
  while IFS= read -r f; do
    n="$(wc -l < "$f" | tr -d ' ')"
    if [ "$n" -gt 800 ]; then
      echo "verify-dsp.sh: LINE BUDGET EXCEEDED: $f has $n lines (max 800)" >&2
      OVER=1
    fi
  done < <(find libs/hex_dsp \( -name '*.blood' -o -name '*.c' \) -print | sort)
  [ "$OVER" -eq 0 ] || exit 1

  if [ ! -d "$DB" ]; then
    "$BLOOD" --db "$DB" --store-branch "$BRANCH" load "$ROOT"
  fi
  # Target the directory instead of individual source files: passing a non-test file such as
  # libs/hex_dsp/resample.blood also pulls in depth-1 TransitiveDef callers from src/ (which
  # depend on hex_host and transcribe.lib), while libs/hex_dsp/ selects every direct hex_dsp
  # test, including inline tests in production files.
  "$BLOOD" --db "$DB" test libs/hex_dsp/

  LINT_RC=0
  LINT_OUT="$("$BLOOD" --db "$DB" --store-branch "$BRANCH" lint libs/hex_dsp/ 2>&1)" || LINT_RC=$?
  printf '%s\n' "$LINT_OUT"
  if [[ "$LINT_RC" -ne 0 || "$LINT_OUT" != *"ok: 0 lint findings"* ]]; then
    echo "verify-dsp.sh: expected 0 lint findings in libs/hex_dsp/ (rc=$LINT_RC)" >&2
    exit 1
  fi
else
  "$ROOT/scripts/test.sh"
fi

BLOOD_RT_POISON=1 BLOOD_RT_NOCACHE=1 "$BLOOD" --db "$DB" \
  test libs/hex_dsp/dsp_tests.blood libs/hex_dsp/dsp_core_tests.blood libs/hex_dsp/dsp_mel_tests.blood libs/hex_dsp/dsp_text_tests.blood

"$BLOOD" --db "$DB" test --seeds 128 "hex_dsp.sim: gguf_inspect never traps on arbitrary seeded mutated headers"
"$BLOOD" --db "$DB" test --seeds 128 "hex_dsp.sim: argmax_f32 and tdt_greedy_step invariants hold under random NaN-laced logits"
"$BLOOD" --db "$DB" test --seeds 128 "hex_dsp.sim: text pipeline & TokenVocab decode preserve UTF-8 tails under arbitrary caps"
"$BLOOD" --db "$DB" test --seeds 128 "hex_dsp.sim: vad_probs_to_segments produces ordered, non-overlapping, in-bounds segments"

"$ROOT/scripts/build.sh" --cdylib --fast

RUN_PATH=""
if hex_is_windows; then
  LINK_LIB="$ROOT/.build/hex_dsp.lib"
  TEST_BIN="$ROOT/.build/hex_dsp_c_test_asan.exe"

  CC="${BLOOD_CC:-clang}"
  case "$CC" in
    [A-Za-z]:*|*\\*) CC="$(cygpath -u "$CC")" ;;
  esac
  if ! command -v "$CC" >/dev/null 2>&1 && [ ! -x "$CC" ]; then
    echo "verify-dsp.sh: clang not found ($CC); put LLVM clang on PATH or set BLOOD_CC." >&2
    exit 1
  fi

  # Link the import library with lld-link and default CRT: passing -fms-runtime-lib=dll with
  # -fsanitize=address,undefined collides on calloc/free/malloc (asan_static_runtime_thunk vs ucrt),
  # and hex_dsp.dll does not cross-free caller CRT allocations.
  "$CC" -std=c11 -O2 -Wall -Wextra -Werror -fuse-ld=lld -fsanitize=address,undefined \
    "$ROOT/libs/hex_dsp/examples/c_test.c" "$LINK_LIB" \
    -o "$TEST_BIN"

  RUN_PATH="$ROOT/.build"
  ASAN_DLL="$("$CC" --print-file-name=clang_rt.asan_dynamic-x86_64.dll 2>/dev/null | tr -d '\r' || true)"
  if [ -n "$ASAN_DLL" ] && [ "$ASAN_DLL" != "clang_rt.asan_dynamic-x86_64.dll" ]; then
    ASAN_DLL_U="$(cygpath -u "$ASAN_DLL")"
    if [ -f "$ASAN_DLL_U" ]; then
      RUN_PATH="$RUN_PATH:$(dirname "$ASAN_DLL_U")"
    fi
  fi
else
  LIB_EXT="dylib"
  [ "$(uname -s)" = "Linux" ] && LIB_EXT="so"
  LIB_PATH="$ROOT/.build/libhex_dsp.$LIB_EXT"
  TEST_BIN="$ROOT/.build/hex_dsp_c_test_asan"

  clang -std=c11 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined \
    "$ROOT/libs/hex_dsp/examples/c_test.c" "$LIB_PATH" \
    -Wl,-rpath,"$ROOT/.build" -lm -o "$TEST_BIN"
fi

MODELS_DIR="$HOME/Library/Application Support/hex/models"
if hex_is_windows; then
  # Rust Hex stores Windows models under %LOCALAPPDATA%\hex\models; fall back to Roaming if only it exists.
  LOCAL_MODELS=""
  ROAMING_MODELS=""
  if [ -n "${LOCALAPPDATA:-}" ]; then
    LOCAL_MODELS="$(cygpath -u "$LOCALAPPDATA")/hex/models"
  fi
  if [ -n "${APPDATA:-}" ]; then
    ROAMING_MODELS="$(cygpath -u "$APPDATA")/hex/models"
  fi
  if [ -n "$LOCAL_MODELS" ] && [ -d "$LOCAL_MODELS" ]; then
    MODELS_DIR="$LOCAL_MODELS"
  elif [ -n "$ROAMING_MODELS" ] && [ -d "$ROAMING_MODELS" ]; then
    MODELS_DIR="$ROAMING_MODELS"
  elif [ -n "$LOCAL_MODELS" ]; then
    MODELS_DIR="$LOCAL_MODELS"
  elif [ -n "$ROAMING_MODELS" ]; then
    MODELS_DIR="$ROAMING_MODELS"
  fi
elif [ "$(uname -s)" = "Linux" ]; then
  BH_MODELS="${BLOOD_HEX_HOME:-$HOME/.blood-hex}/models"
  if [ -d "$BH_MODELS" ]; then
    MODELS_DIR="$BH_MODELS"
  else
    MODELS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/hex/models"
  fi
fi
if [ -n "${HEX_APPLICATION_SUPPORT_DIR:-}" ]; then
  if hex_is_windows; then
    MODELS_DIR="$(cygpath -u "$HEX_APPLICATION_SUPPORT_DIR")/models"
  else
    MODELS_DIR="$HEX_APPLICATION_SUPPORT_DIR/models"
  fi
fi
MODEL_ARGS=()
if [ "$CHECK_MODELS" = "1" ] && [ -d "$MODELS_DIR" ]; then
  while IFS= read -r m; do MODEL_ARGS+=("$m"); done < <(find "$MODELS_DIR" -maxdepth 1 -name '*.gguf' | sort)
fi
if [ -n "$RUN_PATH" ]; then
  if [ "${#MODEL_ARGS[@]}" -gt 0 ]; then
    PATH="$RUN_PATH:$PATH" "$TEST_BIN" "${MODEL_ARGS[@]}"
  else
    PATH="$RUN_PATH:$PATH" "$TEST_BIN"
  fi
elif [ "${#MODEL_ARGS[@]}" -gt 0 ]; then
  "$TEST_BIN" "${MODEL_ARGS[@]}"
else
  "$TEST_BIN"
fi

BENCH_BIN="$ROOT/.build/dsp-bench"
if hex_is_windows; then
  BENCH_BIN="${BENCH_BIN}.exe"
fi
"$BLOOD" --db "$DB" --store-branch "$BRANCH" build dsp_bench.main -o "$BENCH_BIN"
"$BENCH_BIN"