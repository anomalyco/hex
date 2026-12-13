"""Collectors for the offline Hex interfaces, plus event-log ingestion."""
from __future__ import annotations

import json
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Dict, List, Mapping, Optional, Sequence, Tuple

from .common import (
    EvalError,
    json_dump,
    json_load,
    jsonl_dump,
    nonnegative_number,
    owner_only_append,
    owner_only_text,
    require,
    sha256_path,
)
from .corpus import Case, Corpus, load_corpus
from .environment import (
    ASR_MODEL,
    VAD_MODEL,
    make_fixture,
    models_directory,
    prepare_data_root,
    resolve_hex,
    selected_cases,
    wait_for_fixture_end,
)
from .observations import (
    EVENT_ESTIMATE_BOUNDARY,
    FIXTURE_ESTIMATE_BOUNDARY,
    FIXTURE_ESTIMATE_KIND,
    load_observations,
)
from .report import write_scorecard
from .process import (
    binary_mentions_fixture,
    cli,
    hex_version,
    quit_process,
    start_dictation,
    stop_dictation,
    supports_command,
    wait_for_api,
    wait_for_ready,
)
from .scoring import TOOL, score
from .text import normalized_words


def record(
    case: Case,
    status: str,
    *,
    raw: Optional[str] = None,
    final: Optional[str] = None,
    error: Optional[str] = None,
    timing: Optional[Mapping[str, Any]] = None,
    estimate: Optional[Mapping[str, Any]] = None,
    provenance: Optional[Mapping[str, Any]] = None,
) -> Dict[str, Any]:
    row: Dict[str, Any] = {
        "id": case.id,
        "attempt": 1,
        "status": status,
        "provenance": dict(provenance or {}),
    }
    if raw is not None:
        row["raw"] = raw
    if final is not None:
        row["final"] = final
    if error is not None:
        row["error"] = error
    if timing is not None:
        row["timing"] = dict(timing)
    if estimate is not None:
        row["estimate"] = dict(estimate)
    return row


def common_metadata(
    hex_path: Path, mode: str, stages: Sequence[str], corpus: Corpus
) -> Dict[str, Any]:
    return {
        "source": "local-build-{}".format(mode),
        "mode": mode,
        "stages": list(stages),
        "tool": TOOL,
        "hex": {
            "file": hex_path.name,
            "sha256": sha256_path(hex_path),
            "version": hex_version(hex_path),
        },
        "corpus": {"name": corpus.name, "sha256": corpus.sha256},
        "environment": {
            "platform": platform.system(),
            "machine": platform.machine(),
            "python": platform.python_version(),
        },
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }


def write_run(
    out: Path,
    rows: Sequence[Mapping[str, Any]],
    metadata: Mapping[str, Any],
) -> Dict[str, Any]:
    jsonl_dump(out / "observations.jsonl", rows)
    json_dump(out / "run.json", metadata)
    return dict(metadata)


def score_and_write(
    out: Path, corpus: Corpus, rows: Sequence[Mapping[str, Any]], metadata: Mapping[str, Any]
) -> Dict[str, Any]:
    result = score(
        corpus,
        rows,
        metadata=metadata,
        observations_path=out / "observations.jsonl",
    )
    write_scorecard(result, out / "scorecard.json", out / "scorecard.md")
    return result


def command_collect(args) -> int:
    corpus = load_corpus(Path(args.corpus))
    hex_path = resolve_hex(args.hex)
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    selected = selected_cases(corpus, args.case)
    if args.mode == "final":
        require(
            binary_mentions_fixture(hex_path),
            "{} does not contain HEX_AUDIO_FIXTURE support; refusing to run a "
            "build that may open a real microphone".format(hex_path.name),
        )
    if args.mode == "asr":
        rows, metadata = collect_asr(args, corpus, selected, hex_path, out)
    elif args.mode == "cleanup":
        rows, metadata = collect_cleanup(args, corpus, selected, hex_path, out)
    elif args.mode == "final":
        rows, metadata = collect_final(args, corpus, selected, hex_path, out)
    else:
        raise EvalError("unknown collection mode: {}".format(args.mode))
    metadata["selected_cases"] = list(args.case) if args.case else corpus.case_ids
    write_run(out, rows, metadata)
    result = score_and_write(out, corpus, rows, metadata)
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


