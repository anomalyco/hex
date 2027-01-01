#!/usr/bin/env bash
# Warm Blood and native sanitizer tests, static lint, file line-budget check (<= 800 lines), and color-lint gate.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

source "$ROOT/scripts/lib.sh"
[ -x "$BLOOD" ] || { echo "test.sh: run ./scripts/bootstrap.sh first" >&2; exit 1; }
if hex_is_windows; then
  # Avoid Blood 0.0.23's corecrt.h/wincrypt.h C-probe cache poisoning on Windows.
  export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1700000000}"
fi

# 1. Repository hygiene gate (line budgets <= 800, privacy, icons, zero-new-Python ratchet)
"$BLOOD" run tools/repo_lint.blood

# 2. Semantic color-lint gate (0 raw color literals outside theme.blood)
COLOR_LINT="$(command -v color-lint 2>/dev/null || true)"
if [ -n "$COLOR_LINT" ]; then
  "$COLOR_LINT" audit "$ROOT/src" --allow 0
else
  echo "test.sh: warning — color-lint not installed; skipping raw-color check" >&2
fi

if [ "$(uname -s)" = Darwin ] && ! xcrun -sdk macosx metal --version >/dev/null 2>&1; then
  echo "test.sh: note — xcrun metal toolchain not installed; skipping spliced Metal shader compile gate" >&2
fi

# 3. Warm unit tests + lint gate (Blood auto-syncs disk edits in its user-cache store)
TEST_FILES=()
while IFS= read -r f; do
  f="${f%$'\r'}"
  [ -n "$f" ] && TEST_FILES+=("$f")
done < <(
  {
    printf '%s\n' pkg/ui/field/field_tests.blood
    git ls-files ':(glob)cmd/**/*_tests.blood' ':(glob)src/**/*_tests.blood' ':(glob)libs/hex/dsp/**/*_tests.blood' ':(glob)libs/hex/asr/**/*_tests.blood' ':(glob)libs/hex/core/**/*_tests.blood' ':(glob)libs/hex/mobile/**/*_tests.blood' ':(glob)libs/hex/net/**/*_tests.blood' ':(glob)libs/hex/host/**/*_tests.blood'
    grep -rl --include='*.blood' '^test "' cmd/ src/ libs/hex/dsp/ libs/hex/asr/ libs/hex/core/ libs/hex/mobile/ libs/hex/net/ libs/hex/host/ tools/bench_ledger/ tools/declick/ tools/dsp_bench/ tools/hot_dev/ tools/hud_bench/ tools/icon/ 2>/dev/null || true
    # vendor/release is the POSIX bundle updater (uses mkdir/lstat, unsupported on Windows MSVC).
    if ! hex_is_windows; then
      grep -rl --include='*.blood' '^test "' vendor/release/ 2>/dev/null || true
    fi
  } | sort -u
)
if hex_is_windows; then
  (
    # Include delayimp.lib because lld-link requires __delayLoadHelper2 whenever /DELAYLOAD is
    # set, including for pure-Blood test binaries (hex.dsp, hex.asr, hex.net) that omit hex.host.
    export _LINK_="/DELAYLOAD:vulkan-1.dll delayimp.lib"
    export MSYS2_ENV_CONV_EXCL="${MSYS2_ENV_CONV_EXCL:+$MSYS2_ENV_CONV_EXCL;}_LINK_"
    "$BLOOD" test "${TEST_FILES[@]}"
  )
elif [ "$(uname -s)" = Linux ]; then
  (
    # Link ggml-vulkan when installed without injecting wgpu-native into test binaries.
    BLOOD_HEX_NO_WGPU=1
    setup_linux_wgpu_cc test-cc
    "$BLOOD" test "${TEST_FILES[@]}"
  )
else
  "$BLOOD" test "${TEST_FILES[@]}"
fi

LINT_RC=0
LINT_OUT="$("$BLOOD" lint cmd/ src/ libs/hex/dsp/ libs/hex/asr/ libs/hex/core/ libs/hex/mobile/ libs/hex/net/ libs/hex/host/ tools/bench_ledger/ tools/declick/ tools/dsp_bench/ tools/hot_dev/ tools/hud_bench/ tools/icon/ 2>&1)" || LINT_RC=$?
printf '%s\n' "$LINT_OUT"
if [[ "$LINT_RC" -ne 0 || "$LINT_OUT" != *"ok: 0 lint findings"* ]]; then
  echo "test.sh: expected 0 lint findings in src/, libs/, and tools/ (rc=$LINT_RC)" >&2
  exit 1
