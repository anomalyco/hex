#!/usr/bin/env bash
# Build isolated Blood Hex Dev.app (or release .app) with persistent code signing.
# Stages the Mach-O binary OUTSIDE .app/Contents/MacOS/ so Blood's .publish.lock never breaks codesign.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
source "$ROOT/scripts/lib.sh"

RELEASE_MODE=0
FAST_MODE=0
CDYLIB_ONLY=0
UNSIGNED="${BLOOD_HEX_UNSIGNED:-0}"
NAME_OVERRIDE=""
ID_OVERRIDE=""
VERSION_OVERRIDE=""
BUILD_NUMBER="1"
ZIP_OUT=""
HOST_OS="$(uname -s)"
ARCH="arm64"
if [ "$HOST_OS" = "Linux" ] && [ "$(uname -m)" = "x86_64" ]; then
  ARCH="x86_64"
elif hex_is_windows; then
  ARCH="x86_64"
fi
# Hardened-runtime Release bundles must seal mic, AppleEvents, calendar, and camera entitlements:
# macOS denies those APIs without them, and a Developer ID app gets no prompt to fix that later.
ENTITLEMENTS="$ROOT/scripts/entitlements-release.plist"

while [ $# -gt 0 ]; do
  case "$1" in
    --release)            RELEASE_MODE=1; shift ;;
    --dev)                RELEASE_MODE=0; shift ;;
    --cdylib)             CDYLIB_ONLY=1; shift ;;
    --fast|--skip-tests)  FAST_MODE=1; shift ;;
    --unsigned)           UNSIGNED=1; shift ;;
    --name)               NAME_OVERRIDE="${2:?--name requires a value}"; shift 2 ;;
    --id)                 ID_OVERRIDE="${2:?--id requires a value}"; shift 2 ;;
    --version)            VERSION_OVERRIDE="${2:?--version requires a value}"; shift 2 ;;
    --build-number)       BUILD_NUMBER="${2:?--build-number requires a value}"; shift 2 ;;
    --zip)                ZIP_OUT="${2:?--zip requires a value}"; shift 2 ;;
    --arch)               ARCH="${2:?--arch requires arm64 or x86_64}"; shift 2 ;;
    *)
      echo "usage: scripts/build.sh [--dev|--release|--cdylib] [--arch arm64|x86_64] [--fast|--skip-tests] [--unsigned] [--name NAME] [--id BUNDLE_ID] [--version VER] [--build-number N] [--zip PATH]" >&2
      exit 2
      ;;
  esac
done

case "$ARCH" in
  arm64|x86_64) ;;
  *)
    echo "build.sh: unsupported --arch '$ARCH' (expected arm64 or x86_64)" >&2
    exit 2
    ;;
esac

TARGET_ARGS=()
if [ "$HOST_OS" = "Darwin" ] && [ "$ARCH" = "x86_64" ]; then
  TARGET_ARGS=(--target x86_64-apple-darwin)
fi

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

# Verifies libs/hex_host/vendor/transcribe/.sha256 so an unstamped or stale transcribe.cpp
# sidecar is rejected. Accepts either the pinned install-toolchain.sh archive digest
# (macos-arm64, windows-x86_64) or a verified `local:<target>:<commit>:<libtranscribe-sha256>`
# stamp from build-transcribe.sh --install.
check_transcribe_stamp() {
  local target="$1"
  local vendor_dir="$ROOT/libs/hex_host/vendor/transcribe"
  local stamp_file="$vendor_dir/.sha256"
  local tc_lib="libtranscribe.a"
  local hint="./scripts/build-transcribe.sh $target --install"
  if [ "$target" = "macos-arm64" ]; then
    hint="bash scripts/install-toolchain.sh (or ./scripts/build-transcribe.sh macos-arm64 --install)"
  elif [ "$target" = "windows-x86_64" ]; then
    tc_lib="transcribe.lib"
    hint="bash scripts/install-toolchain.sh (or ./scripts/build-transcribe.sh windows-x86_64 --vulkan --install)"
  fi
  if [ -L "$vendor_dir" ]; then
    echo "build.sh: $vendor_dir must not be a symlink; run: $hint" >&2
    exit 1
  fi
  if [ ! -f "$stamp_file" ] || [ -L "$stamp_file" ]; then
    echo "build.sh: missing .sha256 stamp in $vendor_dir (refusing unstamped/stale transcribe.cpp); run: $hint" >&2
    exit 1
  fi
  local stamp
  stamp="$(tr -d '[:space:]' < "$stamp_file")"
  case "$stamp" in
    local:*)
      local _tag s_target s_commit s_sha actual_sha
      IFS=':' read -r _tag s_target s_commit s_sha <<< "$stamp"
      if [ "$s_target" != "$target" ] || [ -z "$s_commit" ] || [ -z "$s_sha" ]; then
        echo "build.sh: invalid local transcribe stamp '$stamp' for target $target; run: $hint" >&2
        exit 1
      fi
      actual_sha="$(sha256_file "$vendor_dir/lib/$tc_lib")"
      if [ "$actual_sha" != "$s_sha" ]; then
        echo "build.sh: local transcribe stamp mismatch for $tc_lib (expected $s_sha, got $actual_sha); run: $hint" >&2
        exit 1
      fi
      ;;
    *)
      local pin_flag=""
      if [ "$target" = "macos-arm64" ]; then
        pin_flag="--print-transcribe-pin"
      elif [ "$target" = "windows-x86_64" ]; then
        pin_flag="--print-transcribe-win-pin"
      else
        echo "build.sh: unexpected transcribe stamp '$stamp' for $target; run: $hint" >&2
        exit 1
      fi
      local pinned_sha
      pinned_sha="$(bash "$ROOT/scripts/install-toolchain.sh" "$pin_flag" | awk '{print $2}' | tr -d '\r')"
      if [ -z "$pinned_sha" ] || [ "$stamp" != "$pinned_sha" ]; then
        echo "build.sh: stale transcribe.cpp stamp in $vendor_dir (got '${stamp:-empty}', expected '${pinned_sha:-unknown}'); run: $hint" >&2
        exit 1
      fi
      if [ "$target" = "macos-arm64" ]; then
        local mtl
        for mtl in default.metallib ggml-tensor.metallib; do
          if [ ! -f "$vendor_dir/metallib/$mtl" ]; then
            echo "build.sh: missing $vendor_dir/metallib/$mtl; run: $hint" >&2
            exit 1
          fi
        done
      fi
      ;;
  esac
}

