#!/usr/bin/env python3
"""Offline MIT real-human swipe evaluation harness for HEXKeyboard (SwipeDecoder).

Streams a bounded validation slice from Hugging Face dataset futo-org/swipe.futo.org
(MIT License, Copyright (c) 2025 FUTO) into $TMPDIR/hex-futo-swipes so zero dataset
bytes are ever written into the repository or bundled into the iOS app.

Subcommands:
  python3 ios/scripts/eval-futo-swipes.py fetch [--split dev|test] [--limit 5000]
  python3 ios/scripts/eval-futo-swipes.py run [--split dev] [--limit 5000]
      [--destination "id=<SIM_UDID>"] [--opt] [--ablate] [--verify-clean]
"""

from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import urllib.request

HF_BASE = "https://huggingface.co/datasets/futo-org/swipe.futo.org/resolve/main"
SPLIT_FILES = {"dev": "dev.jsonl", "test": "test.jsonl"}

IOS_DIR = Path(__file__).resolve().parents[1]
REPO_ROOT = IOS_DIR.parent
MODEL_PATH = IOS_DIR / "HEXKeyboard/TypingModel/en.hextm"
DICT_SWIFT = IOS_DIR / "HEXShared/FullKeyboard/Autocorrect/AutocorrectEngine+Dictionaries.swift"


def default_cache_dir() -> Path:
    env = os.environ.get("HEX_FUTO_CACHE_DIR")
    if env:
        return Path(env)
    return Path(tempfile.gettempdir()) / "hex-futo-swipes"


def load_english_vocab() -> set[str]:
    b = MODEL_PATH.read_bytes()
    magic, _, words_n, _, blob_len, letters_n = struct.unpack_from("<4sI4I", b, 0)
    if magic != b"HXTM":
        raise RuntimeError(f"unexpected typing model header {magic!r} in {MODEL_PATH}")
    chars = [" "] * (letters_n + 1)
    for i in range(letters_n):
        scalar, code = struct.unpack_from("<IB", b, 28 + 8 * i)
        chars[code] = chr(scalar)
    offsets = struct.unpack_from(f"<{words_n + 1}I", b, 28 + 8 * letters_n)
    base = len(b) - blob_len
    vocab = {"".join(chars[c] for c in b[base + offsets[i] : base + offsets[i + 1]]) for i in range(words_n)}
    if DICT_SWIFT.exists():
        txt = DICT_SWIFT.read_text(encoding="utf-8")
        for match in re.findall(r'"([a-zA-Z]+\'[a-zA-Z]+)"', txt):
            vocab.add(match.lower())
            vocab.add(match.lower().replace("'", ""))
    return vocab


def swipe_letters(word: str) -> str:
    cleaned = word.lower().replace("\u2019", "'")
    return "".join(ch for ch in cleaned if "a" <= ch <= "z")


def clean_token(word: str) -> str:
    return word.replace("\u2019", "'").strip(".,!?;:\"()[]{}")


def verify_mit_license(cache_dir: Path) -> None:
    lic_path = cache_dir / "LICENSE.txt"
    if not lic_path.exists():
        with urllib.request.urlopen(f"{HF_BASE}/LICENSE", timeout=20) as resp:
            lic_text = resp.read().decode("utf-8", errors="replace")
        lic_path.write_text(lic_text, encoding="utf-8")
    else:
        lic_text = lic_path.read_text(encoding="utf-8")
    if "MIT License" not in lic_text:
        raise RuntimeError("futo-org/swipe.futo.org LICENSE did not verify as MIT License")


