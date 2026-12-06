#!/usr/bin/env python3
"""Build-blocking cryptographic licence, teacher-lineage, and eval contamination firewall.

Validates training/lexicon manifests (`manifest.tsv` or `.json`) against Hex's verified
commercial-safe SPDX allowlist, blocks tainted datasets and restricted distillation
teachers, indexes all held-out benchmarks into cryptographic exact-sentence, 8-gram, and
rare-5-gram blocklists, scans candidate training corpora, and emits a reproducible
`<lang>.provenance.json` certificate atomically only when `violations == 0`,
`overlap_hits == 0`, and `documents_scanned > 0`.
"""
from __future__ import annotations

import argparse
import csv
from dataclasses import dataclass, field
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import unicodedata
from typing import Any, Iterable, Iterator, Sequence

THIS_DIR = Path(__file__).resolve().parent
REPO_ROOT = THIS_DIR.parents[1]
if str(THIS_DIR) not in sys.path:
    sys.path.insert(0, str(THIS_DIR))

from hextm_v3 import DEFAULT_ANDROID_MODELS, HextmV3  # noqa: E402

STRICT_SPDX_ALLOWLIST: frozenset[str] = frozenset({
    "Apache-2.0",
    "MIT",
    "CC-BY-4.0",
    "CC0-1.0",
})

APPROVED_TEACHERS: frozenset[str] = frozenset({
    "qwen/qwen3-30b-a3b-instruct-2507",
    "qwen/qwen3-32b",
    "allenai/olmo-2-0325-32b-instruct",
    "mistralai/mistral-small-3.1-24b-instruct-2503",
    "openai/gpt-oss-120b",
})

LEGACY_FILTER_ROLES: frozenset[str] = frozenset({
    "build-time-filter",
    "lexicon-filter",
    "spelling-filter",
})

# Canonical banned source/teacher/lineage rules:
# (rule_name, compact_substrings, exact_slug_tokens)
BANNED_LINEAGE_RULES: tuple[tuple[str, tuple[str, ...], tuple[str, ...]], ...] = (
    ("tatoeba", ("tatoeba",), ("tatoeba",)),
    ("ubuntu-dialogue", ("ubuntudialogue", "ubuntuirc"), ("ubuntu_dialogue",)),
    ("dailydialog", ("dailydialog",), ("dailydialog",)),
    ("empatheticdialogues", ("empatheticdialogues", "empatheticdialogue"), ("empatheticdialogues",)),
    ("dolly-15k", ("dolly15k", "databricksdolly"), ("dolly",)),
    ("sgd", ("schemaguideddialogue",), ("sgd",)),
    ("lmsys", ("lmsys",), ("lmsys",)),
    ("wildchat", ("wildchat",), ("wildchat",)),
    ("sharegpt", ("sharegpt",), ("sharegpt",)),
    ("nus-sms", ("nussms",), ("nussms",)),
    ("reddit", ("reddit",), ("reddit",)),
    ("pushshift", ("pushshift",), ("pushshift",)),
    ("smoltalk", ("smoltalk", "smolmagpie"), ("smoltalk",)),
    ("smollm2", ("smollm2",), ("smollm2",)),
    ("soda", ("allenaisoda",), ("soda",)),
    ("openorca", ("openorca",), ("openorca",)),
    ("ultrachat", ("ultrachat",), ("ultrachat",)),
    ("alpaca", ("alpaca", "stanfordalpaca"), ("alpaca",)),
    ("phi-3", ("phi3",), ("phi3",)),
    ("phi-4", ("phi4",), ("phi4",)),
    ("tulu-3", ("tulu3",), ("tulu3",)),
    ("llama-3", ("llama3", "llama2", "metallama"), ("llama", "llama3", "llama2")),
    ("gemma", ("gemma",), ("gemma",)),
    ("qwen2.5-72b", ("qwen2572b",), ()),
    ("gboard", ("gboard",), ("gboard",)),
    ("latinimegoogle", ("latinimegoogle", "libjnilatinimegoogle"), ("latinimegoogle",)),
    ("latinime", ("latinime", "libjnilatinime"), ("latinime",)),
    ("aosp", ("androidopensourceproject", "aosplatinime", "aospkeyboard", "aospdict"), ("aosp",)),
    ("swiftkey", ("swiftkey", "microsoftswiftkey"), ("swiftkey",)),
    ("quicktype", ("quicktype", "applequicktype"), ("quicktype",)),
    ("wikipedia", ("wikipedia",), ("wikipedia",)),
    ("wiktionary", ("wiktionary",), ("wiktionary",)),
    ("stackexchange", ("stackexchange",), ("stackexchange",)),
    ("opensubtitles", ("opensubtitles", "opensubtitle"), ("opensubtitles", "opensubtitle")),
    ("books3", ("books3",), ("books3",)),
    ("nkjp-unversioned", ("nkjp",), ("nkjp",)),
    ("cc-by-2.0", ("ccby20",), ()),
    ("cc-by-2.5", ("ccby25",), ()),
    ("non-commercial", ("noncommercial", "ccbync"), ()),
)