def bias_vocabulary(cases: Sequence[Case]) -> List[str]:
    """Unique identifiers after the benchmark's alphanumeric normalization."""
    vocabulary: Dict[str, str] = {}
    for case in cases:
        for identifier in case.identifiers:
            key = "".join(normalized_words(identifier))
            if key:
                vocabulary.setdefault(key, identifier)
    return [vocabulary[key] for key in sorted(vocabulary)]


def _timing(kind: str, value: Any, boundary: str) -> Optional[Dict[str, Any]]:
    if not nonnegative_number(value):
        return None
    return {"kind": kind, "ms": float(value), "boundary": boundary}


def collect_asr(
    args,
    corpus: Corpus,
    selected: Sequence[Case],
    hex_path: Path,
    out: Path,
) -> Tuple[List[Dict[str, Any]], Dict[str, Any]]:
    cases = [case for case in selected if case.audio is not None]
    require(cases, "no selected cases have audio")
    require(
        supports_command(hex_path, ["benchmark-transcription"]),
        "{} has no benchmark-transcription command (it is macOS-only in this "
        "checkout)".format(hex_path.name),
    )
    vocabulary = bias_vocabulary(cases) if args.asr_bias else []
    manifest = {
        "vocabulary": vocabulary,
        "clips": [
            {
                "id": case.id,
                "audio": str(case.audio),
                "expected": case.verbatim,
                "group": "ordinary",
            }
            for case in cases
        ],
    }
    manifest_path = out / "benchmark-manifest.json"
    json_dump(manifest_path, manifest)
    work = Path(tempfile.mkdtemp(prefix="hex-eval-asr-"))
    try:
        models = None if args.asr_model else models_directory(args.models)
        env = prepare_data_root(work, models=models)
        arguments = [
            "benchmark-transcription",
            str(manifest_path),
            "--warmups",
            "1",
            "--runs",
            "1",
        ]
        if args.asr_model:
            model_path = Path(args.asr_model).expanduser().resolve()
            require(model_path.is_file(), "no ASR model at {}".format(model_path))
            arguments.extend(["--model", str(model_path)])
        if args.asr_bias:
            arguments.append("--bias")
        completed = cli(hex_path, env, arguments, args.timeout)
    finally:
        if not args.keep_workdir:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print("kept work directory: {}".format(work), file=sys.stderr)
    owner_only_text(out / "asr-raw.jsonl", completed.stdout)
    owner_only_text(out / "asr-stderr.txt", completed.stderr)
    clips: Dict[str, Mapping[str, Any]] = {}
    summary: Optional[Mapping[str, Any]] = None
    if completed.returncode != 0:
        error = (completed.stderr.strip() or "benchmark-transcription failed")[:1000]
        rows = [record(case, "failed", error=error) for case in cases]
    else:
        for line in completed.stdout.splitlines():
            if not line.strip():
                continue
            try:
                event = json.loads(line)
            except json.JSONDecodeError as error:
                raise EvalError("benchmark output is not JSONL: {}".format(error)) from error
            require(isinstance(event, dict), "benchmark output row must be an object")
            if event.get("type") == "clip":
                clip_id = event.get("id")
                require(
                    isinstance(clip_id, str),
                    "benchmark clip result has no string id",
                )
                require(
                    clip_id not in clips,
                    "benchmark emitted duplicate clip result: {}".format(clip_id),
                )
                clips[clip_id] = event
            elif event.get("type") == "summary":
                summary = event
        rows = []
        for case in cases:
            event = clips.get(case.id)
            if event is None or not isinstance(event.get("transcript"), str):
                rows.append(
                    record(
                        case,
                        "failed",
                        error="benchmark emitted no transcript for this clip",
                    )
                )
                continue
            rows.append(
                record(
                    case,
                    "ok",
                    raw=event["transcript"],
                    timing=_timing(
                        "inference",
                        event.get("inference_ms"),
                        "clip decode start to transcript return; no capture or field insertion",
                    ),
                    provenance={
                        "interface": "hex benchmark-transcription",
                        "backend": event.get("backend"),
                        "audio_ms": event.get("audio_ms"),
                        "audio_sha256": (
                            case.audio_sha256 or sha256_path(case.audio)
                        ),
                    },
                )
            )
    metadata = common_metadata(hex_path, "asr", ["asr"], corpus)
    metadata["model"] = {
        "requested": bool(args.asr_model),
        "backend": summary.get("backend") if summary else None,
        "load_ms": summary.get("load_ms") if summary else None,
        "clips": len(cases),
        "bias": bool(args.asr_bias),
    }
    metadata["command"] = {
        "argv": ["benchmark-transcription", "<manifest>", "--warmups", "1", "--runs", "1"]
        + (["--model", Path(args.asr_model).name] if args.asr_model else [])
        + (["--bias"] if args.asr_bias else [])
    }
    return rows, metadata


