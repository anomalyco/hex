"""Command-line entrypoints and argument parsing."""
from __future__ import annotations

import argparse
import collections
import json
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any, Mapping, Optional, Sequence

from .collect import command_collect, ingest_events
from .common import EvalError, json_load, require
from .corpus import SCHEMA, load_corpus
from .observations import load_observations
from .report import write_scorecard
from .scoring import score

FIXTURE_ROOT = (
    Path(__file__).resolve().parents[2] / "tests" / "fixtures" / "dictation-eval"
)


def command_validate(args: argparse.Namespace) -> int:
    corpus = load_corpus(Path(args.corpus))
    print(
        "{}: {} cases, categories {}, synthetic={}".format(
            corpus.name,
            len(corpus.cases),
            dict(sorted(collections.Counter(case.category for case in corpus.cases).items())),
            corpus.provenance["synthetic"],
        )
    )
    return 0


def command_score(args: argparse.Namespace) -> int:
    corpus = load_corpus(Path(args.corpus))
    observations = Path(args.observations)
    metadata = json_load(Path(args.run_metadata)) if args.run_metadata else {}
    require(isinstance(metadata, dict), "run metadata must be a JSON object")
    result = score(
        corpus,
        load_observations(observations),
        metadata=metadata,
        observations_path=observations,
        source=args.source,
    )
    out = Path(args.out)
    write_scorecard(result, out / "scorecard.json", out / "scorecard.md")
    print(
        "{}: {} cases, {} ok, {} partial, {} failed, {} missing -> {}".format(
            corpus.name,
            result["summary"]["cases"],
            result["summary"]["successful_cases"],
            result["summary"]["partial_cases"],
            result["summary"]["failed_cases"],
            result["summary"]["missing_cases"],
            out,
        )
    )
    return (
        0
        if result["summary"]["failed_cases"] == 0
        and result["summary"]["missing_cases"] == 0
        and result["summary"]["partial_cases"] == 0
        else 1
    )


def command_ingest_events(args: argparse.Namespace) -> int:
    count = ingest_events(
        Path(args.observations),
        Path(args.events),
        Path(args.durations),
        Path(args.out),
    )
    print(
        "merged {} event-derived fixture estimates -> {}".format(count, Path(args.out))
    )
    return 0


def _self_test_view(result: Mapping[str, Any]) -> dict:
    return {
        "summary": result["summary"],
        "latency": {
            key: value for key, value in result["latency"].items() if key != "note"
        },
        "estimate": {
            key: value for key, value in result["estimate"].items() if key != "note"
        },
        "attempts": {
            "records": result["attempts"]["records"],
            "ok": result["attempts"]["ok"],
            "failed": result["attempts"]["failed"],
            "cases_observed": result["attempts"]["cases_observed"],
            "missing_cases": result["attempts"]["missing_cases"],
        },
        "cases": {
            case["id"]: {
                "status": case["status"],
                "attempt": case["attempt"],
                "asr_wer": case["metrics"].get("asr", {}).get("wer"),
                "final_exact": case["metrics"].get("final", {}).get("exact"),
            }
            for case in result["cases"]
        },
    }


