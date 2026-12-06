#!/usr/bin/env python3
"""Pure-Python HXTM v3 binary reader, next-word predictor, and batch evaluation oracle.

Supports reading `.hextm` v3 models and their `.valid`, `.capitals`, `.spellings`, and
`never-suggest.tsv` sidecars with zero third-party dependencies, plus optional host-JVM
delegation to the exact Kotlin `SpatialDecoder`/`TypingWord` when JDK + Kotlin stdlib
are available. Also exposes `--batch` JSONL mode for Crucible harness evaluation.
"""
from __future__ import annotations

import argparse
from bisect import bisect_left
from dataclasses import dataclass
import json
import math
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import unicodedata
from typing import Iterable, Sequence

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_ANDROID_MODELS = REPO_ROOT / "android/app/src/main/assets/typing"
DEFAULT_IOS_MODELS = REPO_ROOT / "ios/HEXKeyboard/TypingModel"

SHORTHAND_EN = frozenset(
    "ok okay ty thx pls plz tmrw tbh idk imo imho lol lmao omg brb btw afaik fyi nvm rn irl jk np "
    "yw smh ikr ngl fr gg dm pr prs ci ui ux ios macos api apis url urls json sql ssh cli gpu cpu "
    "ram sdk hex wisp seer rune kit gonna wanna gotta kinda sorta yeah yep nope nah hey yo".split()
)

ENGLISH_FIXES: dict[str, str] = {
    "i": "I", "im": "I'm", "ive": "I've",
    "dont": "don't", "cant": "can't", "wont": "won't",
    "didnt": "didn't", "doesnt": "doesn't", "isnt": "isn't",
    "arent": "aren't", "wasnt": "wasn't", "werent": "weren't",
    "hasnt": "hasn't", "havent": "haven't", "hadnt": "hadn't",
    "wouldnt": "wouldn't", "couldnt": "couldn't", "shouldnt": "shouldn't",
    "mustnt": "mustn't", "neednt": "needn't", "youre": "you're",
    "youve": "you've", "youd": "you'd", "youll": "you'll",
    "theyre": "they're", "theyve": "they've", "theyd": "they'd",
    "theyll": "they'll", "weve": "we've", "shes": "she's",
    "hes": "he's", "itll": "it'll", "thats": "that's",
    "theres": "there's", "heres": "here's", "wheres": "where's",
    "whos": "who's", "whats": "what's", "hows": "how's",
    "whens": "when's", "whys": "why's", "aint": "ain't",
    "yall": "y'all", "oclock": "o'clock", "maam": "ma'am",
    "cmon": "c'mon", "wouldve": "would've", "couldve": "could've",
    "shouldve": "should've", "mightve": "might've", "mustve": "must've",
    "itd": "it'd", "thatd": "that'd", "whod": "who'd", "thered": "there'd",
    "whatd": "what'd", "howd": "how'd", "hed": "he'd", "thatll": "that'll",
    "wholl": "who'll", "therell": "there'll", "whatll": "what'll", "shant": "shan't",
    "mightnt": "mightn't",
    "teh": "the", "hte": "the", "taht": "that", "thta": "that",
    "adn": "and", "nad": "and", "wiht": "with", "iwth": "with",
    "waht": "what", "hwat": "what", "wich": "which", "whcih": "which",
    "thier": "their", "theri": "their", "recieve": "receive",
    "definately": "definitely", "seperate": "separate", "occured": "occurred",
    "untill": "until", "abotu": "about", "baout": "about",
    "becuase": "because", "beacuse": "because", "jsut": "just", "jstu": "just",
    "knwo": "know", "konw": "know", "tiem": "time", "tmie": "time",
    "shoudl": "should", "hsould": "should", "woudl": "would", "owuld": "would",
    "coudl": "could", "oculd": "could", "ahve": "have", "hvae": "have",
    "maek": "make", "mkae": "make", "thign": "thing", "hting": "thing",
    "peopel": "people", "poeple": "people", "workign": "working", "goign": "going",
    "doign": "doing", "runnign": "running", "comign": "coming",
    "thnaks": "thanks", "htanks": "thanks", "plase": "please", "pleaes": "please",
    "yuor": "your", "yoru": "your", "yuo": "you", "oyu": "you", "fomr": "from",
    "verry": "very", "evrey": "every", "realyl": "really", "realy": "really",
    "actualyl": "actually", "probalby": "probably", "tomorow": "tomorrow",
    "tommorow": "tomorrow", "tonihgt": "tonight", "tongiht": "tonight",
    "mesasge": "message", "messgae": "message", "keybaord": "keyboard",
    "keboard": "keyboard", "iphnoe": "iPhone", "ipohne": "iPhone",
}