check_macos_transcribe_arch() {
  local want="$1"
  local lib_dir="$ROOT/libs/hex_host/vendor/transcribe/lib"
  local hint="./scripts/build-transcribe.sh macos-$want --install"
  if [ "$want" = "arm64" ]; then
    hint="bash scripts/install-toolchain.sh (or ./scripts/build-transcribe.sh macos-arm64 --install)"
  fi
  local lib archs
  for lib in libtranscribe.a libggml.a libggml-base.a libggml-cpu.a libggml-metal.a; do
    if [ ! -f "$lib_dir/$lib" ]; then
      echo "build.sh: missing $lib_dir/$lib for macOS $want; run: $hint" >&2
      exit 1
    fi
    archs="$(lipo -archs "$lib_dir/$lib" 2>/dev/null || true)"
    case " $archs " in
      *" $want "*) ;;
      *)
        echo "build.sh: $lib_dir/$lib has arch(s) '${archs:-unknown}', missing '$want'." >&2
        echo "build.sh: run: $hint" >&2
        exit 1
        ;;
    esac
  done
  check_transcribe_stamp "macos-$want"
}

check_linux_transcribe() {
  local lib_dir="$ROOT/libs/hex_host/vendor/transcribe/lib"
  local lib
  for lib in libtranscribe.a libggml.a libggml-base.a libggml-cpu.a; do
    if [ ! -f "$lib_dir/$lib" ]; then
      echo "build.sh: missing $lib_dir/$lib for Linux; build and install it with: ./scripts/build-transcribe.sh linux-$ARCH --install" >&2
      exit 1
    fi
  done
  check_transcribe_stamp "linux-$ARCH"
}

check_windows_transcribe() {
  local lib_dir="$ROOT/libs/hex_host/vendor/transcribe/lib"
  local hint="bash scripts/install-toolchain.sh (or ./scripts/build-transcribe.sh windows-$ARCH --vulkan --install)"
  local lib
  for lib in transcribe.lib ggml.lib ggml-base.lib ggml-cpu.lib; do
    if [ ! -f "$lib_dir/$lib" ]; then
      echo "build.sh: missing $lib_dir/$lib for Windows; run: $hint" >&2
      exit 1
    fi
  done
  for lib in ggml-vulkan.lib vulkan-1.lib; do
    if [ ! -f "$lib_dir/$lib" ]; then
      echo "build.sh: missing $lib_dir/$lib for Windows (CPU-only transcribe.cpp bundle detected)." >&2
      echo "build.sh: libs/hex_host/package.blood links the Vulkan + CPU bundle and delay-loads vulkan-1.dll so one binary also runs on CPU-only PCs." >&2
      echo "build.sh: install or rebuild with: $hint" >&2
      exit 1
    fi
  done
  check_transcribe_stamp "windows-$ARCH"
}

find_windows_sdk_include() {
  local pf86 sdk_root sdk_ver inc_root cand latest=""
  pf86="$(printenv 'ProgramFiles(x86)' 2>/dev/null || printf 'C:/Program Files (x86)')"
  sdk_root="${WindowsSdkDir:-$pf86/Windows Kits/10}"
  sdk_root="$(cygpath -u "$sdk_root")"
  sdk_root="${sdk_root%/}"
  inc_root="$sdk_root/Include"
  if [ -n "${WindowsSDKVersion:-}" ]; then
    sdk_ver="${WindowsSDKVersion%\\}"
    sdk_ver="${sdk_ver%/}"
    if [ -f "$inc_root/$sdk_ver/um/winver.h" ] && [ -d "$inc_root/$sdk_ver/shared" ]; then
      printf '%s\n' "$inc_root/$sdk_ver"
      return 0
    fi
  fi
  if [ -d "$inc_root" ]; then
    while IFS= read -r cand; do
      if [ -f "$cand/um/winver.h" ] && [ -d "$cand/shared" ]; then
        latest="$cand"
      fi
    done < <(find "$inc_root" -mindepth 1 -maxdepth 1 -type d | sort -V)
  fi
  if [ -n "$latest" ]; then
    printf '%s\n' "$latest"
    return 0
  fi
  return 1
}

