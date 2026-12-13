"""Observation loading, validation, and attempt selection."""
from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Dict, List, Mapping, Optional, Sequence

from .common import EvalError, finite_number, nonnegative_number, require
from .corpus import Corpus

STAGES = ("asr", "final")
OBSERVED_PASTE_KIND = "observed_paste"
FIXTURE_ESTIMATE_KIND = "fixture_end_to_final_estimate"
FIXTURE_ESTIMATE_BOUNDARY = (
    "fixture start at the dictation start command send + source audio duration "
    "-> dictation stop --print returned final text"
)
EVENT_ESTIMATE_BOUNDARY = (
    "dictation started event + source audio duration -> "
    "dictation printed event"
)


def load_observations(path: Path) -> List[Dict[str, Any]]:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise EvalError("no such file or unreadable file: {} ({})".format(path, error)) from error
    except UnicodeError as error:
        raise EvalError("{} is not UTF-8 text: {}".format(path, error)) from error
    try:
        if text.lstrip().startswith("["):
            rows = json.loads(text)
            require(isinstance(rows, list), "observation array must hold objects")
        else:
            rows = []
            for number, line in enumerate(text.splitlines(), 1):
                if not line.strip():
                    continue
                try:
                    rows.append(json.loads(line))
                except json.JSONDecodeError as error:
                    raise EvalError(
                        "{}:{} is not valid JSON: {}".format(path, number, error)
                    ) from error
    except json.JSONDecodeError as error:
        raise EvalError("{} is not valid JSON: {}".format(path, error)) from error
    require(rows, "observations file is empty")
    require(all(isinstance(row, dict) for row in rows), "observations must be objects")
    return rows


def _validate_latency(record: Mapping[str, Any], where: str) -> Optional[Dict[str, Any]]:
    latency = record.get("latency")
    if latency is None:
        return None
    require(isinstance(latency, dict), where + ".latency must be an object")
    kind = latency.get("kind")
    require(
        kind == OBSERVED_PASTE_KIND,
        where
        + '.latency.kind must be "observed_paste"; put inference or command '
        + "timings under .timing, never paste latency",
    )
    for key in ("end_of_speech_ms", "stable_paste_ms"):
        value = latency.get(key)
        require(
            nonnegative_number(value),
            "{}.latency.{} must be a finite, nonnegative number".format(where, key),
        )
    end = float(latency["end_of_speech_ms"])
    stable = float(latency["stable_paste_ms"])
    require(
        stable >= end,
        where + ".latency must satisfy 0 <= end_of_speech_ms <= stable_paste_ms",
    )
    for key in ("boundary", "clock"):
        value = latency.get(key)
        require(
            isinstance(value, str) and value.strip(),
            "{}.latency.{} must be a nonempty string".format(where, key),
        )
    return {
        "kind": OBSERVED_PASTE_KIND,
        "end_of_speech_ms": end,
        "stable_paste_ms": stable,
        "ms": stable - end,
        "boundary": latency["boundary"].strip(),
        "clock": latency["clock"].strip(),
    }


def _validate_timing(record: Mapping[str, Any], where: str) -> Optional[Dict[str, Any]]:
    timing = record.get("timing")
    if timing is None:
        return None
    require(isinstance(timing, dict), where + ".timing must be an object")
    kind = timing.get("kind")
    require(
        isinstance(kind, str) and kind.strip(),
        where + ".timing.kind must be nonempty",
    )
    require(
        kind != OBSERVED_PASTE_KIND,
        where + ".timing must not carry paste latency; use .latency",
    )
    value = timing.get("ms")
    require(
        nonnegative_number(value),
        where + ".timing.ms must be a finite, nonnegative number",
    )
    boundary = timing.get("boundary")
    require(
        isinstance(boundary, str) and boundary.strip(),
        where + ".timing.boundary must be nonempty",
    )
    return {
        "kind": kind.strip(),
        "ms": float(value),
        "boundary": boundary.strip(),
    }


