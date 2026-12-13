#!/usr/bin/env python3
"""Tests for scripts/dictation-eval.py. No Hex binary, audio device, network,
clipboard, or user data is used. Python 3.9 compatible."""
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
import wave

SCRIPT = Path(__file__).with_name("dictation-eval.py")
sys.path.insert(0, str(SCRIPT.parent))
import dictation_eval as ev  # noqa: E402
from dictation_eval import collect as collect_mod  # noqa: E402
from dictation_eval import environment as environment_mod  # noqa: E402
from dictation_eval import process as process_mod  # noqa: E402

FIXTURES = Path(__file__).resolve().parent.parent / "tests" / "fixtures" / "dictation-eval"
REPO_ROOT = FIXTURES.parents[2]
VOCABULARY_AUDIO = FIXTURES.parent / "vocabulary" / "audio" / "term-hex-1.wav"


def write_corpus(directory, cases, *, provenance=None):
    document = {
        "schema": 1,
        "name": "test-corpus",
        "provenance": provenance
        or {"kind": "authored", "license": "MIT", "synthetic": True},
        "cases": cases,
    }
    path = Path(directory) / "corpus.json"
    path.write_text(json.dumps(document), encoding="utf-8")
    return path


def simple_case(case_id="one", **overrides):
    case = {
        "id": case_id,
        "category": "developer",
        "verbatim": "run tests then ship",
        "final": "Run tests, then ship.",
        "identifiers": [],
    }
    case.update(overrides)
    return case


def records_for(corpus, final_for=None, raw_for=None):
    rows = []
    for case in corpus.cases:
        final = (final_for or {}).get(case.id, case.final)
        raw = (raw_for or {}).get(case.id, case.verbatim)
        rows.append({"id": case.id, "final": final, "raw": raw})
    return rows


def write_v2_bundle(folder, *, tokenizer=True, artifact=True):
    folder.mkdir(parents=True, exist_ok=True)
    if tokenizer:
        (folder / "tokenizer.json").write_text("{}", encoding="utf-8")
    if artifact:
        if ev.platform.system() == "Darwin":
            (folder / "CleanupTaggerV2.mlpackage").mkdir()
        else:
            (folder / "cleanup_tagger_v2.int8.onnx").write_bytes(b"onnx")
    return folder


def write_v3_bundle(folder, *, pin=None, tokenizer=True, runtime=True, artifact=True):
    folder.mkdir(parents=True, exist_ok=True)
    if tokenizer:
        (folder / "tokenizer.json").write_text("{}", encoding="utf-8")
    if runtime:
        (folder / "runtime.json").write_text("{}", encoding="utf-8")
    (folder / ".pin").write_text(
        ev._cleanup_v3_pin() if pin is None else pin, encoding="utf-8"
    )
    if artifact:
        if ev.platform.system() == "Darwin":
            (folder / "CleanupTaggerV3.mlpackage").mkdir()
        else:
            (folder / "cleanup_tagger_v3.int8.onnx").write_bytes(b"onnx")
    return folder


class CorpusTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.corpus = ev.load_corpus(FIXTURES / "corpus.json")
        cls.audio = ev.load_corpus(FIXTURES / "audio-smoke.json")

    def test_checked_in_corpus_is_valid_and_labeled_synthetic(self):
        self.assertEqual(len(self.corpus.cases), 13)
        self.assertTrue(self.corpus.provenance["synthetic"])
        self.assertEqual(
            {case.category for case in self.corpus.cases},
            {"developer", "technical", "conversational"},
        )
        self.assertTrue(
            all(
                case.identifiers or case.corrections
                for case in self.corpus.cases
                if case.id in ("dev-01", "dev-02", "dev-04")
            )
        )

    def test_audio_smoke_reuses_existing_wavs(self):
        self.assertEqual(len(self.audio.cases), 3)
        for case in self.audio.cases:
            self.assertTrue(case.audio.is_file(), case.audio)
            self.assertTrue(str(case.audio).startswith(str(FIXTURES.parent)))

    def test_manifest_rejects_bad_shapes(self):
        with tempfile.TemporaryDirectory() as directory:
            cases = [
                simple_case("same"),
                simple_case("same"),
            ]
            with self.assertRaisesRegex(ev.EvalError, "duplicate case id"):
                ev.load_corpus(write_corpus(directory, cases))
            case = simple_case(identifiers=["Missing"])
            with self.assertRaisesRegex(ev.EvalError, "identifier is absent"):
                ev.load_corpus(write_corpus(directory, [case]))
            bad_correction = simple_case(
                corrections=[{"accepted": "then", "rejected": "ship"}]
            )
            with self.assertRaisesRegex(ev.EvalError, "rejected survives"):
                ev.load_corpus(write_corpus(directory, [bad_correction]))

    def test_manifest_requires_provenance_and_cases(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "corpus.json"
            path.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "name": "x",
                        "provenance": {"kind": "authored"},
                        "cases": [simple_case()],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ev.EvalError, "provenance.license"):
                ev.load_corpus(path)
            path.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "name": "x",
                        "provenance": {"kind": "authored", "license": "MIT", "synthetic": True},
                        "cases": [],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ev.EvalError, "cases must be nonempty"):
                ev.load_corpus(path)

    def test_audio_checksum_is_checked_when_declared(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "clip.wav"
            source.write_bytes(b"not really audio")
            case = simple_case(audio="clip.wav", audio_sha256="0" * 64)
            with self.assertRaisesRegex(ev.EvalError, "audio_sha256 does not match"):
                ev.load_corpus(write_corpus(directory, [case]))


class ScoringTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.corpus = ev.load_corpus(FIXTURES / "corpus.json")

    def score(self, rows, metadata=None, stages=None):
        metadata = dict(metadata or {})
        if stages is not None:
            metadata["stages"] = stages
        return ev.score(self.corpus, rows, metadata=metadata)

    def test_perfect_fixture_scores_perfectly(self):
        result = self.score(records_for(self.corpus))
        summary = result["summary"]
        self.assertEqual(summary["successful_cases"], 13)
        self.assertEqual(summary["failed_cases"], 0)
        self.assertEqual(summary["missing_cases"], 0)
        self.assertEqual(summary["asr"]["word_errors"], 0)
        self.assertEqual(summary["asr"]["wer"], 0.0)
        self.assertEqual(summary["final"]["exact_cases"], 13)
        self.assertEqual(summary["final"]["punctuation"]["f1"], 1.0)
        self.assertEqual(summary["final"]["punctuation"]["position_accuracy"], 1.0)
        self.assertEqual(summary["final"]["identifiers"]["cases_exact"], 6)
        self.assertEqual(summary["final"]["identifiers"]["wrong_case"], 0)
        self.assertEqual(summary["final"]["formatting"]["capitalization_rate"], 1.0)
        self.assertEqual(summary["final"]["corrections"]["applied"], 2)

    def test_wrong_identifier_case_and_underscore_are_not_exact(self):
        rows = []
        for case in self.corpus.cases:
            final = case.final
            if case.id == "dev-10":
                final = "Set max_retries to 5 and log at info level."
            rows.append({"id": case.id, "final": final, "raw": case.verbatim})
        result = self.score(rows)
        final = result["summary"]["final"]
        self.assertEqual(final["exact_cases"], 12)
        self.assertEqual(final["identifiers"]["wrong_case"], 1)
        self.assertEqual(final["identifiers"]["missing"], 1)
        self.assertEqual(final["identifiers"]["cases_exact"], 5)
        detail = next(
            case
            for case in result["cases"]
            if case["id"] == "dev-10"
        )["metrics"]["final"]["identifiers"]["details"][0]
        self.assertEqual(detail["text"], "MAX_RETRIES")
        self.assertEqual(detail["actual"], 0)
        self.assertEqual(detail["wrong_case"], 1)

    def test_punctuation_position_is_scored_with_extra_misplaced_and_missing(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(
                write_corpus(directory, [simple_case("punct")])
            )
            rows = [
                {
                    "id": "punct",
                    "raw": "run tests then ship",
                    "final": "Run tests then, ship.",
                }
            ]
            result = ev.score(corpus, rows)
            punctuation = result["cases"][0]["metrics"]["final"]["punctuation"]
            self.assertEqual(punctuation["matched"], 1)  # final period
            self.assertEqual(punctuation["missing"], 1)  # comma after tests
            self.assertEqual(punctuation["extra"], 1)  # comma after then
            self.assertEqual(punctuation["misplaced"], 1)
            self.assertEqual(punctuation["precision"], 0.5)
            self.assertEqual(punctuation["recall"], 0.5)
            self.assertEqual(punctuation["f1"], 0.5)

    def test_summary_punctuation_precision_matches_the_case(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("punct")]))
            result = ev.score(
                corpus,
                [{"id": "punct", "final": "Run tests then, ship."}],
            )
            case = result["cases"][0]["metrics"]["final"]["punctuation"]
            summary = result["summary"]["final"]["punctuation"]
            self.assertEqual(summary["precision"], case["precision"])
            self.assertEqual(summary["recall"], case["recall"])
            self.assertEqual(summary["f1"], case["f1"])
            self.assertEqual(summary["precision"], 0.5)

    def test_summary_f1_is_zero_when_every_mark_is_dropped(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(
                write_corpus(
                    directory,
                    [simple_case("punct", final="Run tests, then ship.")],
                )
            )
            result = ev.score(
                corpus,
                [{"id": "punct", "final": "Run tests then ship"}],
                metadata={"stages": ["final"]},
            )
            case = result["cases"][0]["metrics"]["final"]["punctuation"]
            summary = result["summary"]["final"]["punctuation"]
            self.assertEqual(case["f1"], 0.0)
            self.assertEqual(summary["precision"], 0.0)
            self.assertEqual(summary["recall"], 0.0)
            self.assertEqual(summary["f1"], 0.0)
            self.assertIn("| 0.0% |", ev.render_markdown(result))

    def test_summary_f1_is_zero_for_an_all_failed_punctuated_run(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("punct")]))
            result = ev.score(
                corpus,
                [{"id": "punct", "status": "failed", "error": "no speech"}],
                metadata={"stages": ["final"]},
            )
            case = result["cases"][0]["metrics"]["final"]["punctuation"]
            summary = result["summary"]["final"]["punctuation"]
            self.assertEqual(case["f1"], 0.0)
            self.assertEqual(summary["f1"], 0.0)
            self.assertEqual(summary["precision"], 0.0)
            self.assertEqual(summary["recall"], 0.0)

    def test_identifier_case_is_clean_on_the_exact_reference(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(
                write_corpus(
                    directory,
                    [
                        simple_case(
                            "case",
                            final="Open the Settings pane to edit settings.",
                            identifiers=["Settings"],
                        )
                    ],
                )
            )
            result = ev.score(corpus, records_for(corpus))
            identifiers = result["cases"][0]["metrics"]["final"]["identifiers"]
            self.assertTrue(identifiers["exact"])
            self.assertEqual(identifiers["wrong_case"], 0)
            self.assertEqual(identifiers["details"][0]["wrong_case"], 0)

    def test_punctuation_tokenizer_ignores_identifiers_and_numbers(self):
        marks = ev.punctuation_marks(
            "Open src/main.rs, then dictation::cleanup at 1,000 ms. Note: done?"
        )
        self.assertEqual(
            [(mark["mark"], mark["word"]) for mark in marks],
            [(",", 4), (".", 11), (":", 12), ("?", 13)],
        )

    def test_identifier_boundaries_and_case(self):
        self.assertEqual(ev.identifier_count("Settings and SettingsPane", "Settings"), 1)
        self.assertEqual(ev.identifier_count("OpenCode opencode", "OpenCode"), 1)
        self.assertEqual(ev.identifier_count("parse_wav_header_extra", "parse_wav_header"), 0)
        self.assertEqual(ev.identifier_count("dictation::cleanup::v2", "dictation::cleanup"), 0)
        self.assertEqual(ev.identifier_count("foo/src/main.rs.bak", "src/main.rs"), 0)
        self.assertEqual(ev.identifier_count("src/main.rs", "src/main.rs"), 1)
        self.assertEqual(ev.identifier_count("a::a a::a", "a::a"), 2)
        self.assertEqual(ev.identifier_count("a::a::a", "a::a"), 0)

    def test_line_breaks_and_sentence_starts_are_formatting(self):
        text = "One line.\nSecond line?"
        self.assertEqual(ev.line_break_positions(text), [2])
        self.assertEqual(ev.sentence_start_positions(text), [0, 2])

    def test_word_errors_normalize_case_and_punctuation(self):
        self.assertEqual(ev.word_errors("Use OpenCode, please.", "use opencode please"), (0, 3))
        self.assertEqual(ev.word_errors("one two three", "one four"), (2, 3))
        self.assertEqual(ev.word_errors("one two", "zero one two three"), (2, 2))

    def test_missing_and_failed_cases_stay_in_the_denominator(self):
        rows = records_for(self.corpus)
        rows = [row for row in rows if row["id"] != "dev-12"]
        for row in rows:
            if row["id"] == "dev-05":
                row.clear()
                row.update({"id": "dev-05", "status": "failed", "error": "no speech"})
        result = self.score(rows, stages=["asr", "final"])
        self.assertEqual(
            next(case for case in result["cases"] if case["id"] == "dev-12")["status"],
            "missing",
        )
        failed = next(case for case in result["cases"] if case["id"] == "dev-05")
        self.assertEqual(failed["status"], "failed")
        self.assertEqual(failed["error"], "no speech")
        self.assertEqual(result["summary"]["failed_cases"], 1)
        self.assertEqual(result["summary"]["missing_cases"], 1)
        self.assertEqual(result["attempts"]["failed"], 1)
        self.assertIn("dev-12", result["attempts"]["missing_cases"])
        # Every reference word of a failed or missing ASR attempt is a deletion.
        self.assertGreater(result["summary"]["asr"]["failed_reference_words"], 0)
        self.assertLess(
            result["summary"]["asr"]["successful_wer"],
            result["summary"]["asr"]["wer"],
        )

    def test_retry_is_selected_but_failed_attempt_is_reported(self):
        rows = records_for(self.corpus)
        rows.insert(
            2,
            {"id": "dev-03", "attempt": 1, "status": "failed", "error": "clip too short"},
        )
        for row in rows:
            if row["id"] == "dev-03" and row.get("status") != "failed":
                row["attempt"] = 2
        result = self.score(rows)
        case = next(case for case in result["cases"] if case["id"] == "dev-03")
        self.assertEqual(case["status"], "ok")
        self.assertEqual(case["attempt"], 2)
        self.assertEqual(result["attempts"]["failed"], 1)
        self.assertEqual(result["summary"]["failed_cases"], 0)
        failed = [row for row in result["attempts"]["rows"] if row["status"] == "failed"]
        self.assertEqual(failed[0]["error"], "clip too short")
        self.assertFalse(failed[0]["selected"])

    def test_partial_stage_is_not_counted_as_success(self):
        rows = records_for(self.corpus, final_for={})
        for row in rows:
            row.pop("final")
        result = self.score(rows, stages=["asr", "final"])
        self.assertEqual(result["summary"]["successful_cases"], 0)
        self.assertEqual(result["summary"]["partial_cases"], 13)
        self.assertEqual(result["summary"]["failed_cases"], 0)
        self.assertEqual(result["cases"][0]["status"], "partial")
        self.assertIn("missing stage output", result["cases"][0]["error"])

    def test_asr_only_run_does_not_report_final_metrics(self):
        rows = [{"id": case.id, "raw": case.verbatim} for case in self.corpus.cases]
        result = self.score(rows, stages=["asr"])
        self.assertFalse(result["summary"]["final"]["evaluated"])
        self.assertEqual(result["summary"]["asr"]["wer"], 0.0)
        self.assertEqual(result["run"]["stages"], ["asr"])

    def test_stage_inference_does_not_turn_absent_final_into_failure(self):
        rows = [{"id": case.id, "raw": case.verbatim} for case in self.corpus.cases]
        result = self.score(rows)
        self.assertFalse(result["summary"]["final"]["evaluated"])
        self.assertTrue(result["summary"]["asr"]["evaluated"])

    def test_duplicate_unknown_and_malformed_observations_are_rejected(self):
        rows = records_for(self.corpus)
        with self.assertRaisesRegex(ev.EvalError, "duplicate observation"):
            ev.score(self.corpus, rows + [rows[0]])
        with self.assertRaisesRegex(ev.EvalError, "unknown case"):
            ev.score(self.corpus, [{"id": "nope", "final": "x"}])
        with self.assertRaisesRegex(ev.EvalError, "nonempty string"):
            ev.score(self.corpus, [{"final": "x"}])
        with self.assertRaisesRegex(ev.EvalError, "neither raw nor final"):
            ev.score(self.corpus, [{"id": "dev-01"}])
        with self.assertRaisesRegex(ev.EvalError, "failed without a nonempty error"):
            ev.score(self.corpus, [{"id": "dev-01", "status": "failed"}])
        with self.assertRaisesRegex(ev.EvalError, "status"):
            ev.score(self.corpus, [{"id": "dev-01", "status": "skipped"}])
        with self.assertRaisesRegex(ev.EvalError, "attempt"):
            ev.score(self.corpus, [{"id": "dev-01", "attempt": 0, "final": "x"}])
        with self.assertRaisesRegex(ev.EvalError, "must be a string"):
            ev.score(self.corpus, [{"id": "dev-01", "final": 3}])

    def test_failed_case_does_not_score_perfect_punctuation_or_formatting(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(
                write_corpus(
                    directory,
                    [simple_case("f1", final="Hello world", verbatim="hello world")],
                )
            )
            result = ev.score(
                corpus,
                [{"id": "f1", "status": "failed", "error": "boom"}],
                metadata={"stages": ["final"]},
            )
            metrics = result["cases"][0]["metrics"]["final"]
            self.assertFalse(metrics["punctuation"]["terminal_correct"])
            self.assertFalse(metrics["formatting"]["line_breaks_exact"])
            self.assertIsNone(metrics["punctuation"]["f1"])
            self.assertFalse(metrics["exact"])
            self.assertEqual(result["cases"][0]["status"], "failed")

    def test_all_failed_run_scores_without_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("f1")]))
            result = ev.score(
                corpus,
                [{"id": "f1", "status": "failed", "error": "boom"}],
            )
            self.assertEqual(result["run"]["stages"], ["asr", "final"])
            self.assertEqual(result["summary"]["failed_cases"], 1)
            self.assertEqual(result["summary"]["asr"]["wer"], 1.0)
            self.assertEqual(result["cases"][0]["status"], "failed")
            self.assertEqual(result["cases"][0]["error"], "boom")

    def test_empty_observation_set_is_rejected(self):
        with self.assertRaisesRegex(ev.EvalError, "file is empty"):
            # The loader rejects empty files before scoring.
            with tempfile.NamedTemporaryFile("w", suffix=".jsonl", delete=False) as handle:
                path = Path(handle.name)
            try:
                ev._load_observations(path)
            finally:
                path.unlink()

    def test_json_array_observations_are_accepted(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rows.json"
            path.write_text(
                json.dumps([{"id": "dev-01", "final": "Open the Settings pane."}]),
                encoding="utf-8",
            )
            rows = ev._load_observations(path)
            self.assertEqual(rows[0]["id"], "dev-01")

    def test_malformed_jsonl_reports_line_number(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rows.jsonl"
            path.write_text('{"id":"x"}\nnot json\n', encoding="utf-8")
            with self.assertRaisesRegex(ev.EvalError, ":2 is not valid JSON"):
                ev._load_observations(path)


class LatencyTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.corpus = ev.load_corpus(FIXTURES / "corpus.json")

    def records(self, values):
        rows = records_for(self.corpus)
        for row, value in zip(rows, values):
            row["latency"] = {
                "kind": "observed_paste",
                "clock": "monotonic",
                "boundary": "last voiced sample to focused field stable for 500 ms",
                "end_of_speech_ms": 1000.0,
                "stable_paste_ms": 1000.0 + value,
            }
        return rows

    def test_observed_paste_latency_uses_nearest_rank_and_units(self):
        result = ev.score(self.corpus, self.records([100.0, 200.0, 300.0]))
        latency = result["latency"]
        self.assertEqual(latency["kind"], "observed_paste")
        self.assertEqual(latency["unit"], "ms")
        self.assertEqual(latency["successful_observations"], 3)
        self.assertEqual(latency["groups"][0]["count"], 3)
        self.assertEqual(latency["groups"][0]["p50_ms"], 200.0)
        self.assertEqual(latency["groups"][0]["p95_ms"], 300.0)
        self.assertEqual(len(latency["absent_cases"]), 10)

    def test_absent_latency_is_not_reported_as_measured(self):
        result = ev.score(self.corpus, records_for(self.corpus))
        self.assertEqual(result["latency"]["observations"], 0)
        self.assertEqual(result["latency"]["groups"], [])
        self.assertIn("No observed paste latency", result["latency"]["note"])
        markdown = ev.render_markdown(result)
        self.assertIn("Not reported", markdown)
        self.assertNotIn("p50 ms", markdown)

    def test_command_and_inference_timings_are_diagnostics_only(self):
        rows = records_for(self.corpus)
        rows[0]["timing"] = {
            "kind": "control_round_trip",
            "ms": 900.0,
            "boundary": "stop accepted to text returned",
        }
        result = ev.score(self.corpus, rows)
        self.assertEqual(result["latency"]["observations"], 0)
        self.assertEqual(result["cases"][0]["diagnostics"]["timing"]["kind"], "control_round_trip")

    def test_inference_cannot_be_filed_as_paste_latency(self):
        rows = records_for(self.corpus)
        rows[0]["latency"] = {
            "kind": "inference",
            "end_of_speech_ms": 0,
            "stable_paste_ms": 100,
            "boundary": "decode",
            "clock": "monotonic",
        }
        with self.assertRaisesRegex(ev.EvalError, "observed_paste"):
            ev.score(self.corpus, rows)
        rows[0]["latency"] = {
            "kind": "observed_paste",
            "end_of_speech_ms": 100,
            "stable_paste_ms": 100,
            "boundary": "decode",
            "clock": "monotonic",
        }
        rows[0]["timing"] = {
            "kind": "observed_paste",
            "ms": 100,
            "boundary": "decode",
        }
        with self.assertRaisesRegex(ev.EvalError, "must not carry paste latency"):
            ev.score(self.corpus, rows)

    def test_observed_latency_needs_clock_boundary_and_order(self):
        rows = records_for(self.corpus)
        for missing in ("clock", "boundary"):
            latency = {
                "kind": "observed_paste",
                "clock": "monotonic",
                "boundary": "field stable",
                "end_of_speech_ms": 10,
                "stable_paste_ms": 20,
            }
            latency.pop(missing)
            rows[0]["latency"] = latency
            with self.assertRaisesRegex(ev.EvalError, missing):
                ev.score(self.corpus, rows)
        rows[0]["latency"] = {
            "kind": "observed_paste",
            "clock": "monotonic",
            "boundary": "field stable",
            "end_of_speech_ms": 30,
            "stable_paste_ms": 20,
        }
        with self.assertRaisesRegex(ev.EvalError, "end_of_speech_ms"):
            ev.score(self.corpus, rows)

    def test_raw_only_latency_is_not_a_paste_percentile(self):
        rows = records_for(self.corpus)
        rows[0].pop("final")
        rows[0]["latency"] = {
            "kind": "observed_paste",
            "clock": "monotonic",
            "boundary": "field stable",
            "end_of_speech_ms": 1000.0,
            "stable_paste_ms": 1050.0,
        }
        result = ev.score(self.corpus, rows)
        self.assertEqual(result["latency"]["groups"], [])
        self.assertEqual(result["latency"]["successful_observations"], 0)
        self.assertEqual(result["latency"]["incomplete_observations"], 1)
        self.assertNotIn("dev-01", result["latency"]["absent_cases"])

    def test_incomplete_and_unselected_latency_partition_observations(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("c1")]))
            latency = {
                "kind": "observed_paste",
                "clock": "monotonic",
                "boundary": "field stable",
                "end_of_speech_ms": 1000.0,
                "stable_paste_ms": 1050.0,
            }
            result = ev.score(
                corpus,
                [
                    {
                        "id": "c1",
                        "attempt": 1,
                        "raw": "run tests then ship",
                        "latency": latency,
                    },
                    {
                        "id": "c1",
                        "attempt": 2,
                        "raw": "run tests then ship",
                        "final": "Run tests, then ship.",
                        "latency": latency,
                    },
                ],
                metadata={"stages": ["asr", "final"]},
            )
            counts = result["latency"]
            self.assertEqual(counts["observations"], 2)
            self.assertEqual(counts["successful_observations"], 1)
            self.assertEqual(counts["incomplete_observations"], 1)
            self.assertEqual(counts["unselected_observations"], 0)
            self.assertEqual(
                counts["successful_observations"]
                + counts["failed_observations"]
                + counts["incomplete_observations"]
                + counts["unselected_observations"],
                counts["observations"],
            )

    def test_excluded_unselected_latency_is_named_in_the_report(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("c1")]))
            latency = {
                "kind": "observed_paste",
                "clock": "monotonic",
                "boundary": "field stable",
                "end_of_speech_ms": 1000.0,
                "stable_paste_ms": 1050.0,
            }
            result = ev.score(
                corpus,
                [
                    {
                        "id": "c1",
                        "attempt": 1,
                        "final": "Run tests, then ship.",
                        "latency": latency,
                    },
                    {
                        "id": "c1",
                        "attempt": 2,
                        "raw": "run tests then ship",
                        "final": "Run tests, then ship.",
                    },
                ],
                metadata={"stages": ["asr", "final"]},
            )
            self.assertEqual(result["latency"]["observations"], 1)
            self.assertEqual(result["latency"]["unselected_observations"], 1)
            self.assertEqual(result["latency"]["groups"], [])
            self.assertIn(
                "0 incomplete, 0 failed, and 1 unselected observations were excluded",
                ev.render_markdown(result),
            )

    def test_failed_attempt_latency_is_counted_but_not_in_percentile(self):
        rows = self.records([100.0])
        rows[0]["status"] = "failed"
        rows[0]["error"] = "pasted late"
        result = ev.score(self.corpus, rows)
        self.assertEqual(result["latency"]["observations"], 1)
        self.assertEqual(result["latency"]["failed_observations"], 1)
        self.assertEqual(result["latency"]["groups"], [])
        self.assertEqual(result["latency"]["failed_attempts"][0]["id"], "dev-01")
        self.assertNotIn("dev-01", result["latency"]["absent_cases"])
        self.assertEqual(len(result["latency"]["absent_cases"]), 12)

    def test_markdown_reports_observed_boundary(self):
        result = ev.score(self.corpus, self.records([100.0]))
        markdown = ev.render_markdown(result)
        self.assertIn("last voiced sample to focused field stable for 500 ms", markdown)
        self.assertIn("| 1 | 100.0 | 100.0 |", markdown)


class EstimateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.corpus = ev.load_corpus(FIXTURES / "corpus.json")

    def estimate(self, value, *, start=1000.0):
        return {
            "kind": "fixture_end_to_final_estimate",
            "clock": "harness-monotonic",
            "boundary": "fixture start command send + source audio -> stop --print text",
            "fixture_start_ms": start,
            "fixture_end_ms": start + 500.0,
            "final_ready_ms": start + 500.0 + value,
            "audio_ms": 500.0,
            "ms": value,
            "start_bracket_ms": 12.0,
            "stop_bracket_ms": 30.0,
        }

    def test_fixture_estimate_summary_uses_nearest_rank(self):
        rows = records_for(self.corpus)
        for row, value in zip(rows, (100.0, 200.0, 300.0, 400.0)):
            row["estimate"] = self.estimate(value)
        result = ev.score(self.corpus, rows, metadata={"stages": ["asr", "final"]})
        estimate = result["estimate"]
        self.assertEqual(estimate["kind"], "fixture_end_to_final_estimate")
        self.assertEqual(estimate["observations"], 4)
        self.assertEqual(estimate["successful_observations"], 4)
        self.assertEqual(estimate["groups"][0]["count"], 4)
        self.assertEqual(estimate["groups"][0]["p50_ms"], 200.0)
        self.assertEqual(estimate["groups"][0]["p95_ms"], 400.0)
        self.assertEqual(estimate["absent_cases"], [
            case.id for case in self.corpus.cases[4:]
        ])
        self.assertEqual(result["latency"]["groups"], [])

    def test_paste_and_fixture_estimate_are_separate(self):
        rows = records_for(self.corpus)
        rows[0]["latency"] = {
            "kind": "observed_paste",
            "clock": "monotonic",
            "boundary": "last voiced sample to field stable",
            "end_of_speech_ms": 1000.0,
            "stable_paste_ms": 1200.0,
        }
        rows[0]["estimate"] = self.estimate(800.0)
        result = ev.score(self.corpus, rows, metadata={"stages": ["final"]})
        self.assertEqual(result["latency"]["groups"][0]["p50_ms"], 200.0)
        self.assertEqual(result["estimate"]["groups"][0]["p50_ms"], 800.0)
        self.assertEqual(result["latency"]["kind"], "observed_paste")
        self.assertEqual(result["estimate"]["kind"], "fixture_end_to_final_estimate")

    def test_estimate_partitions_included_failed_incomplete_and_unselected(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(
                write_corpus(
                    directory,
                    [simple_case("c1"), simple_case("c2"), simple_case("c3")],
                )
            )
            result = ev.score(
                corpus,
                [
                    {
                        "id": "c1",
                        "attempt": 1,
                        "raw": "run tests then ship",
                        "estimate": self.estimate(100.0),
                    },
                    {
                        "id": "c1",
                        "attempt": 2,
                        "raw": "run tests then ship",
                        "final": "Run tests, then ship.",
                        "estimate": self.estimate(200.0),
                    },
                    {
                        "id": "c2",
                        "attempt": 1,
                        "final": "Run tests, then ship.",
                        "estimate": self.estimate(300.0),
                    },
                    {
                        "id": "c2",
                        "attempt": 2,
                        "raw": "run tests then ship",
                        "final": "Run tests, then ship.",
                        "estimate": self.estimate(400.0),
                    },
                    {
                        "id": "c3",
                        "status": "failed",
                        "error": "no speech",
                        "estimate": self.estimate(500.0),
                    },
                ],
                metadata={"stages": ["asr", "final"]},
            )
            counts = result["estimate"]
            self.assertEqual(counts["observations"], 5)
            self.assertEqual(counts["successful_observations"], 2)
            self.assertEqual(counts["incomplete_observations"], 1)
            self.assertEqual(counts["unselected_observations"], 1)
            self.assertEqual(counts["failed_observations"], 1)
            self.assertEqual(
                counts["successful_observations"]
                + counts["failed_observations"]
                + counts["incomplete_observations"]
                + counts["unselected_observations"],
                counts["observations"],
            )
            self.assertEqual(counts["groups"][0]["count"], 2)
            self.assertEqual(counts["groups"][0]["p50_ms"], 200.0)
            self.assertEqual(counts["absent_cases"], [])

    def test_event_corroboration_excludes_incomplete_attempts(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("c1")]))
            estimate = self.estimate(123.0)
            estimate["event"] = {
                "clock": "hex-event-wall-ms",
                "boundary": "dictation started event + source audio duration -> dictation printed event",
                "started_ms": 2000.0,
                "printed_ms": 2623.0,
            }
            result = ev.score(
                corpus,
                [{"id": "c1", "raw": "run tests then ship", "estimate": estimate}],
                metadata={"stages": ["asr", "final"]},
            )
            summary = result["estimate"]
            self.assertEqual(summary["incomplete_observations"], 1)
            self.assertEqual(summary["successful_observations"], 0)
            self.assertEqual(summary["groups"], [])
            self.assertEqual(summary["event_corroborated_observations"], 0)
            markdown = ev.render_markdown(result)
            self.assertIn("Not reported", markdown)
            self.assertNotIn("event-log cross-check", markdown)

    def test_estimate_validation_rejects_fake_boundaries(self):
        bad_values = [
            ({"kind": "observed_paste"}, "fixture_end_to_final_estimate"),
            ({"fixture_end_ms": 900.0}, "must not precede fixture_start_ms"),
            ({"final_ready_ms": 1200.0}, "must not precede fixture_end_ms"),
            ({"audio_ms": True}, "audio_ms"),
            ({"ms": 999.0}, "must equal final_ready_ms"),
            (
                {
                    "event": {
                        "clock": "hex-event-wall-ms",
                        "boundary": "started to printed",
                        "started_ms": 2000.0,
                        "printed_ms": 2100.0,
                    }
                },
                "preceded the fixture end",
            ),
            (
                {
                    "event": {
                        "clock": "hex-event-wall-ms",
                        "boundary": "started to printed",
                        "started_ms": 3000.0,
                        "printed_ms": 2000.0,
                    }
                },
                "must not precede started_ms",
            ),
        ]
        for patch, message in bad_values:
            with self.subTest(patch=patch), tempfile.TemporaryDirectory() as directory:
                corpus = ev.load_corpus(write_corpus(directory, [simple_case("c1")]))
                row = {
                    "id": "c1",
                    "final": "Run tests, then ship.",
                    "estimate": dict(self.estimate(100.0), **patch),
                }
                with self.assertRaisesRegex(ev.EvalError, message):
                    ev.score(corpus, [row], metadata={"stages": ["final"]})

    def test_markdown_estimate_section_never_claims_paste(self):
        rows = records_for(self.corpus)
        rows[0]["estimate"] = self.estimate(123.0)
        result = ev.score(self.corpus, rows, metadata={"stages": ["final"]})
        markdown = ev.render_markdown(result)
        self.assertIn("Fixture end → final text ready (offline estimate)", markdown)
        self.assertIn("This is not an observed paste", markdown)
        self.assertIn("| 1 | 123.0 | 123.0 |", markdown)
        self.assertIn("## End-of-speech → stable paste latency", markdown)
        self.assertEqual(result["latency"]["groups"], [])


class ReportTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.corpus = ev.load_corpus(FIXTURES / "corpus.json")
        cls.result = ev.score(cls.corpus, records_for(cls.corpus))

    def test_json_and_markdown_share_one_result(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            ev._write_scorecard(self.result, out / "scorecard.json", out / "scorecard.md")
            parsed = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            markdown = (out / "scorecard.md").read_text(encoding="utf-8")
            self.assertEqual(parsed["schema"], 1)
            self.assertEqual(parsed["summary"]["final"]["exact_cases"], 13)
            self.assertIn("Hex dictation & cleanup eval scorecard", markdown)
            self.assertIn("synthetic fixtures", markdown)
            self.assertIn("Recognition (corpus WER vs verbatim)", markdown)
            self.assertIn("Punctuation (type + line + word position)", markdown)
            self.assertIn("Identifiers (case-sensitive exact)", markdown)
            self.assertIn("End-of-speech → stable paste latency", markdown)
            self.assertIn("Not reported", markdown)

    def test_markdown_identifiers_column_is_not_yes_without_identifiers(self):
        with tempfile.TemporaryDirectory() as directory:
            corpus = ev.load_corpus(write_corpus(directory, [simple_case("p1")]))
            result = ev.score(corpus, records_for(corpus))
            row = next(
                line
                for line in ev.render_markdown(result).splitlines()
                if line.startswith("| p1 |")
            )
            self.assertIn("| n/a |", row)

    def test_synthetic_scope_is_explicit(self):
        markdown = ev.render_markdown(self.result)
        self.assertIn("not a measurement of Hex", markdown)
        self.assertIn("Synthetic examples are not evidence", markdown)

    def test_failures_section_lists_gaps(self):
        rows = records_for(self.corpus)
        rows = [row for row in rows if row["id"] != "dev-12"]
        rows[0]["status"] = "failed"
        rows[0]["error"] = "fixture failed"
        result = ev.score(self.corpus, rows)
        markdown = ev.render_markdown(result)
        self.assertIn("## Failures and gaps", markdown)
        self.assertIn("fixture failed", markdown)
        self.assertIn("dev-12", markdown)


class HarnessTests(unittest.TestCase):
    def assert_owner_only(self, out, names):
        if os.name == "nt":
            return
        for name in names:
            mode = os.stat(Path(out) / name).st_mode & 0o777
            self.assertEqual(mode, 0o600, name)

    def test_percentile_matches_rust_nearest_rank(self):
        self.assertEqual(ev._percentile([9.0, 1.0, 3.0, 2.0], 0.5), 2.0)
        self.assertEqual(ev._percentile([9.0, 1.0, 3.0, 2.0], 0.95), 9.0)
        self.assertIsNone(ev._percentile([], 0.5))

    def test_fixture_copy_is_mono_pcm_with_silence(self):
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory) / "fixture.wav"
            duration = ev._make_fixture(VOCABULARY_AUDIO, destination)
            self.assertAlmostEqual(duration, 2.08, places=2)
            with wave.open(str(destination), "rb") as reader:
                self.assertEqual(reader.getnchannels(), 1)
                self.assertEqual(reader.getsampwidth(), 2)
                self.assertGreater(reader.getnframes(), int(duration * reader.getframerate()))
                self.assertGreater(reader.getnframes(), 0)

    def test_fixture_binary_guard_refuses_a_build_without_the_hook(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "hex"
            path.write_bytes(b"a build without the hook")
            self.assertFalse(ev._binary_mentions_fixture(path))
            path.write_bytes(b"prefix HEX_AUDIO_FIXTURE suffix")
            self.assertTrue(ev._binary_mentions_fixture(path))

    def test_environment_is_isolated_and_fixture_scoped(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            env = ev._base_environment(work)
            self.assertEqual(env["HEX_APPLICATION_SUPPORT_DIR"], str(work / "data"))
            self.assertNotIn("HEX_AUDIO_FIXTURE", env)
            fixture = work / "clip.wav"
            fixture.write_bytes(b"x")
            env = ev._base_environment(work, fixture)
            self.assertEqual(env["HEX_AUDIO_FIXTURE"], str(fixture))
            self.assertEqual(env["HEX_DISABLE_UPDATES"], "1")
            self.assertEqual(env["HOME"], str(work / "home"))

    def test_environment_scrubs_host_model_overrides(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            with mock.patch.dict(
                os.environ,
                {
                    "HEX_CLEANUP_MODEL_DIR": "/host/cleanup",
                    "HEX_CLEANUP_V2_DIR": "/host/cleanup-v2",
                    "HEX_ANYTHING_ELSE": "1",
                    "HF_HOME": "/host/hf",
                    "HF_ENDPOINT": "https://example.invalid",
                    "RUST_LOG": "debug",
                },
            ):
                env = ev._base_environment(work)
            self.assertNotIn("HEX_CLEANUP_MODEL_DIR", env)
            self.assertNotIn("HEX_CLEANUP_V2_DIR", env)
            self.assertNotIn("HEX_ANYTHING_ELSE", env)
            self.assertNotIn("HF_HOME", env)
            self.assertNotIn("HF_ENDPOINT", env)
            self.assertNotIn("RUST_LOG", env)

    def test_data_root_seed_avoids_the_identity_onboarding_path(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            ev._prepare_data_root(work)
            settings = json.loads((work / "data" / "settings.json").read_text(encoding="utf-8"))
            self.assertTrue(settings["enable_on_launch"])
            self.assertTrue(settings["release_microphone_while_idle"])
            self.assertFalse(settings["sound_effects"])
            self.assertFalse(settings["show_dock_icon"])
            self.assertIsNone(settings["paste_last_hotkey"])
            self.assertEqual(settings["dictation_hotkey"]["keys"][0]["label"], "F19")
            self.assertEqual(settings["capture"]["hotkey"]["keys"][0]["label"], "F18")
            for migration in (
                "anomaly-hex-identity",
                "scrawl-capture-settings",
                "scrawl-routing-settings",
            ):
                self.assertIn(migration, settings["migrations"])
            self.assertTrue((work / "data" / "onboarding-complete").is_file())

    def test_model_discovery_checks_windows_local_appdata(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            models = root / "local" / "hex" / "models"
            models.mkdir(parents=True)
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            with mock.patch.object(ev.Path, "home", return_value=root / "home"), mock.patch.dict(
                os.environ,
                {
                    "LOCALAPPDATA": str(root / "local"),
                    "APPDATA": str(root / "roaming"),
                    "XDG_DATA_HOME": str(root / "xdg"),
                    "HEX_SEED_MODELS": "",
                },
                clear=False,
            ):
                self.assertEqual(ev._discover_models(), models.resolve())

    def test_model_linking_uses_only_required_files(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "models"
            source.mkdir()
            (source / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (source / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            (source / "unrelated.bin").write_bytes(b"skip")
            for folder, file_name in (
                ("cleanup-v3", "runtime.json"),
                ("cleanup-v2", "config.json"),
            ):
                cleanup = source / folder
                cleanup.mkdir()
                (cleanup / file_name).write_text("{}", encoding="utf-8")
            target = Path(directory) / "data" / "models"
            linked = ev._link_models(source, target)
            self.assertTrue((target / "parakeet-unified-en-0.6b-Q8_0.gguf").is_file())
            self.assertTrue((target / "silero-vad-v6.2-F32.gguf").is_file())
            self.assertTrue((target / "cleanup-v3" / "runtime.json").is_file())
            self.assertTrue((target / "cleanup-v2" / "config.json").is_file())
            self.assertFalse((target / "unrelated.bin").exists())
            self.assertEqual(linked, {"cleanup-v3": True, "cleanup-v2": True})

    def test_final_seed_refuses_a_copy_without_a_cleanup_model(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            models = work / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            with self.assertRaisesRegex(ev.EvalError, "neither cleanup-v3 nor cleanup-v2"):
                ev._prepare_data_root(work, models=models, require_cleanup=True)

    def test_final_seed_uses_a_complete_v3_or_falls_back_to_v2(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory) / "v3"
            models = work / "models"
            models.mkdir(parents=True)
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            v3 = models / "cleanup-v3"
            v3.mkdir()
            for name in ("tokenizer.json", "runtime.json"):
                (v3 / name).write_text("{}", encoding="utf-8")
            (v3 / ".pin").write_text(ev._cleanup_v3_pin(), encoding="utf-8")
            artifact = v3 / (
                "CleanupTaggerV3.mlpackage"
                if ev.platform.system() == "Darwin"
                else "cleanup_tagger_v3.int8.onnx"
            )
            if ev.platform.system() == "Darwin":
                artifact.mkdir()
            else:
                artifact.write_bytes(b"onnx")
            (v3 / ".pin").write_text("stale", encoding="utf-8")
            with self.assertRaisesRegex(ev.EvalError, "cleanup-v3 is incomplete"):
                ev._prepare_data_root(work, models=models, require_cleanup=True)
            (v3 / ".pin").write_text(ev._cleanup_v3_pin(), encoding="utf-8")
            env = ev._prepare_data_root(work, models=models, require_cleanup=True)
            self.assertNotIn("HEX_CLEANUP_V2_DIR", env)
            self.assertTrue((work / "data" / "models" / "cleanup-v3").is_dir())

            work2 = Path(directory) / "v2"
            models2 = work2 / "models"
            models2.mkdir(parents=True)
            (models2 / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models2 / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            write_v2_bundle(models2 / "cleanup-v2")
            env2 = ev._prepare_data_root(work2, models=models2, require_cleanup=True)
            self.assertEqual(
                env2["HEX_CLEANUP_V2_DIR"],
                str(work2 / "data" / "models" / "cleanup-v2"),
            )

    def test_final_seed_refuses_an_incomplete_cleanup_v2(self):
        for tokenizer, artifact in ((False, False), (True, False), (False, True)):
            with self.subTest(tokenizer=tokenizer, artifact=artifact), tempfile.TemporaryDirectory() as directory:
                work = Path(directory)
                models = work / "models"
                models.mkdir()
                (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
                (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
                write_v2_bundle(
                    models / "cleanup-v2",
                    tokenizer=tokenizer,
                    artifact=artifact,
                )
                with self.assertRaisesRegex(ev.EvalError, "cleanup-v2 is incomplete"):
                    ev._prepare_data_root(work, models=models, require_cleanup=True)

    def test_final_seed_rejects_incomplete_v3_artifacts(self):
        for missing in ("tokenizer", "runtime", "artifact"):
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as directory:
                work = Path(directory)
                models = work / "models"
                models.mkdir()
                (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
                (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
                write_v3_bundle(
                    models / "cleanup-v3", **{missing: False}
                )
                with self.assertRaisesRegex(ev.EvalError, "cleanup-v3 is incomplete"):
                    ev._prepare_data_root(work, models=models, require_cleanup=True)

    def test_final_seed_rejects_a_v3_pin_with_a_trailing_newline(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            models = work / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            write_v3_bundle(models / "cleanup-v3", pin=ev._cleanup_v3_pin() + "\n")
            with self.assertRaisesRegex(ev.EvalError, "cleanup-v3 is incomplete"):
                ev._prepare_data_root(work, models=models, require_cleanup=True)

    def test_final_seed_prefers_a_complete_v3_over_v2(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            models = work / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            write_v3_bundle(models / "cleanup-v3")
            write_v2_bundle(models / "cleanup-v2")
            env = ev._prepare_data_root(work, models=models, require_cleanup=True)
            self.assertNotIn("HEX_CLEANUP_V2_DIR", env)

    def test_owner_only_text_survives_a_platform_without_fchmod(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "row.txt"
            with mock.patch.object(ev.os, "fchmod", None, create=True):
                ev._owner_only_text(path, "secret transcript")
            self.assertEqual(path.read_text(encoding="utf-8"), "secret transcript")

    @unittest.skipIf(os.name == "nt", "Windows has no POSIX file modes")
    def test_generated_scorecards_are_owner_only(self):
        corpus = ev.load_corpus(FIXTURES / "corpus.json")
        rows = records_for(corpus)
        result = ev.score(corpus, rows)
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            ev._write_scorecard(result, out / "scorecard.json", out / "scorecard.md")
            ev._jsonl_dump(out / "rows.jsonl", rows[:1])
            for name in ("scorecard.json", "scorecard.md", "rows.jsonl"):
                mode = os.stat(out / name).st_mode & 0o777
                self.assertEqual(mode, 0o600, name)

    def test_cli_self_test_is_deterministic_and_needs_no_hex(self):
        completed = subprocess.run(
            [sys.executable, str(SCRIPT), "self-test"],
            text=True,
            capture_output=True,
            timeout=60,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("self-test ok", completed.stdout)
        self.assertIn("13 cases", completed.stdout)

    def test_cli_score_writes_both_views(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "score"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "score",
                    "--corpus",
                    str(FIXTURES / "corpus.json"),
                    "--observations",
                    str(FIXTURES / "sample-observations.jsonl"),
                    "--run-metadata",
                    str(FIXTURES / "sample-run.json"),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 1)  # one intentionally missing case
            self.assertTrue((out / "scorecard.json").is_file())
            self.assertTrue((out / "scorecard.md").is_file())
            parsed = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            self.assertEqual(parsed["attempts"]["failed"], 1)

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_asr_uses_the_local_binary_interface(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import json, sys
if "--help" in sys.argv:
    raise SystemExit(0)
print(json.dumps({"type": "model", "backend": "fake", "load_ms": 1.0}))
manifest_path = sys.argv[sys.argv.index("benchmark-transcription") + 1]
manifest = json.load(open(manifest_path))
for clip in manifest["clips"]:
    print(json.dumps({"type": "clip", "id": clip["id"],
                      "transcript": clip["expected"], "backend": "fake",
                      "audio_ms": 1000.0, "inference_ms": 2.0}))
print(json.dumps({"type": "summary", "backend": "fake", "load_ms": 1.0}))
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            models = root / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            out = root / "out"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "audio-smoke.json"),
                    "--mode",
                    "asr",
                    "--models",
                    str(models),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 0, completed.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            self.assertEqual(result["summary"]["asr"]["wer"], 0.0)
            self.assertEqual(result["run"]["stages"], ["asr"])
            self.assertEqual(result["attempts"]["records"], 3)
            observations = (out / "observations.jsonl").read_text(encoding="utf-8")
            self.assertIn('"kind": "inference"', observations)
            self.assertNotIn("observed_paste", observations)
            self.assert_owner_only(
                out,
                (
                    "asr-raw.jsonl",
                    "asr-stderr.txt",
                    "benchmark-manifest.json",
                    "observations.jsonl",
                    "run.json",
                    "scorecard.json",
                    "scorecard.md",
                ),
            )

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_cleanup_uses_the_offline_evaluator_interface(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import json, sys
if "--help" in sys.argv:
    raise SystemExit(0)
for line in sys.stdin:
    case = json.loads(line)
    print(json.dumps({"id": case["id"], "rendered": case["text"],
                      "actions": [], "trace": [], "latency_ms": 1.0}))
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            model = root / "checkpoint"
            model.mkdir()
            out = root / "out"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "corpus.json"),
                    "--mode",
                    "cleanup",
                    "--cleanup-model-dir",
                    str(model),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 0, completed.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            self.assertEqual(result["run"]["stages"], ["final"])
            self.assertTrue(result["summary"]["final"]["evaluated"])
            self.assertLess(result["summary"]["final"]["exact_cases"], 13)
            self.assertEqual(result["attempts"]["records"], 13)
            self.assertIn("\"kind\": \"cleanup_eval\"", (out / "observations.jsonl").read_text(encoding="utf-8"))
            self.assert_owner_only(
                out,
                (
                    "cleanup-input.jsonl",
                    "cleanup-raw.jsonl",
                    "cleanup-stderr.txt",
                    "observations.jsonl",
                    "scorecard.json",
                    "scorecard.md",
                ),
            )

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_nonzero_exit_with_non_json_stdout_is_a_failed_attempt(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import sys
if "--help" in sys.argv:
    raise SystemExit(0)
print("not json")
print("boom: model failed", file=sys.stderr)
raise SystemExit(1)
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            models = root / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            out = root / "out"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "audio-smoke.json"),
                    "--mode",
                    "asr",
                    "--models",
                    str(models),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 1, completed.stderr)
            self.assertNotIn("output is not JSONL", completed.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            self.assertEqual(result["summary"]["failed_cases"], 3)
            self.assertIn("boom", result["failures"][0]["error"])

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_cleanup_nonzero_exit_with_non_json_stdout_is_failed_attempts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import sys
if "--help" in sys.argv:
    raise SystemExit(0)
print("not json")
print("cleanup boom", file=sys.stderr)
raise SystemExit(1)
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            model = root / "checkpoint"
            model.mkdir()
            out = root / "out"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "corpus.json"),
                    "--mode",
                    "cleanup",
                    "--cleanup-model-dir",
                    str(model),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 1, completed.stderr)
            self.assertNotIn("output is not JSONL", completed.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            self.assertEqual(result["summary"]["failed_cases"], 13)
            self.assertIn("cleanup boom", result["failures"][0]["error"])

    def test_bias_vocabulary_deduplicates_normalized_identifiers(self):
        case = ev.Case(
            id="x",
            category="test",
            verbatim="hello",
            final="OpenCode open code",
            identifiers=("OpenCode", "open code"),
            corrections=(),
            notes="",
            audio=None,
            audio_sha256=None,
        )
        self.assertEqual(ev._bias_vocabulary([case]), ["OpenCode"])

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_final_uses_the_isolated_fixture_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            wav = root / "clip.wav"
            with wave.open(str(wav), "wb") as writer:
                writer.setnchannels(1)
                writer.setsampwidth(2)
                writer.setframerate(16000)
                writer.writeframes(b"\x00\x00" * 1600)
            corpus = write_corpus(
                root,
                [
                    simple_case(
                        "p1",
                        audio="clip.wav",
                        verbatim="hello world",
                        final="Hello world.",
                    )
                ],
            )
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
# This fake build contains HEX_AUDIO_FIXTURE so the collector's guard passes.
import json, os, sys, time
args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("hex fake")
    raise SystemExit(0)
if "--help" in args:
    raise SystemExit(0)
data = os.environ["HEX_APPLICATION_SUPPORT_DIR"]
events = os.path.join(data, "logs", "live.ndjson")
os.makedirs(os.path.dirname(events), exist_ok=True)
def emit(phase):
    with open(events, "a") as log:
        log.write(json.dumps({"kind": "dictation", "phase": phase,
                              "timestamp_ms": int(time.time() * 1000),
                              "text": ""}) + "\\n")
if args[:1] == ["app"]:
    open(os.path.join(data, "local-api.json"), "w").write("{}")
    marker = os.path.join(data, "fake-quit")
    if os.path.exists(marker):
        os.unlink(marker)
    while not os.path.exists(marker):
        time.sleep(0.02)
    raise SystemExit(0)
if args[:1] == ["status"]:
    print(json.dumps({"version": 6, "status": "status", "permissions": {
        "ready": False, "microphone": "ready", "accessibility": "ready",
        "transcription_model": False}}))
elif args[:2] == ["dictation", "start"]:
    emit("started")
    print(json.dumps({"version": 6, "status": "done"}))
elif args[:2] == ["dictation", "stop"]:
    emit("printed")
    print(json.dumps({"version": 6, "status": "transcript",
                      "text": "Hello world."}))
elif args[:1] == ["quit"]:
    open(os.path.join(data, "fake-quit"), "w").write("1")
    print(json.dumps({"version": 6, "status": "done"}))
else:
    print("unexpected fake argv: {}".format(args), file=sys.stderr)
    raise SystemExit(2)
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            models = root / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            cleanup = models / "cleanup-v3"
            cleanup.mkdir()
            for name in ("tokenizer.json", "runtime.json"):
                (cleanup / name).write_text("{}", encoding="utf-8")
            (cleanup / ".pin").write_text(ev._cleanup_v3_pin(), encoding="utf-8")
            artifact = cleanup / (
                "CleanupTaggerV3.mlpackage"
                if ev.platform.system() == "Darwin"
                else "cleanup_tagger_v3.int8.onnx"
            )
            if ev.platform.system() == "Darwin":
                artifact.mkdir()
            else:
                artifact.write_bytes(b"onnx")
            out = root / "out"
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(corpus),
                    "--mode",
                    "final",
                    "--models",
                    str(models),
                    "--case",
                    "p1",
                    "--out",
                    str(out),
                    "--keep-workdir",
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 0, completed.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            case = result["cases"][0]
            self.assertEqual(case["final"], "Hello world.")
            self.assertTrue(case["metrics"]["final"]["exact"])
            self.assertEqual(
                case["diagnostics"]["provenance"]["audio_sha256"],
                ev._sha256_path(wav),
            )
            self.assertIn("fixture_sha256", case["diagnostics"]["provenance"])
            self.assertIn(
                "event-log cross-check",
                case["diagnostics"]["provenance"]["event_log"],
            )
            estimate = result["estimate"]
            attempt = result["attempts"]["rows"][0]
            self.assertEqual(estimate["observations"], 1)
            self.assertEqual(estimate["successful_observations"], 1)
            self.assertEqual(estimate["event_corroborated_observations"], 1)
            self.assertEqual(estimate["groups"][0]["count"], 1)
            self.assertEqual(estimate["groups"][0]["p50_ms"], attempt["estimate"]["ms"])
            self.assertGreaterEqual(
                attempt["estimate"]["scheduled_stop_after_fixture_ms"], 50.0
            )
            self.assertEqual(result["latency"]["groups"], [])
            self.assertEqual(
                result["run"]["metadata"]["timing_methods"][
                    "fixture_end_to_final_estimate"
                ]["clock"],
                "harness-monotonic",
            )
            self.assertEqual(result["run"]["metadata"]["cleanup"]["folder"], "cleanup-v3")
            self.assertEqual(result["run"]["metadata"]["selected_cases"], ["p1"])
            work = next(
                line.split(": ", 1)[1]
                for line in completed.stderr.splitlines()
                if line.startswith("kept work directory: ")
            )
            try:
                self.assert_owner_only(Path(work), ("app.log",))
            finally:
                shutil.rmtree(work, ignore_errors=True)
            self.assert_owner_only(
                out, ("observations.jsonl", "run.json", "scorecard.json", "scorecard.md")
            )

    def test_ingest_events_offline_merges_known_quantiles(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cases = [simple_case("c{}".format(index)) for index in range(4)]
            corpus = write_corpus(root, cases)
            observations = root / "observations.jsonl"
            observations.write_text(
                "".join(
                    json.dumps({"id": case["id"], "final": case["final"]}) + "\n"
                    for case in cases
                ),
                encoding="utf-8",
            )
            audio_ms = 2000.0
            runs = []
            events = []
            for index, value in enumerate((1000.0, 2000.0, 3000.0, 4000.0)):
                started = 1_000_000.0 + index * 100_000.0
                printed = started + audio_ms + value
                runs.append(
                    {"id": "c{}".format(index), "attempt": 1, "audio_ms": audio_ms}
                )
                events.append(
                    {
                        "kind": "dictation",
                        "timestamp_ms": started,
                        "phase": "started",
                        "text": "",
                    }
                )
                events.append(
                    {
                        "kind": "dictation",
                        "timestamp_ms": printed,
                        "phase": "printed",
                        "text": "",
                    }
                )
            durations = root / "durations.json"
            durations.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "clock": "hex-event-wall-ms",
                        "runs": runs,
                    }
                ),
                encoding="utf-8",
            )
            event_log = root / "live.ndjson"
            event_log.write_text(
                "".join(json.dumps(event) + "\n" for event in events),
                encoding="utf-8",
            )
            merged = root / "merged.jsonl"
            ingest = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "ingest-events",
                    "--observations",
                    str(observations),
                    "--events",
                    str(event_log),
                    "--durations",
                    str(durations),
                    "--out",
                    str(merged),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(ingest.returncode, 0, ingest.stderr)
            self.assertIn("merged 4 event-derived", ingest.stdout)
            out = root / "score"
            scored = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "score",
                    "--corpus",
                    str(corpus),
                    "--observations",
                    str(merged),
                    "--out",
                    str(out),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(scored.returncode, 0, scored.stderr)
            result = json.loads((out / "scorecard.json").read_text(encoding="utf-8"))
            estimate = result["estimate"]
            self.assertEqual(estimate["observations"], 4)
            self.assertEqual(estimate["groups"][0]["count"], 4)
            self.assertEqual(estimate["groups"][0]["p50_ms"], 2000.0)
            self.assertEqual(estimate["groups"][0]["p95_ms"], 4000.0)
            self.assertEqual(result["latency"]["groups"], [])
            merged_rows = [
                json.loads(line)
                for line in merged.read_text(encoding="utf-8").splitlines()
                if line.strip()
            ]
            self.assertTrue(
                all(
                    row["estimate"]["clock"] == "hex-event-wall-ms"
                    for row in merged_rows
                )
            )

    def test_ingest_events_rejects_missing_observation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            corpus = write_corpus(root, [simple_case("c1")])
            observations = root / "observations.jsonl"
            observations.write_text(
                json.dumps({"id": "c1", "final": "Run tests, then ship."}) + "\n",
                encoding="utf-8",
            )
            durations = root / "durations.json"
            durations.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "clock": "hex-event-wall-ms",
                        "runs": [{"id": "other", "audio_ms": 1000.0}],
                    }
                ),
                encoding="utf-8",
            )
            event_log = root / "live.ndjson"
            event_log.write_text(
                "".join(
                    json.dumps(event) + "\n"
                    for event in (
                        {
                            "kind": "dictation",
                            "timestamp_ms": 1000.0,
                            "phase": "started",
                            "text": "",
                        },
                        {
                            "kind": "dictation",
                            "timestamp_ms": 2600.0,
                            "phase": "printed",
                            "text": "",
                        },
                    )
                ),
                encoding="utf-8",
            )
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "ingest-events",
                    "--observations",
                    str(observations),
                    "--events",
                    str(event_log),
                    "--durations",
                    str(durations),
                    "--out",
                    str(root / "merged.jsonl"),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 2)
            self.assertIn("no observation for duration run", completed.stderr)
            self.assertNotIn("Traceback", completed.stderr)
            self.assertTrue(corpus.is_file())

    def test_missing_observations_file_is_a_clean_error(self):
        with tempfile.TemporaryDirectory() as directory:
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "score",
                    "--corpus",
                    str(FIXTURES / "corpus.json"),
                    "--observations",
                    str(Path(directory) / "missing.jsonl"),
                    "--out",
                    str(Path(directory) / "out"),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 2)
            self.assertIn("no such file or unreadable file", completed.stderr)
            self.assertNotIn("Traceback", completed.stderr)

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_cleanup_non_object_reply_is_a_clean_error(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import sys
if "--help" in sys.argv:
    raise SystemExit(0)
for line in sys.stdin:
    print("null")
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            model = root / "checkpoint"
            model.mkdir()
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "corpus.json"),
                    "--mode",
                    "cleanup",
                    "--cleanup-model-dir",
                    str(model),
                    "--out",
                    str(root / "out"),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 2)
            self.assertIn("cleanup answer must be an object", completed.stderr)
            self.assertNotIn("Traceback", completed.stderr)

    @unittest.skipIf(os.name == "nt", "fake collector uses a POSIX executable script")
    def test_collect_asr_non_object_row_is_a_clean_error(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "hex"
            fake.write_text(
                """#!/usr/bin/env python3
import sys
if "--help" in sys.argv:
    raise SystemExit(0)
print("null")
""",
                encoding="utf-8",
            )
            fake.chmod(0o755)
            models = root / "models"
            models.mkdir()
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            (models / "silero-vad-v6.2-F32.gguf").write_bytes(b"vad")
            completed = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "collect",
                    "--hex",
                    str(fake),
                    "--corpus",
                    str(FIXTURES / "audio-smoke.json"),
                    "--mode",
                    "asr",
                    "--models",
                    str(models),
                    "--out",
                    str(root / "out"),
                ],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 2)
            self.assertIn("benchmark output row must be an object", completed.stderr)
            self.assertNotIn("Traceback", completed.stderr)

    def test_cli_refuses_a_malformed_corpus(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bad.json"
            path.write_text("{}", encoding="utf-8")
            completed = subprocess.run(
                [sys.executable, str(SCRIPT), "validate", str(path)],
                text=True,
                capture_output=True,
                timeout=60,
            )
            self.assertEqual(completed.returncode, 2)
            self.assertIn("dictation-eval:", completed.stderr)

    def test_no_network_or_clipboard_imports(self):
        sources = [SCRIPT] + sorted(SCRIPT.parent.glob("dictation_eval/*.py"))
        self.assertGreater(len(sources), 2)
        for path in sources:
            source = path.read_text(encoding="utf-8")
            for forbidden in (
                "import socket",
                "urllib.request",
                "http.client",
                "pyperclip",
            ):
                self.assertNotIn(forbidden, source, path.name)


class ProtocolTests(unittest.TestCase):
    def completed(self, payload, returncode=0):
        return subprocess.CompletedProcess(
            ["hex"], returncode, json.dumps(payload), ""
        )

    def test_ready_tcc_with_pending_model_receipt_does_not_abort(self):
        payload = {
            "version": 6,
            "status": "status",
            "permissions": {
                "ready": False,
                "microphone": "ready",
                "accessibility": "ready",
                "transcription_model": False,
            },
        }
        with mock.patch.object(
            process_mod, "cli", return_value=self.completed(payload)
        ), mock.patch.object(
            process_mod.platform, "system", return_value="Darwin"
        ):
            process_mod.wait_for_ready(Path("/fake/hex"), {}, 1)

    def test_missing_tcc_grant_stops_with_the_grant_message(self):
        payload = {
            "version": 6,
            "status": "status",
            "permissions": {
                "ready": False,
                "microphone": "needs-settings",
                "accessibility": "ready",
                "transcription_model": True,
            },
        }
        with mock.patch.object(
            process_mod, "cli", return_value=self.completed(payload)
        ), mock.patch.object(
            process_mod.platform, "system", return_value="Darwin"
        ):
            with self.assertRaisesRegex(ev.EvalError, "Grant this binary"):
                process_mod.wait_for_ready(Path("/fake/hex"), {}, 1)

    def test_flattened_production_reply_is_accepted(self):
        parsed = process_mod.reply(
            self.completed(
                {"version": 6, "status": "transcript", "text": "Hello."}
            ),
            "dictation stop --print",
        )
        self.assertEqual(parsed["status"], "transcript")
        self.assertEqual(parsed["text"], "Hello.")

    def test_non_object_reply_is_a_clean_eval_error(self):
        for text in ("null", "[]", "\"text\""):
            with self.subTest(text=text):
                completed = subprocess.CompletedProcess(["hex"], 0, text, "")
                with self.assertRaisesRegex(ev.EvalError, "JSON is not an object"):
                    process_mod.reply(completed, "status")

    def test_corpus_schema_boolean_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "corpus.json"
            path.write_text(
                json.dumps(
                    {
                        "schema": True,
                        "name": "x",
                        "provenance": {
                            "kind": "authored",
                            "license": "MIT",
                            "synthetic": True,
                        },
                        "cases": [simple_case()],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ev.EvalError, "schema must be 1"):
                ev.load_corpus(path)

    def test_collector_timing_rejects_booleans_negatives_and_nonfinite(self):
        self.assertIsNone(collect_mod._timing("inference", True, "decode"))
        self.assertIsNone(collect_mod._timing("inference", -1.0, "decode"))
        self.assertIsNone(collect_mod._timing("inference", math.nan, "decode"))
        self.assertIsNone(collect_mod._timing("cleanup_eval", math.inf, "render"))
        self.assertEqual(
            collect_mod._timing("inference", 0.0, "decode")["ms"], 0.0
        )

    def test_production_control_protocol_matches_harness_assumptions(self):
        control = (REPO_ROOT / "src" / "control.rs").read_text(encoding="utf-8")
        self.assertIn("#[serde(flatten)]", control)
        self.assertIn(
            '#[serde(tag = "status", rename_all = "kebab-case")]', control
        )
        permissions = control.split("pub struct PermissionReport", 1)[1].split("}", 1)[0]
        for field in ("ready", "microphone", "accessibility", "transcription_model"):
            self.assertIn("pub {}:".format(field), permissions)
        self.assertIn("Transcript {", control)
        cli = (REPO_ROOT / "src" / "control" / "cli.rs").read_text(encoding="utf-8")
        self.assertIn("Dictation {", cli)
        self.assertIn("action: CaptureAction", cli)
        self.assertIn("print: bool", cli)
        self.assertIn("--print works only with", control)

    def test_entrypoint_is_spec_importable_under_the_package_name(self):
        code = """
import importlib.util, sys
from pathlib import Path
script = Path(sys.argv[1])
spec = importlib.util.spec_from_file_location("dictation_eval", script)
module = importlib.util.module_from_spec(spec)
sys.modules["dictation_eval"] = module
spec.loader.exec_module(module)
assert callable(module.score)
assert callable(module._prepare_data_root)
assert callable(module._cleanup_v3_pin)
print("ok")
"""
        completed = subprocess.run(
            [sys.executable, "-c", code, str(SCRIPT)],
            text=True,
            capture_output=True,
            timeout=60,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("ok", completed.stdout)

    def test_final_stop_sleep_does_not_double_count_the_start_bracket(self):
        # The fixture end is 2000 ms after the start send. Acceptance is 800 ms
        # later, so sleeping only duration + 50 ms from acceptance lands stop at
        # 2850 ms: fixture end + one bracket + margin, not two brackets.
        sent_ms = 0.0
        accepted_ms = sent_ms + 800.0
        audio_ms = 2000.0
        with mock.patch.object(environment_mod.time, "sleep") as sleep:
            delay = environment_mod.wait_for_fixture_end(audio_ms / 1000.0, 800.0)
        sleep.assert_called_once_with(2.05)
        self.assertAlmostEqual(delay, 2.05)
        stop_sent_ms = accepted_ms + delay * 1000.0
        fixture_end_ms = sent_ms + audio_ms
        self.assertEqual(stop_sent_ms - fixture_end_ms, 850.0)
        self.assertLess(
            stop_sent_ms - fixture_end_ms, environment_mod.FIXTURE_LOOP_GUARD_MS
        )
        with self.assertRaisesRegex(ev.EvalError, "fixture would loop"):
            environment_mod.fixture_stop_delay_seconds(2.0, 950.0)

    def test_quit_terminates_then_kills_a_stuck_process(self):
        class Stuck:
            def __init__(self):
                self.terminated = False
                self.killed = False
                self.waits = 0

            def wait(self, timeout):
                self.waits += 1
                if self.waits == 1:
                    raise subprocess.TimeoutExpired(["hex"], timeout)
                if self.waits == 2:
                    raise subprocess.TimeoutExpired(["hex"], timeout)
                return 0

            def terminate(self):
                self.terminated = True

            def kill(self):
                self.killed = True

        process = Stuck()
        with mock.patch.object(
            process_mod,
            "cli",
            return_value=subprocess.CompletedProcess(["hex"], 0, "{}", ""),
        ):
            process_mod.quit_process(Path("/fake/hex"), {}, process)
        self.assertTrue(process.terminated)
        self.assertTrue(process.killed)
        self.assertEqual(process.waits, 3)

    def test_empty_xdg_data_home_falls_back_to_home(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            models = root / "home" / ".local" / "share" / "hex" / "models"
            models.mkdir(parents=True)
            (models / "parakeet-unified-en-0.6b-Q8_0.gguf").write_bytes(b"model")
            with mock.patch.object(ev.Path, "home", return_value=root / "home"), mock.patch.dict(
                os.environ, {"XDG_DATA_HOME": ""}, clear=True
            ):
                self.assertEqual(ev._discover_models(), models.resolve())


if __name__ == "__main__":
    unittest.main()