find_windows_vc_redist_dir() {
  local pf86 pf vswhere vs_dir redist_root cand latest=""
  if [ -n "${VCToolsRedistDir:-}" ]; then
    cand="$(cygpath -u "$VCToolsRedistDir")"
    cand="${cand%/}/x64/Microsoft.VC143.CRT"
    if [ -f "$cand/vcruntime140.dll" ]; then
      printf '%s\n' "$cand"
      return 0
    fi
  fi
  local roots=()
  pf86="$(printenv 'ProgramFiles(x86)' 2>/dev/null || printf 'C:/Program Files (x86)')"
  pf="$(printenv 'ProgramFiles' 2>/dev/null || printf 'C:/Program Files')"
  vswhere="$(cygpath -u "$pf86")/Microsoft Visual Studio/Installer/vswhere.exe"
  if [ -x "$vswhere" ]; then
    vs_dir="$("$vswhere" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>/dev/null | tr -d '\r' || true)"
    if [ -n "$vs_dir" ]; then
      roots+=("$(cygpath -u "$vs_dir")/VC/Redist/MSVC")
    fi
  fi
  local base
  for base in "$(cygpath -u "$pf")" "$(cygpath -u "$pf86")"; do
    for cand in "$base"/Microsoft\ Visual\ Studio/*/*/VC/Redist/MSVC; do
      [ -d "$cand" ] && roots+=("$cand")
    done
  done
  for redist_root in ${roots[@]+"${roots[@]}"}; do
    [ -d "$redist_root" ] || continue
    latest=""
    while IFS= read -r cand; do
      if [ -f "$cand/x64/Microsoft.VC143.CRT/vcruntime140.dll" ]; then
        latest="$cand/x64/Microsoft.VC143.CRT"
      fi
    done < <(find "$redist_root" -mindepth 1 -maxdepth 1 -type d | sort -V)
    if [ -n "$latest" ]; then
      printf '%s\n' "$latest"
      return 0
    fi
  done
  return 1
}

pack_windows_zip() {
  local out_zip="$1" base_dir="$2" entry_name="$3"
  local win_tar=""
  # Git Bash ships GNU tar (no .zip support); prefer built-in Windows bsdtar.
  if command -v cygpath >/dev/null 2>&1; then
    out_zip="$(cygpath -u "$out_zip")"
    win_tar="$(cygpath -u "${WINDIR:-${SYSTEMROOT:-${SystemRoot:-C:/Windows}}}")/System32/tar.exe"
  fi
  mkdir -p "$(dirname "$out_zip")"
  rm -f "$out_zip"
  if [ -n "$win_tar" ] && [ -x "$win_tar" ]; then
    "$win_tar" -a -cf "$(cygpath -w "$out_zip")" -C "$(cygpath -w "$base_dir")" "$entry_name"
  elif command -v bsdtar >/dev/null 2>&1; then
    bsdtar -a -cf "$out_zip" -C "$base_dir" "$entry_name"
  else
    echo "build.sh: Windows System32/tar.exe or bsdtar is required for --zip" >&2
    exit 1
  fi
}

if hex_is_windows; then
  if [ "$ARCH" != "x86_64" ]; then
    echo "build.sh: Windows builds only support --arch x86_64 (got '$ARCH')" >&2
    exit 2
  fi
  # Avoid Blood 0.0.23's corecrt.h/wincrypt.h C-probe cache poisoning on Windows.
  export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1700000000}"
fi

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
    echo "build.sh: warning — clang $(clang -dumpversion 2>/dev/null || echo unknown) is older than 19; pkg/ui/linux wgpu shaders require Clang 19+ for C23 #embed (set BLOOD_HEX_NO_WGPU=1 for a headless-test-only build)." >&2
    command -v clang
    return 0
  fi
  echo "build.sh: clang 19+ is required to build on Linux" >&2
  return 1
}

WGPU_CC_INJECTED=0
WGPU_STAGED_SO=""
setup_linux_wgpu_cc() {
  if [ -n "${BLOOD_CC:-}" ]; then
    return 0
  fi
  local wgpu_ver="" wgpu_prefix="" use_wgpu=0 has_ggml_vulkan=0
  local real_cc wrapper tmp_wrapper q_cc q_prefix
  if [ "${BLOOD_HEX_NO_WGPU:-0}" != "1" ]; then
    wgpu_ver="$(bash "$ROOT/scripts/install-toolchain.sh" --print-wgpu-version)"
    wgpu_prefix="$ROOT/.toolchain/wgpu-native-${wgpu_ver}"
    if [ -d "$wgpu_prefix/include/webgpu" ]; then
      use_wgpu=1
    fi
  fi
  if [ -f "$ROOT/libs/hex_host/vendor/transcribe/lib/libggml-vulkan.a" ]; then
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
  wrapper="$ROOT/.build/wgpu-cc"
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
    WGPU_STAGED_SO="$wgpu_prefix/lib/libwgpu_native.so"
  fi
  export BLOOD_CC="$wrapper"
  WGPU_CC_INJECTED=1
  if [ "$use_wgpu" -eq 1 ] && [ "$has_ggml_vulkan" -eq 1 ]; then
    echo "build.sh: using wgpu-native $wgpu_ver + ggml-vulkan via $wrapper ($real_cc)"
  elif [ "$use_wgpu" -eq 1 ]; then
    echo "build.sh: using wgpu-native $wgpu_ver via $wrapper ($real_cc)"
  else
    echo "build.sh: linking ggml-vulkan via $wrapper ($real_cc)"
  fi
}

