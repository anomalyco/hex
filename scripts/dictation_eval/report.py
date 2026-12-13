"""Markdown scorecard rendering."""
from __future__ import annotations

from typing import Any, Mapping, Optional

from .common import json_dump, owner_only_text


def _pct(value: Optional[float]) -> str:
    return "n/a" if value is None else "{:.1f}%".format(value * 100)


def _num(value: Optional[float], places: int = 1) -> str:
    return "n/a" if value is None else ("{:." + str(places) + "f}").format(value)


def _escape(value: Any) -> str:
    return str(value).replace("|", "\\|").replace("\n", " ")


def _render_timing_section(
    lines,
    summary: Mapping[str, Any],
    *,
    title: str,
    measured: str,
    absent: str,
) -> None:
    lines.extend(["## " + title, ""])
    if summary["groups"]:
        lines.extend(
            [
                measured,
                "",
                "| Boundary | Clock | n | p50 ms | p95 ms | min ms | max ms |",
                "| --- | --- | ---: | ---: | ---: | ---: | ---: |",
            ]
        )
        for group in summary["groups"]:
            lines.append(
                "| {} | {} | {} | {} | {} | {} | {} |".format(
                    _escape(group["boundary"]),
                    _escape(group["clock"]),
                    group["count"],
                    _num(group["p50_ms"]),
                    _num(group["p95_ms"]),
                    _num(group["min_ms"]),
                    _num(group["max_ms"]),
                )
            )
        lines.extend(
            [
                "",
                "Observed attempts: {} successful, {} failed, {} incomplete, "
                "{} unselected; {} cases have no observation.".format(
                    summary["successful_observations"],
                    summary["failed_observations"],
                    summary["incomplete_observations"],
                    summary["unselected_observations"],
                    len(summary["absent_cases"]),
                ),
                "",
            ]
        )
    else:
        lines.extend(
            [
                absent
                + " {} incomplete, {} failed, and {} unselected observations "
                "were excluded.".format(
                    summary["incomplete_observations"],
                    summary["failed_observations"],
                    summary["unselected_observations"],
                ),
                "",
            ]
        )


