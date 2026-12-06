#!/usr/bin/env python3
"""Unit tests for clean-room blind eval suites, HXTM v3 oracle, and H1 error taxonomy."""
from __future__ import annotations

import json
from pathlib import Path
import re
import sys
import unittest

THIS_DIR = Path(__file__).resolve().parent
if str(THIS_DIR) not in sys.path:
    sys.path.insert(0, str(THIS_DIR))

import error_taxonomy  # noqa: E402
import firewall  # noqa: E402
import hextm_v3  # noqa: E402

SUITES_DIR = THIS_DIR / "eval-suites"
PRIVATE_PATTERNS_RAW = r"(/Users/|/home/|/var/folders/|\.ts\.net\b|crucible|@gmail\.com|@icloud\.com)"
PRIVATE_PATTERNS = re.compile(PRIVATE_PATTERNS_RAW, re.IGNORECASE)


class EvalSuitesAndTaxonomyTest(unittest.TestCase):
    def test_source_files_contain_no_private_paths_or_internal_codenames(self) -> None:
        self_file = Path(__file__).resolve()
        source_files = sorted(
            {
                *THIS_DIR.rglob("*.py"),
                *THIS_DIR.rglob("*.java"),
            }
        )
        self.assertGreaterEqual(len(source_files), 6)
        for src_path in source_files:
            text = src_path.read_text(encoding="utf-8")
            if src_path.resolve() == self_file:
                self.assertEqual(text.count(PRIVATE_PATTERNS_RAW), 1)
                text = text.replace(PRIVATE_PATTERNS_RAW, "", 1)
            hit = PRIVATE_PATTERNS.search(text)
            if hit is not None:
                self.fail(
                    f"Forbidden private path or internal codename {hit.group(0)!r} in {src_path.relative_to(THIS_DIR)}"
                )
    def _load_jsonl(self, name: str) -> list[dict]:
        path = SUITES_DIR / name
        self.assertTrue(path.is_file(), f"Missing suite {path}")
        return [json.loads(ln) for ln in path.read_text(encoding="utf-8").splitlines() if ln.strip()]

    def test_contested_context_suite_contract(self) -> None:
        rows = self._load_jsonl("contested-context-en.jsonl")
        self.assertGreaterEqual(len(rows), 200)
        categories = {r["category"] for r in rows}
        self.assertEqual(len(categories), 15)
        modes = {r["mode"] for r in rows}
        self.assertEqual(modes, {"repair_needed", "literal_trap"})
        for r in rows:
            self.assertEqual(r["license"], "CC0-1.0")
            self.assertGreaterEqual(len(r["next_word_probes"]), 1)
            if r["mode"] == "literal_trap":
                self.assertEqual(r["typed"], r["expected"])
            else:
                self.assertNotEqual(r["typed"].lower(), r["expected"].lower())

    def test_missed_space_suite_contract(self) -> None:
        rows = self._load_jsonl("missed-space-en.jsonl")
        repairs = [r for r in rows if r["mode"] == "repair_needed"]
        traps = [r for r in rows if r["mode"] == "literal_trap"]
        self.assertGreaterEqual(len(repairs), 150)
        self.assertGreaterEqual(len(traps), 50)
        for r in repairs:
            self.assertNotIn(" ", r["focus_typed"])
            self.assertIn(" ", r["focus_expected"])
        for r in traps:
            self.assertEqual(r["typed"], r["expected"])

    def test_false_correction_traps_suite_contract(self) -> None:
        rows = self._load_jsonl("false-correction-traps-en.jsonl")
        self.assertGreaterEqual(len(rows), 200)
        for r in rows:
            self.assertEqual(r["mode"], "literal_trap")
            self.assertEqual(r["typed"], r["expected"])

    def test_global_uniqueness_zero_pii_and_firewall_registration(self) -> None:
        suite_files = (
            "contested-context-en.jsonl",
            "missed-space-en.jsonl",
            "false-correction-traps-en.jsonl",
        )
        seen_ids: set[str] = set()
        seen_expected: set[str] = set()
        default_paths = {p.resolve() for p in firewall.default_holdout_paths()}

        for sf in suite_files:
            full_p = (SUITES_DIR / sf).resolve()
            self.assertIn(full_p, default_paths, f"{sf} must be auto-registered in firewall holdouts")
            for row in self._load_jsonl(sf):
                self.assertNotIn(row["id"], seen_ids)
                seen_ids.add(row["id"])
                norm_exp = firewall.normalize_sentence(row["expected"])
                self.assertNotIn(norm_exp, seen_expected, f"Duplicate expected sentence: {row['expected']}")
                seen_expected.add(norm_exp)
                self.assertIsNone(PRIVATE_PATTERNS.search(json.dumps(row)))

    def test_hextm_v3_reader_and_batch_oracle(self) -> None:
        model = hextm_v3.HextmV3(hextm_v3.DEFAULT_ANDROID_MODELS / "en.hextm")
        self.assertGreater(model.words_count, 90_000)
        self.assertGreater(model.pairs_count, 300_000)
        nw = model.next_words("in the ", limit=3)
        self.assertEqual(len(nw), 3)

        preds = hextm_v3.decode_batch(
            [
                {
                    "id": "smoke_1",
                    "typed": "teh cat sat on the mat",
                    "next_word_probes": [{"prefix": "on the", "target": "mat"}],
                }
            ],
            prefer_jvm=False,
        )
        self.assertEqual(len(preds), 1)
        self.assertEqual(preds[0]["decoded"].lower(), "the cat sat on the mat")
        self.assertEqual(len(preds[0]["next_word_top3"]["on the"]), 3)

    def test_taxonomy_classifier_covers_all_buckets(self) -> None:
        vocab = {"from": 1, "form": 2, "in": 3, "on": 4, "the": 5, "url": 6, "later": 7, "mary": 8, "it's": 9, "its": 10}
        # 1. validMargin_real_word_blocked
        s1 = error_taxonomy.classify_error_unit(
            vocab, 0, "1", ["from"], ["form"],
            [{"typed": "form", "prev": "came", "known": True, "litCost": 18.0,
              "beam1": ["form", "from"], "topSp": [{"w": "from", "tot": 13.5, "hp": True}]}],
            "came from there", "came form there",
        )
        self.assertEqual(s1.bucket, "validMargin_real_word_blocked")

        # 2. missing_bigram_or_books_prior
        s2 = error_taxonomy.classify_error_unit(
            vocab, 1, "2", ["on"], ["in"],
            [{"typed": "ob", "prev": "experience", "known": False, "fixRepl": "in", "litCost": 24.0,
              "beam1": ["on", "in"], "topSp": [{"w": "on", "tot": 10.3, "hp": False}, {"w": "in", "tot": 7.2, "hp": True}]}],
            "experience on", "experience in",
        )
        self.assertEqual(s2.bucket, "missing_bigram_or_books_prior")

        # 3. missed_space_split
        s3 = error_taxonomy.classify_error_unit(
            vocab, 2, "3", ["in", "the"], ["inthe"],
            [{"typed": "inthe", "known": False, "beam1": []}],
            "in the box", "inthe box",
        )
        self.assertEqual(s3.bucket, "missed_space_split")

        # 4. contraction_or_apostrophe
        s4 = error_taxonomy.classify_error_unit(
            vocab, 3, "4", ["it's"], ["its"],
            [{"typed": "its", "known": True, "beam1": ["its", "it's"], "topSp": []}],
            "it's cold", "its cold",
        )
        self.assertEqual(s4.bucket, "contraction_or_apostrophe")

        # 5. oov_target
        s5 = error_taxonomy.classify_error_unit(
            vocab, 4, "5", ["Ziri"], ["Sori"],
            [{"typed": "Zori", "known": False, "beam1": []}],
            "Ziri left", "Sori left",
        )
        self.assertEqual(s5.bucket, "oov_target")

        # 6. two_plus_edits_or_spatial_miss
        s6 = error_taxonomy.classify_error_unit(
            vocab, 5, "6", ["from"], ["zzzz"],
            [{"typed": "zzzz", "known": False, "beam1": []}],
            "from home", "zzzz home",
        )
        self.assertEqual(s6.bucket, "two_plus_edits_or_spatial_miss")

        # 7. casing_or_proper_noun
        s7 = error_taxonomy.classify_error_unit(
            vocab, 6, "7", ["later", "Mary"], ["laterMary"],
            [{"typed": "laterMary", "known": False, "decReplace": "later mary", "beam1": []}],
            "later Mary", "laterMary",
        )
        self.assertEqual(s7.bucket, "casing_or_proper_noun")

        # 8. other (single-char guard)
        s8 = error_taxonomy.classify_error_unit(
            vocab, 7, "8", ["on"], ["j"],
            [{"typed": "j", "known": True, "beam1": []}],
            "on time", "j time",
        )
        self.assertEqual(s8.bucket, "other")


if __name__ == "__main__":
    unittest.main()