DB="${BLOOD_DB:-${B2_DB:-$ROOT/.blood/store}}"
BRANCH="${BLOOD_BRANCH:-main}"
[ -x "$BLOOD" ] || { echo "build.sh: run ./scripts/bootstrap.sh first" >&2; exit 1; }

if [ "$FAST_MODE" != "1" ]; then
  "$ROOT/scripts/test.sh"
fi

mkdir -p "$ROOT/.build"
STAGED_BIN="$ROOT/.build/blood-hex"
if hex_is_windows; then
  mkdir -p "$ROOT/.build/stage"
  STAGED_BIN="$ROOT/.build/stage/blood-hex.exe"
fi

# Blood 0.0.23 auto-syncs disk edits on check/test/build; only load when the store is absent.
# In --fast mode, --stage-only skips eager whole-workspace checking (tests/unused pkgs) and lets
# the subsequent build check only what hex_cmd.main / hex_dsp.c reach.
if [ ! -d "$DB" ]; then
  if [ "$FAST_MODE" = "1" ]; then
    "$BLOOD" --db "$DB" --store-branch "$BRANCH" load --stage-only "$ROOT"
  else
    "$BLOOD" --db "$DB" --store-branch "$BRANCH" load "$ROOT"
  fi
fi

# Blood 0.0.23 stores C/ObjC objects content-addressed in $DB/k2-objects/ (keyed by compiler,
# target, flags, source bytes, and .o.d headers, verified via .o.rcpt), so no manual rm is needed.

if [ "$CDYLIB_ONLY" = "1" ]; then
  if hex_is_windows; then
    unset _LINK_ || true
    DSP_OUT="$ROOT/.build/hex_dsp.dll"
  else
    DSP_EXT="dylib"
    [ "$HOST_OS" = "Linux" ] && DSP_EXT="so"
    DSP_OUT="$ROOT/.build/libhex_dsp.$DSP_EXT"
  fi
  T0="$(hex_now_ms)"
  # Blood 0.0.23 --emit cdylib stamps @rpath/<name> and ad-hoc signs the Mach-O dylib directly.
  "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_dsp.c --emit cdylib ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -o "$DSP_OUT"
  T1="$(hex_now_ms)"
  echo "build.sh: compiled $DSP_OUT in $((T1 - T0)) ms ($(du -h "$DSP_OUT" | awk '{print $1}'))"
  exit 0
fi

ACTOOL_PID=""
ACTOOL_LOG=""
ICON_STAGE=""
if [ "$HOST_OS" = "Darwin" ]; then
  check_macos_transcribe_arch "$ARCH"
  # Compile the asset catalog in parallel with blood build hex_cmd.main (independent of .blood/store).
  # Keep hex_dsp.c sequential after hex_cmd.main: Blood's store rejects concurrent build owners.
  if [ -d "$ROOT/resources/AppIcon.icon" ] && xcrun --find actool >/dev/null 2>&1; then
    ICON_STAGE="$ROOT/.build/app-icon"
    ACTOOL_LOG="$ROOT/.build/app-icon.log"
    rm -rf "$ICON_STAGE" "$ACTOOL_LOG"
    mkdir -p "$ICON_STAGE"
    xcrun actool "$ROOT/resources/AppIcon.icon" \
      --compile "$ICON_STAGE" \
      --platform macosx \
      --minimum-deployment-target 15.0 \
      --app-icon AppIcon \
      --standalone-icon-behavior default \
      --optimization space \
      --output-partial-info-plist "$ICON_STAGE/Info.plist" \
      --output-format human-readable-text \
      --warnings >"$ACTOOL_LOG" 2>&1 &
    ACTOOL_PID=$!
    trap 'if [ -n "${ACTOOL_PID:-}" ]; then kill "$ACTOOL_PID" 2>/dev/null || true; wait "$ACTOOL_PID" 2>/dev/null || true; fi' EXIT
  fi
elif [ "$HOST_OS" = "Linux" ]; then
  check_linux_transcribe
  setup_linux_wgpu_cc
elif hex_is_windows; then
  check_windows_transcribe
fi

