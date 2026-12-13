"""Scorecase metrics and corpus summaries."""
from __future__ import annotations

import collections
from pathlib import Path
from typing import Any, Dict, List, Mapping, Optional, Sequence

from .common import percentile, ratio, sha256_path
from .corpus import SCHEMA, Case
from .observations import (
    FIXTURE_ESTIMATE_KIND,
    OBSERVED_PASTE_KIND,
    _validate_records,
    metadata_stages,
    select_attempt,
    stage_fields,
)
from .text import (
    PUNCTUATION,
    identifier_count,
    line_break_positions,
    normalized_words,
    mark_key,
    punctuation_marks,
    sentence_start_positions,
    word_at,
    word_errors,
)

TOOL = "hex-dictation-eval"


def score_case(
    case: Case, selected: Optional[Mapping[str, Any]], stages: Sequence[str]
) -> Dict[str, Any]:
    raw_text = selected["raw"] if selected else None
    final_text = selected["final"] if selected else None
    fields = stage_fields()
    missing_stages = (
        [stage for stage in stages if selected is None or selected[fields[stage]] is None]
        if selected is not None
        else list(stages)
    )
    result: Dict[str, Any] = {
        "id": case.id,
        "category": case.category,
        "status": (
            "failed" if selected is None else ("partial" if missing_stages else "ok")
        ),
        "attempt": selected["attempt"] if selected else None,
        "raw": raw_text,
        "final": final_text,
        "reference": {"verbatim": case.verbatim, "final": case.final},
        "metrics": {},
        "diagnostics": {
            "timing": selected.get("timing") if selected else None,
            "provenance": selected.get("provenance") if selected else {},
        },
        "error": (
            selected.get("error")
            if selected and selected.get("error")
            else (
                None
                if not missing_stages
                else "missing stage output: {}".format(", ".join(missing_stages))
            )
        ),
    }
    metrics = result["metrics"]
    if "asr" in stages:
        reference_words = len(normalized_words(case.verbatim))
        if raw_text is None:
            metrics["asr"] = {
                "evaluated": True,
                "word_errors": reference_words,
                "reference_words": reference_words,
                "wer": 1.0 if reference_words else None,
                "failed": True,
            }
        else:
            errors, words = word_errors(case.verbatim, raw_text)
            metrics["asr"] = {
                "evaluated": True,
                "word_errors": errors,
                "reference_words": words,
                "wer": ratio(errors, words),
                "failed": False,
            }
    else:
        metrics["asr"] = {"evaluated": False}

    if "final" not in stages:
        metrics["final"] = {"evaluated": False}
        return result

    exact_final = final_text is not None and final_text.strip() == case.final.strip()
    if final_text is None:
        final_word_errors = len(normalized_words(case.final))
        final_reference_words = final_word_errors
        final_wer = 1.0 if final_reference_words else None
    else:
        final_word_errors, final_reference_words = word_errors(case.final, final_text)
        final_wer = ratio(final_word_errors, final_reference_words)

    expected_marks = punctuation_marks(case.final)
    actual_marks = punctuation_marks(final_text) if final_text is not None else []
    expected_counter = collections.Counter(mark_key(mark) for mark in expected_marks)
    actual_counter = collections.Counter(mark_key(mark) for mark in actual_marks)
    exact_matched = sum((expected_counter & actual_counter).values())
    missing_marks = sum(expected_counter.values()) - exact_matched
    extra_marks = sum(actual_counter.values()) - exact_matched
    misplaced = 0
    for mark in PUNCTUATION:
        expected_by_key = collections.Counter(
            mark_key(item) for item in expected_marks if item["mark"] == mark
        )
        actual_by_key = collections.Counter(
            mark_key(item) for item in actual_marks if item["mark"] == mark
        )
        exact_count = sum((expected_by_key & actual_by_key).values())
        misplaced += max(
            0,
            min(sum(expected_by_key.values()), sum(actual_by_key.values()))
            - exact_count,
        )
    if final_text is None:
        precision = 0.0 if expected_marks else None
        recall = 0.0 if expected_marks else None
        f1 = 0.0 if expected_marks else None
    elif not expected_marks:
        precision = 0.0 if actual_marks else None
        recall = None
        f1 = None
    else:
        precision = ratio(exact_matched, len(actual_marks)) if actual_marks else 0.0
        recall = ratio(exact_matched, len(expected_marks))
        f1 = (
            0.0
            if precision + recall == 0
            else 2 * precision * recall / (precision + recall)
        )

    identifier_details = []
    expected_identifier_occurrences = 0
    exact_identifier_occurrences = 0
    missing_identifiers = 0
    extra_identifiers = 0
    wrong_case_identifiers = 0
    for identifier in case.identifiers:
        expected_count = identifier_count(case.final, identifier)
        actual_count = (
            identifier_count(final_text, identifier) if final_text is not None else 0
        )
        exact_count = min(expected_count, actual_count)
        case_insensitive_count = (
            identifier_count(final_text, identifier, case_sensitive=False)
            if final_text is not None
            else 0
        )
        expected_other_case = (
            identifier_count(case.final, identifier, case_sensitive=False)
            - expected_count
        )
        wrong_case = max(
            0, case_insensitive_count - actual_count - expected_other_case
        )
        expected_identifier_occurrences += expected_count
        exact_identifier_occurrences += exact_count
        missing_identifiers += max(0, expected_count - actual_count)
        extra_identifiers += max(0, actual_count - expected_count)
        wrong_case_identifiers += wrong_case
        identifier_details.append(
            {
                "text": identifier,
                "expected": expected_count,
                "actual": actual_count,
                "exact": exact_count,
                "missing": max(0, expected_count - actual_count),
                "extra": max(0, actual_count - expected_count),
                "wrong_case": wrong_case,
            }
        )
    identifiers_exact = final_text is not None and all(
        item["expected"] == item["actual"] and item["wrong_case"] == 0
        for item in identifier_details
    )

    expected_line_breaks = line_break_positions(case.final)
    actual_line_breaks = (
        line_break_positions(final_text) if final_text is not None else []
    )
    expected_starts = sentence_start_positions(case.final)
    capitalized = 0
    for position in expected_starts:
        expected_word = word_at(case.final, position)
        actual_word = word_at(final_text, position) if final_text is not None else None
        if (
            expected_word
            and actual_word
            and expected_word[0].isupper() == actual_word[0].isupper()
        ):
            capitalized += 1
    expected_terminal = case.final.rstrip()[-1:] in ".!?"
    actual_terminal = (
        final_text.rstrip()[-1:] in ".!?" if final_text is not None else False
    )

    corrections = []
    for correction in case.corrections:
        accepted_count = identifier_count(
            final_text or "", correction.accepted, case_sensitive=False
        )
        rejected_count = identifier_count(
            final_text or "", correction.rejected, case_sensitive=False
        )
        corrections.append(
            {
                "accepted": correction.accepted,
                "rejected": correction.rejected,
                "accepted_present": accepted_count > 0,
                "rejected_present": rejected_count > 0,
                "applied": accepted_count > 0 and rejected_count == 0,
            }
        )

    metrics["final"] = {
        "evaluated": True,
        "exact": exact_final,
        "word_errors": final_word_errors,
        "reference_words": final_reference_words,
        "wer": final_wer,
        "failed": final_text is None,
        "identifiers": {
            "details": identifier_details,
            "expected_occurrences": expected_identifier_occurrences,
            "exact_occurrences": exact_identifier_occurrences,
            "missing": missing_identifiers,
            "extra": extra_identifiers,
            "wrong_case": wrong_case_identifiers,
            "exact": identifiers_exact,
        },
        "punctuation": {
            "expected": expected_marks,
            "actual": actual_marks,
            "matched": exact_matched,
            "missing": missing_marks,
            "extra": extra_marks,
            "misplaced": misplaced,
            "precision": precision,
            "recall": recall,
            "f1": f1,
            "position_accuracy": recall,
            "terminal_expected": expected_terminal,
            "terminal_correct": (
                final_text is not None and expected_terminal == actual_terminal
            ),
        },
        "formatting": {
            "line_breaks_expected": expected_line_breaks,
            "line_breaks_actual": actual_line_breaks,
            "line_breaks_exact": (
                final_text is not None
                and expected_line_breaks == actual_line_breaks
            ),
            "sentence_starts": len(expected_starts),
            "sentence_starts_capitalized": capitalized,
        },
        "corrections": corrections,
    }
    return result