def command_self_test(args: argparse.Namespace) -> int:
    corpus_path = FIXTURE_ROOT / "corpus.json"
    observations = FIXTURE_ROOT / "sample-observations.jsonl"
    expected = json_load(FIXTURE_ROOT / "expected-scorecard.json")
    require(isinstance(expected, dict), "expected-scorecard.json must be an object")
    corpus = load_corpus(corpus_path)
    metadata = json_load(FIXTURE_ROOT / "sample-run.json")
    require(isinstance(metadata, dict), "sample-run.json must be an object")
    result = score(
        corpus,
        load_observations(observations),
        metadata=metadata,
        observations_path=observations,
    )
    view = _self_test_view(result)
    if view != expected:
        raise EvalError(
            "self-test scorecard differs from expected-scorecard.json\n"
            + "expected: {}\nactual: {}".format(
                json.dumps(expected, indent=2, sort_keys=True),
                json.dumps(view, indent=2, sort_keys=True),
            )
        )
    out_dir = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix="hex-eval-selftest-"))
    try:
        write_scorecard(result, out_dir / "scorecard.json", out_dir / "scorecard.md")
        rendered = (out_dir / "scorecard.md").read_text(encoding="utf-8")
        require("Hex dictation & cleanup eval scorecard" in rendered, "markdown title missing")
        require(
            "End-of-speech → stable paste latency" in rendered,
            "paste latency section missing",
        )
        require(
            "Fixture end → final text ready (offline estimate)" in rendered,
            "fixture estimate section missing",
        )
        require(
            "Not reported" in rendered or "| Boundary |" in rendered,
            "a latency section did not explain its evidence",
        )
        parsed = json.loads((out_dir / "scorecard.json").read_text(encoding="utf-8"))
        require(parsed["schema"] == SCHEMA, "JSON scorecard schema changed")
        print(
            "self-test ok: {} cases, {} attempts ({} failed), {} cases failed, {} missing; wrote {}".format(
                result["summary"]["cases"],
                result["attempts"]["records"],
                result["attempts"]["failed"],
                result["summary"]["failed_cases"],
                result["summary"]["missing_cases"],
                out_dir,
            )
        )
    finally:
        if not args.out:
            shutil.rmtree(out_dir, ignore_errors=True)
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Offline Hex dictation and cleanup evaluation"
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    validate = subparsers.add_parser("validate", help="validate a corpus manifest")
    validate.add_argument("corpus")
    validate.set_defaults(function=command_validate)

    score_parser = subparsers.add_parser(
        "score", help="score JSONL observations and write JSON + Markdown"
    )
    score_parser.add_argument("--corpus", required=True)
    score_parser.add_argument("--observations", required=True)
    score_parser.add_argument(
        "--run-metadata",
        help="optional JSON object with source, stages, and provenance",
    )
    score_parser.add_argument(
        "--source",
        default="unspecified",
        help="label used when run metadata has no source",
    )
    score_parser.add_argument(
        "--out", required=True, help="directory for scorecard.json and scorecard.md"
    )
    score_parser.set_defaults(function=command_score)

    ingest = subparsers.add_parser(
        "ingest-events",
        help="merge wall-clock Hex event timings into observations as estimates",
    )
    ingest.add_argument("--observations", required=True, help="JSONL observations to annotate")
    ingest.add_argument("--events", required=True, help="Hex live.ndjson event log")
    ingest.add_argument(
        "--durations",
        required=True,
        help="JSON {schema:1, clock:'hex-event-wall-ms', runs:[{id, attempt, audio_ms}]}",
    )
    ingest.add_argument("--out", required=True, help="merged JSONL observations")
    ingest.set_defaults(function=command_ingest_events)

    self_test = subparsers.add_parser(
        "self-test", help="deterministically score the checked-in sample"
    )
    self_test.add_argument("--out", help="keep the generated scorecard in this directory")
    self_test.set_defaults(function=command_self_test)

    collect = subparsers.add_parser(
        "collect", help="run an offline local Hex interface and score its output"
    )
    collect.add_argument("--hex", required=True, help="locally built hex binary")
    collect.add_argument("--corpus", required=True)
    collect.add_argument("--mode", choices=("asr", "cleanup", "final"), required=True)
    collect.add_argument("--out", required=True)
    collect.add_argument(
        "--case", action="append", help="score only this case id (repeatable)"
    )
    collect.add_argument(
        "--models",
        help="Hex models directory with the Unified English GGUF and Silero VAD; "
        "auto-detected read-only when omitted",
    )
    collect.add_argument(
        "--asr-model", help="pass a local GGUF to benchmark-transcription --model"
    )
    collect.add_argument(
        "--asr-bias", action="store_true", help="hear with the corpus vocabulary at Normal boost"
    )
    collect.add_argument(
        "--cleanup-model-dir", help="local cleanup checkpoint for --mode cleanup"
    )
    collect.add_argument(
        "--timeout", type=float, default=3600, help="per-command timeout in seconds"
    )
    collect.add_argument(
        "--app-timeout", type=float, default=90, help="app startup and dictation readiness timeout"
    )
    collect.add_argument(
        "--workdir",
        help="parent for the isolated app data root (default: system temp)",
    )
    collect.add_argument(
        "--keep-workdir",
        action="store_true",
        help="keep the isolated app data root for debugging",
    )
    collect.set_defaults(function=command_collect)
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return args.function(args)
    except EvalError as error:
        print("dictation-eval: {}".format(error), file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
