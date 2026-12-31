#!/usr/bin/env bash
# Build pinned anomalyco/transcribe.cpp static libraries for Blood Hex.
# Outputs headers, static archives (.a on macOS/Linux, .lib on Windows), and transcribe-link.json
# into --out (default: .build/transcribe-<target>), and optionally copies them into
# libs/hex/host/vendor/transcribe with --install. Never commits .a/.lib binaries (both .build/
# and libs/hex/host/vendor/ are gitignored).
#
# Usage:
#   ./scripts/build-transcribe.sh <macos-arm64|macos-x86_64|linux-x86_64|linux-arm64|windows-x86_64> [options]
#
# Options:
#   --src DIR     Use an existing transcribe.cpp checkout instead of cloning.
#   --out DIR     Output prefix (default: .build/transcribe-<target>).
#   --ref REV     Git ref/commit to fetch when cloning (default: pinned ref in install-toolchain.sh).
#   --vulkan      Enable the Vulkan backend (Linux and Windows targets; requires Vulkan SDK/headers).
#   --install     Copy the built include/, lib/, and optional metallib/ into libs/hex/host/vendor/transcribe.
#   --jobs N      Parallel build jobs (default: host CPU count).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEFAULT_REF="$(bash "$ROOT/scripts/install-toolchain.sh" --print-transcribe-source-ref)"
[ -n "$DEFAULT_REF" ] || { echo "build-transcribe.sh: failed to read pinned transcribe ref from install-toolchain.sh" >&2; exit 1; }
REPO_URL="${TRANSCRIBE_REPO_URL:-https://github.com/anomalyco/transcribe.cpp.git}"

TARGET=""
SRC_DIR=""
OUT_DIR=""
REF="$DEFAULT_REF"
ENABLE_VULKAN=0
DO_INSTALL=0
JOBS=""

usage() {
  sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}

# Import the x64 MSVC toolchain environment (vcvars64.bat) into Git Bash when cl.exe is not on PATH.
load_msvc_env() {
  if command -v cl >/dev/null 2>&1; then
    return 0
  fi
  local pf86 vswhere vs_dir vcvars_win k v
  pf86="$(printenv 'ProgramFiles(x86)' 2>/dev/null || echo 'C:\Program Files (x86)')"
  vswhere="$(cygpath -u "$pf86")/Microsoft Visual Studio/Installer/vswhere.exe"
  if [ ! -x "$vswhere" ]; then
    echo "build-transcribe.sh: cl.exe is not on PATH and vswhere.exe was not found; run from a VS x64 Developer Prompt or install Visual Studio Build Tools" >&2
    exit 1
  fi
  vs_dir="$("$vswhere" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | tr -d '\r')"
  if [ -z "$vs_dir" ]; then
    echo "build-transcribe.sh: no Visual Studio installation with VC.Tools.x86.x64 found" >&2
    exit 1
  fi
  vcvars_win="${vs_dir}\\VC\\Auxiliary\\Build\\vcvars64.bat"
  if [ ! -f "$(cygpath -u "$vcvars_win")" ]; then
    echo "build-transcribe.sh: missing $vcvars_win" >&2
    exit 1
  fi
  while IFS='=' read -r k v; do
    case "$k" in
      Path|PATH)
        PATH="$(cygpath -u -p "$v")"
        export PATH
        ;;
      INCLUDE|LIB|LIBPATH|VCINSTALLDIR|VCToolsInstallDir|VCToolsVersion|WindowsSdkDir|WindowsSDKVersion|UniversalCRTSdkDir|UCRTVersion)
        export "$k=$v"
        ;;
    esac
  done < <(printf '@call "%s" >nul 2>&1 && set\r\n@exit\r\n' "$vcvars_win" | MSYS2_ARG_CONV_EXCL='*' cmd.exe /d /q 2>/dev/null | tr -d '\r')
  command -v cl >/dev/null 2>&1 || {
    echo "build-transcribe.sh: failed to load MSVC x64 environment from $vcvars_win" >&2
    exit 1
  }
}