def render_markdown(result: Mapping[str, Any]) -> str:
    corpus = result["corpus"]
    summary = result["summary"]
    latency = result["latency"]
    estimate = result.get("estimate")
    run = result["run"]
    provenance = corpus["provenance"]
    scope = (
        "synthetic fixtures; this is a harness check, not a measurement of Hex"
        if provenance.get("synthetic")
        else "declared corpus; see provenance"
    )
    lines = [
        "# Hex dictation & cleanup eval scorecard",
        "",
        "**Scope:** {} · **source:** `{}` · **cases:** {} · **corpus SHA-256:** `{}`".format(
            scope, run["source"], corpus["cases"], corpus["sha256"]
        ),
        "",
        "## Attempts",
        "",
        "| Case records | Attempts ok | Attempts failed | Cases succeeded | Cases partial | Cases failed | Cases missing |",
        "| ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
        "| {} | {} | {} | {} | {} | {} | {} |".format(
            summary["attempt_records"],
            result["attempts"]["ok"],
            result["attempts"]["failed"],
            summary["successful_cases"],
            summary["partial_cases"],
            summary["failed_cases"],
            summary["missing_cases"],
        ),
        "",
    ]
    if summary["asr"].get("evaluated"):
        asr = summary["asr"]
        lines.extend(
            [
                "## Recognition (corpus WER vs verbatim)",
                "",
                "| Word errors | Reference words | WER | Successful WER | Failed reference words |",
                "| ---: | ---: | ---: | ---: | ---: |",
                "| {} | {} | {} | {} | {} |".format(
                    asr["word_errors"],
                    asr["reference_words"],
                    _pct(asr["wer"]),
                    _pct(asr["successful_wer"]),
                    asr["failed_reference_words"],
                ),
                "",
            ]
        )
    if summary["final"].get("evaluated"):
        final = summary["final"]
        punctuation = final["punctuation"]
        identifiers = final["identifiers"]
        formatting = final["formatting"]
        corrections = final["corrections"]
        lines.extend(
            [
                "## Final output",
                "",
                "| Exact final | Exact rate | Final WER |",
                "| ---: | ---: | ---: |",
                "| {} / {} | {} | {} |".format(
                    final["exact_cases"],
                    final["evaluated_cases"],
                    _pct(final["exact_rate"]),
                    _pct(final["wer"]),
                ),
                "",
                "### Punctuation (type + line + word position)",
                "",
                "| Matched | Missing | Extra | Misplaced | Precision | Recall | F1 | Position accuracy |",
                "| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
                "| {} | {} | {} | {} | {} | {} | {} | {} |".format(
                    punctuation["matched"],
                    punctuation["missing"],
                    punctuation["extra"],
                    punctuation["misplaced"],
                    _pct(punctuation["precision"]),
                    _pct(punctuation["recall"]),
                    _pct(punctuation["f1"]),
                    _pct(punctuation["position_accuracy"]),
                ),
                "",
                "### Identifiers (case-sensitive exact)",
                "",
                "| Cases exact | Expected occurrences | Exact occurrences | Missing | Extra | Wrong case | Recall |",
                "| ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
                "| {} / {} | {} | {} | {} | {} | {} | {} |".format(
                    identifiers["cases_exact"],
                    identifiers["cases"],
                    identifiers["expected_occurrences"],
                    identifiers["exact_occurrences"],
                    identifiers["missing"],
                    identifiers["extra"],
                    identifiers["wrong_case"],
                    _pct(identifiers["recall"]),
                ),
                "",
                "### Formatting",
                "",
                "| Line-break cases exact | Sentence starts capitalized |",
                "| ---: | ---: |",
                "| {} | {} / {} |".format(
                    (
                        "n/a"
                        if formatting["line_break_cases"] == 0
                        else "{} / {}".format(
                            formatting["line_breaks_exact_cases"],
                            formatting["line_break_cases"],
                        )
                    ),
                    formatting["sentence_starts_capitalized"],
                    formatting["sentence_starts"],
                ),
                "",
                "### Corrections",
                "",
                "| Cases with repairs | Repair spans expected | Applied |",
                "| ---: | ---: | ---: |",
                "| {} | {} | {} |".format(
                    corrections["cases"], corrections["expected"], corrections["applied"]
                ),
                "",
            ]
        )
    _render_timing_section(
        lines,
        latency,
        title="End-of-speech → stable paste latency",
        measured=(
            "Observed only from explicit `latency.kind = observed_paste` records on one "
            "monotonic clock. Units: milliseconds, nearest-rank percentiles."
        ),
        absent=(
            "Not reported: no observed end-of-speech → stable-paste measurement was "
            "supplied. Inference and command timings are not paste latency."
        ),
    )
    if estimate is not None:
        _render_timing_section(
            lines,
            estimate,
            title="Fixture end → final text ready (offline estimate)",
            measured=(
                "Estimated in final mode on the harness `time.monotonic()` clock: "
                "the start is the `dictation start` command send, the annotated "
                "fixture end is that timestamp plus the source audio duration, and "
                "the end is `dictation stop --print` returning final text. The "
                "microphone-open bracket is recorded per observation. This is not "
                "an observed paste, ASR, or cleanup measurement."
            ),
            absent=(
                "Not reported: no fixture end → final text ready estimate was "
                "supplied. This section never borrows paste latency, inference, or "
                "command timings."
            ),
        )
        corroborated = estimate.get("event_corroborated_observations") or 0
        if corroborated:
            lines[-1:-1] = [
                "",
                "{} selected {} {} a wall-clock Hex event-log cross-check; "
                "the table uses only the monotonic estimate.".format(
                    corroborated,
                    "observation" if corroborated == 1 else "observations",
                    "carries" if corroborated == 1 else "carry",
                ),
            ]
    lines.extend(
        [
            "## Cases",
            "",
            "| ID | Category | Status | Attempt | ASR WER | Final exact | Identifiers | Punct F1 |",
            "| --- | --- | --- | ---: | ---: | :---: | :---: | ---: |",
        ]
    )
    for case in result["cases"]:
        metrics = case["metrics"]
        asr = metrics.get("asr", {})
        final_metrics = metrics.get("final", {})
        identifiers_exact = (
            "n/a"
            if not final_metrics.get("evaluated")
            or not final_metrics["identifiers"]["details"]
            else ("yes" if final_metrics["identifiers"]["exact"] else "no")
        )
        lines.append(
            "| {} | {} | {} | {} | {} | {} | {} | {} |".format(
                _escape(case["id"]),
                _escape(case["category"]),
                _escape(case["status"]),
                "" if case["attempt"] is None else case["attempt"],
                _pct(asr.get("wer")) if asr.get("evaluated") else "n/a",
                (
                    "n/a"
                    if not final_metrics.get("evaluated")
                    else ("yes" if final_metrics["exact"] else "no")
                ),
                identifiers_exact,
                (
                    "n/a"
                    if not final_metrics.get("evaluated")
                    else _pct(final_metrics["punctuation"]["f1"])
                ),
            )
        )
    lines.append("")
    differing = [
        case
        for case in result["cases"]
        if case["metrics"].get("final", {}).get("evaluated")
        and not case["metrics"]["final"]["exact"]
    ]
    if differing:
        lines.extend(["## Case diffs", ""])
        for case in differing:
            actual = (case["final"] or "").replace("`", "'").replace("\n", " ⏎ ")
            expected = case["reference"]["final"].replace("`", "'").replace("\n", " ⏎ ")
            if len(actual) > 180:
                actual = actual[:177] + "…"
            if len(expected) > 180:
                expected = expected[:177] + "…"
            lines.append(
                "- **{}** — got `{}`; expected `{}`".format(
                    _escape(case["id"]), actual, expected
                )
            )
        lines.append("")
    if result["failures"]:
        lines.extend(["## Failures and gaps", ""])
        for failure in result["failures"]:
            if failure["status"] == "missing":
                reason = "no observation recorded"
            elif failure["error"]:
                reason = _escape(failure["error"])
            else:
                reason = failure["status"]
            lines.append(
                "- **{}** — {}: {}".format(
                    _escape(failure["id"]), failure["status"], reason
                )
            )
        lines.append("")
    lines.extend(
        [
            "Provenance is in the JSON result and the corpus file. Synthetic examples are "
            "not evidence of Hex quality; only observations from a declared local build and "
            "audio fixtures are.",
            "",
        ]
    )
    return "\n".join(lines)


def write_scorecard(
    result: Mapping[str, Any], json_path, markdown_path
) -> None:
    json_dump(json_path, result)
    owner_only_text(markdown_path, render_markdown(result))