def collect_cleanup(
    args,
    corpus: Corpus,
    selected: Sequence[Case],
    hex_path: Path,
    out: Path,
) -> Tuple[List[Dict[str, Any]], Dict[str, Any]]:
    require(args.cleanup_model_dir, "cleanup mode needs --cleanup-model-dir")
    require(
        supports_command(hex_path, ["dev", "cleanup-eval"]),
        "{} has no dev cleanup-eval command".format(hex_path.name),
    )
    model_dir = Path(args.cleanup_model_dir).expanduser().resolve()
    require(model_dir.is_dir(), "no cleanup checkpoint at {}".format(model_dir))
    cases = list(selected)
    lines = []
    for case in cases:
        lines.append(
            json.dumps(
                {
                    "id": case.id,
                    "text": case.verbatim,
                    "protected_terms": list(case.identifiers),
                },
                ensure_ascii=False,
            )
        )
    payload = "\n".join(lines) + "\n"
    owner_only_text(out / "cleanup-input.jsonl", payload)
    work = Path(tempfile.mkdtemp(prefix="hex-eval-cleanup-"))
    try:
        env = prepare_data_root(work)
        completed = cli(
            hex_path,
            env,
            ["dev", "cleanup-eval", "--model-dir", str(model_dir)],
            args.timeout,
            input_text=payload,
        )
    finally:
        if not args.keep_workdir:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print("kept work directory: {}".format(work), file=sys.stderr)
    owner_only_text(out / "cleanup-raw.jsonl", completed.stdout)
    owner_only_text(out / "cleanup-stderr.txt", completed.stderr)
    answers: Dict[str, Mapping[str, Any]] = {}
    if completed.returncode != 0:
        error = (completed.stderr.strip() or "cleanup-eval failed")[:1000]
        rows = [record(case, "failed", error=error) for case in cases]
    else:
        for line in completed.stdout.splitlines():
            if not line.strip():
                continue
            try:
                answer = json.loads(line)
            except json.JSONDecodeError as error:
                raise EvalError("cleanup output is not JSONL: {}".format(error)) from error
            require(isinstance(answer, dict), "cleanup answer must be an object")
            case_id = answer.get("id")
            require(isinstance(case_id, str), "cleanup answer has no string id")
            require(
                case_id not in answers,
                "cleanup emitted duplicate answer: {}".format(case_id),
            )
            answers[case_id] = answer
        rows = []
        for case in cases:
            answer = answers.get(case.id)
            if answer is None:
                rows.append(record(case, "failed", error="cleanup-eval emitted no answer"))
                continue
            trace = answer.get("trace") or []
            if trace:
                rows.append(
                    record(
                        case,
                        "failed",
                        error="cleanup trace: {}".format("; ".join(map(str, trace)))[:1000],
                    )
                )
                continue
            rendered = answer.get("rendered")
            if not isinstance(rendered, str):
                rows.append(
                    record(case, "failed", error="cleanup answer has no rendered text")
                )
                continue
            rows.append(
                record(
                    case,
                    "ok",
                    final=rendered,
                    timing=_timing(
                        "cleanup_eval",
                        answer.get("latency_ms"),
                        "cleanup line start to rendered answer; no ASR, capture, or field insertion",
                    ),
                    provenance={
                        "interface": "hex dev cleanup-eval",
                        "model": model_dir.name,
                        "actions": answer.get("actions"),
                    },
                )
            )
    metadata = common_metadata(hex_path, "cleanup", ["final"], corpus)
    metadata["cleanup_model"] = {"directory": model_dir.name}
    metadata["command"] = {"argv": ["dev", "cleanup-eval", "--model-dir", "<checkpoint>"]}
    return rows, metadata