def fetch_and_prepare(split: str, limit: int, cache_dir: Path) -> Path:
    cache_dir.mkdir(parents=True, exist_ok=True)
    verify_mit_license(cache_dir)
    out_json = cache_dir / f"futo-{split}-{limit}.json"
    if out_json.exists():
        data = json.loads(out_json.read_text(encoding="utf-8"))
        if len(data.get("swipes", [])) == limit:
            return out_json

    raw_jsonl = cache_dir / f"futo-{split}-stream.jsonl"
    vocab = load_english_vocab()
    target_raw = max(limit + 1800, int(limit * 1.4))

    existing_lines = 0
    if raw_jsonl.exists():
        with raw_jsonl.open("r", encoding="utf-8") as f:
            existing_lines = sum(1 for _ in f)

    if existing_lines < target_raw:
        url = f"{HF_BASE}/{SPLIT_FILES[split]}"
        print(f"Streaming MIT {split}.jsonl from {url} -> {raw_jsonl} ...", file=sys.stderr)
        count = 0
        with urllib.request.urlopen(url, timeout=45) as resp, raw_jsonl.open("wb") as out:
            for raw_line in resp:
                if not raw_line.strip():
                    continue
                out.write(raw_line)
                count += 1
                if count >= target_raw:
                    break

    stats: Counter[str] = Counter()
    seen_slots: set[tuple[str, str, int]] = set()
    swipes: list[dict] = []

    with raw_jsonl.open("r", encoding="utf-8") as f:
        for line in f:
            if len(swipes) >= limit:
                break
            if not line.strip():
                continue
            record = json.loads(line)
            stats["scanned"] += 1
            if record.get("potentially_invalid_sentence"):
                stats["invalid_sentence"] += 1
                continue
            if record.get("dual_finger") or record.get("distance", 0) >= 100003:
                stats["sentinel_or_dual"] += 1
                continue
            if record.get("layout", "qwerty") != "qwerty" or record.get("language", "en") != "en":
                stats["non_en_qwerty"] += 1
                continue
            pts = record.get("data")
            if not isinstance(pts, list) or len(pts) < 3:
                stats["short_or_tap"] += 1
                continue
            word_idx = int(record["word_idx"])
            sentence = str(record["sentence"])
            slot = (str(record["session"]), sentence, word_idx)
            if slot in seen_slots:
                stats["duplicate_slot"] += 1
                continue
            seen_slots.add(slot)

            raw_word = str(record["word"])
            token = clean_token(raw_word)
            letters = swipe_letters(token)
            if len(letters) < 2:
                stats["single_letter"] += 1
                continue
            if token.lower() not in vocab and letters not in vocab:
                stats["oov"] += 1
                continue

            pts_sorted = sorted(pts, key=lambda s: s["t"])
            xs = [round(float(s["x"]), 5) for s in pts_sorted]
            ys = [round(float(s["y"]), 5) for s in pts_sorted]
            if any(x < -0.5 or x > 1.5 or y < -0.5 or y > 1.5 for x, y in zip(xs, ys)):
                stats["out_of_range"] += 1
                continue
            t0 = float(pts_sorted[0]["t"])
            ts = [round(float(s["t"]) - t0, 3) for s in pts_sorted]

            sent_tokens = sentence.split()
            previous: str | None = None
            starts_sentence = word_idx == 0
            if 0 < word_idx <= len(sent_tokens):
                prev_raw = sent_tokens[word_idx - 1]
                if prev_raw.endswith((".", "!", "?")):
                    starts_sentence = True
                elif not prev_raw.endswith((",", ";", ":", '"', "'", ")", "]")):
                    prev_clean = clean_token(prev_raw).lower()
                    if prev_clean and all(c.isalpha() or c == "'" for c in prev_clean):
                        previous = prev_clean

            swipes.append({
                "id": int(record["id"]),
                "word": token,
                "previous": previous,
                "startsSentence": starts_sentence,
                "x": xs,
                "y": ys,
                "t": ts,
            })

    if len(swipes) < limit:
        raise RuntimeError(f"collected only {len(swipes)} valid swipes (< {limit}); increase stream target")

    payload = {
        "dataset": "futo-org/swipe.futo.org",
        "license": "MIT",
        "split": split,
        "count": len(swipes),
        "stats": dict(stats),
        "swipes": swipes,
    }
    out_json.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    print(f"Prepared {len(swipes)} MIT {split} swipes at {out_json} (stats={dict(stats)})", file=sys.stderr)
    return out_json


def verify_repo_clean() -> None:
    leaked = [
        str(p.relative_to(REPO_ROOT))
        for p in IOS_DIR.rglob("*")
        if p.is_file() and (p.name.endswith(".jsonl") or p.name.startswith("futo-"))
    ]
    if leaked:
        raise SystemExit(f"Repository contains dataset artifacts: {leaked}")
    git_check = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "rev-parse", "--is-inside-work-tree"],
        capture_output=True,
        text=True,
    )
    if git_check.returncode == 0:
        proc = subprocess.run(
            ["git", "-C", str(REPO_ROOT), "status", "--porcelain"],
            check=True,
            capture_output=True,
            text=True,
        )
        bad = [
            line for line in proc.stdout.splitlines()
            if any(ext in line for ext in (".jsonl", "futo-", "hex-futo-swipes"))
        ]
        if bad:
            raise SystemExit(f"Repository git status has dataset artifacts: {bad}")


def resolve_destination(explicit: str | None) -> str:
    if explicit:
        return explicit
    sim_udid = os.environ.get("SIM_UDID")
    if sim_udid:
        return f"id={sim_udid}"
    raise SystemExit("Pass --destination 'id=<SIM_UDID>' or set SIM_UDID in the environment")


