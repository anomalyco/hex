"""Offline dictation and cleanup evaluation for Hex.

The command-line entrypoint is `scripts/dictation-eval.py`; it keeps the
zero-dependency, one-command workflow while the implementation lives in this
package so each module stays reviewable.

The aliases below preserve the helper names the original single-file harness
exposed. The checked-in tests and read-only reproductions load the entrypoint
as a module, so keeping those names avoids a breaking import change.
"""
from __future__ import annotations

import os
import platform
from pathlib import Path

from .common import (
    EvalError,
    require as _require,
    sha256_path as _sha256_path,
    json_load as _json_load,
    owner_only_text as _owner_only_text,
    owner_only_append as _owner_only_append,
    json_dump as _json_dump,
    jsonl_dump as _jsonl_dump,
    percentile as _percentile,
    ratio as _ratio,
)
from .text import (
    PUNCTUATION,
    identifier_count,
    line_break_positions,
    normalized_words,
    punctuation_marks,
    sentence_start_positions,
    word_errors,
    _is_scored_punctuation,
    _identifier_boundary,
    _identifier_char,
    mark_key as _mark_key,
    word_at as _word_at,
)
from .corpus import SCHEMA, Case, Corpus, Correction, load_corpus
from .observations import (
    STAGES,
    load_observations,
    load_observations as _load_observations,
    metadata_stages as _metadata_stages,
    select_attempt as _select_attempt,
    stage_fields as _stage_fields,
    _validate_estimate,
    _validate_latency,
    _validate_records,
    _validate_timing,
)
from .scoring import (
    TOOL,
    score,
    score_case,
    _estimate_summary,
    _latency_summary,
    _summarize,
)
from .report import (
    render_markdown,
    write_scorecard,
    write_scorecard as _write_scorecard,
    _escape,
    _num,
    _pct,
)
from .environment import (
    base_environment as _base_environment,
    cleanup_v2_ready as _cleanup_v2_ready,
    cleanup_v3_pin as _cleanup_v3_pin,
    cleanup_v3_ready as _cleanup_v3_ready,
    discover_models as _discover_models,
    link_models as _link_models,
    link_or_copy as _link_or_copy,
    make_fixture as _make_fixture,
    models_directory as _models_directory,
    prepare_data_root as _prepare_data_root,
    resolve_hex as _resolve_hex,
    selected_cases as _selected_cases,
    _settings_document,
)
from .process import (
    binary_mentions_fixture as _binary_mentions_fixture,
    cli as _cli,
    hex_version as _hex_version,
    quit_process as _quit,
    reply as _reply,
    run as _run,
    start_dictation as _start_dictation,
    stop_dictation as _stop_dictation,
    supports_command as _supports_command,
    wait_for_api as _wait_for_api,
    wait_for_ready as _wait_for_ready,
)
from .collect import (
    bias_vocabulary as _bias_vocabulary,
    collect_asr as _collect_asr,
    collect_cleanup as _collect_cleanup,
    collect_final as _collect_final,
    common_metadata as _common_metadata,
    read_events,
    record as _record,
    score_and_write as _score_and_write,
    write_run as _write_run,
    _event_pair_estimate,
)

__all__ = [
    "Case",
    "Corpus",
    "EvalError",
    "load_corpus",
    "score",
    "render_markdown",
]