while [ $# -gt 0 ]; do
  case "$1" in
    macos-arm64|macos-x86_64|linux-x86_64|linux-arm64|windows-x86_64)
      [ -z "$TARGET" ] || usage
      TARGET="$1"; shift ;;
    --src)     SRC_DIR="${2:?--src requires a directory}"; shift 2 ;;
    --out)     OUT_DIR="${2:?--out requires a directory}"; shift 2 ;;
    --ref)     REF="${2:?--ref requires a git ref}"; shift 2 ;;
    --vulkan)  ENABLE_VULKAN=1; shift ;;
    --install) DO_INSTALL=1; shift ;;
    --jobs)    JOBS="${2:?--jobs requires a number}"; shift 2 ;;
    -h|--help) usage ;;
    *)         echo "build-transcribe.sh: unknown argument: $1" >&2; usage ;;
  esac
done

[ -n "$TARGET" ] || usage
if [ "$ENABLE_VULKAN" = "1" ] && [[ "$TARGET" != linux-* && "$TARGET" != windows-* ]]; then
  echo "build-transcribe.sh: --vulkan is only supported with Linux and Windows targets" >&2
  exit 2
fi
if [ "$TARGET" = "linux-x86_64" ] || [ "$TARGET" = "linux-arm64" ]; then
  [ "$(uname -s)" = "Linux" ] || { echo "build-transcribe.sh: $TARGET must be built on Linux" >&2; exit 1; }
  if [ -z "${CMAKE_TOOLCHAIN_FILE:-}" ]; then
    HOST_ARCH="$(uname -m)"
    case "$TARGET:$HOST_ARCH" in
      linux-x86_64:x86_64|linux-x86_64:amd64|linux-arm64:aarch64|linux-arm64:arm64) ;;
      *)
        echo "build-transcribe.sh: $TARGET cannot be built natively on $HOST_ARCH (set CMAKE_TOOLCHAIN_FILE to cross-compile)" >&2
        exit 1
        ;;
    esac
  fi
fi
command -v cmake >/dev/null 2>&1 || { echo "build-transcribe.sh: cmake is required" >&2; exit 1; }

if [ -z "$JOBS" ]; then
  if command -v nproc >/dev/null 2>&1; then
    JOBS="$(nproc)"
  else
    JOBS="$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
  fi
fi

if [ -z "$OUT_DIR" ]; then
  OUT_DIR="$ROOT/.build/transcribe-$TARGET"
fi
if [ "$ENABLE_VULKAN" = "1" ]; then
  BUILD_DIR="$ROOT/.build/transcribe-build-${TARGET}-vulkan"
else
  BUILD_DIR="$ROOT/.build/transcribe-build-$TARGET"
fi

if [ -z "$SRC_DIR" ]; then
  SRC_DIR="$ROOT/.build/transcribe-src"
  if [ ! -d "$SRC_DIR/.git" ]; then
    mkdir -p "$ROOT/.build"
    echo "build-transcribe.sh: cloning $REPO_URL (ref $REF)..."
    git clone --filter=blob:none --no-checkout "$REPO_URL" "$SRC_DIR"
  fi
  git -C "$SRC_DIR" fetch --depth 1 origin "$REF" 2>/dev/null || git -C "$SRC_DIR" fetch origin
  git -C "$SRC_DIR" checkout --detach "$REF"
  git -C "$SRC_DIR" submodule update --init --recursive --depth 1
fi

CMAKE_ARGS=(
  -DCMAKE_BUILD_TYPE=Release
  -DCMAKE_POSITION_INDEPENDENT_CODE=ON
  -DTRANSCRIBE_BUILD_SHARED=OFF
  -DTRANSCRIBE_BUILD_TESTS=OFF
  -DTRANSCRIBE_BUILD_EXAMPLES=OFF
  -DTRANSCRIBE_BUILD_TOOLS=OFF
  -DTRANSCRIBE_USE_OPENMP=OFF
  -DTRANSCRIBE_USE_SYSTEM_BLAS=OFF
  -DBUILD_SHARED_LIBS=OFF
  # Avoid ccache/sccache serving stale .incbin objects for embedded Metal sources.
  -DGGML_CCACHE=OFF
)

