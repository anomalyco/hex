#!/usr/bin/env python3
"""Generate Hex's static Custom API catalog snapshot from models.dev v2.

Bundles a small pre-mapped audio-model catalog into src/models_dev/snapshot.json.gz
(compact UTF-8 JSON, gzip level 9, mtime=0) so the picker opens instantly offline
with deterministic goldens. No live network or hot-update runs in Hex itself.

Usage:
  scripts/update-models-dev.py                          # fetch live models.dev v2
  scripts/update-models-dev.py --input api.json         # build from a saved file
  scripts/update-models-dev.py --input api.json --output /tmp/snapshot.json.gz

Standard library only; no regular expressions.
"""

import argparse
import collections
import gzip
import io
import json
import sys
import time
import urllib.request
from pathlib import Path

CATALOG_URL = "https://models.dev/experimental/v2.0/api.json"
USER_AGENT = "hex-models-dev-snapshot/1"
DEFAULT_OUTPUT = Path(__file__).resolve().parent.parent / "src" / "models_dev" / "snapshot.json.gz"

# OpenCode's own backends are served by Hex's Console/OpenCode backends, and the
# OAuth-plan providers need client-managed sign-in. Deepgram and AssemblyAI are
# built-in providers in src/models_dev.rs (absent from models.dev).
EXCLUDED_PROVIDERS = frozenset(
    {"opencode", "opencode-go", "openai-codex", "openai-chatgpt", "google-ai-plan"}
)

CHAT_PROTOCOLS = frozenset({"openai-chat", "openai-responses", "google-gemini"})
ALLOWED_VARIANTS = ("none", "minimal", "low", "medium", "high", "xhigh", "max")
ALLOWED_VARIANT_SET = frozenset(ALLOWED_VARIANTS)
OPENAI_TRANSCRIPTION_PACKAGES = frozenset(
    {
        "@opencode/ai/providers/openai/transcriptions",
        "@opencode/ai/providers/openai-compatible/transcriptions",
    }
)


def has_wav_or_generic_audio(modalities_input: list) -> bool:
    for item in modalities_input:
        if item in ("audio", "audio/wav", "audio/*"):
            return True
    return False


def has_text_output(modalities_output: list) -> bool:
    for item in modalities_output:
        if item == "text" or (isinstance(item, str) and item.startswith("text/")):
            return True
    return False


def has_image_input(modalities_input: list) -> bool:
    for item in modalities_input:
        if item == "image" or (isinstance(item, str) and item.startswith("image/")):
            return True
    return False


def is_non_model_alias(model_id: str) -> bool:
    """Rolling/stealth aliases (~...), routers (openrouter/*), and batch pseudo-ids."""
    if not model_id or model_id.startswith("~") or "/~" in model_id:
        return True
    if model_id.startswith("openrouter/") or model_id.endswith(":batch"):
        return True
    return False


def map_api_entry(provider_id: str, model_type: str, model_id: str, api_key: str, entry: dict):
    if entry.get("path"):
        return None
    base_url = entry.get("base_url") or ""
    if not isinstance(base_url, str):
        return None
    if not (base_url.startswith("http://") or base_url.startswith("https://")):
        return None
    if "$" in base_url:
        return None

    sdk = entry.get("sdk") or {}
    oc = sdk.get("opencodeai") or ""
    ai = sdk.get("aisdk") or ""

    if api_key == "chat-completions":
        return "openai-chat"
    if api_key == "responses" and model_type == "chat":
        return "openai-responses"
    if api_key == "generate-content" and provider_id == "google" and model_type == "chat":
        return "google-gemini"
    if api_key == "transcriptions":
        if oc in OPENAI_TRANSCRIPTION_PACKAGES:
            return "openai-transcriptions"
        if provider_id == "mistral" and ai == "@ai-sdk/mistral":
            return "openai-transcriptions"
        if oc == "@opencode/ai/providers/google/transcriptions" and "transcribe" in model_id.lower():
            return "google-transcriptions"
        if oc == "@opencode/ai/providers/elevenlabs":
            return "elevenlabs"
        if oc == "@opencode/ai/providers/deepgram/transcriptions":
            return "deepgram"
    return None