T0="$(hex_now_ms)"
if hex_is_windows; then
  # Blood 0.0.23 does not yet allowlist -Wl,/DELAYLOAD: in package.blood ld_flags.
  # Scope _LINK_ strictly to blood-hex.exe so hex_dsp.dll and helper tools do not warn.
  (
    export _LINK_="/DELAYLOAD:vulkan-1.dll"
    export MSYS2_ENV_CONV_EXCL="${MSYS2_ENV_CONV_EXCL:+$MSYS2_ENV_CONV_EXCL;}_LINK_"
    "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_cmd.main ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -o "$STAGED_BIN"
  )
else
  "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_cmd.main ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -o "$STAGED_BIN"
fi
T1="$(hex_now_ms)"
echo "build.sh: compiled $STAGED_BIN in $((T1 - T0)) ms ($(du -h "$STAGED_BIN" | awk '{print $1}'))"

if [ "$HOST_OS" = "Linux" ]; then
  if [ -n "$WGPU_STAGED_SO" ] && [ -f "$WGPU_STAGED_SO" ]; then
    cp -f "$WGPU_STAGED_SO" "$ROOT/.build/libwgpu_native.so"
  fi
  # Keep libhex_dsp.so free of the app-only wgpu-native RUNPATH when we injected BLOOD_CC.
  if [ "$WGPU_CC_INJECTED" = "1" ]; then
    unset BLOOD_CC
  fi
  DSP_OUT="$ROOT/.build/libhex_dsp.so"
  "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_dsp.c --emit cdylib -o "$DSP_OUT"
  LIN_RES="$ROOT/.build/resources"
  rm -rf "$LIN_RES"
  mkdir -p "$LIN_RES/shaders"
  cp -R "$ROOT/resources/icons" "$LIN_RES/icons"
  rm -f "$LIN_RES/icons/onboarding/guide.hlsl" "$LIN_RES/icons/onboarding/guide.metal" \
    "$LIN_RES/icons/menubar-idle@2x.png" "$LIN_RES/icons/menubar-recording@2x.png"
  if [ -d "$ROOT/resources/sounds" ]; then
    cp -R "$ROOT/resources/sounds" "$LIN_RES/sounds"
  fi
  cp -f "$ROOT/pkg/ui/linux/shaders.wgsl.inc" "$LIN_RES/shaders/shaders.wgsl.inc"
  cp -f "$ROOT/shaders/hex_hud.wgsl" "$ROOT/shaders/keycap.wgsl" "$ROOT/shaders/app_icon.wgsl" "$LIN_RES/shaders/"
  cp -f "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$LIN_RES/"
  if [ -n "$VERSION_OVERRIDE" ]; then
    printf '%s\n' "$VERSION_OVERRIDE" > "$LIN_RES/VERSION"
  fi
  find "$LIN_RES" -type d -exec chmod 0755 {} +
  find "$LIN_RES" -type f -exec chmod 0644 {} +
  echo "build.sh: staged Linux binary $STAGED_BIN, $DSP_OUT, and $LIN_RES"
  exit 0
fi

SHORT_VER="$(sed -nE 's/^(pub |priv )?const HEX_VERSION: str = "([0-9]+\.[0-9]+\.[0-9]+).*/\2/p' "$ROOT/src/main.blood" | head -n 1)"
SHORT_VER="${VERSION_OVERRIDE:-${SHORT_VER:-0.1.0}}"

if [ "$RELEASE_MODE" = "1" ]; then
  APP_NAME="${NAME_OVERRIDE:-Blood Hex}"
  BUNDLE_ID="${ID_OVERRIDE:-com.kitlangton.blood-hex}"
else
  APP_NAME="${NAME_OVERRIDE:-Blood Hex Dev}"
  BUNDLE_ID="${ID_OVERRIDE:-com.kitlangton.blood-hex.dev}"
fi
# A CI or remote-signing unsigned build must not overwrite a local signed bundle.
OUT_DIR="$ROOT/.build"
if [ "$UNSIGNED" = "1" ]; then OUT_DIR="$ROOT/.build/unsigned"; fi