CONTEXT_GROUPS_EN: tuple[tuple[str, ...], ...] = (
    ("id", "I'd"), ("ill", "I'll"), ("hell", "he'll"), ("shell", "she'll"),
    ("wed", "we'd"), ("lets", "let's"), ("well", "we'll"),
    ("its", "it's"), ("your", "you're"), ("there", "their", "they're"), ("then", "than"),
)
CONTEXT_GROUP_OF_EN: dict[str, tuple[str, ...]] = {
    member.lower(): group for group in CONTEXT_GROUPS_EN for member in group
}
CONTEXT_EXPANSIONS_EN: dict[str, tuple[tuple[str, ...], ...]] = {
    "i'd": (("i", "would"), ("i", "had")),
    "i'll": (("i", "will"),),
    "he'll": (("he", "will"),),
    "she'll": (("she", "will"),),
    "we'd": (("we", "would"), ("we", "had")),
    "let's": (("let", "us"),),
    "we'll": (("we", "will"),),
    "it's": (("it", "is"), ("it", "has")),
    "you're": (("you", "are"),),
    "they're": (("they", "are"),),
}
RICH_FOLLOWERS_EN = frozenset(("will", "would", "had", "us"))

SENTENCE_STARTERS_EN = ("I", "the", "I'm")
CLAUSE_STARTERS_EN = ("I", "but", "and")
COMMON_WORDS_EN = ("the", "to", "and", "a", "I", "of")


def _fold_accents(text: str) -> str:
    return "".join(
        ch for ch in unicodedata.normalize("NFD", text) if not ("\u0300" <= ch <= "\u036f")
    )


@dataclass(frozen=True)
class KeyGeom:
    centres: dict[str, tuple[float, float]]
    pitch_x: float
    pitch_y: float
    space_rect: tuple[float, float, float, float]
    bottom_y: float


def english_key_geometry() -> KeyGeom:
    pitch = 39.5
    rows = ("qwertyuiop", "asdfghjkl", "zxcvbnm")
    centres: dict[str, tuple[float, float]] = {}
    for r, letters in enumerate(rows):
        y = 66.5 + 56.0 * r
        for i, ch in enumerate(letters):
            x = 201.0 + (i - (len(letters) - 1) / 2.0) * pitch
            centres[ch] = (x, y)
    return KeyGeom(
        centres=centres,
        pitch_x=pitch,
        pitch_y=56.0,
        space_rect=(64.76, 212.0, 303.1, 257.0),
        bottom_y=66.5 + 56.0 * 2,
    )