def _summarize(
    cases: Sequence[Case],
    case_results: Sequence[Mapping[str, Any]],
    records: Sequence[Mapping[str, Any]],
    stages: Sequence[str],
) -> Dict[str, Any]:
    total = len(cases)
    statuses = collections.Counter(result["status"] for result in case_results)
    summary: Dict[str, Any] = {
        "cases": total,
        "attempt_records": len(records),
        "successful_cases": statuses.get("ok", 0),
        "partial_cases": statuses.get("partial", 0),
        "failed_cases": statuses.get("failed", 0),
        "missing_cases": statuses.get("missing", 0),
    }
    if "asr" in stages:
        asr = [result["metrics"]["asr"] for result in case_results]
        errors = sum(item["word_errors"] for item in asr)
        words = sum(item["reference_words"] for item in asr)
        successful_asr = [item for item in asr if not item.get("failed")]
        successful_errors = sum(item["word_errors"] for item in successful_asr)
        successful_words = sum(item["reference_words"] for item in successful_asr)
        summary["asr"] = {
            "evaluated": True,
            "evaluated_cases": total,
            "word_errors": errors,
            "reference_words": words,
            "wer": ratio(errors, words),
            "successful_cases": len(successful_asr),
            "successful_word_errors": successful_errors,
            "successful_reference_words": successful_words,
            "successful_wer": ratio(successful_errors, successful_words),
            "failed_reference_words": words - successful_words,
        }
    else:
        summary["asr"] = {"evaluated": False}

    if "final" in stages:
        finals = [result["metrics"]["final"] for result in case_results]
        exact = sum(1 for item in finals if item["exact"])
        errors = sum(item["word_errors"] for item in finals)
        words = sum(item["reference_words"] for item in finals)
        expected_marks = sum(len(item["punctuation"]["expected"]) for item in finals)
        actual_marks = sum(len(item["punctuation"]["actual"]) for item in finals)
        matched_marks = sum(item["punctuation"]["matched"] for item in finals)
        missing_marks = sum(item["punctuation"]["missing"] for item in finals)
        extra_marks = sum(item["punctuation"]["extra"] for item in finals)
        misplaced_marks = sum(item["punctuation"]["misplaced"] for item in finals)
        if expected_marks == 0:
            punctuation_precision = 0.0 if actual_marks else None
            punctuation_recall = None
        else:
            punctuation_precision = (
                0.0 if actual_marks == 0 else ratio(matched_marks, actual_marks)
            )
            punctuation_recall = ratio(matched_marks, expected_marks)
        identifier_expected = sum(
            item["identifiers"]["expected_occurrences"] for item in finals
        )
        identifier_exact = sum(
            item["identifiers"]["exact_occurrences"] for item in finals
        )
        identifier_missing = sum(item["identifiers"]["missing"] for item in finals)
        identifier_extra = sum(item["identifiers"]["extra"] for item in finals)
        identifier_wrong_case = sum(item["identifiers"]["wrong_case"] for item in finals)
        identifier_cases = sum(1 for item in finals if item["identifiers"]["details"])
        identifier_cases_exact = sum(
            1
            for item in finals
            if item["identifiers"]["details"] and item["identifiers"]["exact"]
        )
        expected_starts = sum(item["formatting"]["sentence_starts"] for item in finals)
        capitalized_starts = sum(
            item["formatting"]["sentence_starts_capitalized"] for item in finals
        )
        line_break_cases = sum(
            1
            for item in finals
            if item["formatting"]["line_breaks_expected"]
            or item["formatting"]["line_breaks_actual"]
        )
        line_break_exact = sum(
            1
            for item in finals
            if (
                item["formatting"]["line_breaks_expected"]
                or item["formatting"]["line_breaks_actual"]
            )
            and item["formatting"]["line_breaks_exact"]
        )
        correction_cases = [item for item in finals if item["corrections"]]
        corrections = [
            correction
            for item in correction_cases
            for correction in item["corrections"]
        ]
        summary["final"] = {
            "evaluated": True,
            "evaluated_cases": total,
            "exact_cases": exact,
            "exact_rate": ratio(exact, total),
            "word_errors": errors,
            "reference_words": words,
            "wer": ratio(errors, words),
            "punctuation": {
                "expected": expected_marks,
                "matched": matched_marks,
                "missing": missing_marks,
                "extra": extra_marks,
                "misplaced": misplaced_marks,
                "precision": punctuation_precision,
                "recall": punctuation_recall,
                "f1": None,
                "position_accuracy": punctuation_recall,
            },
            "identifiers": {
                "cases": identifier_cases,
                "cases_exact": identifier_cases_exact,
                "expected_occurrences": identifier_expected,
                "exact_occurrences": identifier_exact,
                "missing": identifier_missing,
                "extra": identifier_extra,
                "wrong_case": identifier_wrong_case,
                "recall": ratio(identifier_exact, identifier_expected),
            },
            "formatting": {
                "line_break_cases": line_break_cases,
                "line_breaks_exact_cases": line_break_exact,
                "sentence_starts": expected_starts,
                "sentence_starts_capitalized": capitalized_starts,
                "capitalization_rate": ratio(capitalized_starts, expected_starts),
            },
            "corrections": {
                "cases": len(correction_cases),
                "expected": len(corrections),
                "applied": sum(1 for item in corrections if item["applied"]),
            },
        }
        punctuation = summary["final"]["punctuation"]
        if punctuation["precision"] is not None and punctuation["recall"] is not None:
            total_pr = punctuation["precision"] + punctuation["recall"]
            punctuation["f1"] = (
                0.0
                if total_pr == 0
                else 2
                * punctuation["precision"]
                * punctuation["recall"]
                / total_pr
            )
    else:
        summary["final"] = {"evaluated": False}
    return summary


