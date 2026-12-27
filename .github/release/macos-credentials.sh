#!/usr/bin/env bash
# macos-credentials.sh <dir>
# macos-credentials.sh --cleanup <dir>
#
# Imports Anomaly's passwordless Developer ID .p12 into an ephemeral keychain
# and writes the App Store Connect API .p8 key there. Appends CU_KEYCHAIN,
# CU_SIGNING_IDENTITY, and CU_NOTARY_KEY to $GITHUB_ENV.
#
# With `--cleanup <dir>` (or if import fails midway), removes the ephemeral
# keychain from `security list-keychains -d user`, deletes the keychain, and
# removes <dir>.
set -euo pipefail

die() {
  echo "::error::$*" >&2
  exit 1
}

read_user_keychains() {
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    line="${line#\"}"
    line="${line%\"}"
    [[ -n "$line" ]] && printf '%s\n' "$line"
  done < <(security list-keychains -d user 2>/dev/null || true)
}

cleanup_credentials() {
  local target_dir="$1"
  local canon_dir="$target_dir"
  if [[ -d "$target_dir" ]]; then
    canon_dir="$(cd "$target_dir" && pwd -P)"
  fi
  local raw_kc="$target_dir/signing.keychain-db"
  local canon_kc="$canon_dir/signing.keychain-db"

  local remaining=()
  local kc
  while IFS= read -r kc; do
    [[ -n "$kc" ]] || continue
    if [[ "$kc" != "$raw_kc" && "$kc" != "$canon_kc" ]]; then
      remaining+=("$kc")
    fi
  done < <(read_user_keychains)

  if (( ${#remaining[@]} > 0 )); then
    security list-keychains -d user -s "${remaining[@]}" 2>/dev/null || true
  else
    security list-keychains -d user -s 2>/dev/null || true
  fi

  security delete-keychain "$canon_kc" 2>/dev/null || true
  if [[ "$raw_kc" != "$canon_kc" ]]; then
    security delete-keychain "$raw_kc" 2>/dev/null || true
  fi
  rm -rf "$target_dir"
}

if [[ "${1:-}" == "--cleanup" ]]; then
  [[ $# -eq 2 ]] || die "Usage: macos-credentials.sh --cleanup <dir>"
  cleanup_credentials "$2"
  exit 0
fi

[[ $# -eq 1 ]] || die "Usage: macos-credentials.sh [--cleanup] <dir>"
mkdir -p "$1"
dir="$(cd "$1" && pwd -P)"
chmod 700 "$dir"

import_done=0
on_exit() {
  local rc=$?
  if (( import_done == 0 )); then
    cleanup_credentials "$dir"
  fi
  exit "$rc"
}
trap on_exit EXIT

certificate="$dir/certificate.p12"
keychain="$dir/signing.keychain-db"
key="$dir/notary-key.p8"

(umask 077 && printf '%s' "$APPLE_SIGNING_CERTIFICATE" | tr -d '\r\n ' | base64 -D > "$certificate") ||
  die "APPLE_SIGNING_CERTIFICATE is not valid base64."
[[ -s "$certificate" ]] || die "APPLE_SIGNING_CERTIFICATE is empty."

password="$(uuidgen)"
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$certificate" -k "$keychain" -f pkcs12 -P "" \
  -T /usr/bin/codesign -T /usr/bin/security >/dev/null 2>&1 ||
  die "APPLE_SIGNING_CERTIFICATE did not import; expected a passwordless .p12."
rm -f "$certificate"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null

existing_keychains=()
while IFS= read -r kc; do
  [[ -n "$kc" && "$kc" != "$keychain" ]] && existing_keychains+=("$kc")
done < <(read_user_keychains)

if (( ${#existing_keychains[@]} > 0 )); then
  security list-keychains -d user -s "$keychain" "${existing_keychains[@]}"
else
  security list-keychains -d user -s "$keychain"
fi

team_id="${CU_TEAM_ID:-5NZ4Q7NXJ4}"
identity="$(security find-identity -v -p codesigning "$keychain" |
  sed -n "s/.*\"\(Developer ID Application:.*($team_id)\)\"/\1/p" | head -n 1)"
[[ -n "$identity" ]] || die "APPLE_SIGNING_CERTIFICATE has no Developer ID Application identity for team $team_id."
echo "Signing as $identity."

case "$APPLE_NOTARY_KEY" in
  -----BEGIN*) (umask 077 && printf '%s\n' "$APPLE_NOTARY_KEY" > "$key") ;;
  *) (umask 077 && printf '%s' "$APPLE_NOTARY_KEY" | tr -d '\r\n ' | base64 -D > "$key") ||
       die "APPLE_NOTARY_KEY is neither PEM nor valid base64." ;;
esac
grep -q -- '-----BEGIN PRIVATE KEY-----' "$key" ||
  die "APPLE_NOTARY_KEY is not an App Store Connect API key (.p8)."

{
  echo "CU_KEYCHAIN=$keychain"
  echo "CU_SIGNING_IDENTITY=$identity"
  echo "CU_NOTARY_KEY=$key"
} >> "$GITHUB_ENV"

import_done=1