FORBIDDEN_LICENSE_TOKENS: frozenset[str] = frozenset({
    "nc", "noncommercial", "non-commercial", "sa", "sharealike", "share-alike",
    "nd", "noderivs", "noderivatives", "no-derivs", "no-derivatives",
    "unknown", "unlicensed", "proprietary", "custom", "research",
    "gpl", "agpl", "lgpl", "sspl", "copyleft", "fdl", "gfdl", "odbl",
    "cc-by-1.0", "cc-by-2.0", "cc-by-2.5",
})

FORBIDDEN_LICENSE_COMPACT_SUBSTRINGS: tuple[str, ...] = (
    "noncommercial", "sharealike", "noderivs", "noderivatives",
    "bync", "bysa", "bynd", "ncsa", "ncnd",
    "ccby10", "ccby20", "ccby25", "gplv", "agpl", "lgpl", "sspl",
)

HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
TOKEN_RE = re.compile(r"[a-z0-9]+(?:'[a-z0-9]+)*|[a-z0-9_./:@+-]+")
ARENA_PROMPT_RE = re.compile(r'\{\s*id:\s*"([^"]+)"[^}]*?\btext:\s*"([^"]+)"\s*\}')


def normalize_sentence(text: str) -> str:
    """Canonical sentence normalization for exact SHA-256 and n-gram indexing."""
    nfc = unicodedata.normalize("NFC", text)
    nfc = nfc.replace("\u2019", "'").replace("\u2018", "'").replace("\u201c", '"').replace("\u201d", '"')
    low = nfc.lower()
    # Replace punctuation outside internal apostrophes/URLs with spaces
    cleaned = re.sub(r"(?<![a-z0-9])'|'(?![a-z0-9])", " ", low)
    cleaned = re.sub(r"[^\w\s'/:.+-@]", " ", cleaned)
    tokens: list[str] = []
    for raw_tok in cleaned.split():
        tok = raw_tok.strip(".,!?;:()[]{}\"'")
        if tok:
            tokens.append(tok)
    return " ".join(tokens)


def tokenize_normalized(norm_sentence: str) -> list[str]:
    return norm_sentence.split() if norm_sentence else []


def sentence_sha256(norm_sentence: str) -> bytes:
    return hashlib.sha256(norm_sentence.encode("utf-8")).digest()


def ngram_digest16(tokens: Sequence[str]) -> bytes:
    return hashlib.sha256("\x1f".join(tokens).encode("utf-8")).digest()[:16]