class HextmV3:
    """In-memory reader for HXTM v3 binary language models and sidecars."""

    def __init__(self, model_path: Path | str, sidecar_dir: Path | str | None = None) -> None:
        self.model_path = Path(model_path)
        raw = self.model_path.read_bytes()
        magic, version, words_n, pairs_n, blob_bytes, alphabet_n = struct.unpack_from("<6I", raw, 0)
        if magic != 0x4D545848 or version != 3:
            raise ValueError(f"Unsupported HXTM header in {self.model_path}: magic={magic:#x}, v={version}")
        lang_bytes = bytes(b for b in raw[24:28] if b != 0)
        self.language = lang_bytes.decode("ascii")
        self.words_count = words_n
        self.pairs_count = pairs_n
        self.alphabet_count = alphabet_n

        chars = [""] * (alphabet_n + 1)
        bases = [0] * (alphabet_n + 1)
        codes: dict[str, int] = {}
        for i in range(alphabet_n):
            scalar, code, base = struct.unpack_from("<IBB", raw, 28 + 8 * i)
            ch = chr(scalar)
            chars[code] = ch
            bases[code] = base
            codes[ch] = code
        self.chars = chars
        self.bases = bases
        self.codes = codes

        starts_off = 28 + 8 * alphabet_n
        offsets = struct.unpack_from(f"<{words_n + 1}I", raw, starts_off)
        uni_off = starts_off + 4 * (words_n + 1)
        self.uni_bytes = raw[uni_off : uni_off + words_n]
        rows_off = (uni_off + words_n + 3) & -4
        self.row_ptrs = struct.unpack_from(f"<{words_n + 1}I", raw, rows_off)
        sec_off = rows_off + 4 * (words_n + 1)
        self.seconds = struct.unpack_from(f"<{pairs_n}I", raw, sec_off)
        bi_off = sec_off + 4 * pairs_n
        self.bi_bytes = raw[bi_off : bi_off + pairs_n]
        blob_off = bi_off + pairs_n
        if blob_off + blob_bytes != len(raw):
            raise ValueError(f"Corrupt HXTM size in {self.model_path}")

        words: list[str] = []
        word_to_id: dict[str, int] = {}
        for i in range(words_n):
            w = "".join(chars[c] for c in raw[blob_off + offsets[i] : blob_off + offsets[i + 1]])
            words.append(w)
            word_to_id[w] = i
        self.words = words
        self.word_to_id = word_to_id

        sdir = Path(sidecar_dir) if sidecar_dir is not None else self.model_path.parent
        self.valid_words: dict[str, int | None] = {}
        valid_path = sdir / f"{self.language}.valid"
        if valid_path.is_file():
            for line in valid_path.read_text(encoding="utf-8").splitlines():
                if not line:
                    continue
                if "\t" in line:
                    w, c_str = line.split("\t", 1)
                    self.valid_words[w] = int(c_str)
                else:
                    self.valid_words[line] = None

        self.capitals: dict[str, int] = {}
        cap_path = sdir / f"{self.language}.capitals"
        if cap_path.is_file():
            for line in cap_path.read_text(encoding="utf-8").splitlines():
                if "\t" in line:
                    w, pct = line.split("\t", 1)
                    self.capitals[w] = int(pct)

        self.spellings: dict[str, str] = {}
        sp_path = sdir / f"{self.language}.spellings"
        if sp_path.is_file():
            for line in sp_path.read_text(encoding="utf-8").splitlines():
                if "\t" in line:
                    w, sp = line.split("\t", 1)
                    self.spellings[w] = sp

        self.never_suggest: set[str] = set()
        ns_path = sdir / "never-suggest.tsv"
        if not ns_path.is_file():
            alt_ns = REPO_ROOT / "ios/HEXShared/FullKeyboard/never-suggest.tsv"
            if alt_ns.is_file():
                ns_path = alt_ns
        if ns_path.is_file():
            for line in ns_path.read_text(encoding="utf-8").splitlines():
                s = line.strip()
                if not s or s.startswith("#"):
                    continue
                parts = s.split("\t")
                if len(parts) >= 2 and parts[0] in (self.language, "*"):
                    self.never_suggest.add(parts[1].lower())

        # Precompute top unigram indices for fast completion/next-word fill
        self._top_unigram_ids = [
            idx
            for idx in sorted(range(words_n), key=lambda idx: (self.uni_bytes[idx], self.words[idx]))
            if self.words[idx] not in self.never_suggest
        ][:32]

    def index(self, word: str) -> int:
        return self.word_to_id.get(word, -1)

    def unigram_cost(self, word_id: int) -> float:
        return self.uni_bytes[word_id] * 0.125

    def pair_slot(self, prev_id: int, word_id: int) -> int:
        if prev_id < 0 or prev_id >= self.words_count:
            return -1
        lo = self.row_ptrs[prev_id]
        hi = self.row_ptrs[prev_id + 1]
        pos = bisect_left(self.seconds, word_id, lo, hi)
        return pos if pos < hi and self.seconds[pos] == word_id else -1

    def pair_cost(self, prev_id: int, word_id: int) -> float:
        slot = self.pair_slot(prev_id, word_id)
        return self.bi_bytes[slot] * 0.125 if slot >= 0 else -1.0

    def language_cost(self, prev_id: int, word_id: int) -> float:
        backoff = 0.92 + self.uni_bytes[word_id] * 0.125
        slot = self.pair_slot(prev_id, word_id)
        if slot >= 0:
            return min(backoff, self.bi_bytes[slot] * 0.125)
        return backoff

    def cost_str(self, word: str, previous: str | None) -> float | None:
        wid = self.index(word)
        if wid < 0:
            return None
        pid = self.index(previous) if previous else -1
        return self.language_cost(pid, wid)

    def has_pair(self, first: str, second: str) -> bool:
        a = self.index(first)
        b = self.index(second)
        return a >= 0 and b >= 0 and self.pair_slot(a, b) >= 0

    def valid_literal(self, word: str) -> bool:
        return word in self.valid_words

    def valid_cost(self, word: str) -> float | None:
        if word not in self.valid_words:
            return None
        val = self.valid_words[word]
        return (0.92 + val * 0.125) if val is not None and 0 <= val <= 255 else None

    def known(self, word: str) -> bool:
        low = word.lower().replace("\u2019", "'")
        return (
            low in self.word_to_id
            or low in self.valid_words
            or self.capitals.get(low, -1) >= 0
            or (self.language == "en" and low in SHORTHAND_EN)
        )

    def top_k_frequent_words(self, k: int = 5000) -> set[str]:
        ranked = sorted(range(self.words_count), key=lambda i: (self.uni_bytes[i], i))
        return {self.words[i] for i in ranked[: min(k, self.words_count)]}

    def model_cased(self, word: str) -> str:
        low = word.lower().replace("\u2019", "'")
        if self.language == "en" and (low == "i" or low.startswith("i'")):
            return "I" + word[1:]
        if len(low) < 2:
            return word
        if low in self.spellings:
            return self.spellings[low]
        if word == low and self.capitals.get(low, -1) >= 95:
            return word[0].upper() + word[1:]
        return word

    def next_words(self, before_text: str, limit: int = 3) -> list[str]:
        """Exact mirror of TypingWord.predictions(before) for next-word strip MRR@3."""
        text = before_text
        if text and (text[-1].isalpha() or text[-1] in ("'", "\u2019")):
            text = text + " "
        stripped = text.rstrip(" \t")
        starts_sent = (
            not stripped
            or stripped.endswith("\n")
            or stripped.rstrip("\"'’”)]").endswith((".", "!", "?"))
        )
        if starts_sent:
            raw = list(SENTENCE_STARTERS_EN)
        elif not text or not text[-1].isspace():
            return []
        elif text[:-1] and text[:-1][-1] in ",;:)\"'\u201d\u2019\u2014":
            raw = list(CLAUSE_STARTERS_EN)
        else:
            body = text[:-1]
            m = re.search(r"([A-Za-z]+(?:['\u2019][A-Za-z]+)*)$", body)
            if not m:
                return []
            start_pos = m.start()
            if start_pos > 0 and (body[start_pos - 1] in "@/.#_-:" or body[start_pos - 1].isdigit()):
                return []
            prev_tok = m.group(1).lower().replace("\u2019", "'")
            pid = self.index(prev_tok)
            best_slots: list[tuple[int, int]] = []
            if pid >= 0:
                for slot in range(self.row_ptrs[pid], self.row_ptrs[pid + 1]):
                    sec_id = self.seconds[slot]
                    sec_w = self.words[sec_id]
                    if sec_w in self.never_suggest:
                        continue
                    best_slots.append((self.bi_bytes[slot], sec_id))
                best_slots.sort(key=lambda x: x[0])
            candidates = [self.words[sec_id] for _, sec_id in best_slots[:limit]]
            for cw in COMMON_WORDS_EN:
                if cw.lower() != prev_tok and cw.lower() not in self.never_suggest:
                    candidates.append(cw)
            raw = candidates

        out: list[str] = []
        for w in raw:
            shown = (w[0].upper() + w[1:]) if starts_sent and w else self.model_cased(w)
            if not any(existing.lower() == shown.lower() for existing in out):
                out.append(shown)
            if len(out) >= limit:
                break
        return out

    def context_choice(
        self,
        word: str,
        previous: str | None,
        next_word: str | None,
        starts_sentence: bool,
    ) -> str | None:
        if self.language != "en":
            return None
        low = word.lower()
        group = CONTEXT_GROUP_OF_EN.get(low)
        if not group:
            return None

        def score_member(candidate: str) -> float:
            expanded = CONTEXT_EXPANSIONS_EN.get(candidate.lower())
            seqs = expanded if expanded is not None else ((candidate.lower(),),)
            best = math.inf
            for seq in seqs:
                c0 = self.cost_str(seq[0], previous)
                total = c0 if c0 is not None else 15.0
                for k in range(1, len(seq)):
                    ck = self.cost_str(seq[k], seq[k - 1])
                    total += ck if ck is not None else 15.0
                if next_word is not None:
                    last = seq[-1]
                    cn = self.cost_str(next_word, last)
                    total += cn if cn is not None else 15.0
                    if last in RICH_FOLLOWERS_EN and not self.has_pair(last, next_word):
                        total += 5.0
                if total < best:
                    best = total
            return (best - 3.0) if (expanded is not None and starts_sentence) else best

        own = score_member(word)
        best_other: str | None = None
        best_cost = math.inf
        for other in group:
            if other.lower() == low:
                continue
            c = score_member(other)
            if c < best_cost:
                best_cost = c
                best_other = other
        if best_other is None:
            return None
        same_letters = _fold_accents(best_other.replace("'", "").lower()) == _fold_accents(low.replace("'", ""))
        margin = (3.0 if next_word is None else 1.5) if same_letters else (6.0 if next_word is None else 3.0)
        if own - best_cost < margin:
            return None
        mid_i = not starts_sentence and word.startswith("I'") and word[2:].islower()
        if word[0].isupper() and not mid_i:
            return best_other[0].upper() + best_other[1:]
        return best_other


