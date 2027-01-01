#!/usr/bin/env bash
# Build the iOS static library and its Swift module. Run after installing the
# workspace packages. Set BLOOD_HEX_BLOOD to select an installed Blood 0.0.30.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
source scripts/lib.sh
export BLOOD_TOOLCHAIN=local
version="$("$BLOOD" --version)"
case "$version" in
  "blood 0.0.30 "*) ;;
  *) echo "HexCore requires Blood 0.0.30. Found: $version" >&2; exit 1 ;;
esac

src="$ROOT/libs/hex/mobile"
out="$ROOT/.build/HexCore"
mkdir -p "$out"
work="$(mktemp -d "$out/build.XXXXXX")"
trap 'rm -rf "$work"' EXIT
export ZERO_AR_DATE=1

slice() {
  local target="$1" sdk="$2" triple="$3"
  local dir="$work/$target" headers="$work/$target/Headers"
  mkdir -p "$headers"
  "$BLOOD" build hex.mobile --emit staticlib --release --opt z --target "$target" \
    --rt-prefix hexm --emit-header "$headers/hex_mobile.h" -o "$dir/blood.a"
  diff -u "$src/hex_mobile.h" "$headers/hex_mobile.h"
  cp "$src/ios/hex_coreml.h" "$headers/"
  cp "$src/ios/module.modulemap" "$headers/"
  local sysroot
  sysroot="$(xcrun --sdk "$sdk" --show-sdk-path)"
  xcrun clang -target "$triple" -isysroot "$sysroot" -fobjc-arc -fapplication-extension \
    -Wall -Wextra -Werror -Oz -I"$headers" -c "$src/ios/hex_coreml.m" -o "$dir/hex_coreml.o"
  xcrun libtool -static -o "$dir/libhex_mobile.a" "$dir/blood.a" "$dir/hex_coreml.o"
  xcrun swiftc -typecheck -application-extension -sdk "$sysroot" -target "$triple" \
    -I "$headers" - <<'SWIFT'
import HexCore
let _: UInt32 = hex_core_abi_version()
let _ = hx_load
SWIFT
}

slice ios-arm64 iphoneos arm64-apple-ios18.0
slice ios-sim-arm64 iphonesimulator arm64-apple-ios18.0-simulator
xcodebuild -create-xcframework \
  -library "$work/ios-arm64/libhex_mobile.a" -headers "$work/ios-arm64/Headers" \
  -library "$work/ios-sim-arm64/libhex_mobile.a" -headers "$work/ios-sim-arm64/Headers" \
  -output "$work/HexCore.xcframework"
# Link a device extension with every API live so missing symbols fail the build.
device="$work/HexCore.xcframework/ios-arm64"
xcrun clang -target arm64-apple-ios18.0 -isysroot "$(xcrun --sdk iphoneos --show-sdk-path)" \
  -fapplication-extension -Oz -Wall -Wextra -Werror -I"$device/Headers" \
  "$src/ios/tests/appex.c" "$device/libhex_mobile.a" -framework Foundation -framework CoreML \
  -Wl,-application_extension,-dead_strip,-e,_NSExtensionMain,-u,_main -o "$work/HexCore.appex"
xcrun strip -x "$work/HexCore.appex"
cd "$work"
COPYFILE_DISABLE=1 tar -czf HexCore.xcframework.tar.gz HexCore.xcframework
shasum -a 256 HexCore.xcframework.tar.gz | tee SHA256SUMS.txt
rm -rf "$out/HexCore.xcframework"
mv HexCore.xcframework HexCore.xcframework.tar.gz HexCore.appex SHA256SUMS.txt "$out/"