LIB_PREFIX="lib"
LIB_EXT="a"
ARCHIVE_NAMES=(transcribe ggml ggml-base ggml-cpu)
VK_IMPORT_LIB=""
BACKENDS_JSON='["cpu"]'
LIBS_JSON='["transcribe", "ggml", "ggml-cpu", "ggml-base"]'
SYS_LIBS_JSON='["stdc++", "m", "pthread", "dl"]'
FRAMEWORKS_JSON='[]'
METAL_EMBED="false"

case "$TARGET" in
  macos-arm64)
    [ "$(uname -s)" = "Darwin" ] || { echo "build-transcribe.sh: macos-arm64 must be built on macOS" >&2; exit 1; }
    CMAKE_ARGS+=(
      -DCMAKE_OSX_ARCHITECTURES=arm64
      -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0
      -DTRANSCRIBE_METAL=ON
      -DGGML_METAL_EMBED_LIBRARY=ON
      -DGGML_NATIVE=OFF
    )
    ARCHIVE_NAMES+=(ggml-metal)
    BACKENDS_JSON='["metal", "cpu"]'
    LIBS_JSON='["transcribe", "ggml", "ggml-cpu", "ggml-metal", "ggml-base"]'
    SYS_LIBS_JSON='["c++", "m"]'
    FRAMEWORKS_JSON='["Accelerate", "Foundation", "Metal", "MetalKit"]'
    METAL_EMBED="true"
    ;;
  macos-x86_64)
    [ "$(uname -s)" = "Darwin" ] || { echo "build-transcribe.sh: macos-x86_64 must be built on macOS" >&2; exit 1; }
    # Keep Metal enabled so libggml-metal.a matches libs/hex/host/package.blood; Intel Macs
    # on macOS 15 support Metal, and callers can still pass --cpu at runtime.
    CMAKE_ARGS+=(
      -DCMAKE_OSX_ARCHITECTURES=x86_64
      -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0
      -DTRANSCRIBE_METAL=ON
      -DGGML_METAL_EMBED_LIBRARY=ON
      -DGGML_NATIVE=OFF
      -DGGML_AVX2=ON
      -DGGML_FMA=ON
      -DGGML_F16C=ON
    )
    ARCHIVE_NAMES+=(ggml-metal)
    BACKENDS_JSON='["metal", "cpu"]'
    LIBS_JSON='["transcribe", "ggml", "ggml-cpu", "ggml-metal", "ggml-base"]'
    SYS_LIBS_JSON='["c++", "m"]'
    FRAMEWORKS_JSON='["Accelerate", "Foundation", "Metal", "MetalKit"]'
    METAL_EMBED="true"
    ;;
  linux-x86_64|linux-arm64)
    CMAKE_ARGS+=(
      -DTRANSCRIBE_METAL=OFF
      -DGGML_NATIVE=OFF
    )
    if [ "$TARGET" = "linux-x86_64" ]; then
      CMAKE_ARGS+=(
        -DGGML_AVX2=ON
        -DGGML_FMA=ON
        -DGGML_F16C=ON
      )
    fi
    if [ "$ENABLE_VULKAN" = "1" ]; then
      CMAKE_ARGS+=(-DTRANSCRIBE_VULKAN=ON)
      ARCHIVE_NAMES+=(ggml-vulkan)
      BACKENDS_JSON='["vulkan", "cpu"]'
      LIBS_JSON='["transcribe", "ggml", "ggml-cpu", "ggml-vulkan", "ggml-base"]'
      SYS_LIBS_JSON='["vulkan", "stdc++", "m", "pthread", "dl"]'
    else
      CMAKE_ARGS+=(-DTRANSCRIBE_VULKAN=OFF)
    fi
    ;;
  windows-x86_64)
    case "$(uname -s)" in
      MINGW64*|MSYS*|CYGWIN*) ;;
      *) echo "build-transcribe.sh: windows-x86_64 must be built from Git Bash or MSYS2 on Windows" >&2; exit 1 ;;
    esac
    command -v cygpath >/dev/null 2>&1 || { echo "build-transcribe.sh: cygpath is required on Windows" >&2; exit 1; }
    LIB_PREFIX=""
    LIB_EXT="lib"
    # Use Ninja + MSVC cl.exe when available (loading vcvars64.bat via vswhere if needed);
    # otherwise fall back to CMake's default Visual Studio generator targeting x64.
    if [ -z "${CMAKE_GENERATOR:-}" ]; then
      if command -v ninja >/dev/null 2>&1; then
        CMAKE_ARGS+=(-G Ninja)
        if [ -z "${CC:-}" ] && [ -z "${CXX:-}" ]; then
          load_msvc_env
          CMAKE_ARGS+=(-DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl)
        fi
      else
        CMAKE_ARGS+=(-A x64)
      fi
    elif [[ "${CMAKE_GENERATOR}" == Ninja* ]] && [ -z "${CC:-}" ] && [ -z "${CXX:-}" ]; then
      load_msvc_env
      CMAKE_ARGS+=(-DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl)
    fi
    # Blood 0.0.23 links Windows MSVC targets with -fms-runtime-lib=dll (/MD) and
    # /NODEFAULTLIB:libcmt, so static archives must use MultiThreadedDLL.
    CMAKE_ARGS+=(
      -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreadedDLL
      -DTRANSCRIBE_METAL=OFF
      -DGGML_NATIVE=OFF
      -DGGML_AVX2=ON
      -DGGML_FMA=ON
      -DGGML_F16C=ON
    )
    SYS_LIBS_JSON='["advapi32"]'
    if [ "$ENABLE_VULKAN" = "1" ]; then
      if [ -z "${VULKAN_SDK:-}" ]; then
        echo "build-transcribe.sh: VULKAN_SDK must be set for windows-x86_64 --vulkan" >&2
        exit 1
      fi
      VK_SDK_U="$(cygpath -u "$VULKAN_SDK")"
      if [ ! -f "$VK_SDK_U/Lib/vulkan-1.lib" ]; then
        echo "build-transcribe.sh: missing $VK_SDK_U/Lib/vulkan-1.lib (check VULKAN_SDK)" >&2
        exit 1
      fi
      VK_IMPORT_LIB="$VK_SDK_U/Lib/vulkan-1.lib"
      if [ -d "$VK_SDK_U/Bin" ] && ! command -v glslc >/dev/null 2>&1; then
        PATH="$VK_SDK_U/Bin:$PATH"
        export PATH
      fi
      VULKAN_SDK="$(cygpath -m "$VK_SDK_U")"
      export VULKAN_SDK
      CMAKE_ARGS+=(-DTRANSCRIBE_VULKAN=ON)
      ARCHIVE_NAMES+=(ggml-vulkan)
      BACKENDS_JSON='["vulkan", "cpu"]'
      LIBS_JSON='["transcribe", "ggml", "ggml-cpu", "ggml-vulkan", "ggml-base"]'
      SYS_LIBS_JSON='["advapi32", "vulkan-1"]'
    else
      CMAKE_ARGS+=(-DTRANSCRIBE_VULKAN=OFF)
    fi
    ;;