def compact_alnum(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", "", text.lower())


def slug_tokens(text: str) -> set[str]:
    low = text.lower()
    parts = set(re.split(r"[^a-z0-9]+", low))
    # Also collapse hyphenated versioned names like phi-3 -> phi3, dolly-15k -> dolly15k
    parts.update(re.findall(r"[a-z]+-[0-9]+[a-z0-9]*", low))
    parts.update(s.replace("-", "") for s in re.findall(r"[a-z]+-[0-9]+[a-z0-9]*", low))
    parts.discard("")
    return parts


def detect_banned_lineage(value: str) -> str | None:
    if not value:
        return None
    comp = compact_alnum(value)
    toks = slug_tokens(value)
    for rule_name, comp_subs, exact_toks in BANNED_LINEAGE_RULES:
        for sub in comp_subs:
            if sub and sub in comp:
                return rule_name
        for et in exact_toks:
            if et in toks:
                return rule_name
    return None


def _has_valid_attribution(attribution: str) -> bool:
    cleaned = (attribution or "").strip()
    return bool(cleaned and cleaned.lower() not in ("false", "0", "no", "none", "null", "n/a"))


def validate_spdx_license(
    spdx: str,
    source_ident: str,
    role: str,
    attribution: str,
    allow_legacy_lexicon_tail: bool,
) -> str | None:
    """Return None if license is valid, or an actionable error reason."""
    raw = (spdx or "").strip()
    if not raw:
        return "missing SPDX license"

    low = raw.lower()
    lic_parts = set(re.split(r"[^a-z0-9]+", low))
    hyphen_norm = re.sub(r"-+", "-", re.sub(r"[\s_/]+", "-", low))
    comp_lic = compact_alnum(low)
    if (
        lic_parts & FORBIDDEN_LICENSE_TOKENS
        or any(tok in hyphen_norm for tok in FORBIDDEN_LICENSE_TOKENS if "-" in tok or "." in tok)
        or any(sub in comp_lic for sub in FORBIDDEN_LICENSE_COMPACT_SUBSTRINGS)
    ):
        return f"forbidden license '{raw}' (NC/SA/ND/CC-BY-2.0/CC-BY-2.5/unknown/proprietary/copyleft strictly banned)"

    has_attr = _has_valid_attribution(attribution)

    if raw in STRICT_SPDX_ALLOWLIST:
        if raw != "CC0-1.0" and not has_attr:
            return f"license '{raw}' requires non-empty attribution (only CC0-1.0 allows empty attribution)"
        return None

    if allow_legacy_lexicon_tail:
        comp_src = compact_alnum(source_ident)
        if raw == "CC-BY-3.0":
            if ("googlebooks" in comp_src or "booksngrams" in comp_src) and has_attr:
                return None
            return "CC-BY-3.0 is permitted under --allow-legacy-lexicon-tail ONLY for attributed Google Books Ngram"
        if raw == "BSD-2-Clause":
            if "polimorf" in comp_src and has_attr:
                return None
            return "BSD-2-Clause is permitted under --allow-legacy-lexicon-tail ONLY for attributed PoliMorf"
        if raw == "MPL-1.1":
            if "rlaes" in comp_src and role.strip().lower() in LEGACY_FILTER_ROLES and has_attr:
                return None
            return (
                "MPL-1.1 is permitted under --allow-legacy-lexicon-tail ONLY for attributed RLA-ES "
                "with role in {build-time-filter, lexicon-filter, spelling-filter}"
            )

    return f"license '{raw}' is not in verified SPDX allowlist {sorted(STRICT_SPDX_ALLOWLIST)}"


@dataclass
class ManifestEntry:
    source_id: str
    spdx_license: str
    sha256: str
    url: str = ""
    role: str = "training"
    teachers: list[str] = field(default_factory=list)
    lineage: str = ""
    attribution: str = ""
    corpus_path: str = ""
    name: str = ""
    notes: str = ""


def _entry_from_mapping(raw_map: dict[str, Any]) -> ManifestEntry:
    norm = {str(k or "").strip().lower(): v for k, v in raw_map.items()}
    raw_t = norm.get("teachers", norm.get("teacher", ""))
    teacher_items = re.split(r"[,;]", raw_t) if isinstance(raw_t, str) else [str(t) for t in (raw_t or [])]
    teachers = [t.strip() for t in teacher_items if t.strip() and t.strip().lower() != "none"]

    def pick(*keys: str, default: str = "") -> str:
        for k in keys:
            val = norm.get(k)
            if val is not None and str(val).strip():
                return str(val).strip()
        return default

    return ManifestEntry(
        source_id=pick("source_id", "id", "name"),
        spdx_license=pick("spdx_license", "license", "spdx"),
        sha256=pick("sha256").lower(),
        url=pick("url"),
        role=pick("role", default="training"),
        teachers=teachers,
        lineage=" ".join(dict.fromkeys(str(norm[k]).strip() for k in ("lineage", "parent") if str(norm.get(k) or "").strip())),
        attribution=pick("attribution", "attributed"),
        corpus_path=pick("corpus_path", "path", "file"),
        name=" ".join(dict.fromkeys(str(norm[k]).strip() for k in ("name", "id") if str(norm.get(k) or "").strip())),
        notes=" ".join(dict.fromkeys(str(norm[k]).strip() for k in ("notes", "note", "description") if str(norm.get(k) or "").strip())),
    )


def load_manifest(manifest_path: Path) -> tuple[str | None, list[ManifestEntry]]:
    """Parse `.tsv` or `.json` data manifest into normalized `ManifestEntry` items."""
    text = manifest_path.read_text(encoding="utf-8")
    if manifest_path.suffix.lower() == ".json":
        payload = json.loads(text)
        lang: str | None = None
        if isinstance(payload, dict):
            lang = payload.get("language")
            raw_items = payload.get("sources", [])
        elif isinstance(payload, list):
            raw_items = payload
        else:
            raise ValueError("JSON manifest must be an object with 'sources' or an array")
        for item in raw_items:
            if not isinstance(item, dict):
                raise ValueError("Each JSON manifest source must be an object")
        return lang, [_entry_from_mapping(item) for item in raw_items]

    lines = [ln for ln in text.splitlines() if ln.strip() and not ln.lstrip().startswith("#")]
    if not lines:
        return None, []
    return None, [_entry_from_mapping(row) for row in csv.DictReader(lines, delimiter="\t")]


def validate_manifest_entries(
    entries: Sequence[ManifestEntry],
    allow_legacy_lexicon_tail: bool,
    manifest_dir: Path | None = None,
    manifest_only: bool = False,
) -> list[str]:
    """Validate all manifest rows; return list of human-readable violation strings."""
    violations: list[str] = []
    if not entries:
        violations.append("manifest contains zero data sources")
        return violations

    for idx, entry in enumerate(entries):
        prefix = f"source[{idx}] ({entry.source_id or '<unnamed>'})"
        if not entry.source_id:
            violations.append(f"{prefix}: missing required source_id")

        if not HEX64_RE.match(entry.sha256):
            violations.append(f"{prefix}: missing or invalid 64-hex sha256 '{entry.sha256}'")

        # Check banned sources / lineages across all identifying, attribution, and notes fields
        for field_name, val in (
            ("source_id", entry.source_id),
            ("name", entry.name),
            ("url", entry.url),
            ("lineage", entry.lineage),
            ("attribution", entry.attribution),
            ("notes", entry.notes),
            ("corpus_path", entry.corpus_path),
        ):
            hit = detect_banned_lineage(val)
            if hit is not None:
                violations.append(f"{prefix}: field '{field_name}'='{val}' matches hard-blocked source/lineage '{hit}'")

        # Leipzig API guard (downloads are CC-BY-4.0, API/web are CC-BY-NC)
        if "leipzig" in compact_alnum(entry.source_id + " " + entry.url) and "/api" in entry.url.lower():
            violations.append(f"{prefix}: Leipzig Corpora API URLs are CC-BY-NC and banned; use SHA-pinned tarballs only")

        # Validate teachers if present or if synthetic/distilled role
        for t in entry.teachers:
            hit = detect_banned_lineage(t)
            if hit is not None:
                violations.append(f"{prefix}: teacher '{t}' matches hard-blocked lineage '{hit}'")
            elif t.lower() not in APPROVED_TEACHERS:
                violations.append(
                    f"{prefix}: unverified distillation teacher '{t}' (must be in approved Apache-2.0 teacher allowlist)"
                )

        if any(k in entry.role.lower() for k in ("synthetic", "distill")) and not entry.teachers:
            violations.append(f"{prefix}: synthetic/distilled role '{entry.role}' must declare approved teacher(s)")

        # Validate SPDX license & attribution requirements
        lic_err = validate_spdx_license(
            entry.spdx_license,
            f"{entry.source_id} {entry.name} {entry.url}",
            entry.role,
            entry.attribution,
            allow_legacy_lexicon_tail=allow_legacy_lexicon_tail,
        )
        if lic_err is not None:
            violations.append(f"{prefix}: {lic_err}")

        # Require an existing corpus_path + verified SHA-256 unless explicitly running --manifest-only
        if not entry.corpus_path:
            if not manifest_only:
                violations.append(
                    f"{prefix}: missing required corpus_path (required for provenance certification; "
                    "pass --manifest-only for metadata-only checks)"
                )
        else:
            cpath = Path(entry.corpus_path)
            if not cpath.is_absolute() and manifest_dir is not None:
                cpath = manifest_dir / cpath
            if not cpath.is_file():
                if not manifest_only:
                    violations.append(f"{prefix}: corpus_path '{cpath}' does not exist")
            elif HEX64_RE.match(entry.sha256):
                actual_sha = hashlib.sha256(cpath.read_bytes()).hexdigest()
                if actual_sha != entry.sha256:
                    violations.append(
                        f"{prefix}: file sha256 mismatch for '{cpath}' (expected {entry.sha256}, got {actual_sha})"
                    )

    return violations


@dataclass
class ContaminationIndex:
    exact_sentence_hashes: set[bytes] = field(default_factory=set)
    exact_8gram_hashes: set[bytes] = field(default_factory=set)
    rare_5gram_hashes: set[bytes] = field(default_factory=set)
    top5k_vocab: frozenset[str] = field(default_factory=frozenset)
    indexed_files: list[dict[str, Any]] = field(default_factory=list)

    def add_sentence(self, text: str) -> None:
        norm = normalize_sentence(text)
        if not norm:
            return
        self.exact_sentence_hashes.add(sentence_sha256(norm))
        tokens = tokenize_normalized(norm)
        n = len(tokens)
        if n >= 8:
            for i in range(n - 7):
                self.exact_8gram_hashes.add(ngram_digest16(tokens[i : i + 8]))
        if n >= 5:
            for i in range(n - 4):
                window = tokens[i : i + 5]
                if any(tok not in self.top5k_vocab for tok in window):
                    self.rare_5gram_hashes.add(ngram_digest16(window))


def load_top5k_vocab(language: str = "en", top5k_words: Iterable[str] | None = None) -> frozenset[str]:
    if top5k_words is not None:
        return frozenset(w.lower() for w in top5k_words)
    hextm_path = DEFAULT_ANDROID_MODELS / f"{language}.hextm"
    if not hextm_path.is_file():
        hextm_path = DEFAULT_ANDROID_MODELS / "en.hextm"
    if hextm_path.is_file():
        return frozenset(HextmV3(hextm_path).top_k_frequent_words(5000))
    return frozenset()


def _iter_holdout_sentences_from_file(path: Path) -> Iterator[str]:
    name = path.name.lower()
    if name.endswith(".tsv.gz"):
        with gzip.open(path, "rt", encoding="utf-8") as f:
            for line in f:
                parts = line.rstrip("\n").split("\t")
                if len(parts) >= 3:
                    yield parts[2]
        return
    if name.startswith("accent-") and name.endswith(".tsv"):
        for line in path.read_text(encoding="utf-8").splitlines():
            parts = line.split("\t")
            if len(parts) >= 3:
                yield parts[2]
        return
    if name == "critical-cases.json":
        data = json.loads(path.read_text(encoding="utf-8"))
        for cases in data.values():
            for entry in cases:
                if len(entry) >= 3:
                    yield str(entry[1])
                    yield str(entry[2])
        return
    if name.endswith(".jsonl"):
        for line in path.read_text(encoding="utf-8").splitlines():
            s = line.strip()
            if not s:
                continue
            obj = json.loads(s)
            for key in ("expected", "typed", "reference", "text", "prompt", "input"):
                val = obj.get(key)
                if isinstance(val, str) and val.strip():
                    yield val
        return
    if name == "prompts.ts":
        raw = path.read_text(encoding="utf-8")
        for _pid, ptext in ARENA_PROMPT_RE.findall(raw):
            yield ptext
        return
    # Generic plain text / tsv fallback for --extra-holdout
    opener = gzip.open if name.endswith(".gz") else open
    with opener(path, "rt", encoding="utf-8") as f:
        for line in f:
            s = line.strip()
            if s:
                yield s


def default_holdout_paths(
    repo_root: Path = REPO_ROOT,
    arena_root: Path | None = None,
) -> list[Path]:
    paths: list[Path] = []
    held_dir = repo_root / "android/benchmark/typing/held-out"
    if held_dir.is_dir():
        paths.extend(sorted(held_dir.glob("*.tsv.gz")))
        paths.extend(sorted(held_dir.glob("accent-*.tsv")))
    crit = repo_root / "android/benchmark/typing/critical-cases.json"
    if crit.is_file():
        paths.append(crit)
    suites_dir = repo_root / "tools/typing-lm/eval-suites"
    if suites_dir.is_dir():
        paths.extend(sorted(suites_dir.glob("*.jsonl")))
    if arena_root is None:
        env_arena = os.environ.get("HEX_TYPING_ARENA_DIR")
        if env_arena:
            arena_root = Path(env_arena)
    if arena_root is not None:
        arena_prompts = arena_root / "src/prompts.ts"
        if arena_prompts.is_file():
            paths.append(arena_prompts)
    return paths


def build_contamination_index(
    language: str = "en",
    holdout_paths: Sequence[Path] | None = None,
    extra_holdout_paths: Sequence[Path] = (),
    top5k_words: Iterable[str] | None = None,
) -> ContaminationIndex:
    top5k = load_top5k_vocab(language=language, top5k_words=top5k_words)
    index = ContaminationIndex(top5k_vocab=top5k)
    base_paths = list(holdout_paths) if holdout_paths is not None else default_holdout_paths()
    seen_paths: set[Path] = set()

    for raw_p in [*base_paths, *extra_holdout_paths]:
        p = raw_p.resolve()
        if p in seen_paths or not p.is_file():
            continue
        seen_paths.add(p)
        file_sha = hashlib.sha256(p.read_bytes()).hexdigest()
        sent_count = 0
        for sent in _iter_holdout_sentences_from_file(p):
            index.add_sentence(sent)
            sent_count += 1
        try:
            display_label = str(p.relative_to(REPO_ROOT))
        except ValueError:
            display_label = p.name
        index.indexed_files.append({
            "label": display_label,
            "sha256": file_sha,
            "sentences_indexed": sent_count,
        })
    return index


def _iter_json_strings(root: Any) -> Iterator[str]:
    """Recursively yield all non-empty string leaf values from nested dicts and lists."""
    stack: list[Any] = [root]
    while stack:
        node = stack.pop()
        if isinstance(node, str):
            if node.strip():
                yield node
        elif isinstance(node, dict):
            for val in reversed(list(node.values())):
                stack.append(val)
        elif isinstance(node, list):
            for item in reversed(node):
                stack.append(item)


def _iter_corpus_records(path: Path) -> Iterator[tuple[int, str]]:
    name = path.name.lower()
    is_gz = name.endswith(".gz")
    stem_name = name[:-3] if is_gz else name
    opener = gzip.open if is_gz else open
    yielded = 0
    with opener(path, "rt", encoding="utf-8") as f:
        for line_no, raw_line in enumerate(f, start=1):
            s = raw_line.strip()
            if not s:
                continue
            if stem_name.endswith(".jsonl"):
                obj = json.loads(s)
                for leaf in _iter_json_strings(obj):
                    yielded += 1
                    yield line_no, leaf
                continue
            if stem_name.endswith(".tsv"):
                for col in raw_line.rstrip("\n").split("\t"):
                    if col.strip():
                        yielded += 1
                        yield line_no, col
                continue
            yielded += 1
            yield line_no, s
    if yielded == 0:
        raise ValueError(f"Corpus file yielded 0 extractable text records: {path}")


@dataclass(frozen=True)
class OverlapHit:
    corpus_label: str
    line_number: int
    match_kind: str  # exact_sentence | exact_8gram | rare_5gram
    match_digest_hex: str


def _empty_scan_summary() -> dict[str, Any]:
    return {
        "documents_scanned": 0,
        "tokens_scanned": 0,
        "overlap_hits": 0,
        "exact_sentence_hits": 0,
        "exact_8gram_hits": 0,
        "rare_5gram_hits": 0,
        "sample_hits": [],
    }


def scan_corpus_files(
    index: ContaminationIndex,
    corpus_paths: Sequence[Path],
    max_recorded_hits: int = 50,
) -> dict[str, Any]:
    docs_scanned = 0
    tokens_scanned = 0
    exact_sentence_hits = 0
    exact_8gram_hits = 0
    rare_5gram_hits = 0
    recorded: list[dict[str, Any]] = []

    for cpath in corpus_paths:
        if not cpath.is_file():
            raise FileNotFoundError(f"Corpus file does not exist: {cpath}")
        label = cpath.name
        file_docs_scanned = 0
        for line_no, text in _iter_corpus_records(cpath):
            # Split multi-sentence turns on newlines / sentence terminators while also checking full line
            segments = [text]
            if any(p in text for p in (". ", "! ", "? ", "\n")):
                segments.extend(re.split(r"(?<=[.!?])\s+|\n+", text))

            seen_norms: set[str] = set()
            for idx_seg, seg in enumerate(segments):
                norm = normalize_sentence(seg)
                if not norm or norm in seen_norms:
                    continue
                seen_norms.add(norm)
                tokens = tokenize_normalized(norm)
                if idx_seg == 0 and any(ch.isalnum() for ch in norm):
                    docs_scanned += 1
                    file_docs_scanned += 1
                    tokens_scanned += len(tokens)

                s_hash = sentence_sha256(norm)
                if s_hash in index.exact_sentence_hashes:
                    exact_sentence_hits += 1
                    if len(recorded) < max_recorded_hits:
                        recorded.append({
                            "corpus": label,
                            "line": line_no,
                            "kind": "exact_sentence",
                            "digest": s_hash.hex()[:32],
                        })

                if idx_seg > 0:
                    continue  # Sliding windows on full turn cover all sub-segments once

                n = len(tokens)
                if n >= 8:
                    for i in range(n - 7):
                        dg8 = ngram_digest16(tokens[i : i + 8])
                        if dg8 in index.exact_8gram_hashes:
                            exact_8gram_hits += 1
                            if len(recorded) < max_recorded_hits:
                                recorded.append({
                                    "corpus": label,
                                    "line": line_no,
                                    "kind": "exact_8gram",
                                    "digest": dg8.hex(),
                                })

                if n >= 5:
                    for i in range(n - 4):
                        win5 = tokens[i : i + 5]
                        if any(tok not in index.top5k_vocab for tok in win5):
                            dg5 = ngram_digest16(win5)
                            if dg5 in index.rare_5gram_hashes:
                                rare_5gram_hits += 1
                                if len(recorded) < max_recorded_hits:
                                    recorded.append({
                                        "corpus": label,
                                        "line": line_no,
                                        "kind": "rare_5gram",
                                        "digest": dg5.hex(),
                                    })

        if file_docs_scanned == 0:
            raise ValueError(f"Corpus file yielded 0 normalized documents: {cpath}")

    total_hits = exact_sentence_hits + exact_8gram_hits + rare_5gram_hits
    return {
        "documents_scanned": docs_scanned,
        "tokens_scanned": tokens_scanned,
        "overlap_hits": total_hits,
        "exact_sentence_hits": exact_sentence_hits,
        "exact_8gram_hits": exact_8gram_hits,
        "rare_5gram_hits": rare_5gram_hits,
        "sample_hits": recorded,
    }


def _atomic_write_text(target: Path, content: str) -> None:
    """Write `content` to a temp file in `target.parent`, fsync, and atomically `os.replace`."""
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{target.name}.",
        suffix=".tmp",
        dir=str(target.parent),
    )
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(content)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_path, target)
    except BaseException:
        tmp_path.unlink(missing_ok=True)
        raise


