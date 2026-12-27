#!/usr/bin/env bash
# sign-macos.sh <unsigned app zip> <entitlements> <out dir>
#
# Signs "$CU_DISPLAY.app" inside-out with Developer ID + hardened runtime,
# notarizes with `xcrun notarytool --wait`, staples the ticket, and writes:
#   - $CU_FILE.zip (+ .sha256) — stapled app archive for the auto-updater
#   - $CU_FILE.dmg (+ .sha256) — signed, notarized, stapled drag-to-Applications disk image
#
# Inside-out signing order:
#   1. Contents/Frameworks/libhex_dsp.dylib
#   2. $CU_DISPLAY.app (main executable, with entitlements)
set -euo pipefail

die() {
  echo "::error::$*" >&2
  exit 1
}

if [[ $# -ne 3 ]]; then
  die "Usage: $0 <unsigned-zip> <entitlements> <out-dir>"
fi

input="$1"
entitlements="$2"
out="$3"

: "${CU_DISPLAY:?Set CU_DISPLAY}"
: "${CU_FILE:?Set CU_FILE}"
: "${CU_EXE:?Set CU_EXE}"
: "${CU_BUNDLE_ID:?Set CU_BUNDLE_ID}"
: "${CU_VERSION:?Set CU_VERSION}"
: "${CU_KEYCHAIN:?Set CU_KEYCHAIN}"
: "${CU_SIGNING_IDENTITY:?Set CU_SIGNING_IDENTITY}"
: "${CU_NOTARY_KEY:?Set CU_NOTARY_KEY}"
: "${CU_NOTARY_KEY_ID:?Set CU_NOTARY_KEY_ID}"
: "${CU_NOTARY_ISSUER:?Set CU_NOTARY_ISSUER}"

[[ -f "$input" ]] || die "Unsigned zip not found: $input"
[[ -f "$entitlements" ]] || die "Entitlements file not found: $entitlements"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

notarize() {
  local target="$1" label="$2" json="$work/notary-$2.json" status submission_id
  xcrun notarytool submit "$target" \
    --key "$CU_NOTARY_KEY" \
    --key-id "$CU_NOTARY_KEY_ID" \
    --issuer "$CU_NOTARY_ISSUER" \
    --wait --timeout 45m \
    --output-format json > "$json" || true
  cat "$json"

  status="$(jq -r '.status // empty' "$json" 2>/dev/null || true)"
  if [[ "$status" != "Accepted" ]]; then
    submission_id="$(jq -r '.id // empty' "$json" 2>/dev/null || true)"
    if [[ -n "$submission_id" ]]; then
      xcrun notarytool log "$submission_id" \
        --key "$CU_NOTARY_KEY" \
        --key-id "$CU_NOTARY_KEY_ID" \
        --issuer "$CU_NOTARY_ISSUER" || true
    fi
    die "Notarization of $label ended with status '${status:-unknown}'."
  fi
}

/usr/bin/ditto -x -k "$input" "$work/unpacked"
app="$work/unpacked/$CU_DISPLAY.app"
if [[ ! -d "$app" ]] || [[ "$(find "$work/unpacked" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')" != "1" ]]; then
  die "The unsigned macOS archive must contain exactly $CU_DISPLAY.app."
fi

plist="$app/Contents/Info.plist"
bundle_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")"
[[ "$bundle_id" == "$CU_BUNDLE_ID" ]] || die "$CU_DISPLAY.app bundle id is '$bundle_id', expected '$CU_BUNDLE_ID'."

bundle_ver="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")"
[[ "$bundle_ver" == "$CU_VERSION" ]] || die "$CU_DISPLAY.app version is '$bundle_ver', expected '$CU_VERSION'."

bundle_exe="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")"
[[ "$bundle_exe" == "$CU_EXE" ]] || die "$CU_DISPLAY.app executable is '$bundle_exe', expected '$CU_EXE'."