def _partition(
    records: Sequence[Mapping[str, Any]],
    selected: Mapping[str, Mapping[str, Any]],
    field: str,
):
    observed = [record for record in records if record[field]]
    failed = [record for record in observed if record["status"] != "ok"]
    incomplete = [
        record
        for record in observed
        if record["status"] == "ok" and record["final"] is None
    ]
    unselected = [
        record
        for record in observed
        if record["status"] == "ok"
        and record["final"] is not None
        and selected.get(record["id"]) is not record
    ]
    included = [
        record
        for record in observed
        if record["status"] == "ok"
        and record["final"] is not None
        and selected.get(record["id"]) is record
    ]
    return observed, included, failed, incomplete, unselected


def _group_rows(
    records: Sequence[Mapping[str, Any]], field: str
) -> List[Dict[str, Any]]:
    groups: Dict[tuple, List[float]] = collections.defaultdict(list)
    for record in records:
        measurement = record[field]
        groups[(measurement["boundary"], measurement["clock"])].append(
            measurement["ms"]
        )
    rows = []
    for (boundary, clock), values in sorted(groups.items()):
        rows.append(
            {
                "boundary": boundary,
                "clock": clock,
                "count": len(values),
                "p50_ms": percentile(values, 0.50),
                "p95_ms": percentile(values, 0.95),
                "min_ms": min(values),
                "max_ms": max(values),
            }
        )
    return rows