if hex_is_windows; then
  unset _LINK_ || true
  DSP_OUT="$ROOT/.build/hex_dsp.dll"
  T0_DSP="$(hex_now_ms)"
  "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_dsp.c --emit cdylib -o "$DSP_OUT"
  T1_DSP="$(hex_now_ms)"
  echo "build.sh: compiled $DSP_OUT in $((T1_DSP - T0_DSP)) ms ($(du -h "$DSP_OUT" | awk '{print $1}'))"

  CC="${BLOOD_CC:-clang}"
  case "$CC" in
    [A-Za-z]:*|*\\*) CC="$(cygpath -u "$CC")" ;;
  esac
  CC_RESOLVED="$(command -v "$CC" 2>/dev/null || true)"
  if [ -z "$CC_RESOLVED" ] && [ -x "$CC" ]; then
    CC_RESOLVED="$CC"
  fi
  if [ -z "$CC_RESOLVED" ]; then
    echo "build.sh: clang not found ($CC); put LLVM clang on PATH or set BLOOD_CC." >&2
    exit 1
  fi
  CC_DIR="$(cd "$(dirname "$CC_RESOLVED")" && pwd)"

  WIN_TOOL_CFLAGS=(
    -std=c11 -O2
    -DWIN32_LEAN_AND_MEAN -DNOMINMAX -DUNICODE -D_UNICODE -D_CRT_SECURE_NO_WARNINGS
    -Wall -Wextra -Werror -fuse-ld=lld -fms-runtime-lib=static
  )
  STAMP_BIN="$ROOT/.build/stamp_res.exe"
  SHIM_BIN="$ROOT/.build/stage/blood-hex.com"
  "$CC_RESOLVED" "${WIN_TOOL_CFLAGS[@]}" "$ROOT/tools/win/stamp_res.c" -o "$STAMP_BIN"
  "$CC_RESOLVED" "${WIN_TOOL_CFLAGS[@]}" "$ROOT/tools/win/cli_shim.c" -o "$SHIM_BIN"

  SDK_INC="$(find_windows_sdk_include || true)"
  if [ -z "$SDK_INC" ]; then
    echo "build.sh: Windows SDK Include directory (um/winver.h + shared) not found; set WindowsSdkDir." >&2
    exit 1
  fi
  SDK_VER="$(basename "$SDK_INC")"
  SDK_ROOT="$(cd "$SDK_INC/../.." && pwd)"

  RC_BIN=""
  if [ -x "$CC_DIR/llvm-rc.exe" ]; then
    RC_BIN="$CC_DIR/llvm-rc.exe"
  elif command -v llvm-rc >/dev/null 2>&1; then
    RC_BIN="$(command -v llvm-rc)"
  elif command -v rc.exe >/dev/null 2>&1; then
    RC_BIN="$(command -v rc.exe)"
  elif [ -x "$SDK_ROOT/bin/$SDK_VER/x64/rc.exe" ]; then
    RC_BIN="$SDK_ROOT/bin/$SDK_VER/x64/rc.exe"
  fi
  if [ -z "$RC_BIN" ]; then
    echo "build.sh: neither llvm-rc nor Windows SDK rc.exe was found." >&2
    exit 1
  fi

  VER_CORE="${SHORT_VER%%-*}"
  VER_CORE="${VER_CORE%%+*}"
  VER_MAJOR="0"; VER_MINOR="1"; VER_PATCH="0"
  IFS='.' read -r VER_MAJOR VER_MINOR VER_PATCH _ <<< "$VER_CORE"
  case "${VER_MAJOR:-}" in ''|*[!0-9]*) VER_MAJOR="0" ;; esac
  case "${VER_MINOR:-}" in ''|*[!0-9]*) VER_MINOR="0" ;; esac
  case "${VER_PATCH:-}" in ''|*[!0-9]*) VER_PATCH="0" ;; esac
  VER_BUILD="$BUILD_NUMBER"
  case "${VER_BUILD:-}" in ''|*[!0-9]*) VER_BUILD="1" ;; esac
  VER_MAJOR="$((10#$VER_MAJOR))"
  VER_MINOR="$((10#$VER_MINOR))"
  VER_PATCH="$((10#$VER_PATCH))"
  VER_BUILD="$((10#$VER_BUILD))"
  for vpart in "$VER_MAJOR" "$VER_MINOR" "$VER_PATCH" "$VER_BUILD"; do
    if [ "$vpart" -gt 65535 ]; then
      echo "build.sh: Windows FILEVERSION component '$vpart' exceeds 65535" >&2
      exit 2
    fi
  done
  RC_VER_STR="${SHORT_VER//\\/\\\\}"; RC_VER_STR="${RC_VER_STR//\"/\\\"}"
  RC_PROD_NAME="${APP_NAME//\\/\\\\}"; RC_PROD_NAME="${RC_PROD_NAME//\"/\\\"}"
  RES_OUT="$ROOT/.build/blood_hex.res"
  rm -f "$RES_OUT"
  PATH="$CC_DIR:$PATH" MSYS2_ARG_CONV_EXCL='*' "$RC_BIN" /nologo \
    /I "$(cygpath -m "$ROOT/resources/windows")" \
    /I "$(cygpath -m "$SDK_INC/um")" \
    /I "$(cygpath -m "$SDK_INC/shared")" \
    /D "HEX_VER_MAJOR=$VER_MAJOR" \
    /D "HEX_VER_MINOR=$VER_MINOR" \
    /D "HEX_VER_PATCH=$VER_PATCH" \
    /D "HEX_VER_BUILD=$VER_BUILD" \
    /D "HEX_VER_STR=\"$RC_VER_STR\"" \
    /D "HEX_PRODUCT_NAME=\"$RC_PROD_NAME\"" \
    /D "HEX_ORIGINAL_FILENAME=\"blood-hex.exe\"" \
    /FO "$(cygpath -m "$RES_OUT")" \
    "$(cygpath -m "$ROOT/resources/windows/blood_hex.rc")"

  if [ "$RELEASE_MODE" = "1" ]; then
    STAGE_NAME="blood-hex-windows-$ARCH"
  else
    STAGE_NAME="blood-hex-dev-windows-$ARCH"
  fi
  STAGE_DIR="$OUT_DIR/$STAGE_NAME"
  rm -rf "$STAGE_DIR"
  mkdir -p "$STAGE_DIR/resources/windows" "$STAGE_DIR/resources/shaders"

  cp -f "$STAGED_BIN" "$STAGE_DIR/blood-hex.exe"
  "$STAMP_BIN" --verify "$(cygpath -w "$STAGE_DIR/blood-hex.exe")" "$(cygpath -w "$RES_OUT")"
  cp -f "$SHIM_BIN" "$STAGE_DIR/blood-hex.com"
  cp -f "$DSP_OUT" "$STAGE_DIR/hex_dsp.dll"
  cp -R "$ROOT/resources/icons" "$STAGE_DIR/resources/icons"
  rm -f "$STAGE_DIR/resources/icons/onboarding/guide.metal" "$STAGE_DIR/resources/icons/onboarding/guide.wgsl" \
    "$STAGE_DIR/resources/icons/menubar-idle@2x.png" "$STAGE_DIR/resources/icons/menubar-recording@2x.png"
  if [ -d "$ROOT/resources/sounds" ]; then
    cp -R "$ROOT/resources/sounds" "$STAGE_DIR/resources/sounds"
  fi
  cp -f "$ROOT/resources/windows/"*.ico "$STAGE_DIR/resources/windows/"
  cp -f "$ROOT/pkg/ui/win/shaders.hlsl" "$STAGE_DIR/resources/shaders/shaders.hlsl"
  cp -f "$ROOT/shaders/hex_hud.hlsl" "$ROOT/shaders/keycap.hlsl" "$ROOT/shaders/app_icon.hlsl" "$STAGE_DIR/resources/shaders/"
  cp -f "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE_DIR/resources/"

  if [ "$RELEASE_MODE" = "1" ]; then
    REDIST_DIR="$(find_windows_vc_redist_dir || true)"
    if [ -n "$REDIST_DIR" ]; then
      COPIED_CRT=()
      for dll in vcruntime140.dll vcruntime140_1.dll msvcp140.dll; do
        if [ -f "$REDIST_DIR/$dll" ]; then
          cp -f "$REDIST_DIR/$dll" "$STAGE_DIR/$dll"
          COPIED_CRT+=("$dll")
        fi
      done
      echo "build.sh: bundled app-local MSVC CRT (${COPIED_CRT[*]}) from $REDIST_DIR"
    else
      echo "build.sh: note: MSVC VC143 CRT redist not found; target PCs need the Microsoft Visual C++ 2015-2022 x64 Redistributable." >&2
    fi
  fi

  echo "build.sh: staged Windows directory $STAGE_DIR ($APP_NAME $SHORT_VER+$VER_BUILD)"
  if [ -n "$ZIP_OUT" ]; then
    pack_windows_zip "$ZIP_OUT" "$OUT_DIR" "$STAGE_NAME"
    echo "build.sh: packed $ZIP_OUT ($(du -h "$ZIP_OUT" | awk '{print $1}'))"
  fi
  exit 0