def extract_variants(model: dict, entry: dict, protocol: str) -> list:
    if protocol not in CHAT_PROTOCOLS:
        return []
    reasoning = (entry.get("capabilities") or {}).get("reasoning")
    if reasoning is None:
        reasoning = (model.get("capabilities") or {}).get("reasoning") or {}
    if not isinstance(reasoning, dict) or reasoning.get("supported") is False:
        return []
    variants = []
    for effort in reasoning.get("effort") or []:
        if effort in ALLOWED_VARIANT_SET and effort not in variants:
            variants.append(effort)
    return variants


def filter_cost(cost):
    """Project only the cost fields Hex's parse_cost reads (text/audio rates)."""
    if not isinstance(cost, dict):
        return None
    kept = {}
    text = cost.get("text")
    if isinstance(text, dict):
        text_kept = {}
        for key in ("input", "output"):
            node = text.get(key)
            if not isinstance(node, dict) or node.get("price") is None:
                continue
            item = {"price": node["price"]}
            cache = node.get("cache") if key == "input" else None
            if isinstance(cache, dict):
                cache = {k: cache[k] for k in ("read", "write") if cache.get(k) is not None}
                if cache:
                    item["cache"] = cache
            text_kept[key] = item
        if text_kept:
            kept["text"] = text_kept
    audio = cost.get("audio")
    if isinstance(audio, dict) and isinstance(audio.get("input"), dict):
        node = audio["input"]
        audio_in = {k: node[k] for k in ("price", "unit") if node.get(k) is not None}
        if audio_in:
            kept["audio"] = {"input": audio_in}
    return kept or None


def build_provider(provider_id: str, provider: dict):
    provider_name = provider.get("name") or provider_id
    models = []
    for model_key, model in (provider.get("models") or {}).items():
        if not isinstance(model, dict):
            continue
        model_id = model.get("id") or model_key
        model_type = model.get("type")
        if model.get("status") == "deprecated":
            continue
        if model_type not in ("chat", "transcription"):
            continue
        if model_key != model_id:
            continue
        if is_non_model_alias(model_key):
            continue
        modalities = model.get("modalities") or {}
        inputs = modalities.get("input") or []
        outputs = modalities.get("output") or []
        if not has_wav_or_generic_audio(inputs):
            continue
        if not has_text_output(outputs):
            continue

        endpoints = []
        seen_protocols = set()
        api = model.get("api") or {}
        for api_key, entry in api.items():
            if not isinstance(entry, dict):
                continue
            protocol = map_api_entry(provider_id, model_type, model_key, api_key, entry)
            if protocol is None or protocol in seen_protocols:
                continue
            seen_protocols.add(protocol)
            item = {
                "protocol": protocol,
                "base_url": entry.get("base_url"),
            }
            variants = extract_variants(model, entry, protocol)
            if variants:
                item["variants"] = variants
            endpoints.append(item)

        if not endpoints:
            continue

        first_tr = None
        if model_type == "transcription":
            for index, endpoint in enumerate(endpoints):
                if endpoint["protocol"] not in CHAT_PROTOCOLS:
                    first_tr = index
                    break
        if first_tr is not None:
            if first_tr != 0:
                endpoints.insert(0, endpoints.pop(first_tr))
        else:
            recommended = model.get("recommended_api") or ""
            mapped_recommended = None
            if recommended in api and isinstance(api[recommended], dict):
                mapped_recommended = map_api_entry(
                    provider_id, model_type, model_key, recommended, api[recommended]
                )
            for index, endpoint in enumerate(endpoints):
                if endpoint["protocol"] == mapped_recommended and index != 0:
                    endpoints.insert(0, endpoints.pop(index))
                    break

        model_entry = {
            "id": model_key,
            "name": model.get("name") or model_key,
            "api": "transcription" if model_type == "transcription" else "chat",
        }
        image_input = model_type == "chat" and has_image_input(inputs)
        if image_input:
            model_entry["image_input"] = True
        model_entry["endpoints"] = endpoints
        cost = filter_cost(model.get("cost"))
        if cost is not None:
            model_entry["cost"] = cost
        models.append(model_entry)

    models.sort(key=lambda m: (0 if m["api"] == "chat" else 1, m["name"].lower(), m["id"]))
    if not models:
        return None

    env_value = None
    for candidate in provider.get("env") or []:
        if isinstance(candidate, str) and candidate:
            env_value = candidate
            break
    entry = {"id": provider_id, "name": provider_name}
    if env_value is not None:
        entry["env"] = env_value
    entry["models"] = models
    return entry