def _timing_summary(
    cases: Sequence[Case],
    records: Sequence[Mapping[str, Any]],
    selected: Mapping[str, Mapping[str, Any]],
    stages: Sequence[str],
    *,
    kind: str,
    field: str,
    note: str,
) -> Dict[str, Any]:
    observed, included, failed, incomplete, unselected = _partition(
        records, selected, field
    )
    group_rows = _group_rows(included, field)
    observed_cases = {record["id"] for record in observed}
    absent = []
    if "final" in stages:
        absent = [case.id for case in cases if case.id not in observed_cases]
    result = {
        "kind": kind,
        "unit": "ms",
        "observations": len(observed),
        "successful_observations": len(included),
        "failed_observations": len(failed),
        "incomplete_observations": len(incomplete),
        "unselected_observations": len(unselected),
        "groups": group_rows,
        "absent_cases": absent,
        "failed_attempts": [
            {
                "id": record["id"],
                "attempt": record["attempt"],
                "error": record["error"],
                "ms": record[field]["ms"],
                "boundary": record[field]["boundary"],
            }
            for record in failed
        ],
        "incomplete_attempts": [
            {
                "id": record["id"],
                "attempt": record["attempt"],
                "ms": record[field]["ms"],
                "boundary": record[field]["boundary"],
            }
            for record in incomplete
        ],
        "note": note if not group_rows else "The boundary and clock are stated per group.",
    }
    return result