fi

APP_DIR="$OUT_DIR/${APP_NAME}.app"

rm -rf "$APP_DIR"
DSP_OUT="$ROOT/.build/libhex_dsp.dylib"
if [ "$HOST_OS" = "Darwin" ]; then
  T0_DSP="$(hex_now_ms)"
  "$BLOOD" --db "$DB" --store-branch "$BRANCH" build hex_dsp.c --emit cdylib ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -o "$DSP_OUT"
  T1_DSP="$(hex_now_ms)"
  echo "build.sh: compiled $DSP_OUT in $((T1_DSP - T0_DSP)) ms ($(du -h "$DSP_OUT" | awk '{print $1}'))"
fi

mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$APP_DIR/Contents/Frameworks"
cp "$ROOT/shaders/hex_hud.metal" "$ROOT/shaders/keycap.metal" "$ROOT/shaders/app_icon.metal" "$ROOT/pkg/ui/mac/"{ui_types,shaders}.metal.inc "$APP_DIR/Contents/Resources/"
if [ -d "$ROOT/libs/hex_host/vendor/transcribe/metallib" ]; then
  for mtl in "$ROOT/libs/hex_host/vendor/transcribe/metallib/"*.metallib; do
    [ -f "$mtl" ] || continue
    cp -f "$mtl" "$APP_DIR/Contents/Resources/"
  done
fi
cp -f "$STAGED_BIN" "$APP_DIR/Contents/MacOS/blood-hex"
ICON_FILE="BloodHex.icns"
ICON_NAME_XML=""
if [ -n "$ACTOOL_PID" ]; then
  if ! wait "$ACTOOL_PID"; then
    ACTOOL_PID=""
    echo "build.sh: actool failed:" >&2
    cat "$ACTOOL_LOG" >&2 || true
    exit 1
  fi
  ACTOOL_PID=""
  rm -f "$ACTOOL_LOG"
  cp -f "$ICON_STAGE/AppIcon.icns" "$ICON_STAGE/Assets.car" "$APP_DIR/Contents/Resources/"
  ICON_FILE="AppIcon"
  ICON_NAME_XML=$'\n  <key>CFBundleIconName</key><string>AppIcon</string>'
else
  cp -f "$ROOT/resources/BloodHex.icns" "$APP_DIR/Contents/Resources/BloodHex.icns"