def run_eval(args: argparse.Namespace) -> int:
    cache_dir = Path(args.cache_dir) if args.cache_dir else default_cache_dir()
    swipe_json = fetch_and_prepare(args.split, args.limit, cache_dir)
    report_out = cache_dir / f"report-{args.split}-{args.limit}.json"
    if report_out.exists():
        report_out.unlink()

    env = dict(os.environ)
    env["PATH"] = f"/opt/homebrew/bin:/usr/local/bin:{env.get('PATH', '')}"
    env["TEST_RUNNER_HEX_FUTO_SWIPE_PATH"] = str(swipe_json)
    env["TEST_RUNNER_HEX_FUTO_REPORT_OUT"] = str(report_out)
    if args.ablate:
        env["TEST_RUNNER_HEX_FUTO_ABLATE"] = "1"

    subprocess.run(["sh", str(IOS_DIR / "scripts/fetch-cleanup-model.sh")], cwd=IOS_DIR, env=env, check=True)
    subprocess.run(["xcodegen", "generate"], cwd=IOS_DIR, env=env, check=True)

    destination = resolve_destination(args.destination)
    cmd = [
        "xcodebuild",
        "test",
        "-project",
        str(IOS_DIR / "HEXMobile.xcodeproj"),
        "-scheme",
        "HEXMobile",
        "-destination",
        destination,
        "-parallel-testing-enabled",
        "NO",
        "-only-testing:HEXMobileTests/SwipeDecoderTests",
        "-only-testing:HEXMobileTests/SwipeBenchmarkTests",
        "-only-testing:HEXMobileTests/SwipeHumanEvalTests",
    ]
    sim_dd = env.get("SIM_DD")
    if sim_dd:
        cmd.extend(["-derivedDataPath", sim_dd])
    if args.opt:
        cmd.append("SWIFT_OPTIMIZATION_LEVEL=-O")

    log_path = cache_dir / "xcodebuild-futo-eval.log"
    with log_path.open("w", encoding="utf-8") as log_file:
        code = subprocess.call(cmd, cwd=IOS_DIR, env=env, stdout=log_file, stderr=subprocess.STDOUT)

    log_text = log_path.read_text(encoding="utf-8", errors="replace")
    for line in log_text.splitlines():
        if line.startswith(("HEX-FUTO-", "HEX-PR2-SWIPE")):
            print(line)

    if code != 0:
        tail = "\n".join(log_text.splitlines()[-45:])
        print(f"xcodebuild exited with {code}; log tail ({log_path}):\n{tail}", file=sys.stderr)
        return code

    if report_out.exists():
        if args.show_misses:
            rep = json.loads(report_out.read_text(encoding="utf-8"))
            for m in rep.get("sampleMisses", [])[:40]:
                print(f"HEX-FUTO-MISS {m}")
        if args.json_out:
            Path(args.json_out).write_text(report_out.read_text(encoding="utf-8"), encoding="utf-8")

    if args.verify_clean:
        verify_repo_clean()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    fetch_p = sub.add_parser("fetch", help="Stream and cache MIT futo-org/swipe.futo.org subset in $TMPDIR")
    fetch_p.add_argument("--split", choices=tuple(SPLIT_FILES), default="dev")
    fetch_p.add_argument("--limit", type=int, default=5000)
    fetch_p.add_argument("--cache-dir", help="Override $TMPDIR/hex-futo-swipes cache folder")

    run_p = sub.add_parser("run", help="Run SwipeHumanEvalTests + SwipeBenchmarkTests on iOS Simulator")
    run_p.add_argument("--split", choices=tuple(SPLIT_FILES), default="dev")
    run_p.add_argument("--limit", type=int, default=5000)
    run_p.add_argument("--cache-dir", help="Override $TMPDIR/hex-futo-swipes cache folder")
    run_p.add_argument("--destination", help="xcodebuild destination (defaults to id=$SIM_UDID)")
    run_p.add_argument("--opt", action="store_true", help="Compile with SWIFT_OPTIMIZATION_LEVEL=-O")
    run_p.add_argument("--ablate", action="store_true", help="Run per-lever ablation passes")
    run_p.add_argument("--show-misses", action="store_true", help="Print sample miss diagnostics")
    run_p.add_argument("--verify-clean", action="store_true", help="Verify zero dataset files in git status")
    run_p.add_argument("--json-out", help="Optional path to copy structured JSON evaluation report")

    args = parser.parse_args()
    if args.command == "fetch":
        cache_dir = Path(args.cache_dir) if args.cache_dir else default_cache_dir()
        fetch_and_prepare(args.split, args.limit, cache_dir)
        return 0
    return run_eval(args)


if __name__ == "__main__":
    raise SystemExit(main())