def find_jvm_toolchain() -> tuple[Path, Path, Path, Path] | None:
    """Locate (java, javac, kotlin_compiler_cp_dir_or_jar, runtime_cp) if available on host."""
    java_candidates: list[Path] = []
    if "JAVA_HOME" in os.environ:
        java_candidates.append(Path(os.environ["JAVA_HOME"]) / "bin/java")
    java_candidates.extend([
        Path("/opt/homebrew/opt/openjdk@21/bin/java"),
        Path("/opt/homebrew/opt/openjdk/bin/java"),
    ])
    which_java = shutil.which("java")
    if which_java:
        java_candidates.append(Path(which_java))

    java_bin: Path | None = None
    javac_bin: Path | None = None
    for cand in java_candidates:
        jc = cand.parent / "javac"
        if cand.is_file() and jc.is_file():
            try:
                proc = subprocess.run([str(cand), "-version"], capture_output=True, timeout=5)
                if proc.returncode == 0:
                    java_bin, javac_bin = cand, jc
                    break
            except OSError:
                continue
    if java_bin is None or javac_bin is None:
        return None

    gradle_home = Path.home() / ".gradle"
    if not gradle_home.is_dir():
        return None
    gradle_libs = sorted(gradle_home.glob("wrapper/dists/gradle-*/**/gradle-*/lib"), reverse=True)
    kstd_jars = sorted(gradle_home.glob("caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib/*/aa*/kotlin-stdlib-*.jar"))
    if not kstd_jars:
        kstd_jars = sorted(gradle_home.glob("caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib/*/*/kotlin-stdlib-*.jar"))
    android_jars = sorted(gradle_home.glob("caches/*/transforms/*/transformed/android.jar"))
    if not gradle_libs or not kstd_jars or not android_jars:
        return None
    return java_bin, javac_bin, gradle_libs[0], Path(f"{kstd_jars[-1]}{os.pathsep}{android_jars[-1]}")