def _validate_event_estimate(
    event: Any, where: str, audio_ms: float
) -> Optional[Dict[str, Any]]:
    if event is None:
        return None
    require(isinstance(event, dict), where + ".estimate.event must be an object")
    for key in ("started_ms", "printed_ms"):
        require(
            nonnegative_number(event.get(key)),
            "{}.estimate.event.{} must be a finite, nonnegative number".format(where, key),
        )
    started = float(event["started_ms"])
    printed = float(event["printed_ms"])
    require(
        printed >= started,
        where + ".estimate.event.printed_ms must not precede started_ms",
    )
    clock = event.get("clock")
    require(
        isinstance(clock, str) and clock.strip(),
        where + ".estimate.event.clock must be nonempty",
    )
    boundary = event.get("boundary")
    require(
        isinstance(boundary, str) and boundary.strip(),
        where + ".estimate.event.boundary must be nonempty",
    )
    # The event clock is wall-clock Hex event time, never the harness's
    # monotonic clock. Its interval is a corroborating estimate only.
    ms = (printed - started) - audio_ms
    require(
        ms >= 0,
        where + ".estimate.event implies the final text preceded the fixture end",
    )
    return {
        "clock": clock.strip(),
        "boundary": boundary.strip(),
        "started_ms": started,
        "printed_ms": printed,
        "ms": ms,
    }


def _validate_estimate(record: Mapping[str, Any], where: str) -> Optional[Dict[str, Any]]:
    estimate = record.get("estimate")
    if estimate is None:
        return None
    require(isinstance(estimate, dict), where + ".estimate must be an object")
    require(
        estimate.get("kind") == FIXTURE_ESTIMATE_KIND,
        where
        + '.estimate.kind must be "'
        + FIXTURE_ESTIMATE_KIND
        + '"; an end-to-end fixture estimate is not a paste measurement',
    )
    for key in ("fixture_start_ms", "fixture_end_ms", "final_ready_ms", "audio_ms"):
        require(
            nonnegative_number(estimate.get(key)),
            "{}.estimate.{} must be a finite, nonnegative number".format(where, key),
        )
    start = float(estimate["fixture_start_ms"])
    end = float(estimate["fixture_end_ms"])
    ready = float(estimate["final_ready_ms"])
    audio = float(estimate["audio_ms"])
    require(end >= start, where + ".estimate.fixture_end_ms must not precede fixture_start_ms")
    require(ready >= end, where + ".estimate.final_ready_ms must not precede fixture_end_ms")
    require(
        abs((end - start) - audio) <= 1.0,
        where + ".estimate.fixture_end_ms must equal fixture_start_ms + audio_ms",
    )
    for key in ("boundary", "clock"):
        value = estimate.get(key)
        require(
            isinstance(value, str) and value.strip(),
            "{}.estimate.{} must be a nonempty string".format(where, key),
        )
    start_bracket = estimate.get("start_bracket_ms")
    if start_bracket is not None:
        require(
            nonnegative_number(start_bracket),
            where + ".estimate.start_bracket_ms must be finite and nonnegative",
        )
        start_bracket = float(start_bracket)
    stop_bracket = estimate.get("stop_bracket_ms")
    if stop_bracket is not None:
        require(
            nonnegative_number(stop_bracket),
            where + ".estimate.stop_bracket_ms must be finite and nonnegative",
        )
        stop_bracket = float(stop_bracket)
    stop_after_fixture = estimate.get("scheduled_stop_after_fixture_ms")
    if stop_after_fixture is not None:
        require(
            nonnegative_number(stop_after_fixture),
            where
            + ".estimate.scheduled_stop_after_fixture_ms must be finite and nonnegative",
        )
        stop_after_fixture = float(stop_after_fixture)
    computed = ready - end
    supplied = estimate.get("ms")
    if supplied is not None:
        require(finite_number(supplied), where + ".estimate.ms must be a finite number")
        require(
            abs(float(supplied) - computed) <= 0.5,
            "{}.estimate.ms must equal final_ready_ms - fixture_end_ms".format(where),
        )
    event = _validate_event_estimate(estimate.get("event"), where, audio)
    normalized = {
        "kind": FIXTURE_ESTIMATE_KIND,
        "clock": estimate["clock"].strip(),
        "boundary": estimate["boundary"].strip(),
        "fixture_start_ms": start,
        "fixture_end_ms": end,
        "final_ready_ms": ready,
        "audio_ms": audio,
        "ms": computed,
        "start_bracket_ms": start_bracket,
        "stop_bracket_ms": stop_bracket,
        "scheduled_stop_after_fixture_ms": stop_after_fixture,
        "event": event,
    }
    return normalized