def run_firewall(
    manifest_path: Path,
    language: str = "en",
    corpus_paths: Sequence[Path] = (),
    output_provenance: Path | None = None,
    allow_legacy_lexicon_tail: bool = False,
    holdout_paths: Sequence[Path] | None = None,
    extra_holdout_paths: Sequence[Path] = (),
    top5k_words: Iterable[str] | None = None,
    manifest_only: bool = False,
) -> tuple[int, dict[str, Any]]:
    """Run full manifest + cryptographic holdout scan. Returns `(exit_code, report_dict)`."""
    manifest_bytes = manifest_path.read_bytes()
    manifest_sha = hashlib.sha256(manifest_bytes).hexdigest()
    manifest_lang, entries = load_manifest(manifest_path)
    effective_lang = manifest_lang or language

    violations = validate_manifest_entries(
        entries,
        allow_legacy_lexicon_tail=allow_legacy_lexicon_tail,
        manifest_dir=manifest_path.parent,
        manifest_only=manifest_only,
    )

    if manifest_only and output_provenance is not None:
        violations.append(
            "--manifest-only refuses to emit a provenance certificate (--output/--out is forbidden with --manifest-only)"
        )

    sources_summary = [
        {
            "source_id": e.source_id,
            "spdx_license": e.spdx_license,
            "sha256": e.sha256,
            "url": e.url,
            "role": e.role,
            "teachers": sorted(e.teachers),
            "attributed": _has_valid_attribution(e.attribution),
        }
        for e in entries
    ]

    if manifest_only:
        if violations:
            return 1, {
                "status": "FAIL",
                "exit_code": 1,
                "language": effective_lang,
                "manifest_violations": violations,
                "scan_summary": _empty_scan_summary(),
            }
        return 0, {
            "status": "MANIFEST_ONLY",
            "language": effective_lang,
            "allow_legacy_lexicon_tail": allow_legacy_lexicon_tail,
            "manifest_sha256": manifest_sha,
            "sources": sources_summary,
            "provenance_emitted": False,
        }

    index = build_contamination_index(
        language=effective_lang,
        holdout_paths=holdout_paths,
        extra_holdout_paths=extra_holdout_paths,
        top5k_words=top5k_words,
    )
    if not index.exact_sentence_hashes:
        violations.append("holdout contamination index is empty; refusing unguarded build")

    all_corpora: list[Path] = []
    seen_corpora: set[Path] = set()
    for entry in entries:
        if entry.corpus_path:
            cp = Path(entry.corpus_path)
            if not cp.is_absolute():
                cp = manifest_path.parent / cp
            if cp.resolve() not in seen_corpora:
                seen_corpora.add(cp.resolve())
                all_corpora.append(cp)
    for cp in corpus_paths:
        if cp.resolve() not in seen_corpora:
            seen_corpora.add(cp.resolve())
            all_corpora.append(cp)

    scan = _empty_scan_summary()
    if not all_corpora:
        violations.append("zero corpus files provided; refusing to emit 0-document provenance certificate")
    elif all(cp.is_file() for cp in all_corpora):
        try:
            scan = scan_corpus_files(index, all_corpora)
        except (OSError, ValueError) as exc:
            violations.append(str(exc))
    else:
        for cp in all_corpora:
            if not cp.is_file():
                violations.append(f"corpus file does not exist: '{cp}'")

    if scan["documents_scanned"] <= 0 and not violations:
        violations.append("zero documents scanned; refusing to emit PASS provenance certificate")

    if violations or scan["overlap_hits"] > 0:
        exit_code = 1 if violations else 2
        failure = {
            "status": "FAIL",
            "exit_code": exit_code,
            "language": effective_lang,
            "manifest_violations": violations,
            "scan_summary": scan,
        }
        return exit_code, failure

    top5k_digest = hashlib.sha256(
        "\n".join(sorted(index.top5k_vocab)).encode("utf-8")
    ).hexdigest()
    holdout_manifest_digest = hashlib.sha256(
        json.dumps(index.indexed_files, sort_keys=True).encode("utf-8")
    ).hexdigest()

    cert_body: dict[str, Any] = {
        "schema_version": 1,
        "status": "PASS",
        "language": effective_lang,
        "allow_legacy_lexicon_tail": allow_legacy_lexicon_tail,
        "allowed_spdx": sorted(STRICT_SPDX_ALLOWLIST),
        "manifest_sha256": manifest_sha,
        "sources": sources_summary,
        "holdout_index": {
            "files_indexed": len(index.indexed_files),
            "files": index.indexed_files,
            "holdout_files_manifest_sha256": holdout_manifest_digest,
            "exact_sentence_hashes": len(index.exact_sentence_hashes),
            "exact_8gram_hashes": len(index.exact_8gram_hashes),
            "rare_5gram_hashes": len(index.rare_5gram_hashes),
            "top5k_vocab_size": len(index.top5k_vocab),
            "top5k_vocab_sha256": top5k_digest,
        },
        "scan_summary": {
            "documents_scanned": scan["documents_scanned"],
            "tokens_scanned": scan["tokens_scanned"],
            "overlap_hits": 0,
            "exact_sentence_hits": 0,
            "exact_8gram_hits": 0,
            "rare_5gram_hits": 0,
        },
    }
    canonical_bytes = json.dumps(cert_body, sort_keys=True, separators=(",", ":")).encode("utf-8")
    cert_body["certificate_sha256"] = hashlib.sha256(canonical_bytes).hexdigest()

    if output_provenance is not None:
        _atomic_write_text(
            output_provenance,
            json.dumps(cert_body, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
        )
    return 0, cert_body


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True, help="Path to manifest.tsv or manifest.json")
    parser.add_argument("--lang", default="en", help="Language code (e.g., en, es, de, fr, pl, pt, it, nb)")
    parser.add_argument("--corpus", type=Path, nargs="*", default=(), help="Candidate training corpus files to scan")
    parser.add_argument("--output", "--out", dest="output", type=Path, default=None, help="Output <lang>.provenance.json path")
    parser.add_argument(
        "--manifest-only",
        action="store_true",
        help="Validate manifest metadata only without scanning corpora; refuses to write a provenance certificate",
    )
    parser.add_argument(
        "--allow-legacy-lexicon-tail",
        action="store_true",
        help="Permit attributed CC-BY-3.0 Google Books, BSD-2-Clause PoliMorf, and MPL-1.1 RLA-ES build-time filter",
    )
    parser.add_argument(
        "--extra-holdout",
        type=Path,
        nargs="*",
        default=(),
        help="Additional holdout files to index",
    )
    args = parser.parse_args(argv)

    out_path = args.output if args.manifest_only else (args.output or Path(f"{args.lang}.provenance.json"))
    code, report = run_firewall(
        manifest_path=args.manifest,
        language=args.lang,
        corpus_paths=args.corpus,
        output_provenance=out_path,
        allow_legacy_lexicon_tail=args.allow_legacy_lexicon_tail,
        extra_holdout_paths=args.extra_holdout,
        manifest_only=args.manifest_only,
    )
    if code != 0:
        sys.stderr.write(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
        return code
    if args.manifest_only:
        print(
            f"FIREWALL MANIFEST-ONLY [{report['language']}]: {len(report['sources'])} sources verified "
            "(no provenance certificate emitted)"
        )
        return 0
    print(
        f"FIREWALL PASS [{report['language']}]: {len(report['sources'])} sources verified, "
        f"{report['scan_summary']['documents_scanned']} docs scanned, overlap_hits=0 -> {out_path}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())