esac

rm -rf "$OUT_DIR"
mkdir -p "$BUILD_DIR" "$OUT_DIR/include" "$OUT_DIR/lib"

CMAKE_SRC_DIR="$SRC_DIR"
CMAKE_BUILD_DIR="$BUILD_DIR"
CMAKE_OUT_DIR="$OUT_DIR"
if [[ "$TARGET" == windows-* ]]; then
  # Pass forward-slash Windows paths so native CMake never sees unconverted /d/... values after '='.
  CMAKE_SRC_DIR="$(cygpath -m "$SRC_DIR")"
  CMAKE_BUILD_DIR="$(cygpath -m "$BUILD_DIR")"
  CMAKE_OUT_DIR="$(cygpath -m "$OUT_DIR")"
fi
CMAKE_ARGS+=(-DCMAKE_INSTALL_PREFIX="$CMAKE_OUT_DIR")

cmake -S "$CMAKE_SRC_DIR" -B "$CMAKE_BUILD_DIR" "${CMAKE_ARGS[@]}"
cmake --build "$CMAKE_BUILD_DIR" --config Release -j "$JOBS"
cmake --install "$CMAKE_BUILD_DIR" --config Release --prefix "$CMAKE_OUT_DIR"

# Copy any static archives produced outside the default cmake install target.
for name in "${ARCHIVE_NAMES[@]}"; do
  lib="${LIB_PREFIX}${name}.${LIB_EXT}"
  if [ ! -f "$OUT_DIR/lib/$lib" ]; then
    found="$(find "$BUILD_DIR" -name "$lib" -type f -print -quit 2>/dev/null || true)"
    if [ -n "$found" ]; then
      cp -f "$found" "$OUT_DIR/lib/$lib"
    fi
  fi
