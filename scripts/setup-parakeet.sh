#!/bin/sh
set -eu

support="$HOME/Library/Application Support/hex"
model_dir="$support/models"
model="$model_dir/parakeet-unified-en-0.6b-Q8_0.gguf"
partial="$model.partial"
revision="7e948f21b7bdbac698d3318db9d350f1096f3b6c"
# HF_ENDPOINT names an HTTPS Hugging Face mirror, checked like the app checks
# it; the checksum below still applies.
endpoint=$(printf '%s' "${HF_ENDPOINT:-}" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')
endpoint=${endpoint:-https://huggingface.co}
while [ "${endpoint%/}" != "$endpoint" ]; do endpoint=${endpoint%/}; done
authority=${endpoint#https://}
authority=${authority%%/*}
case "$endpoint" in
  https://*) ;;
  *) echo "HF_ENDPOINT must be an https URL" >&2; exit 1 ;;
esac
case "$endpoint" in
  *'?'* | *'#'* | *[[:space:]]*) echo "HF_ENDPOINT must not contain a query, fragment, or spaces" >&2; exit 1 ;;
esac
case "$authority" in
  '' | :*) echo "HF_ENDPOINT has no host" >&2; exit 1 ;;
  *@*) echo "HF_ENDPOINT must not contain a user name or password" >&2; exit 1 ;;
esac
sha256="4b50b6dd862bf6e346929aaf4f5eaacec003bfa3f56462d6c874b41ef2f38795"

mkdir -p "$model_dir"
if [ -f "$model" ] && echo "$sha256  $model" | shasum -a 256 -c - >/dev/null 2>&1; then
  exit 0
fi
curl -fL --retry 3 --continue-at - \
  "$endpoint/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/$revision/parakeet-unified-en-0.6b-Q8_0.gguf" \
  -o "$partial"
echo "$sha256  $partial" | shasum -a 256 -c -
mv "$partial" "$model"