# Strict Mach-O allowlist so no unexpected binary ships unsigned or unvetted.
dsp_rel="Contents/Frameworks/libhex_dsp.dylib"
exe_rel="Contents/MacOS/$CU_EXE"
expected_machos="$(printf '%s\n%s\n' "$exe_rel" "$dsp_rel" | sort)"
found_machos="$(
  cd "$app" &&
    find . -type f -exec sh -c 'file -b "$1" | grep -q Mach-O && printf "%s\n" "${1#./}"' _ {} \; |
    sort
)"
if [[ "$found_machos" != "$expected_machos" ]]; then
  die "Unexpected Mach-O binaries in $CU_DISPLAY.app: $(printf '%s' "$found_machos" | tr '\n' ' ')"
fi
if find "$app" -type l -exec sh -c 'case "$(readlink "$1")" in /*) exit 0;; *) exit 1;; esac' _ {} \; -print | grep -q .; then
  die "$CU_DISPLAY.app contains absolute symlinks."
fi

for rel in "$exe_rel" "$dsp_rel"; do
  bin="$app/$rel"
  lipo -archs "$bin" | tr ' ' '\n' | grep -qx arm64 || die "$rel has no arm64 slice."
  if otool -L "$bin" | grep -iE '/opt/homebrew|/usr/local|/Users/|sqlite'; then
    die "$rel links a disallowed or non-system dylib."
  fi
done

xattr -cr "$app" 2>/dev/null || true

# 1. Nested DSP library first (inside-out; notarization checks its timestamp independently).
codesign --force --timestamp --options runtime \
  --keychain "$CU_KEYCHAIN" \
  --sign "$CU_SIGNING_IDENTITY" \
  "$app/$dsp_rel"

# 2. Outer .app bundle last (seals the main executable with the entitlements).
codesign --force --timestamp --options runtime \
  --keychain "$CU_KEYCHAIN" \
  --identifier "$CU_BUNDLE_ID" \
  --entitlements "$entitlements" \
  --sign "$CU_SIGNING_IDENTITY" \
  "$app"

codesign --verify --deep --strict --verbose=2 "$app"

# Notarize and staple the app first so its ticket is embedded inside both zip and DMG.
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$work/notarize.zip"
notarize "$work/notarize.zip" "app"
xcrun stapler staple "$app"
xcrun stapler validate "$app"

zip_name="$CU_FILE.zip"
dmg_name="$CU_FILE.dmg"
rm -f "$out/$zip_name" "$out/$zip_name.sha256" "$out/$dmg_name" "$out/$dmg_name.sha256"

/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$out/$zip_name"
(cd "$out" && shasum -a 256 "$zip_name" > "$zip_name.sha256")

mkdir -p "$work/dmg-stage"
/usr/bin/ditto "$app" "$work/dmg-stage/$CU_DISPLAY.app"
ln -s /Applications "$work/dmg-stage/Applications"
for attempt in 1 2 3 4 5; do
  # Two-step UDRO -> ULMO avoids ~113 KB of CUDIFEncoding-bytes-wasted padding from direct ULMO.
  if hdiutil create -volname "$CU_DISPLAY" -srcfolder "$work/dmg-stage" -ov -format UDRO "$work/raw.dmg" \
    && hdiutil convert "$work/raw.dmg" -ov -format ULMO -o "$out/$dmg_name"; then
    rm -f "$work/raw.dmg"
    break
  fi
  [[ "$attempt" -lt 5 ]] || die "hdiutil create/convert failed after 5 attempts."
  echo "hdiutil create/convert failed (attempt $attempt); retrying..." >&2
  rm -f "$work/raw.dmg" "$out/$dmg_name"
  sleep 10
done

codesign --force --timestamp \
  --keychain "$CU_KEYCHAIN" \
  --sign "$CU_SIGNING_IDENTITY" \
  "$out/$dmg_name"
notarize "$out/$dmg_name" "dmg"
xcrun stapler staple "$out/$dmg_name"
xcrun stapler validate "$out/$dmg_name"
(cd "$out" && shasum -a 256 "$dmg_name" > "$dmg_name.sha256")

ls -l "$out"
