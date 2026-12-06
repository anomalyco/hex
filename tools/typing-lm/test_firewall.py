#!/usr/bin/env python3
"""Comprehensive unit tests for `tools/typing-lm/firewall.py`."""
from __future__ import annotations

import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

THIS_DIR = Path(__file__).resolve().parent
if str(THIS_DIR) not in sys.path:
    sys.path.insert(0, str(THIS_DIR))

import firewall  # noqa: E402


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class FirewallTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

        # Build a compact deterministic holdout fixture alongside testing default repo index
        self.holdout_file = self.tmp / "mini-holdout.jsonl"
        holdout_rows = [
            {
                "id": "h1",
                "expected": "Ziri found Rima's green jeep parked beside the mossy waterfall yesterday",
            },
            {
                "id": "h2",
                "expected": "Ship the clippy fix from this clean worktree right after standup",
            },
            {
                "id": "h3",
                "expected": "I do not want to go there today",
            },
        ]
        self.holdout_file.write_text(
            "\n".join(json.dumps(r) for r in holdout_rows) + "\n",
            encoding="utf-8",
        )
        self.top5k = {
            "i", "do", "not", "want", "to", "go", "there", "today",
            "the", "from", "this", "clean", "right", "after", "found", "green", "beside",
        }

        self.clean_corpus = self.tmp / "clean-train.jsonl"
        clean_bytes = (
            json.dumps({"text": "grabbed two warm almond croissants before catching the morning ferry"}) + "\n"
            + json.dumps({"text": "i do not want to rewrite the whole parser this evening"}) + "\n"
        ).encode("utf-8")
        self.clean_corpus.write_bytes(clean_bytes)
        self.clean_sha = _sha256_bytes(clean_bytes)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write_tsv_manifest(self, rows: list[dict[str, str]], name: str = "manifest.tsv") -> Path:
        cols = ["source_id", "spdx_license", "sha256", "url", "role", "teachers", "lineage", "attribution", "corpus_path"]
        lines = ["\t".join(cols)]
        for r in rows:
            lines.append("\t".join(r.get(c, "") for c in cols))
        p = self.tmp / name
        p.write_text("\n".join(lines) + "\n", encoding="utf-8")
        return p

    def test_clean_tsv_and_json_manifests_emit_reproducible_provenance(self) -> None:
        manifest_tsv = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": self.clean_sha,
                "url": "https://huggingface.co/datasets/OpenAssistant/oasst2",
                "role": "training",
                "corpus_path": str(self.clean_corpus),
            },
            {
                "source_id": "synthetic-mobile-chat-en-v1",
                "spdx_license": "Apache-2.0",
                "sha256": "a" * 64,
                "role": "synthetic-chat",
                "teachers": "Qwen/Qwen3-30B-A3B-Instruct-2507,allenai/OLMo-2-0325-32B-Instruct",
            },
            {
                "source_id": "futo-org/swipe.futo.org",
                "spdx_license": "MIT",
                "sha256": "b" * 64,
                "role": "touch-calibration",
            },
            {
                "source_id": "allenai/prosocial-dialog",
                "spdx_license": "CC-BY-4.0",
                "sha256": "c" * 64,
                "role": "training",
            },
            {
                "source_id": "HPLT/HPLT2.0_cleaned",
                "spdx_license": "CC0-1.0",
                "sha256": "d" * 64,
                "role": "training",
            },
        ])

        cert1 = self.tmp / "en.1.provenance.json"
        cert2 = self.tmp / "en.2.provenance.json"
        code1, rep1 = firewall.run_firewall(
            manifest_path=manifest_tsv,
            language="en",
            output_provenance=cert1,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        code2, rep2 = firewall.run_firewall(
            manifest_path=manifest_tsv,
            language="en",
            output_provenance=cert2,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code1, 0)
        self.assertEqual(code2, 0)
        self.assertTrue(cert1.is_file())
        self.assertEqual(cert1.read_text(encoding="utf-8"), cert2.read_text(encoding="utf-8"))
        self.assertEqual(rep1["certificate_sha256"], rep2["certificate_sha256"])
        self.assertEqual(rep1["scan_summary"]["overlap_hits"], 0)

        # Also verify JSON manifest format
        manifest_json = self.tmp / "manifest.json"
        manifest_json.write_text(
            json.dumps({
                "language": "en",
                "sources": [
                    {
                        "id": "OpenAssistant/oasst2",
                        "license": "Apache-2.0",
                        "sha256": self.clean_sha,
                        "path": str(self.clean_corpus),
                    }
                ],
            }),
            encoding="utf-8",
        )
        cert_json = self.tmp / "en.json.provenance.json"
        code_j, _ = firewall.run_firewall(
            manifest_path=manifest_json,
            output_provenance=cert_json,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_j, 0)
        self.assertTrue(cert_json.is_file())

    def test_all_banned_sources_and_tainted_teachers_are_hard_blocked(self) -> None:
        banned_inputs = [
            "tatoeba",
            "tatoeba-en-2026",
            "ubuntu-dialogue",
            "Ubuntu_Dialogue_Corpus",
            "dailydialog",
            "empatheticdialogues",
            "dolly-15k",
            "databricks-dolly-15k",
            "sgd",
            "schema-guided-dialogue",
            "lmsys-chat-1m",
            "wildchat",
            "sharegpt",
            "nus-sms",
            "reddit-comments",
            "pushshift-io",
            "HuggingFaceTB/smoltalk",
            "HuggingFaceTB/SmolLM2-Instruct",
            "allenai/soda",
            "Open-Orca/OpenOrca",
            "stingning/ultrachat",
            "tatsu-lab/alpaca",
            "microsoft/Phi-3-mini",
            "microsoft/phi-4",
            "allenai/tulu-3-sft-mixture",
            "meta-llama/Llama-3.1-405B-Instruct",
            "google/gemma-2-27b",
            "Qwen/Qwen2.5-72B-Instruct",
            "gboard-dict-dump",
            "libjni_latinimegoogle.so",
            "apple-quicktype-lm",
            "nkjp-raw",
        ]
        for bad in banned_inputs:
            with self.subTest(banned=bad):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": bad,
                        "spdx_license": "Apache-2.0",
                        "sha256": "1" * 64,
                    }
                ], name=f"bad-{hashlib.md5(bad.encode()).hexdigest()[:8]}.tsv")
                out_cert = self.tmp / "blocked.provenance.json"
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    output_provenance=out_cert,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1, f"Expected exit 1 for banned source {bad}")
                self.assertFalse(out_cert.exists())
                self.assertTrue(rep["manifest_violations"])

        # Also test banned teacher on an otherwise clean source_id
        for bad_teacher in ("meta-llama/Llama-3.3-70B-Instruct", "Qwen/Qwen2.5-72B", "google/gemma-3-27b", "microsoft/phi-4"):
            with self.subTest(teacher=bad_teacher):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": "synthetic-chat-clean-name",
                        "spdx_license": "Apache-2.0",
                        "sha256": "2" * 64,
                        "role": "synthetic-chat",
                        "teachers": bad_teacher,
                    }
                ])
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1)
                self.assertTrue(any("teacher" in v for v in rep["manifest_violations"]))

    def test_forbidden_licenses_and_legacy_lexicon_tail_flag(self) -> None:
        bad_licenses = [
            "CC-BY-NC-4.0",
            "CC-BY-SA-4.0",
            "CC-BY-NC-SA-4.0",
            "CC-BY-ND-4.0",
            "CC-BY-2.0-FR",
            "unknown",
            "proprietary",
            "custom",
            "GPL-3.0-only",
            "AGPL-3.0",
        ]
        for lic in bad_licenses:
            with self.subTest(license=lic):
                manifest = self._write_tsv_manifest([
                    {"source_id": "some-clean-corpus", "spdx_license": lic, "sha256": "3" * 64}
                ])
                code, _ = firewall.run_firewall(
                    manifest_path=manifest,
                    allow_legacy_lexicon_tail=True,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1, f"License {lic} must fail even with --allow-legacy-lexicon-tail")

        # Legacy lexicon tail sources MUST fail without --allow-legacy-lexicon-tail
        legacy_manifest = self._write_tsv_manifest([
            {
                "source_id": "google-books-ngram-v3",
                "spdx_license": "CC-BY-3.0",
                "sha256": "4" * 64,
                "role": "lexicon-tail",
                "attribution": "Google Books Ngram Dataset v3 (CC BY 3.0)",
            },
            {
                "source_id": "polimorf-2024",
                "spdx_license": "BSD-2-Clause",
                "sha256": "5" * 64,
                "role": "lexicon-tail",
                "attribution": "PoliMorf (BSD-2-Clause)",
            },
            {
                "source_id": "rla-es-hunspell",
                "spdx_license": "MPL-1.1",
                "sha256": "6" * 64,
                "role": "build-time-filter",
                "attribution": "RLA-ES spelling filter",
            },
        ])
        code_strict, _ = firewall.run_firewall(
            manifest_path=legacy_manifest,
            allow_legacy_lexicon_tail=False,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_strict, 1)

        code_legacy_ok, _ = firewall.run_firewall(
            manifest_path=legacy_manifest,
            allow_legacy_lexicon_tail=True,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_legacy_ok, 0)

        # MPL-1.1 RLA-ES must STILL fail if used as 'training' instead of build-time-filter!
        bad_rla = self._write_tsv_manifest([
            {
                "source_id": "rla-es-hunspell",
                "spdx_license": "MPL-1.1",
                "sha256": "6" * 64,
                "role": "training",
                "attribution": "RLA-ES",
            }
        ])
        code_bad_rla, _ = firewall.run_firewall(
            manifest_path=bad_rla,
            allow_legacy_lexicon_tail=True,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_bad_rla, 1)

        # Unattributed Google Books CC-BY-3.0 must fail even with --allow-legacy-lexicon-tail
        unattr_books = self._write_tsv_manifest([
            {
                "source_id": "google-books-ngram-v3",
                "spdx_license": "CC-BY-3.0",
                "sha256": "4" * 64,
                "role": "lexicon-tail",
                "attribution": "",
            }
        ])
        code_unattr, _ = firewall.run_firewall(
            manifest_path=unattr_books,
            allow_legacy_lexicon_tail=True,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_unattr, 1)

    def test_exact_sentence_8gram_and_rare_5gram_contamination_detection(self) -> None:
        # 1. Exact sentence overlap (with altered casing, smart quotes, and punctuation!)
        exact_leak = self.tmp / "leak-exact.txt"
        b1 = "  I DO NOT WANT TO GO THERE TODAY!!! \n".encode("utf-8")
        exact_leak.write_bytes(b1)
        m1 = self._write_tsv_manifest([
            {"source_id": "clean-src", "spdx_license": "MIT", "sha256": _sha256_bytes(b1), "corpus_path": str(exact_leak)}
        ])
        out_cert = self.tmp / "leak1.provenance.json"
        code1, rep1 = firewall.run_firewall(
            manifest_path=m1,
            output_provenance=out_cert,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code1, 2)
        self.assertFalse(out_cert.exists())
        self.assertGreaterEqual(rep1["scan_summary"]["exact_sentence_hits"], 1)

        # 2. 8-gram sliding window overlap inside a longer distinct paragraph
        gram8_leak = self.tmp / "leak-8gram.jsonl.gz"
        with gzip.open(gram8_leak, "wt", encoding="utf-8") as gz:
            gz.write(json.dumps({
                "text": "Hey team please remember to ship the clippy fix from this clean worktree whenever review finishes tonight"
            }) + "\n")
        b2 = gram8_leak.read_bytes()
        m2 = self._write_tsv_manifest([
            {"source_id": "clean-src", "spdx_license": "MIT", "sha256": _sha256_bytes(b2), "corpus_path": str(gram8_leak)}
        ])
        code2, rep2 = firewall.run_firewall(
            manifest_path=m2,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code2, 2)
        self.assertEqual(rep2["scan_summary"]["exact_sentence_hits"], 0)
        self.assertGreaterEqual(rep2["scan_summary"]["exact_8gram_hits"], 1)

        # 3. Rare 5-gram overlap (< 8 matching tokens, contains rare words 'mossy' / 'waterfall')
        rare5_leak = self.tmp / "leak-rare5.txt"
        b3 = "Yesterday afternoon hikers rested parked beside the mossy waterfall until dusk\n".encode("utf-8")
        rare5_leak.write_bytes(b3)
        m3 = self._write_tsv_manifest([
            {"source_id": "clean-src", "spdx_license": "MIT", "sha256": _sha256_bytes(b3), "corpus_path": str(rare5_leak)}
        ])
        code3, rep3 = firewall.run_firewall(
            manifest_path=m3,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code3, 2)
        self.assertEqual(rep3["scan_summary"]["exact_sentence_hits"], 0)
        self.assertEqual(rep3["scan_summary"]["exact_8gram_hits"], 0)
        self.assertGreaterEqual(rep3["scan_summary"]["rare_5gram_hits"], 1)

    def test_file_sha256_mismatch_and_cli_exit_code(self) -> None:
        bad_sha_manifest = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": "f" * 64,  # Wrong sha256 for self.clean_corpus!
                "corpus_path": str(self.clean_corpus),
            }
        ])
        proc = subprocess.run(
            [sys.executable, str(THIS_DIR / "firewall.py"), "--manifest", str(bad_sha_manifest), "--output", str(self.tmp / "cli.json")],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(proc.returncode, 0)
        self.assertFalse((self.tmp / "cli.json").exists())

    def test_default_repo_holdout_index_blocks_tatoeba_and_eval_suites(self) -> None:
        # Verify real repo holdout index catches both Tatoeba and our new blind eval suites!
        tatoeba_leak = self.tmp / "tat-leak.txt"
        b_tat = "Ziri found Rima's Jeep still parked near the hiking trail\n".encode("utf-8")
        tatoeba_leak.write_bytes(b_tat)
        m_tat = self._write_tsv_manifest([
            {"source_id": "OpenAssistant/oasst2", "spdx_license": "Apache-2.0", "sha256": _sha256_bytes(b_tat), "corpus_path": str(tatoeba_leak)}
        ])
        code_tat, rep_tat = firewall.run_firewall(manifest_path=m_tat)
        self.assertEqual(code_tat, 2)
        self.assertGreater(rep_tat["scan_summary"]["overlap_hits"], 0)

        suite_leak = self.tmp / "suite-leak.txt"
        b_suite = "run kubectl describe pod on the staging namespace\n".encode("utf-8")
        suite_leak.write_bytes(b_suite)
        m_suite = self._write_tsv_manifest([
            {"source_id": "OpenAssistant/oasst2", "spdx_license": "Apache-2.0", "sha256": _sha256_bytes(b_suite), "corpus_path": str(suite_leak)}
        ])
        code_suite, rep_suite = firewall.run_firewall(manifest_path=m_suite)
        self.assertEqual(code_suite, 2)
        self.assertGreater(rep_suite["scan_summary"]["exact_sentence_hits"], 0)


if __name__ == "__main__":
    unittest.main()