fi
cp -R "$ROOT/resources/icons" "$APP_DIR/Contents/Resources/icons"
rm -f "$APP_DIR/Contents/Resources/icons/onboarding/guide.hlsl" "$APP_DIR/Contents/Resources/icons/onboarding/guide.wgsl"
chmod +x "$APP_DIR/Contents/MacOS/blood-hex"
# Keep Contents/MacOS/hex for existing CLI symlinks and MCP configs replacing Rust Hex.
ln -sfn blood-hex "$APP_DIR/Contents/MacOS/hex"
if [ -f "$DSP_OUT" ]; then
  cp -f "$DSP_OUT" "$APP_DIR/Contents/Frameworks/libhex_dsp.dylib"
fi
if [ -d "$ROOT/resources/sounds" ]; then
  cp -R "$ROOT/resources/sounds" "$APP_DIR/Contents/Resources/sounds"
fi
cp -f "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$APP_DIR/Contents/Resources/"

cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleExecutable</key><string>blood-hex</string>
  <key>CFBundleIconFile</key><string>${ICON_FILE}</string>${ICON_NAME_XML}
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${SHORT_VER}</string>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>${APP_NAME} uses your microphone to dictate text and to record your side of meetings. Audio stays on this Mac.</string>
  <key>NSAudioCaptureUsageDescription</key><string>${APP_NAME} records the other side of meetings and can filter system sound while you dictate. Audio stays on this Mac.</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>${APP_NAME} transcribes speech locally using Parakeet on Apple Metal.</string>
  <key>NSAppleEventsUsageDescription</key><string>${APP_NAME} pastes completed dictations into your active application, pauses and resumes media players (Music, Spotify, VLC) while dictating, and optionally checks browser call tabs when automation is granted.</string>
  <key>NSAccessibilityUsageDescription</key><string>${APP_NAME} uses Accessibility to paste dictation and identify active browser calls.</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>${APP_NAME} optionally reads upcoming calendar events to name recorded meetings and show reminders.</string>
  <key>NSCalendarsUsageDescription</key><string>${APP_NAME} optionally reads upcoming calendar events to name recorded meetings and show reminders.</string>
  <key>NSCameraUsageDescription</key><string>${APP_NAME} optionally displays your camera overlay while recording your screen.</string>
  <key>NSScreenCaptureUsageDescription</key><string>${APP_NAME} captures screenshots, screen text via Vision OCR, and screen recordings when you trigger capture.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP_DIR/Contents/Info.plist" >/dev/null

if [ "$UNSIGNED" != "1" ]; then
  SIGN_ID="${BLOOD_HEX_CODESIGN_ID:-${BLOOD_HEX_SIGN_IDENTITY:-${CODESIGN_IDENTITY:-}}}"
  if [ -z "$SIGN_ID" ]; then
    IDENTITIES="$(security find-identity -v -p codesigning 2>/dev/null || true)"
    for cand in \
      "Blood Hex Local Dev" \
      "Developer ID Application:"; do
      if grep -Fq "$cand" <<< "$IDENTITIES"; then
        SIGN_ID="$(printf '%s\n' "$IDENTITIES" | grep -F "$cand" | head -n 1 | sed -n 's/.*"\(.*\)".*/\1/p')"
        break
      fi
    done
  fi
  if [ -z "$SIGN_ID" ]; then
    echo "build.sh: refusing ad-hoc sign (TCC grants would re-prompt). Set BLOOD_HEX_CODESIGN_ID (or create a \"Blood Hex Local Dev\" certificate), or pass --unsigned only for non-launched CI artifacts." >&2
    exit 1
  fi
  if [ "$RELEASE_MODE" = "1" ]; then
    if [ ! -f "$ENTITLEMENTS" ]; then
      echo "build.sh: missing $ENTITLEMENTS" >&2
      exit 1
    fi
    # Notarization checks the DSP library's timestamp independently of the app.
    codesign --force --options runtime --timestamp --sign "$SIGN_ID" "$APP_DIR/Contents/Frameworks/libhex_dsp.dylib"
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" --sign "$SIGN_ID" --identifier "$BUNDLE_ID" "$APP_DIR"
    codesign --verify --deep --strict --verbose=1 "$APP_DIR" 2>&1 | sed 's/^/build.sh: /'
    verify_entitlements "$APP_DIR"
    echo "build.sh: verified entitlements on $APP_DIR (audio-input + apple-events + calendars + camera)"
  else
    codesign --force --deep --timestamp=none --sign "$SIGN_ID" --identifier "$BUNDLE_ID" "$APP_DIR"
    codesign --verify --deep --strict --verbose=1 "$APP_DIR" 2>&1 | sed 's/^/build.sh: /'
  fi
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP_DIR" || true
  echo "build.sh: signed $APP_DIR ($BUNDLE_ID) with $SIGN_ID"
else
  echo "build.sh: staged unsigned $APP_DIR ($BUNDLE_ID)"
fi

if [ -n "$ZIP_OUT" ]; then
  mkdir -p "$(dirname "$ZIP_OUT")"
  rm -f "$ZIP_OUT"
  /usr/bin/ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_OUT"
  echo "build.sh: packed $ZIP_OUT"
fi