fi

DEAD_RC=0
DEAD_OUT="$("$BLOOD" lint --dead --entry hex_cmd.main cmd/ src/ libs/hex/dsp/ libs/hex/asr/ libs/hex/core/ libs/hex/mobile/ libs/hex/net/ libs/hex/host/ 2>&1)" || DEAD_RC=$?
if [[ "$DEAD_RC" -ne 0 || "$DEAD_OUT" != *"dead: none"* ]]; then
  printf '%s\n' "$DEAD_OUT"
  echo "test.sh: expected 0 dead definitions in cmd/, src/, and libs/hex/ (rc=$DEAD_RC)" >&2
  exit 1
fi
echo "ok: 0 dead definitions"

# 4. Exercise production host code with sanitizers, without opening any devices.
if [ "$(uname -s)" = Darwin ]; then
  mkdir -p "$ROOT/.build"
  "$BLOOD" build hex.dsp.c --emit cdylib -o "$ROOT/.build/libhex_dsp.dylib"
  make -s -j4 -f libs/hex/host/mac/tests/Makefile test
elif [ "$(uname -s)" = Linux ]; then
  CC="${BLOOD_CC:-}"
  if [ -z "$CC" ]; then
    for cand in clang gcc cc; do
      if command -v "$cand" >/dev/null 2>&1; then
        CC="$cand"
        break
      fi
    done
  fi
  if [ -z "$CC" ] || { ! command -v "$CC" >/dev/null 2>&1 && [ ! -x "$CC" ]; }; then
    echo "test.sh: C compiler not found (${CC:-clang/gcc/cc}); install clang or gcc, or set BLOOD_CC." >&2
    exit 1
  fi
  LIN_TEST_DIR="$ROOT/.build/linux-host-tests"
  rm -rf "$LIN_TEST_DIR"
  mkdir -p "$LIN_TEST_DIR"
  LIN_SAN_FLAGS=()
  if printf 'int main(void){return 0;}\n' | "$CC" -x c - -fsanitize=address,undefined -fno-sanitize-recover=all -o "$LIN_TEST_DIR/san_probe" >/dev/null 2>&1; then
    LIN_SAN_FLAGS=("-fsanitize=address,undefined" -fno-sanitize-recover=all -fno-omit-frame-pointer)
  else
    echo "test.sh: warning — $CC cannot link -fsanitize=address,undefined; running Linux C11 host tests without sanitizers" >&2
  fi
  rm -f "$LIN_TEST_DIR/san_probe"
  LIN_CFLAGS=(
    -std=c11 -D_GNU_SOURCE -O1 -g
    -Wall -Wextra -Werror -pthread
    -Ilibs/hex/host/linux -Ilibs/hex/host/mac -Ilibs/hex/host/vendor/transcribe/include
  )
  echo "test.sh: compiling and running Linux C11 host tests (silent, non-invasive)..."
  "$CC" "${LIN_CFLAGS[@]}" -DHX_EVDEV_DIR='""' ${LIN_SAN_FLAGS[@]+"${LIN_SAN_FLAGS[@]}"} \
    libs/hex/host/linux/*.c libs/hex/host/asr_shim.c \
    libs/hex/host/linux/tests/test_linux_host.c \
    -lm -ldl -o "$LIN_TEST_DIR/test_linux_host"
  "$LIN_TEST_DIR/test_linux_host"
  "$CC" "${LIN_CFLAGS[@]}" ${LIN_SAN_FLAGS[@]+"${LIN_SAN_FLAGS[@]}"} \
    libs/hex/host/linux/portal_util_linux.c libs/hex/host/linux/portal_linux.c \
    libs/hex/host/linux/kde_linux.c libs/hex/host/linux/wayland_linux.c \
    libs/hex/host/linux/dbus_linux.c libs/hex/host/linux/util_linux.c \
    libs/hex/host/linux/runtime_linux.c \
    libs/hex/host/linux/tests/test_portal_linux.c \
    -lm -ldl -o "$LIN_TEST_DIR/test_portal_linux"
  "$LIN_TEST_DIR/test_portal_linux"
  "$CC" "${LIN_CFLAGS[@]}" ${LIN_SAN_FLAGS[@]+"${LIN_SAN_FLAGS[@]}"} \
    libs/hex/host/linux/updater_linux.c libs/hex/host/linux/dbus_linux.c \
    libs/hex/host/linux/util_linux.c libs/hex/host/linux/runtime_linux.c \
    libs/hex/host/linux/tests/test_updater_linux.c \
    -lm -ldl -o "$LIN_TEST_DIR/test_updater_linux"
  "$LIN_TEST_DIR/test_updater_linux"
  "$CC" "${LIN_CFLAGS[@]}" -DHX_EVDEV_DIR='""' ${LIN_SAN_FLAGS[@]+"${LIN_SAN_FLAGS[@]}"} \
    libs/hex/host/linux/dbus_linux.c libs/hex/host/linux/util_linux.c \
    libs/hex/host/linux/runtime_linux.c libs/hex/host/linux/hotkey_linux.c \
    libs/hex/host/linux/hotkey_x11_linux.c \
    libs/hex/host/linux/tests/test_wake_linux.c \
    -lm -ldl -o "$LIN_TEST_DIR/test_wake_linux"
  "$LIN_TEST_DIR/test_wake_linux"
  echo "test.sh: Linux C11 host tests passed."
  echo "test.sh: building libhex_dsp.so and running C11 ABI test..."
  "$BLOOD" build hex.dsp.c --emit cdylib -o "$ROOT/.build/libhex_dsp.so"
  "$CC" -std=c11 -O2 -Wall -Wextra -Werror -pthread \
    ${LIN_SAN_FLAGS[@]+"${LIN_SAN_FLAGS[@]}"} \
    "$ROOT/libs/hex/dsp/examples/c_test.c" "$ROOT/.build/libhex_dsp.so" \
    -Wl,-rpath,"$ROOT/.build" -lm -o "$LIN_TEST_DIR/hex_dsp_c_test"
  "$LIN_TEST_DIR/hex_dsp_c_test"
elif hex_is_windows; then
  # Prevent a caller-exported _LINK_ (e.g. /DELAYLOAD:vulkan-1.dll) from leaking into C11 test links.
  unset _LINK_ || true
  CC="$(pick_windows_clang)"
  WIN_TEST_DIR="$ROOT/.build/win-host-tests"
  rm -rf "$WIN_TEST_DIR"
  mkdir -p "$WIN_TEST_DIR/cap-scratch" "$WIN_TEST_DIR/uia-scratch"
  WIN_HOST="libs/hex/host/windows"
  WIN_CFLAGS=(
    -std=c11 -O1 -g -fuse-ld=lld
    -DWIN32_LEAN_AND_MEAN -DNOMINMAX -DUNICODE -D_UNICODE -DCOBJMACROS
    -D_CRT_SECURE_NO_WARNINGS -DTRANSCRIBE_STATIC
    -Wall -Wextra -Werror
    -Ilibs/hex/host/windows -Ilibs/hex/host/mac -Ilibs/hex/host/vendor/transcribe/include
  )
  echo "test.sh: compiling and running 13 Windows C11 host test suites (silent, non-invasive)..."
  WIN_FAILED=()
  run_win_suite() {
    local name="$1"
    shift
    if ! "$@"; then
      WIN_FAILED+=("$name")
    fi
  }
  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_runtime_win.c" libs/hex/host/asr_shim.c \
    "$WIN_HOST/runtime_win.c" "$WIN_HOST/runtime_shell_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lversion -ldwmapi -lwtsapi32 -lcomctl32 \
    -o "$WIN_TEST_DIR/test_runtime_win.exe"
  "$WIN_TEST_DIR/test_runtime_win.exe"
  "$WIN_TEST_DIR/test_runtime_win.exe" --vk-disabled

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_updater_win.c" "$WIN_HOST/updater_win.c" \
    "$WIN_HOST/runtime_win.c" "$WIN_HOST/runtime_shell_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lversion -ldwmapi -lwtsapi32 -lcomctl32 \
    -lwinhttp -lwintrust -lcrypt32 -lbcrypt \
    -o "$WIN_TEST_DIR/test_updater_win.exe"
  "$WIN_TEST_DIR/test_updater_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" -DHEX_TEST_WHITEBOX \
    "$WIN_HOST/tests/test_audio_win.c" \
    -luser32 -lole32 -loleaut32 -luuid -lmmdevapi -lavrt -ladvapi32 -lruntimeobject \
    -o "$WIN_TEST_DIR/test_audio_win.exe"
  "$WIN_TEST_DIR/test_audio_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_input_win.c" "$WIN_HOST/hotkey_win.c" "$WIN_HOST/paste_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -luuid -lwindowscodecs -lwtsapi32 \
    -o "$WIN_TEST_DIR/test_input_win.exe"
  "$WIN_TEST_DIR/test_input_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_status_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -lcomctl32 -ldwmapi -lwtsapi32 \
    -o "$WIN_TEST_DIR/test_status_win.exe"
  "$WIN_TEST_DIR/test_status_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_capture_win.c" "$WIN_HOST/capture_win.c" "$WIN_HOST/screen_rec_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -lmfplat -lmfreadwrite -lmfuuid -lruntimeobject \
    -o "$WIN_TEST_DIR/test_capture_win.exe"
  run_win_suite test_capture_win "$WIN_TEST_DIR/test_capture_win.exe" "$(cygpath -w "$WIN_TEST_DIR/cap-scratch")"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_uia_media_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -lmfplat -lmfreadwrite -lmfuuid \
    -o "$WIN_TEST_DIR/test_uia_media_win.exe"
  "$WIN_TEST_DIR/test_uia_media_win.exe" \
    "$(cygpath -w "$ROOT/resources/sounds/classic/start.wav")" \
    "$(cygpath -w "$WIN_TEST_DIR/uia-scratch")"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_overlays_t1_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -o "$WIN_TEST_DIR/test_overlays_t1_win.exe"
  "$WIN_TEST_DIR/test_overlays_t1_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_overlays_t2_win.c" "$WIN_HOST/thumb_stack_win_helpers.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -o "$WIN_TEST_DIR/test_overlays_t2_win.exe"
  "$WIN_TEST_DIR/test_overlays_t2_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_overlays_rec_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -lmf -lmfplat -lmfreadwrite -lmfuuid \
    -o "$WIN_TEST_DIR/test_overlays_rec_win.exe"
  "$WIN_TEST_DIR/test_overlays_rec_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" -DHEX_WIN_OVERLAY_TEST=1 \
    "$WIN_HOST/tests/test_annot_win.c" \
    "$WIN_HOST/annot_media_batch_win.c" "$WIN_HOST/annot_capsule_draw_win.c" \
    "$WIN_HOST/annot_overlay_input_win.c" "$WIN_HOST/annot_overlay_ctrl_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -lmfplat -lmfreadwrite -lmfuuid \
    -o "$WIN_TEST_DIR/test_annot_win.exe"
  "$WIN_TEST_DIR/test_annot_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_shot_editor_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -o "$WIN_TEST_DIR/test_shot_editor_win.exe"
  "$WIN_TEST_DIR/test_shot_editor_win.exe"

  "$CC" "${WIN_CFLAGS[@]}" \
    "$WIN_HOST/tests/test_rec_editor_win.c" \
    -luser32 -lgdi32 -lshell32 -ladvapi32 -lole32 -loleaut32 -luuid -lwindowscodecs -ldwmapi -ld2d1 -ldwrite \
    -lmfplat -lmfreadwrite -lmfuuid \
    -o "$WIN_TEST_DIR/test_rec_editor_win.exe"
  "$WIN_TEST_DIR/test_rec_editor_win.exe"

  rm -rf "$WIN_TEST_DIR/cap-scratch" "$WIN_TEST_DIR/uia-scratch"
  if [ "${#WIN_FAILED[@]}" -gt 0 ]; then
    echo "test.sh: Windows C11 host test suite(s) failed: ${WIN_FAILED[*]}" >&2
    exit 1
  fi
  echo "test.sh: all 13 Windows C11 host test suites passed."
fi