def _latency_summary(
    cases: Sequence[Case],
    records: Sequence[Mapping[str, Any]],
    selected: Mapping[str, Mapping[str, Any]],
    stages: Sequence[str],
) -> Dict[str, Any]:
    return _timing_summary(
        cases,
        records,
        selected,
        stages,
        kind=OBSERVED_PASTE_KIND,
        field="latency",
        note="No observed paste latency: this run does not measure field insertion.",
    )


def _estimate_summary(
    cases: Sequence[Case],
    records: Sequence[Mapping[str, Any]],
    selected: Mapping[str, Mapping[str, Any]],
    stages: Sequence[str],
) -> Dict[str, Any]:
    summary = _timing_summary(
        cases,
        records,
        selected,
        stages,
        kind=FIXTURE_ESTIMATE_KIND,
        field="estimate",
        note=(
            "No fixture end -> final text ready estimate: this run did not "
            "measure the offline fixture path."
        ),
    )
    summary["event_corroborated_observations"] = sum(
        1
        for record in records
        if record["estimate"]
        and record["estimate"].get("event")
        and record["status"] == "ok"
        and record["final"] is not None
        and selected.get(record["id"]) is record
    )
    return summary


def score(
    corpus,
    raw_records: Sequence[Mapping[str, Any]],
    metadata: Optional[Mapping[str, Any]] = None,
    observations_path: Optional[Path] = None,
    source: str = "unspecified",
) -> Dict[str, Any]:
    metadata = dict(metadata or {})
    records = _validate_records(corpus, raw_records)
    stages = metadata_stages(metadata, records)
    by_case: Dict[str, List[Mapping[str, Any]]] = collections.defaultdict(list)
    for record in records:
        by_case[record["id"]].append(record)
    selected = {
        case.id: select_attempt(by_case.get(case.id, []), stages)
        for case in corpus.cases
    }
    case_results = [
        score_case(case, selected[case.id], stages) for case in corpus.cases
    ]
    # Distinguish a case with no record from one with only failed attempts.
    for result in case_results:
        attempts = by_case.get(result["id"], [])
        if not attempts:
            result["status"] = "missing"
            result["error"] = "no observation"
        elif selected[result["id"]] is None:
            result["status"] = "failed"
            first = sorted(attempts, key=lambda item: item["attempt"])[0]
            result["error"] = first["error"] or "all attempts failed"
    summary = _summarize(corpus.cases, case_results, records, stages)
    latency = _latency_summary(corpus.cases, records, selected, stages)
    estimate = _estimate_summary(corpus.cases, records, selected, stages)
    attempts = []
    for record in sorted(records, key=lambda item: (item["id"], item["attempt"])):
        attempts.append(
            {
                "id": record["id"],
                "attempt": record["attempt"],
                "status": record["status"],
                "error": record["error"],
                "has_raw": record["raw"] is not None,
                "has_final": record["final"] is not None,
                "selected": selected.get(record["id"]) is record,
                "latency": record["latency"],
                "timing": record["timing"],
                "estimate": record["estimate"],
                "provenance": record["provenance"],
            }
        )
    failures = [
        {
            "id": result["id"],
            "status": result["status"],
            "error": result["error"],
            "attempts": len(by_case.get(result["id"], [])),
        }
        for result in case_results
        if result["status"] != "ok"
    ]
    return {
        "schema": SCHEMA,
        "tool": {"name": TOOL, "version": SCHEMA},
        "corpus": {
            "name": corpus.name,
            "file": corpus.path.name,
            "sha256": corpus.sha256,
            "cases": len(corpus.cases),
            "categories": dict(
                sorted(collections.Counter(case.category for case in corpus.cases).items())
            ),
            "provenance": corpus.provenance,
        },
        "run": {
            "source": metadata.get("source", source),
            "stages": stages,
            "metadata": metadata,
            "observations": {
                "file": observations_path.name if observations_path else None,
                "sha256": sha256_path(observations_path) if observations_path else None,
                "records": len(records),
            },
        },
        "attempts": {
            "records": len(records),
            "ok": sum(1 for record in records if record["status"] == "ok"),
            "failed": sum(1 for record in records if record["status"] == "failed"),
            "cases_observed": len(by_case),
            "missing_cases": [
                result["id"] for result in case_results if result["status"] == "missing"
            ],
            "rows": attempts,
        },
        "summary": summary,
        "latency": latency,
        "estimate": estimate,
        "cases": case_results,
        "failures": failures,
    }