def build_snapshot(document: dict) -> dict:
    providers = []
    for provider_id in sorted(document.keys()):
        if provider_id in EXCLUDED_PROVIDERS:
            continue
        provider = document[provider_id]
        if not isinstance(provider, dict):
            continue
        built = build_provider(provider_id, provider)
        if built is not None:
            providers.append(built)
    providers.sort(key=lambda p: p["id"])
    return {"providers": providers}


def load_input(path: Path | None) -> tuple[bytes, dict]:
    if path is not None:
        raw = path.read_bytes()
    else:
        request = urllib.request.Request(
            CATALOG_URL,
            headers={
                "User-Agent": USER_AGENT,
                "Accept": "application/json",
                "Accept-Encoding": "gzip",
            },
        )
        with urllib.request.urlopen(request, timeout=60) as response:
            raw = response.read()
    if raw[:2] == b"\x1f\x8b":
        raw = gzip.decompress(raw)
    document = json.loads(raw.decode("utf-8"))
    if not isinstance(document, dict):
        raise ValueError("models.dev v2 catalog root must be an object")
    return raw, document


def compress_snapshot(payload: bytes) -> bytes:
    buffer = io.BytesIO()
    with gzip.GzipFile(
        filename="", mode="wb", compresslevel=9, mtime=0, fileobj=buffer
    ) as handle:
        handle.write(payload)
    return buffer.getvalue()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--input",
        type=Path,
        default=None,
        help=f"Path to a local models.dev v2 api.json file (default: fetch {CATALOG_URL})",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help=f"Destination .json.gz path (default: {DEFAULT_OUTPUT})",
    )
    args = parser.parse_args()

    started = time.monotonic()
    raw, document = load_input(args.input)
    snapshot = build_snapshot(document)
    payload = json.dumps(snapshot, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    compressed = compress_snapshot(payload)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(compressed)

    protocol_counts = collections.Counter()
    endpoint_total = 0
    model_total = 0
    for provider in snapshot["providers"]:
        for model in provider["models"]:
            model_total += 1
            endpoint_total += len(model["endpoints"])
            for endpoint in model["endpoints"]:
                protocol_counts[endpoint["protocol"]] += 1

    elapsed_ms = (time.monotonic() - started) * 1000.0
    print(f"input: {'--input ' + str(args.input) if args.input else CATALOG_URL} ({len(raw):,} raw JSON bytes)")
    print(f"output: {args.output}")
    print(f"providers: {len(snapshot['providers'])}, models: {model_total}, endpoints: {endpoint_total}")
    print(f"snapshot JSON: {len(payload):,} bytes; gzip(9, mtime=0): {len(compressed):,} bytes; elapsed: {elapsed_ms:.0f} ms")
    print("endpoints by protocol: " + ", ".join(f"{k}={v}" for k, v in sorted(protocol_counts.items())))
    return 0


if __name__ == "__main__":
    sys.exit(main())