def _event_log_path(work: Path) -> Path:
    return work / "data" / "logs" / "live.ndjson"


def _event_size(path: Path) -> int:
    try:
        return path.stat().st_size
    except OSError:
        return 0


def read_events(path: Path, offset: int = 0) -> List[Dict[str, Any]]:
    try:
        with path.open("rb") as handle:
            handle.seek(offset)
            payload = handle.read()
    except OSError:
        return []
    events: List[Dict[str, Any]] = []
    for line in payload.decode("utf-8", errors="replace").splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict):
            events.append(event)
    return events


def _event_pair_estimate(
    events: Sequence[Mapping[str, Any]], audio_ms: float
) -> Optional[Dict[str, Any]]:
    starts = [
        event
        for event in events
        if event.get("kind") == "dictation" and event.get("phase") == "started"
    ]
    printed = [
        event
        for event in events
        if event.get("kind") == "dictation" and event.get("phase") == "printed"
    ]
    if len(starts) != 1 or len(printed) != 1:
        return None
    started = starts[0].get("timestamp_ms")
    finished = printed[0].get("timestamp_ms")
    if not nonnegative_number(started) or not nonnegative_number(finished):
        return None
    started = float(started)
    finished = float(finished)
    if finished < started:
        return None
    ms = (finished - started) - audio_ms
    if ms < 0:
        return None
    return {
        "clock": "hex-event-wall-ms",
        "boundary": EVENT_ESTIMATE_BOUNDARY,
        "started_ms": started,
        "printed_ms": finished,
    }