_TYPING_KT_FILES = (
    "AdaptiveTouch.kt",
    "AdaptiveTouchLabels.kt",
    "AdaptiveTouchModel.kt",
    "Capitals.kt",
    "ContextWords.kt",
    "EnglishFixes.kt",
    "FastTaps.kt",
    "LearnedWords.kt",
    "NeverSuggest.kt",
    "PersonalWords.kt",
    "ShiftedHand.kt",
    "SmartQuotes.kt",
    "SpatialDecoder.kt",
    "SwipeDecoder.kt",
    "TypingModel.kt",
    "TypingWord.kt",
)


def compile_jvm_replay(classes_dir: Path, extra_java_sources: Sequence[tuple[str, str]] = ()) -> tuple[Path, str] | None:
    """Compile Hex Kotlin typing classes + Replay.java into `classes_dir` (read-only on repo)."""
    tc = find_jvm_toolchain()
    if tc is None:
        return None
    java_bin, javac_bin, glib_dir, runtime_cp = tc
    classes_dir.mkdir(parents=True, exist_ok=True)
    sentinel = classes_dir / ".compiled_v1"
    kt_dir = REPO_ROOT / "android/app/src/main/java/ly/anoma/hex/typing"
    replay_src = REPO_ROOT / "android/benchmark/typing/Replay.java"

    if not sentinel.is_file():
        kt_paths = [str(kt_dir / name) for name in _TYPING_KT_FILES]
        subprocess.run(
            [
                str(java_bin),
                "-cp",
                f"{glib_dir}/*",
                "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler",
                "-no-stdlib",
                "-cp",
                str(runtime_cp),
                "-d",
                str(classes_dir),
                *kt_paths,
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        patched_replay = replay_src.read_text(encoding="utf-8").replace(
            "state.letter(String.valueOf(key),x,y,grid);",
            "state.letter(String.valueOf(key),x,y,grid,0.0);",
        )
        replay_copy = classes_dir / "Replay.java"
        replay_copy.write_text(patched_replay, encoding="utf-8")
        subprocess.run(
            [
                str(javac_bin),
                "-encoding",
                "UTF-8",
                "-cp",
                f"{classes_dir}{os.pathsep}{runtime_cp}",
                "-d",
                str(classes_dir),
                str(replay_copy),
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        sentinel.write_text("ok\n", encoding="utf-8")

    for filename, source_code in extra_java_sources:
        target_java = classes_dir / filename
        if not target_java.is_file() or target_java.read_text(encoding="utf-8") != source_code:
            target_java.write_text(source_code, encoding="utf-8")
            subprocess.run(
                [
                    str(javac_bin),
                    "-encoding",
                    "UTF-8",
                    "-cp",
                    f"{classes_dir}{os.pathsep}{runtime_cp}",
                    "-d",
                    str(classes_dir),
                    str(target_java),
                ],
                check=True,
                capture_output=True,
                text=True,
            )

    return java_bin, f"{classes_dir}{os.pathsep}{runtime_cp}"


def python_decode_sentence(model: HextmV3, text: str) -> str:
    """Fast pure-Python center-tap fallback decoder when host JVM is unavailable."""
    # Preserve URLs, emails, paths, identifiers, and punctuation tokens cleanly
    tokens = text.strip().split()
    if not tokens:
        return ""
    out: list[str] = []
    for idx, tok in enumerate(tokens):
        starts_sent = idx == 0
        prev = out[-1].lower().replace("\u2019", "'") if out else None
        low = tok.lower().replace("\u2019", "'")
        # Protected surfaces: URLs, emails, paths, digits, internal caps, ALL_CAPS, shorthand
        if (
            any(ch in tok for ch in "@/:._-+0123456789")
            or (len(tok) >= 2 and tok.isupper())
            or (len(tok) >= 2 and any(c.isupper() for c in tok[1:]))
            or low in SHORTHAND_EN
            or model.never_suggest.__contains__(low)
        ):
            out.append(tok)
            continue

        choice = None
        if "'" not in tok and "\u2019" not in tok:
            choice = model.context_choice(tok, prev, None, starts_sent)
        if choice is not None:
            fixed = choice
        elif low in ENGLISH_FIXES:
            rep = ENGLISH_FIXES[low]
            fixed = rep[0].upper() + rep[1:] if tok[0].isupper() and rep[1:].islower() else rep
        elif not model.known(tok) and len(low) >= 4:
            # Check exact 2-word missed-space split in HXTM v3 under 6.0 space penalty
            best_split: str | None = None
            best_cost = 1.5 * 22.0
            pid = model.index(prev) if prev else -1
            for cut in range(1, len(low)):
                w1, w2 = low[:cut], low[cut:]
                id1, id2 = model.index(w1), model.index(w2)
                if id1 >= 0 and id2 >= 0:
                    if (len(w1) == 1 and model.uni_bytes[id1] >= 56) or (len(w2) == 1 and model.uni_bytes[id2] >= 56):
                        continue
                    c = 6.0 + 1.5 * (model.language_cost(pid, id1) + model.language_cost(id1, id2))
                    if best_cost - c >= 2.0 and c < best_cost:
                        best_cost = c
                        c1 = (w1[0].upper() + w1[1:]) if tok[0].isupper() else model.model_cased(w1)
                        c2 = model.model_cased(w2)
                        best_split = f"{c1} {c2}"
            fixed = best_split if best_split is not None else model.model_cased(tok)
        else:
            fixed = model.model_cased(tok)

        # Retroactive t-1 context revision (matching TypingWord.revision)
        if out and "'" not in out[-1]:
            prev2 = out[-2].lower() if len(out) >= 2 else None
            first_next = fixed.split()[0].lower()
            rev = model.context_choice(out[-1], prev2, first_next, len(out) == 1)
            if rev is not None:
                out[-1] = rev
        out.extend(fixed.split())
    return " ".join(out)


def decode_batch(
    records: Sequence[dict],
    model_path: Path | None = None,
    cache_dir: Path | None = None,
    prefer_jvm: bool = True,
) -> list[dict]:
    """Decode a batch of eval records `{id, typed, points?, next_word_probes?}`."""
    mpath = model_path or (DEFAULT_ANDROID_MODELS / "en.hextm")
    model = HextmV3(mpath)

    decoded_lines: list[str] | None = None
    t0 = time.perf_counter()
    if prefer_jvm and records:
        cdir = cache_dir or Path(tempfile.gettempdir()) / "hex-typing-jvm-cache"
        jvm = compile_jvm_replay(cdir)
        if jvm is not None:
            java_bin, cp = jvm
            with tempfile.TemporaryDirectory() as tmp_s:
                inp_file = Path(tmp_s) / "batch.tsv"
                tsv_lines: list[str] = []
                geom = english_key_geometry()
                for rec in records:
                    typed = rec["typed"]
                    if not typed.endswith(" "):
                        typed_with_space = typed + " "
                    else:
                        typed_with_space = typed
                    pts = rec.get("points")
                    if pts:
                        tsv_lines.append(f"{typed_with_space}\t{pts}")
                    elif any(ch not in geom.centres and ch.lower() not in geom.centres and ch not in (" ", "'") for ch in typed_with_space):
                        # Contains URL/punctuation characters: feed as center-tap gate line
                        tsv_lines.append(typed_with_space)
                    else:
                        tsv_lines.append(typed_with_space)
                inp_file.write_text("\n".join(tsv_lines) + "\n", encoding="utf-8")
                out = subprocess.check_output(
                    [str(java_bin), "-Xmx768m", "-Dfile.encoding=UTF-8", "-cp", cp,
                     "local.hex.bench.Replay", str(mpath), str(inp_file), model.language, "--gate"],
                    encoding="utf-8",
                ).splitlines()
                if len(out) == len(records):
                    decoded_lines = out

    if decoded_lines is None:
        decoded_lines = [python_decode_sentence(model, r["typed"]) for r in records]
    per_item_ms = ((time.perf_counter() - t0) * 1000.0) / max(1, len(records))

    results: list[dict] = []
    for rec, dec in zip(records, decoded_lines):
        probes = rec.get("next_word_probes") or []
        nw_map: dict[str, list[str]] = {}
        for probe in probes:
            prefix = probe["prefix"]
            nw_map[prefix] = model.next_words(prefix, limit=3)
        results.append({
            "id": rec["id"],
            "decoded": dec,
            "next_word_top3": nw_map,
            "latency_ms": round(per_item_ms, 3),
        })
    return results


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", type=Path, default=DEFAULT_ANDROID_MODELS / "en.hextm")
    parser.add_argument("--batch", action="store_true", help="Read JSONL cases on stdin, write JSONL predictions on stdout")
    parser.add_argument("--no-jvm", action="store_true", help="Force pure-Python decoder")
    args = parser.parse_args(argv)

    if args.batch:
        raw_lines = [ln for ln in sys.stdin.read().splitlines() if ln.strip()]
        records = [json.loads(ln) for ln in raw_lines]
        preds = decode_batch(records, model_path=args.model, prefer_jvm=not args.no_jvm)
        for p in preds:
            sys.stdout.write(json.dumps(p, ensure_ascii=False) + "\n")
        return 0

    m = HextmV3(args.model)
    print(json.dumps({
        "model": str(args.model),
        "language": m.language,
        "words": m.words_count,
        "pairs": m.pairs_count,
        "valid_sidecar": len(m.valid_words),
        "capitals_sidecar": len(m.capitals),
        "spellings_sidecar": len(m.spellings),
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())