def _validate_records(
    corpus: Corpus, raw_records: Sequence[Mapping[str, Any]]
) -> List[Dict[str, Any]]:
    known = set(corpus.case_ids)
    records: List[Dict[str, Any]] = []
    seen: set = set()
    for index, raw in enumerate(raw_records, 1):
        where = "observation {}".format(index)
        case_id = raw.get("id")
        require(
            isinstance(case_id, str) and case_id,
            where + ".id must be a nonempty string",
        )
        require(case_id in known, where + " names an unknown case: {}".format(case_id))
        attempt = raw.get("attempt", 1)
        require(
            isinstance(attempt, int) and not isinstance(attempt, bool) and attempt >= 1,
            where + ".attempt must be a positive integer",
        )
        key = (case_id, attempt)
        require(key not in seen, "duplicate observation for {} attempt {}".format(case_id, attempt))
        seen.add(key)
        status = raw.get("status", "ok")
        require(status in ("ok", "failed"), where + '.status must be "ok" or "failed"')
        raw_text = raw.get("raw")
        final_text = raw.get("final")
        for key_name, value in (("raw", raw_text), ("final", final_text)):
            require(
                value is None or isinstance(value, str),
                "{}.{} must be a string when present".format(where, key_name),
            )
        error = raw.get("error")
        if status == "ok":
            require(
                raw_text is not None or final_text is not None,
                where + " is ok but holds neither raw nor final text",
            )
        else:
            require(
                isinstance(error, str) and error.strip(),
                where + " failed without a nonempty error",
            )
        provenance = raw.get("provenance", {})
        require(isinstance(provenance, dict), where + ".provenance must be an object")
        record = {
            "id": case_id,
            "attempt": attempt,
            "status": status,
            "raw": raw_text.strip() if isinstance(raw_text, str) else None,
            "final": final_text.strip() if isinstance(final_text, str) else None,
            "error": error.strip() if isinstance(error, str) else None,
            "provenance": provenance,
            "latency": _validate_latency(raw, where),
            "timing": _validate_timing(raw, where),
            "estimate": _validate_estimate(raw, where),
        }
        records.append(record)
    return records


def stage_fields() -> Mapping[str, str]:
    return {"asr": "raw", "final": "final"}


def select_attempt(
    records: Sequence[Mapping[str, Any]], stages: Sequence[str]
) -> Optional[Mapping[str, Any]]:
    fields = stage_fields()
    successful = [record for record in records if record["status"] == "ok"]
    if not successful:
        return None

    def coverage(record: Mapping[str, Any]) -> int:
        return sum(record[fields[stage]] is not None for stage in stages)

    return sorted(successful, key=lambda record: (-coverage(record), record["attempt"]))[0]


def metadata_stages(
    metadata: Mapping[str, Any], records: Sequence[Mapping[str, Any]]
) -> List[str]:
    stages = metadata.get("stages")
    if stages is not None:
        require(
            isinstance(stages, list)
            and stages
            and all(stage in STAGES for stage in stages)
            and len(set(stages)) == len(stages),
            "run metadata stages must be unique members of {}".format(list(STAGES)),
        )
        return list(stages)
    observed = []
    for stage in STAGES:
        field = stage_fields()[stage]
        if any(record["status"] == "ok" and record[field] is not None for record in records):
            observed.append(stage)
    # An all-failed run has no text to infer from. Score both references so
    # every failed attempt stays in a denominator rather than crashing.
    return observed or list(STAGES)