def collect_final(
    args,
    corpus: Corpus,
    selected: Sequence[Case],
    hex_path: Path,
    out: Path,
) -> Tuple[List[Dict[str, Any]], Dict[str, Any]]:
    cases = [case for case in selected if case.audio is not None]
    require(cases, "no selected cases have audio")
    require(
        binary_mentions_fixture(hex_path),
        "{} lacks HEX_AUDIO_FIXTURE support; refusing to open a microphone".format(
            hex_path.name
        ),
    )
    models = models_directory(args.models)
    work_root = Path(args.workdir).expanduser().resolve() if args.workdir else None
    work = Path(
        tempfile.mkdtemp(prefix="hex-dictation-eval-", dir=str(work_root) if work_root else None)
    )
    keep = bool(args.keep_workdir)
    rows: List[Dict[str, Any]] = []
    try:
        env = prepare_data_root(work, models=models, require_cleanup=True)
        cleanup = {
            "folder": "cleanup-v2" if env.get("HEX_CLEANUP_V2_DIR") else "cleanup-v3",
            "override": "HEX_CLEANUP_V2_DIR" if env.get("HEX_CLEANUP_V2_DIR") else None,
            "v2_requires_complete_bundle": True,
        }
        for required in (ASR_MODEL, VAD_MODEL):
            require(
                (work / "data" / "models" / required).is_file(),
                "models folder is missing {}; nothing was downloaded".format(required),
            )
        fixtures = work / "fixtures"
        event_path = _event_log_path(work)
        for index, case in enumerate(cases, 1):
            fixture = fixtures / "{}.wav".format(re.sub(r"[^A-Za-z0-9._-]", "_", case.id))
            process = None
            text: Optional[str] = None
            error: Optional[EvalError] = None
            estimate: Optional[Dict[str, Any]] = None
            timing: Optional[Dict[str, Any]] = None
            event_offset = _event_size(event_path)
            audio_ms = 0.0
            try:
                duration = make_fixture(case.audio, fixture)
                audio_ms = duration * 1000.0
                print(
                    "[{}/{}] {} ({:.1f}s)".format(index, len(cases), case.id, duration),
                    file=sys.stderr,
                )
                case_env = dict(env)
                case_env["HEX_AUDIO_FIXTURE"] = str(fixture)
                for stale in ("local-api.json", "local-api.lock", "listener.lock"):
                    (work / "data" / stale).unlink(missing_ok=True)
                arguments = [str(hex_path), "app", "--hidden"]
                if platform.system() == "Darwin":
                    arguments.extend(["--device", "Audio fixture"])
                log_path = work / "app.log"
                with owner_only_append(log_path) as log:
                    process = subprocess.Popen(
                        arguments,
                        stdin=subprocess.DEVNULL,
                        stdout=log,
                        stderr=log,
                        env=case_env,
                    )
                wait_for_api(process, work, args.app_timeout)
                wait_for_ready(hex_path, case_env, args.app_timeout)
                start_timing = start_dictation(hex_path, case_env, args.app_timeout)
                start_bracket_ms = max(
                    0.0, start_timing["accepted_ms"] - start_timing["sent_ms"]
                )
                # Sleep from the accepted start, not from the send: acceptance
                # is already start_bracket_ms after the send, so the stop lands
                # at fixture_end + start_bracket_ms + margin, not twice the
                # bracket. The guard keeps that inside the appended silence.
                wait_for_fixture_end(duration, start_bracket_ms)
                text, command_ms, final_ready = stop_dictation(
                    hex_path, case_env, 70
                )
                fixture_end = start_timing["sent_ms"] + audio_ms
                stop_sent_ms = final_ready - command_ms
                estimate = {
                    "kind": FIXTURE_ESTIMATE_KIND,
                    "clock": "harness-monotonic",
                    "boundary": FIXTURE_ESTIMATE_BOUNDARY,
                    "fixture_start_ms": start_timing["sent_ms"],
                    "fixture_end_ms": fixture_end,
                    "final_ready_ms": final_ready,
                    "audio_ms": audio_ms,
                    "ms": final_ready - fixture_end,
                    "start_bracket_ms": (
                        start_timing["accepted_ms"] - start_timing["sent_ms"]
                    ),
                    "stop_bracket_ms": command_ms,
                    "scheduled_stop_after_fixture_ms": max(
                        0.0, stop_sent_ms - fixture_end
                    ),
                }
                timing = {
                    "kind": "control_round_trip",
                    "ms": command_ms,
                    "boundary": (
                        "dictation stop accepted to final text returned by the "
                        "control API; no field insertion observed"
                    ),
                }
            except (EvalError, OSError) as caught:
                error = caught if isinstance(caught, EvalError) else EvalError(str(caught))
            finally:
                if process is not None:
                    quit_process(hex_path, case_env, process)
                if not keep and fixture.exists():
                    fixture.unlink()
            if error is not None:
                rows.append(record(case, "failed", error=str(error)))
                continue
            event = _event_pair_estimate(read_events(event_path, event_offset), audio_ms)
            if estimate is not None and event is not None:
                estimate["event"] = event
            rows.append(
                record(
                    case,
                    "ok",
                    final=text,
                    timing=timing,
                    estimate=estimate,
                    provenance={
                        "interface": "hex dictation stop --print",
                        "audio_sha256": case.audio_sha256 or sha256_path(case.audio),
                        "fixture_sha256": sha256_path(fixture) if keep else None,
                        "fixture": "HEX_AUDIO_FIXTURE",
                        "duration_s": round(audio_ms / 1000.0, 3),
                        "event_log": (
                            "event-log cross-check attached (wall-clock ms)"
                            if event is not None
                            else "no unambiguous started/printed event pair"
                        ),
                    },
                )
            )
    finally:
        if keep:
            print("kept work directory: {}".format(work), file=sys.stderr)
        else:
            shutil.rmtree(work, ignore_errors=True)
    metadata = common_metadata(hex_path, "final", ["final"], corpus)
    metadata["models"] = {"directory": models.name}
    metadata["cleanup"] = cleanup
    metadata["timing_methods"] = {
        "observed_paste": (
            "Only explicit latency.kind=observed_paste observations; final mode "
            "never fabricates one."
        ),
        "fixture_end_to_final_estimate": {
            "clock": "harness-monotonic",
            "start": FIXTURE_ESTIMATE_BOUNDARY,
            "end": "dictation stop --print returned final text",
            "not": "field insertion, ASR, or cleanup time",
        },
        "event_cross_check": (
            "Hex live.ndjson dictation started/printed events are wall-clock "
            "milliseconds, not the harness monotonic clock."
        ),
    }
    metadata["command"] = {
        "argv": ["app", "--hidden"]
        + (["--device", "Audio fixture"] if platform.system() == "Darwin" else [])
        + ["; dictation start; dictation stop --print"],
        "boundary": (
            "fixture plays from its start at each microphone open; stop --print "
            "never pastes; fixture end is the annotated source audio duration"
        ),
    }
    return rows, metadata


