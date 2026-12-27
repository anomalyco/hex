#!/bin/bash
# Regenerate the checked-in .icns using an external Metal custom-shader helper directory.
# Run this from a GPU-capable Mac with ICON_RENDER_LIB set. Normal builds only need the
# packaged resources/BloodHex.icns asset.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
lib="${ICON_RENDER_LIB:?set ICON_RENDER_LIB to the directory containing canvas_internal.h, metal_shared.{h,m}, shader_custom_mac.m, and err_shared.h}"
work="$(mktemp -d "${TMPDIR:-/tmp}/blood-hex-icon.XXXXXX")"
trap 'rm -rf "$work"' EXIT
cp "$here"/{BloodHex.metal,render.m} "$work/"
cp "$lib"/{canvas_internal.h,metal_shared.h,metal_shared.m,shader_custom_mac.m,err_shared.h} "$work/"
(
  cd "$work"
  mkdir -p out BloodHex.iconset
  clang -std=c23 -fobjc-arc -O2 -Wall -Wextra -Werror -I. render.m metal_shared.m shader_custom_mac.m -framework AppKit -framework Metal -o render
  ./render
  for size in 16 32 128 256 512; do
    cp "out/mark-$size.png" "BloodHex.iconset/icon_${size}x${size}.png"
    cp "out/mark-$((size * 2)).png" "BloodHex.iconset/icon_${size}x${size}@2x.png"
  done
  iconutil -c icns BloodHex.iconset -o out/BloodHex.icns
)
cp "$work/out/BloodHex.icns" "$here/../../resources/BloodHex.icns"
