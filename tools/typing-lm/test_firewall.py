#!/usr/bin/env python3
"""Comprehensive unit and regression tests for `tools/typing-lm/firewall.py`."""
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

        # Compact deterministic holdout fixture alongside testing default repo index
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

        self.clean_corpus, self.clean_sha = self._write_corpus(
            "clean-train.jsonl",
            json.dumps({"text": "grabbed two warm almond croissants before catching the morning ferry"}) + "\n"
            + json.dumps({"text": "i do not want to rewrite the whole parser this evening"}) + "\n",
        )

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write_corpus(self, name: str, content: str | bytes) -> tuple[Path, str]:
        raw = content.encode("utf-8") if isinstance(content, str) else content
        p = self.tmp / name
        p.write_bytes(raw)
        return p, _sha256_bytes(raw)

    def _write_tsv_manifest(self, rows: list[dict[str, str]], name: str = "manifest.tsv") -> Path:
        cols = [
            "source_id", "spdx_license", "sha256", "url", "role",
            "teachers", "lineage", "attribution", "corpus_path", "name", "notes",
        ]
        lines = ["\t".join(cols)]
        for r in rows:
            lines.append("\t".join(r.get(c, "") for c in cols))
        p = self.tmp / name
        p.write_text("\n".join(lines) + "\n", encoding="utf-8")
        return p

    def test_clean_tsv_and_json_manifests_emit_reproducible_provenance(self) -> None:
        synth_path, synth_sha = self._write_corpus("synth-chat.txt", "see you outside the coffee shop at noon\n")
        swipe_path, swipe_sha = self._write_corpus("swipe-cal.tsv", "hello\tworld\n")
        prosocial_path, prosocial_sha = self._write_corpus("prosocial.txt", "thanks for checking on the schedule\n")
        hplt_path, hplt_sha = self._write_corpus("hplt-cc0.txt", "fresh bread cooled on the wooden rack\n")

        manifest_tsv = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": self.clean_sha,
                "url": "https://huggingface.co/datasets/OpenAssistant/oasst2",
                "role": "training",
                "attribution": "OpenAssistant Contributors (Apache-2.0)",
                "corpus_path": str(self.clean_corpus),
            },
            {
                "source_id": "synthetic-mobile-chat-en-v1",
                "spdx_license": "Apache-2.0",
                "sha256": synth_sha,
                "role": "synthetic-chat",
                "teachers": "Qwen/Qwen3-30B-A3B-Instruct-2507,allenai/OLMo-2-0325-32B-Instruct",
                "attribution": "Hex Synthetic Mobile Chat (Apache-2.0)",
                "corpus_path": str(synth_path),
            },
            {
                "source_id": "futo-org/swipe.futo.org",
                "spdx_license": "MIT",
                "sha256": swipe_sha,
                "role": "touch-calibration",
                "attribution": "FUTO Swipe Dataset (MIT)",
                "corpus_path": str(swipe_path),
            },
            {
                "source_id": "allenai/prosocial-dialog",
                "spdx_license": "CC-BY-4.0",
                "sha256": prosocial_sha,
                "role": "training",
                "attribution": "Allen Institute for AI (CC-BY-4.0)",
                "corpus_path": str(prosocial_path),
            },
            {
                "source_id": "HPLT/HPLT2.0_cleaned",
                "spdx_license": "CC0-1.0",
                "sha256": hplt_sha,
                "role": "training",
                "attribution": "",
                "corpus_path": str(hplt_path),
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
        self.assertGreater(rep1["scan_summary"]["documents_scanned"], 0)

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
                        "attribution": "OpenAssistant Contributors (Apache-2.0)",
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
            "latinime",
            "aosp-latinime-dict",
            "aosp",
            "swiftkey",
            "microsoft-swiftkey",
            "apple-quicktype-lm",
            "wikipedia",
            "wiktionary",
            "stackexchange",
            "opensubtitles",
            "books3",
            "nkjp-raw",
        ]
        for bad in banned_inputs:
            with self.subTest(banned=bad):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": bad,
                        "spdx_license": "Apache-2.0",
                        "sha256": self.clean_sha,
                        "attribution": "Clean Attribution (Apache-2.0)",
                        "corpus_path": str(self.clean_corpus),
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
                self.assertTrue(any("hard-blocked" in v for v in rep["manifest_violations"]))

        # Also test banned teacher on an otherwise clean source_id
        for bad_teacher in ("meta-llama/Llama-3.3-70B-Instruct", "Qwen/Qwen2.5-72B", "google/gemma-3-27b", "microsoft/phi-4"):
            with self.subTest(teacher=bad_teacher):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": "synthetic-chat-clean-name",
                        "spdx_license": "Apache-2.0",
                        "sha256": self.clean_sha,
                        "role": "synthetic-chat",
                        "teachers": bad_teacher,
                        "attribution": "Clean Attribution (Apache-2.0)",
                        "corpus_path": str(self.clean_corpus),
                    }
                ])
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1)
                self.assertTrue(any("teacher" in v for v in rep["manifest_violations"]))

    def test_expanded_banned_lineage_attribution_scan_and_license_normalization(self) -> None:
        # 1. Banned lineage hidden inside `attribution`, `notes`, or `name` (with clean source_id)
        tainted_attributions = [
            "Portions from LatinIME dictionary",
            "Derived from AOSP keyboard",
            "Adapted from SwiftKey wordlist",
            "Extracted from English Wikipedia",
            "Wiktionary frequency list",
            "StackExchange Q&A archive",
            "Stack Exchange dump",
            "OpenSubtitles dialogue corpus",
            "The Pile Books3 subset",
            "Licensed under cc-by-2.0",
            "Licensed under cc-by-2.5",
            "For non-commercial use only",
        ]
        for attr in tainted_attributions:
            with self.subTest(attribution=attr):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": "clean-vendor-pack-v1",
                        "spdx_license": "Apache-2.0",
                        "sha256": self.clean_sha,
                        "attribution": attr,
                        "corpus_path": str(self.clean_corpus),
                    }
                ])
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1, f"Expected attribution '{attr}' to be hard-blocked")
                self.assertTrue(
                    any("field 'attribution'" in v and "hard-blocked" in v for v in rep["manifest_violations"]),
                    rep["manifest_violations"],
                )

        # Also verify `notes` and `name` are scanned against BANNED_LINEAGE_RULES
        for field_key, bad_val in (("notes", "seeded from opensubtitles"), ("name", "wiktionary-headwords")):
            with self.subTest(field=field_key, value=bad_val):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": "clean-lexicon-v1",
                        "spdx_license": "MIT",
                        "sha256": self.clean_sha,
                        "attribution": "Clean Team (MIT)",
                        "corpus_path": str(self.clean_corpus),
                        field_key: bad_val,
                    }
                ])
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1)
                self.assertTrue(any(f"field '{field_key}'" in v for v in rep["manifest_violations"]))

        # 2. License normalization catches hyphen/dot/space variants explicitly as forbidden licenses
        normalized_bad_licenses = [
            "cc-by-2.0",
            "CC-BY-2.0",
            "cc by 2.0",
            "CC.BY.2.0",
            "cc-by-2.5",
            "CC BY 2.5",
            "cc.by.2.5",
            "non-commercial",
            "non commercial",
            "noncommercial",
            "CC BY-NC 4.0",
            "CC BY-SA 4.0",
        ]
        for bad_lic in normalized_bad_licenses:
            with self.subTest(spdx=bad_lic):
                err = firewall.validate_spdx_license(
                    spdx=bad_lic,
                    source_ident="some-clean-corpus",
                    role="training",
                    attribution="Clean Author",
                    allow_legacy_lexicon_tail=True,
                )
                self.assertIsNotNone(err)
                self.assertIn("forbidden license", err or "")

    def test_mandatory_attribution_by_spdx_license(self) -> None:
        # CC-BY-4.0, MIT, and Apache-2.0 MUST fail closed when attribution is empty/whitespace/none
        for lic in ("CC-BY-4.0", "MIT", "Apache-2.0"):
            for empty_attr in ("", "   ", "none", "false"):
                with self.subTest(license=lic, attribution=empty_attr):
                    out_cert = self.tmp / f"unattr-{lic}.json"
                    manifest = self._write_tsv_manifest([
                        {
                            "source_id": "clean-attributed-required-src",
                            "spdx_license": lic,
                            "sha256": self.clean_sha,
                            "attribution": empty_attr,
                            "corpus_path": str(self.clean_corpus),
                        }
                    ])
                    code, rep = firewall.run_firewall(
                        manifest_path=manifest,
                        output_provenance=out_cert,
                        holdout_paths=[self.holdout_file],
                        top5k_words=self.top5k,
                    )
                    self.assertEqual(code, 1)
                    self.assertFalse(out_cert.exists())
                    self.assertTrue(
                        any("requires non-empty attribution" in v for v in rep["manifest_violations"]),
                        rep["manifest_violations"],
                    )

        # CC0-1.0 explicitly allows empty attribution
        cc0_cert = self.tmp / "cc0.provenance.json"
        cc0_manifest = self._write_tsv_manifest([
            {
                "source_id": "clean-cc0-public-domain",
                "spdx_license": "CC0-1.0",
                "sha256": self.clean_sha,
                "attribution": "",
                "corpus_path": str(self.clean_corpus),
            }
        ])
        code_cc0, rep_cc0 = firewall.run_firewall(
            manifest_path=cc0_manifest,
            output_provenance=cc0_cert,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_cc0, 0)
        self.assertTrue(cc0_cert.is_file())
        self.assertFalse(rep_cc0["sources"][0]["attributed"])

    def test_forbidden_licenses_and_legacy_lexicon_tail_flag(self) -> None:
        bad_licenses = [
            "CC-BY-NC-4.0",
            "CC-BY-SA-4.0",
            "CC-BY-NC-SA-4.0",
            "CC-BY-ND-4.0",
            "CC-BY-2.0-FR",
            "CC-BY-2.5",
            "non-commercial",
            "unknown",
            "proprietary",
            "custom",
            "GPL-3.0-only",
            "AGPL-3.0",
        ]
        for lic in bad_licenses:
            with self.subTest(license=lic):
                manifest = self._write_tsv_manifest([
                    {
                        "source_id": "some-clean-corpus",
                        "spdx_license": lic,
                        "sha256": self.clean_sha,
                        "attribution": "Author Attribution",
                        "corpus_path": str(self.clean_corpus),
                    }
                ])
                code, _ = firewall.run_firewall(
                    manifest_path=manifest,
                    allow_legacy_lexicon_tail=True,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1, f"License {lic} must fail even with --allow-legacy-lexicon-tail")

        books_file, books_sha = self._write_corpus("books-tail.tsv", "morning\t120\nferry\t85\n")
        polimorf_file, polimorf_sha = self._write_corpus("polimorf.tsv", "kot\tkota\n")
        rla_file, rla_sha = self._write_corpus("rla-es.txt", "hola\nmundo\n")

        # Legacy lexicon tail sources MUST fail without --allow-legacy-lexicon-tail
        legacy_manifest = self._write_tsv_manifest([
            {
                "source_id": "google-books-ngram-v3",
                "spdx_license": "CC-BY-3.0",
                "sha256": books_sha,
                "role": "lexicon-tail",
                "attribution": "Google Books Ngram Dataset v3 (CC BY 3.0)",
                "corpus_path": str(books_file),
            },
            {
                "source_id": "polimorf-2024",
                "spdx_license": "BSD-2-Clause",
                "sha256": polimorf_sha,
                "role": "lexicon-tail",
                "attribution": "PoliMorf (BSD-2-Clause)",
                "corpus_path": str(polimorf_file),
            },
            {
                "source_id": "rla-es-hunspell",
                "spdx_license": "MPL-1.1",
                "sha256": rla_sha,
                "role": "build-time-filter",
                "attribution": "RLA-ES spelling filter",
                "corpus_path": str(rla_file),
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
                "sha256": rla_sha,
                "role": "training",
                "attribution": "RLA-ES",
                "corpus_path": str(rla_file),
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
                "sha256": books_sha,
                "role": "lexicon-tail",
                "attribution": "",
                "corpus_path": str(books_file),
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
        exact_leak, s1 = self._write_corpus("leak-exact.txt", "  I DO NOT WANT TO GO THERE TODAY!!! \n")
        m1 = self._write_tsv_manifest([
            {
                "source_id": "clean-src",
                "spdx_license": "MIT",
                "sha256": s1,
                "attribution": "Clean Fixture (MIT)",
                "corpus_path": str(exact_leak),
            }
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
            {
                "source_id": "clean-src",
                "spdx_license": "MIT",
                "sha256": _sha256_bytes(b2),
                "attribution": "Clean Fixture (MIT)",
                "corpus_path": str(gram8_leak),
            }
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
        rare5_leak, s3 = self._write_corpus(
            "leak-rare5.txt",
            "Yesterday afternoon hikers rested parked beside the mossy waterfall until dusk\n",
        )
        m3 = self._write_tsv_manifest([
            {
                "source_id": "clean-src",
                "spdx_license": "MIT",
                "sha256": s3,
                "attribution": "Clean Fixture (MIT)",
                "corpus_path": str(rare5_leak),
            }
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

    def test_nested_jsonl_string_leaf_contamination_caught(self) -> None:
        nested_payloads = {
            "conversations_value": {
                "conversations": [
                    {"from": "human", "value": "any update on the hike?"},
                    {"from": "gpt", "value": "Ziri found Rima's green jeep parked beside the mossy waterfall yesterday"},
                ]
            },
            "output": {
                "instruction": "write standup note",
                "output": "Ship the clippy fix from this clean worktree right after standup",
            },
            "response": {
                "request": "reply briefly",
                "response": "I do not want to go there today",
            },
            "completion": {
                "prefix": "status:",
                "completion": "Ship the clippy fix from this clean worktree right after standup",
            },
            "chosen": {
                "chosen": [
                    {"role": "user", "body": "what happened?"},
                    {"role": "assistant", "body": "Ziri found Rima's green jeep parked beside the mossy waterfall yesterday"},
                ]
            },
            "body": {
                "record": {
                    "nested": {
                        "body": "I do not want to go there today",
                    }
                }
            },
        }
        for label, obj in nested_payloads.items():
            with self.subTest(schema=label):
                cpath, csha = self._write_corpus(f"nested-{label}.jsonl", json.dumps(obj) + "\n")
                manifest = self._write_tsv_manifest(
                    [
                        {
                            "source_id": f"nested-{label}",
                            "spdx_license": "MIT",
                            "sha256": csha,
                            "attribution": "Clean Fixture (MIT)",
                            "corpus_path": str(cpath),
                        }
                    ],
                    name=f"manifest-{label}.tsv",
                )
                out_cert = self.tmp / f"nested-{label}.provenance.json"
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    output_provenance=out_cert,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 2, f"Schema '{label}' failed to trigger contamination exit code 2")
                self.assertFalse(out_cert.exists())
                self.assertGreater(rep["scan_summary"]["overlap_hits"], 0)

    def test_empty_or_zero_document_corpus_fails_closed(self) -> None:
        zero_doc_corpora = {
            "empty_bytes.txt": "",
            "whitespace_only.txt": "   \n\t  \n",
            "empty_objects.jsonl": "{}\n{\"id\": 99, \"tokens\": []}\n",
            "punctuation_only.txt": "...\n---\n!!!\n",
        }
        idx = firewall.build_contamination_index(
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        for fname, content in zero_doc_corpora.items():
            with self.subTest(corpus=fname):
                cpath, csha = self._write_corpus(fname, content)
                with self.assertRaises(ValueError):
                    firewall.scan_corpus_files(idx, [cpath])

                manifest = self._write_tsv_manifest(
                    [
                        {
                            "source_id": "zero-doc-src",
                            "spdx_license": "CC0-1.0",
                            "sha256": csha,
                            "corpus_path": str(cpath),
                        }
                    ],
                    name=f"m-{fname}.tsv",
                )
                out_cert = self.tmp / f"{fname}.provenance.json"
                code, rep = firewall.run_firewall(
                    manifest_path=manifest,
                    output_provenance=out_cert,
                    holdout_paths=[self.holdout_file],
                    top5k_words=self.top5k,
                )
                self.assertEqual(code, 1)
                self.assertFalse(out_cert.exists())
                self.assertTrue(rep["manifest_violations"])

    def test_missing_or_nonexistent_corpus_path_fails_closed(self) -> None:
        # 1. Single row omitting corpus_path
        m_missing = self._write_tsv_manifest([
            {
                "source_id": "no-corpus-row",
                "spdx_license": "CC0-1.0",
                "sha256": "a" * 64,
                "corpus_path": "",
            }
        ])
        out1 = self.tmp / "missing1.provenance.json"
        code1, rep1 = firewall.run_firewall(
            manifest_path=m_missing,
            output_provenance=out1,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code1, 1)
        self.assertFalse(out1.exists())
        self.assertTrue(any("missing required corpus_path" in v for v in rep1["manifest_violations"]))

        # 2. Second row omitting corpus_path even when first row has valid documents
        m_partial = self._write_tsv_manifest([
            {
                "source_id": "verified-row",
                "spdx_license": "CC0-1.0",
                "sha256": self.clean_sha,
                "corpus_path": str(self.clean_corpus),
            },
            {
                "source_id": "unverified-row",
                "spdx_license": "CC0-1.0",
                "sha256": "b" * 64,
                "corpus_path": "",
            },
        ])
        out2 = self.tmp / "missing2.provenance.json"
        code2, _ = firewall.run_firewall(
            manifest_path=m_partial,
            output_provenance=out2,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code2, 1)
        self.assertFalse(out2.exists())

        # 3. Nonexistent corpus_path on disk
        m_nonexistent = self._write_tsv_manifest([
            {
                "source_id": "ghost-file-row",
                "spdx_license": "CC0-1.0",
                "sha256": "c" * 64,
                "corpus_path": str(self.tmp / "does-not-exist.jsonl"),
            }
        ])
        out3 = self.tmp / "missing3.provenance.json"
        code3, rep3 = firewall.run_firewall(
            manifest_path=m_nonexistent,
            output_provenance=out3,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code3, 1)
        self.assertFalse(out3.exists())
        self.assertTrue(any("does not exist" in v for v in rep3["manifest_violations"]))

    def test_manifest_only_mode_and_certificate_rejection(self) -> None:
        metadata_manifest = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": "d" * 64,
                "attribution": "OpenAssistant Contributors (Apache-2.0)",
                "corpus_path": "",
            }
        ])
        # Valid metadata-only check without output_provenance succeeds and emits no certificate
        code_ok, rep_ok = firewall.run_firewall(
            manifest_path=metadata_manifest,
            manifest_only=True,
            output_provenance=None,
        )
        self.assertEqual(code_ok, 0)
        self.assertEqual(rep_ok["status"], "MANIFEST_ONLY")
        self.assertFalse(rep_ok["provenance_emitted"])

        # Passing output_provenance with manifest_only=True MUST fail closed and write nothing
        forbidden_cert = self.tmp / "forbidden.provenance.json"
        code_err, rep_err = firewall.run_firewall(
            manifest_path=metadata_manifest,
            manifest_only=True,
            output_provenance=forbidden_cert,
        )
        self.assertEqual(code_err, 1)
        self.assertFalse(forbidden_cert.exists())
        self.assertTrue(any("--manifest-only" in v for v in rep_err["manifest_violations"]))

        # CLI --manifest-only + --out / --output rejects writing a provenance certificate
        for out_flag in ("--out", "--output"):
            cli_cert = self.tmp / f"cli-{out_flag.lstrip('-')}.json"
            proc_bad = subprocess.run(
                [
                    sys.executable,
                    str(THIS_DIR / "firewall.py"),
                    "--manifest",
                    str(metadata_manifest),
                    "--manifest-only",
                    out_flag,
                    str(cli_cert),
                ],
                capture_output=True,
                text=True,
                cwd=str(self.tmp),
            )
            self.assertEqual(proc_bad.returncode, 1)
            self.assertFalse(cli_cert.exists())

        # CLI --manifest-only without --output succeeds and does NOT create default en.provenance.json
        proc_ok = subprocess.run(
            [
                sys.executable,
                str(THIS_DIR / "firewall.py"),
                "--manifest",
                str(metadata_manifest),
                "--manifest-only",
            ],
            capture_output=True,
            text=True,
            cwd=str(self.tmp),
        )
        self.assertEqual(proc_ok.returncode, 0)
        self.assertFalse((self.tmp / "en.provenance.json").exists())

    def test_atomic_write_preserves_existing_provenance_on_failure(self) -> None:
        good_manifest = self._write_tsv_manifest(
            [
                {
                    "source_id": "OpenAssistant/oasst2",
                    "spdx_license": "Apache-2.0",
                    "sha256": self.clean_sha,
                    "attribution": "OpenAssistant Contributors (Apache-2.0)",
                    "corpus_path": str(self.clean_corpus),
                }
            ],
            name="good.tsv",
        )
        cert_path = self.tmp / "atomic.provenance.json"
        code_good, _ = firewall.run_firewall(
            manifest_path=good_manifest,
            output_provenance=cert_path,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_good, 0)
        original_bytes = cert_path.read_bytes()

        # 1. Manifest violation targeting same output_provenance leaves existing file untouched
        bad_manifest = self._write_tsv_manifest(
            [
                {
                    "source_id": "wikipedia-dump",
                    "spdx_license": "CC-BY-SA-4.0",
                    "sha256": self.clean_sha,
                    "attribution": "Wikipedia",
                    "corpus_path": str(self.clean_corpus),
                }
            ],
            name="bad.tsv",
        )
        code_bad, _ = firewall.run_firewall(
            manifest_path=bad_manifest,
            output_provenance=cert_path,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_bad, 1)
        self.assertEqual(cert_path.read_bytes(), original_bytes)

        # 2. Contamination failure (exit 2) targeting same output_provenance leaves existing file untouched
        leak_path, leak_sha = self._write_corpus("leak-atomic.txt", "I do not want to go there today\n")
        leak_manifest = self._write_tsv_manifest(
            [
                {
                    "source_id": "clean-name",
                    "spdx_license": "MIT",
                    "sha256": leak_sha,
                    "attribution": "Clean Fixture (MIT)",
                    "corpus_path": str(leak_path),
                }
            ],
            name="leak.tsv",
        )
        code_leak, _ = firewall.run_firewall(
            manifest_path=leak_manifest,
            output_provenance=cert_path,
            holdout_paths=[self.holdout_file],
            top5k_words=self.top5k,
        )
        self.assertEqual(code_leak, 2)
        self.assertEqual(cert_path.read_bytes(), original_bytes)
        self.assertEqual(list(self.tmp.glob(".*.tmp")), [])

    def test_file_sha256_mismatch_and_cli_exit_code(self) -> None:
        bad_sha_manifest = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": "f" * 64,  # Wrong sha256 for self.clean_corpus!
                "attribution": "OpenAssistant Contributors (Apache-2.0)",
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
        tatoeba_leak, s_tat = self._write_corpus(
            "tat-leak.txt",
            "Ziri found Rima's Jeep still parked near the hiking trail\n",
        )
        m_tat = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": s_tat,
                "attribution": "OpenAssistant Contributors (Apache-2.0)",
                "corpus_path": str(tatoeba_leak),
            }
        ])
        code_tat, rep_tat = firewall.run_firewall(manifest_path=m_tat)
        self.assertEqual(code_tat, 2)
        self.assertGreater(rep_tat["scan_summary"]["overlap_hits"], 0)

        suite_leak, s_suite = self._write_corpus(
            "suite-leak.txt",
            "run kubectl describe pod on the staging namespace\n",
        )
        m_suite = self._write_tsv_manifest([
            {
                "source_id": "OpenAssistant/oasst2",
                "spdx_license": "Apache-2.0",
                "sha256": s_suite,
                "attribution": "OpenAssistant Contributors (Apache-2.0)",
                "corpus_path": str(suite_leak),
            }
        ])
        code_suite, rep_suite = firewall.run_firewall(manifest_path=m_suite)
        self.assertEqual(code_suite, 2)
        self.assertGreater(rep_suite["scan_summary"]["exact_sentence_hits"], 0)


if __name__ == "__main__":
    unittest.main()