done

# Bundle the tiny Vulkan loader import library on Windows so Blood's package-confined
# -Lvendor/transcribe/lib resolves vulkan-1 without an absolute external SDK path.
if [ -n "$VK_IMPORT_LIB" ] && [ ! -f "$OUT_DIR/lib/vulkan-1.lib" ]; then
  cp -f "$VK_IMPORT_LIB" "$OUT_DIR/lib/vulkan-1.lib"
fi

if [ ! -f "$OUT_DIR/include/transcribe.h" ] && [ -d "$SRC_DIR/include" ]; then
  cp -RL "$SRC_DIR/include/." "$OUT_DIR/include/"
fi

for name in "${ARCHIVE_NAMES[@]}"; do
  req="${LIB_PREFIX}${name}.${LIB_EXT}"
  [ -f "$OUT_DIR/lib/$req" ] || { echo "build-transcribe.sh: missing expected archive $OUT_DIR/lib/$req" >&2; exit 1; }
done

COMMIT="$(git -C "$SRC_DIR" rev-parse --short HEAD 2>/dev/null || echo "$REF")"
if [ ! -f "$OUT_DIR/lib/transcribe-link.json" ]; then
  cat > "$OUT_DIR/lib/transcribe-link.json" <<JSON
{
  "version": "0.6.0",
  "commit": "${COMMIT}",
  "target": "${TARGET}",
  "shared": false,
  "backend_dl": false,
  "module_dir": null,
  "backends": ${BACKENDS_JSON},
  "metal_embed": ${METAL_EMBED},
  "include_dir": "include",
  "lib_dir": "lib",
  "libraries": ${LIBS_JSON},
  "library_paths": [],
  "system_libs": ${SYS_LIBS_JSON},
  "frameworks": ${FRAMEWORKS_JSON},
  "link_flags": []
}
JSON
fi

echo "build-transcribe.sh: built $TARGET ($COMMIT) -> $OUT_DIR"

PRIMARY_LIB="${LIB_PREFIX}transcribe.${LIB_EXT}"
if [ "$DO_INSTALL" = "1" ]; then
  VENDOR="$ROOT/libs/hex/host/vendor/transcribe"
  (
    stage="${VENDOR}.new"
    trap 'rm -rf "$stage"' EXIT
    rm -rf "$stage"
    mkdir -p "$stage"
    cp -RL "$OUT_DIR/include" "$stage/include"
    cp -RL "$OUT_DIR/lib" "$stage/lib"
    if [ -d "$OUT_DIR/metallib" ]; then
      cp -RL "$OUT_DIR/metallib" "$stage/metallib"
    fi
    if command -v sha256sum >/dev/null 2>&1; then
      lib_sha="$(sha256sum "$stage/lib/$PRIMARY_LIB" | awk '{print $1}')"
    else
      lib_sha="$(shasum -a 256 "$stage/lib/$PRIMARY_LIB" | awk '{print $1}')"
    fi
    printf 'local:%s:%s:%s\n' "$TARGET" "$COMMIT" "$lib_sha" > "$stage/.sha256"
    rm -rf "$VENDOR"
    mv "$stage" "$VENDOR"
  )
  echo "build-transcribe.sh: installed into $VENDOR (stamped local:$TARGET:$COMMIT)"
fi