def ingest_events(
    observations_path: Path, events_path: Path, durations_path: Path, out: Path
) -> int:
    """Merge wall-clock Hex event timings into observations as estimates.

    Durations name the same cases and attempts as the observations and the
    annotated source audio length. The output is still scored by `score`;
    this path recomputes an end-to-end interval offline from an existing
    `live.ndjson` without launching Hex.
    """
    rows = load_observations(observations_path)
    by_key: Dict[Tuple[str, int], Dict[str, Any]] = {}
    for row in rows:
        case_id = row.get("id")
        attempt = row.get("attempt", 1)
        require(isinstance(case_id, str), "observation id must be a string")
        require(
            isinstance(attempt, int) and not isinstance(attempt, bool) and attempt >= 1,
            "observation attempt must be a positive integer",
        )
        key = (case_id, attempt)
        require(key not in by_key, "duplicate observation for {} attempt {}".format(*key))
        by_key[key] = row
    durations = json_load(durations_path)
    require(isinstance(durations, dict), "durations file must be a JSON object")
    require(
        type(durations.get("schema")) is int and durations.get("schema") == 1,
        "durations schema must be 1",
    )
    require(
        durations.get("clock") == "hex-event-wall-ms",
        'durations clock must be "hex-event-wall-ms"',
    )
    runs = durations.get("runs")
    require(isinstance(runs, list) and runs, "durations runs must be nonempty")
    events = read_events(events_path)
    pairs: List[Tuple[Mapping[str, Any], Mapping[str, Any]]] = []
    pending: Optional[Mapping[str, Any]] = None
    for event in events:
        if event.get("kind") != "dictation":
            continue
        phase = event.get("phase")
        if phase == "started":
            require(pending is None, "event log has a started event without a printed event")
            pending = event
        elif phase == "printed" and pending is not None:
            pairs.append((pending, event))
            pending = None
    require(pending is None, "event log has a started event without a printed event")
    require(
        len(pairs) == len(runs),
        "event log has {} started/printed pairs for {} durations".format(
            len(pairs), len(runs)
        ),
    )
    for run, (started_event, printed_event) in zip(runs, pairs):
        require(isinstance(run, dict), "each duration run must be an object")
        case_id = run.get("id")
        attempt = run.get("attempt", 1)
        require(isinstance(case_id, str), "duration run id must be a string")
        require(
            isinstance(attempt, int) and not isinstance(attempt, bool) and attempt >= 1,
            "duration run attempt must be a positive integer",
        )
        audio_ms = run.get("audio_ms")
        require(
            nonnegative_number(audio_ms),
            "duration run audio_ms must be finite and nonnegative",
        )
        row = by_key.get((case_id, attempt))
        require(
            row is not None,
            "no observation for duration run {} attempt {}".format(case_id, attempt),
        )
        require(
            row.get("estimate") is None,
            "observation {} attempt {} already has an estimate".format(case_id, attempt),
        )
        started = started_event.get("timestamp_ms")
        printed = printed_event.get("timestamp_ms")
        require(
            nonnegative_number(started) and nonnegative_number(printed),
            "event timestamps must be finite and nonnegative",
        )
        started = float(started)
        printed = float(printed)
        fixture_end = started + float(audio_ms)
        require(
            printed >= fixture_end,
            "printed event for {} precedes its fixture end".format(case_id),
        )
        row["estimate"] = {
            "kind": FIXTURE_ESTIMATE_KIND,
            "clock": "hex-event-wall-ms",
            "boundary": EVENT_ESTIMATE_BOUNDARY,
            "fixture_start_ms": started,
            "fixture_end_ms": fixture_end,
            "final_ready_ms": printed,
            "audio_ms": float(audio_ms),
            "ms": printed - fixture_end,
        }
    jsonl_dump(out, rows)
    return len(runs)
