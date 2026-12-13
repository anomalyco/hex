# Offline dictation and cleanup evaluation

`scripts/dictation-eval.py` scores Hex's recognition and final output against
a fixed corpus and writes one result as machine-readable JSON and readable
Markdown. It is an evaluation harness, not a product feature. The checked-in
sample is synthetic; a passing self-test does not measure Hex quality and is
not evidence of a win over another product.

The entrypoint stays one command with only Python's standard library. Its
implementation is a small package under `scripts/dictation_eval/` (corpus,
observations, scoring, report, environment, process protocol, collectors, and
CLI), so no module carries the whole harness.

## Quick start

From a fresh checkout, no model, server, secret, network, or new dependency is
needed:

```sh
python3 scripts/dictation-eval.py self-test
python3 scripts/test-dictation-eval.py
```

`self-test` scores `tests/fixtures/dictation-eval/` into a temporary
`scorecard.json` and `scorecard.md`, compares the result to known answers, and
deletes the output. It exercises a failed attempt, a missing case, an identifier
with the wrong case, a misplaced/missing punctuation mark, a failed correction,
and absent paste latency. It never starts Hex.

Read the generated report with `--out` when you want to keep it:

```sh
python3 scripts/dictation-eval.py self-test --out .local-corpus/dictation-eval/self-test
```

## Collect from a local build

Every collector writes `<out>/observations.jsonl`, `<out>/run.json`,
`<out>/scorecard.json`, and `<out>/scorecard.md`. Generated files are
owner-only (0600). Output under `.local-corpus/` is ignored by git. The
transcript text in generated output may be private; do not commit it unless
its audio and text are cleared.

### Raw recognition

```sh
python3 scripts/dictation-eval.py collect \
  --hex target/release/hex \
  --corpus tests/fixtures/dictation-eval/audio-smoke.json \
  --mode asr \
  --out .local-corpus/dictation-eval/asr
```

This builds a `hex benchmark-transcription` manifest from cases with an
`audio` path and runs one warmup and one measured pass. That command is
macOS-only in this checkout; the collector says so instead of producing an
empty score on another host. It records the raw
transcript and clip decode time; decode time is a diagnostic, never paste
latency. A local model is required. Pass `--models <folder>` pointing at a Hex
`models` directory (or `--asr-model <gguf>`); otherwise the collector looks
read-only at `HEX_SEED_MODELS`, the normal Hex install, or
`XDG_DATA_HOME/hex/models`. Nothing is downloaded. `--asr-bias` hears with the
corpus identifiers as the scoring vocabulary. Cohere chunks are untouched:
this mode does not add streaming or chunking.

### Cleanup only

```sh
python3 scripts/dictation-eval.py collect \
  --hex target/release/hex \
  --corpus tests/fixtures/dictation-eval/corpus.json \
  --mode cleanup \
  --cleanup-model-dir /path/to/a/local/cleanup/checkpoint \
  --out .local-corpus/dictation-eval/cleanup
```

This sends each case's `verbatim` text to `hex dev cleanup-eval` on stdin,
with the case identifiers as protected terms, and scores the checkpoint's
`rendered` answer. It needs a local cleanup checkpoint that the evaluator can
load (schema 2 or 3, as that command supports). A trace or missing answer
counts as a failed attempt. `latency_ms` from that evaluator is cleanup time,
not recognition or paste latency.

### Final output from the production path

```sh
python3 scripts/dictation-eval.py collect \
  --hex target/release/hex \
  --corpus tests/fixtures/dictation-eval/audio-smoke.json \
  --mode final \
  --out .local-corpus/dictation-eval/final
```

This starts the local binary with an isolated data root and a WAV fixture
(`HEX_AUDIO_FIXTURE`), then runs `dictation start` and `dictation stop
--print`. The printed text is the same processed output that would be pasted,
without a paste. Each case gets one app launch because the fixture replaces
every microphone open; the fixture is copied to mono PCM with 1.5 s of
trailing silence so the stop lands before its loop. Model load is per case, so
this mode is slower than `asr` and `cleanup`.

Each successful case also records an **offline fixture end → final text ready
estimate**. The harness reads `time.monotonic()` immediately before sending
`dictation start`, adds the source audio duration (without the appended
silence) as the annotated fixture end, and reads the clock again when
`dictation stop --print` returns final text. The start command's
`sent_ms` → `accepted_ms` bracket is recorded because the microphone opens
inside that command, so the estimate is conservative (the start is at or
before the fixture's first sample). This is labelled
`fixture_end_to_final_estimate`; it is not paste latency and never enters the
paste percentile. The report shows its p50/p95 separately.

The same run stores Hex's `live.ndjson` `dictation started` and
`dictation printed` events as a wall-clock cross-check when there is exactly one
pair for the case. Event time is not monotonic, so it is corroboration only;
the table uses the monotonic estimate. A saved event log can be re-ingested
offline with `ingest-events` (below) without launching Hex.

Safety and isolation:

- The data root is a fresh temporary directory (`--workdir` selects its
  parent; `--keep-workdir` keeps it for debugging). `HOME`, `USERPROFILE`,
  `APPDATA`, `LOCALAPPDATA`, XDG folders, and `HF_HUB_CACHE` point inside it.
  `HEX_DISABLE_UPDATES=1`.
- The collected binary must contain `HEX_AUDIO_FIXTURE`; otherwise the
  collector refuses to launch it. On macOS it also passes `--device "Audio
  fixture"`, so an older build cannot open the real microphone. The seeded
  settings release the microphone while idle, so the fixture opens only when
  a dictation starts.
- On macOS the copy must already have Microphone and Accessibility grants for
  that exact binary. The collector reads `hex status --json` and stops with
  the missing permission names instead of waiting; it never changes TCC
  grants. A bare development binary often differs from the installed Hex.app
  and needs its own grant. Without those grants, use `--mode asr` and
  `--mode cleanup`, which do not need the listener or a permission.
- The seed links only the default English model, the speech detector, and
  its receipts, plus a local cleanup model. It prefers `cleanup-v3` (the
  production default) and verifies its pinned `.pin` receipt; a complete v2
  folder is used through the legacy `HEX_CLEANUP_V2_DIR` override. An
  incomplete or stale v3 folder with no v2 fallback is refused rather than
  left to download or skip cleanup. The source models stay read-only.
- The child environment is scrubbed of inherited `HEX_*`, `HF_HOME`,
  `HF_ENDPOINT`, `RUST_LOG`, `WGPU_*`, and `RUNE_*` variables before the
  isolated paths are set.
- A v3 cleanup folder is ready only when `.pin` matches production's exact
  pinned digest and the tokenizer, runtime, and platform artifact files are
  present. A v2 fallback is ready only with `tokenizer.json` plus the macOS
  package or one of the Linux/Windows ONNX files. An empty or partial
  `cleanup-v2/` is refused instead of silently skipping cleanup.
- `stop --print` never pastes or copies to the clipboard and Paste Last skips
  it. The timing recorded there is a control round trip from the stop command
  to the returned final text; it is labelled `control_round_trip` and is not
  reported as end-of-speech → paste latency.

`--case <id>` (repeatable) runs one or more cases. Unselected cases are still
scored as `missing`, so that invocation exits 1; `run.json` records
`selected_cases`. `--timeout` bounds batch commands and `--app-timeout`
bounds app startup and dictation readiness.

## Corpus format

The schema is `1`. A corpus is one JSON object:

```json
{
  "schema": 1,
  "name": "my-eval",
  "provenance": {
    "kind": "authored",
    "license": "MIT",
    "synthetic": true,
    "description": "what this is, and what rights it has"
  },
  "cases": [
    {
      "id": "dev-01",
      "category": "developer",
      "verbatim": "open the settings pane and run scripts check dictation cleanup",
      "final": "Open the Settings pane and run scripts/check dictation::cleanup.",
      "identifiers": ["Settings", "scripts/check", "dictation::cleanup"],
      "corrections": [{"accepted": "Thursday", "rejected": "Tuesday"}],
      "audio": "audio/dev-01.wav",
      "audio_sha256": "…64 hex characters…",
      "notes": "optional"
    }
  ]
}
```

- `id` is unique and nonempty. Observation IDs must name a case; duplicate
  case IDs and duplicate `(id, attempt)` observations are refused.
- `verbatim` is the exact reference for raw recognition, before cleanup.
- `final` is the intended final text, after punctuation, formatting, casing,
  identifier spelling, and spoken repairs. It is what an ideal paste contains.
- `identifiers` are exact, case-sensitive strings that must appear in `final`.
  They are checked with word boundaries: `Settings` does not match inside
  `SettingsPane`, `parse_wav_header` does not match
  `parse_wav_header_extra`, and `OpenCode` does not match `opencode`.
- `corrections` name a phrase that must survive (`accepted`) and a phrase that
  must not (`rejected`). The validator refuses a corpus where the rejected
  phrase survives in its own intended final.
- `audio` is optional and relative to the corpus file. `audio_sha256`, when
  present, is verified. The checked-in `audio-smoke.json` reuses three
  vocabulary WAVs without changing them.
- `provenance.synthetic` must be `true` or `false`. A false/synthetic claim
  needs a real, reviewed, rights-cleared corpus; the harness prints whatever
  the corpus declares, so do not overstate it.

Keep checked-in corpora small and authored or rights-cleared. A private corpus
goes outside git (for example under `.local-corpus/`) with owner-only files.
Do not put real meetings, screen content, URLs, or other people's speech in a
committed corpus.

## Observations

`score` reads JSONL (one object per line) or a JSON array. Each object is one
attempt:

```json
{"id":"dev-01","attempt":1,"status":"ok","raw":"…","final":"…",
 "provenance":{"source":"local-build"}}
{"id":"dev-02","attempt":1,"status":"failed","error":"clip was silent"}
```

`attempt` defaults to 1. A successful attempt must contain `raw`, `final`, or
both. A failed attempt must contain a nonempty `error`; failed attempts stay in
the result and in the attempt counts. If several attempts succeed, the earliest
one covering the most requested stages is selected; failed attempts are never
silently dropped. A missing case is reported as `missing`, not omitted.

An observation may also carry `latency` (observed paste), `timing`
(diagnostics), and `estimate` (the fixture end → final text estimate above).
The three are validated separately and never substitute for one another.
`estimate` requires `fixture_start_ms`, `fixture_end_ms`,
`final_ready_ms`, `audio_ms`, `clock`, and `boundary`; its `ms` is
recomputed and must match `final_ready_ms - fixture_end_ms`.

Run metadata is optional but gives provenance and controls which stages are
expected:

```json
{"source":"local-build-final","stages":["final"]}
```

`stages` is a nonempty subset of `asr` and `final`. Without metadata, a stage
counts as expected only when at least one observation supplied it, so an
ASR-only run does not turn every absent final into a failure. An all-failed run
with no text at all assumes both stages. A collector writes `stages`
explicitly.

## What is scored

### Recognition

WER is `(substitutions + deletions + insertions) / reference words` against
`verbatim`, with words lowercased and reduced to alphanumeric runs (Rust's
`benchmark-transcription` normalization). Punctuation, case, and underscores
do not count as word errors. Failed or missing attempts contribute every
reference word as a deletion and stay in `wer`; `successful_wer`
excludes them so the two are never confused.

### Final text

- `exact` compares the final text to `final` after trimming surrounding
  whitespace. Case, punctuation, internal spacing, and identifiers are all
  significant.
- Final WER is the same word-level measure against the intended final text; it
  is a coarse complement to exact matching, not a replacement for it.
- Punctuation is scored as `(line, word position, mark)` for `. , ! ? ; :`.
  A comma in `Run tests, then ship.` is at line 0, word 2; the period is at word
  4. Dots inside paths, identifiers, and decimals and colons inside URLs or
  paths are not sentence punctuation. The summary reports matched, missing,
  extra, misplaced, precision, recall, F1, and position accuracy (the exact
  position recall). A right mark in the wrong place is both missing and extra,
  and `misplaced` shows the same-type mismatch. F1 is `0.0` whenever the
  intended text has punctuation and none of it matched; it is `null` only
  when there is no expected punctuation to score.
- Identifiers are compared per exact occurrence and per case. The summary
  reports expected and exact occurrences, missing, extra, wrong-case variants,
  cases exact, and recall. An identifier present only in another case does not
  earn credit. A path or scope fragment is not an occurrence: `src/main.rs`
  does not match inside `foo/src/main.rs.bak`, and `dictation::cleanup` does
  not match inside `dictation::cleanup::v2`. Case variants already present in
  the intended final do not count as wrong-case output.
- Formatting reports line-break word positions, line breaks exact, and
  capitalization at the expected sentence starts (start of text, after `.`,
  `!`, or `?`, and after a line break). It is deliberately small and
  deterministic; it is not a style grader.
- Corrections report whether each accepted phrase is present and its rejected
  phrase absent in the final text.
- Failures and missing cases remain in every denominator. A failed or missing
  final cannot score a perfect empty comparison: terminal punctuation and line
  breaks are false, and punctuation/identifier metrics reflect the loss. The
  Markdown report lists them separately, and the JSON `attempts.rows` records
  every attempt.

### End-of-speech → stable paste latency

The summary only uses records that carry an explicit observation:

```json
{"latency": {
  "kind": "observed_paste",
  "clock": "monotonic",
  "boundary": "last voiced fixture sample to focused field text stable for 500 ms",
  "end_of_speech_ms": 1200.0,
  "stable_paste_ms": 1642.5
}}
```

`ms` is `stable_paste_ms - end_of_speech_ms`. Both timestamps must be on the
same documented monotonic clock; `stable_paste_ms >= end_of_speech_ms`;
`clock` and `boundary` are required. The report groups by boundary and clock,
uses nearest-rank p50/p95 in milliseconds, and reports successful, failed,
incomplete, and unselected observations plus the cases with no observation.
Only the selected successful attempt with final text enters the percentile. A
failed or raw-only attempt's latency is counted separately and never enters
the percentile or the absent-case list.

### Fixture end → final text ready (estimate)

`--mode final` measures a second, explicitly separate quantity from one
monotonic clock in the harness:

```json
{"estimate": {
  "kind": "fixture_end_to_final_estimate",
  "clock": "harness-monotonic",
  "boundary": "fixture start at the dictation start command send + source audio duration -> dictation stop --print returned final text",
  "fixture_start_ms": 41230.0,
  "fixture_end_ms": 43310.0,
  "final_ready_ms": 44780.0,
  "audio_ms": 2080.0,
  "ms": 1470.0,
  "start_bracket_ms": 32.0,
  "stop_bracket_ms": 38.0,
  "scheduled_stop_after_fixture_ms": 82.0
}}
```

The start is the last harness `time.monotonic()` reading before the
`dictation start` command is sent; the microphone opens during that command,
so `start_bracket_ms` records how far into the command the acceptance landed.
The annotated fixture end is `fixture_start_ms + audio_ms` (the source WAV,
not the appended silence). The end is the monotonic reading when
`dictation stop --print` returns final text. `ms` is
`final_ready_ms - fixture_end_ms` and must be nonnegative. The collector waits
from the accepted start for the source duration plus a 50 ms safety margin.
Acceptance is already `start_bracket_ms` after the send, so stop lands at
`fixture_end + start_bracket_ms + 50 ms` (not twice the bracket), inside the
fixture's trailing silence. That deliberate gap is recorded as
`scheduled_stop_after_fixture_ms` and stays inside `ms`. Because the start
is at or before the first fixture sample, this is a conservative estimate, not
an exact sample stamp. It is still a real end-to-end interval:
recognition, cleanup, and returning the final text all sit between those
bounds.

This number is **not** paste latency, ASR inference, or cleanup time. It is
reported in its own `estimate` table with nearest-rank p50/p95; it never enters
the `latency` percentile and `latency` never enters it. A failed, incomplete,
or unselected attempt is counted and excluded exactly like paste latency. The
JSON also records a `hex-event-wall-ms` cross-check when Hex's `live.ndjson`
holds exactly one `dictation started` / `dictation printed` pair for that
case; wall-clock time is not monotonic, so that value never drives the table.

### Diagnostics

Anything else is a diagnostic:

```json
{"timing": {"kind": "control_round_trip", "ms": 840,
            "boundary": "stop command to returned final text; no field insertion"}}
```

`timing` entries never enter either measurement table. Filing inference,
cleanup, or command time as `latency.kind = observed_paste` is rejected, as is
a `timing.kind` of `observed_paste`. This keeps a synthetic or inference-only
number from being presented as observed paste latency.

### Capturing a real paste measurement offline

The collector deliberately does not paste, so it cannot report paste latency.
To add a matching real observation without user's data:

1. Use a purpose-recorded or synthetic WAV cleared for this work, with a known
   last voiced sample, and a disposable local test field or local test
   application. Do not use a real document, account, meeting, or clipboard.
2. Put the same WAV behind `HEX_AUDIO_FIXTURE` in an isolated data root, run
   the same local build and settings, and dictate into only that field.
3. On one monotonic clock, record the last voiced sample's timestamp and the
   first moment the field contains the intended final text; confirm it stays
   unchanged for 500 ms without charging that window to the measurement. Record
   the boundary and clock strings exactly, plus the case `id` and attempt.
4. Merge the record into the JSONL and score it. Keep the raw observation and
   audio local unless they are explicitly cleared for sharing.

If a probe cannot observe the field, omit `latency`; do not substitute decode
or command time. The report will say that paste latency was not measured.

### Re-ingesting an existing event log offline

`--mode final` keeps one app launch per case, so its `live.ndjson` has one
`dictation started` and one `dictation printed` event per case. To recompute
the estimate from a saved log without launching Hex, supply the annotated
audio duration per case:

```json
{"schema": 1, "clock": "hex-event-wall-ms",
 "runs": [{"id": "dev-01", "attempt": 1, "audio_ms": 2080.0}]}
```

```sh
python3 scripts/dictation-eval.py ingest-events \
  --observations .local-corpus/dictation-eval/final/observations.jsonl \
  --events /path/to/saved/live.ndjson \
  --durations .local-corpus/dictation-eval/final/durations.json \
  --out .local-corpus/dictation-eval/final/observations-with-events.jsonl
python3 scripts/dictation-eval.py score \
  --corpus tests/fixtures/dictation-eval/audio-smoke.json \
  --observations .local-corpus/dictation-eval/final/observations-with-events.jsonl \
  --out .local-corpus/dictation-eval/final/event-rerun
```

The command pairs events in order, requires exactly one `started` → `printed`
pair per run, refuses missing observations, duplicate observations, or rows
that already carry an estimate, and writes owner-only JSONL. Its groups carry `clock = hex-event-wall-ms`, so
they never mix with the monotonic `harness-monotonic` table. This is an
estimate path, not a claim that wall-clock event time is monotonic.

## Reproducing and extending

```sh
python3 scripts/dictation-eval.py validate tests/fixtures/dictation-eval/corpus.json
python3 scripts/dictation-eval.py score \
  --corpus tests/fixtures/dictation-eval/corpus.json \
  --observations .local-corpus/dictation-eval/final/observations.jsonl \
  --run-metadata .local-corpus/dictation-eval/final/run.json \
  --source local-build-final \
  --out .local-corpus/dictation-eval/rerun
```

Related existing interfaces:

- `scripts/vocabulary-eval.py` and `tests/fixtures/vocabulary/`: term recall,
  false replacements, and the emitted WAV corpus. This harness reuses three of
  those WAVs and does not replace that scorer.
- `hex dev cleanup-eval` (`src/dictation/cleanup/v2/eval.rs`): the offline
  cleanup checkpoint interface used by `--mode cleanup`.
- `hex benchmark-transcription` (`src/transcription/benchmark.rs`): the raw
  GGUF benchmark interface used by `--mode asr`.
- `HEX_AUDIO_FIXTURE` (`src/audio/fixture.rs`) and the dictation cases in
  `perf/dictation.bench.ts`: the fixture and isolated-copy pattern used by
  `--mode final`. This harness does not run strobe or measure CPU/memory.

## Limits

- The checked-in sample is authored, synthetic, and incomplete (one case is
  intentionally missing). It demonstrates scoring, not Hex's quality.
- The final collector needs a build with `HEX_AUDIO_FIXTURE`, a local model,
  and a supported desktop host. Its isolated launch, model seeding, and
  permission check were exercised on macOS. That host had no Accessibility
  grant, so it stopped with the message above instead of producing a final
  transcript; no run bypassed the check. The Linux and Windows paths follow
  the same CLI and isolation but were not exercised.
- `--mode asr` needs the macOS-only `hex benchmark-transcription` command.
  `--mode cleanup` uses `hex dev cleanup-eval`, which this checkout routes
  before app startup on every desktop host.
- One app launch per case reloads the model. Use `--case` for focused runs.
- There is no paste observer and no real clipboard use. Paste latency is
  absent unless a separate observation supplies it with its boundary.
- The fixture end → final text estimate is conservative, not sample-exact:
  the start is the `dictation start` command send and the microphone opens
  inside that command. `start_bracket_ms` records the size of that bracket,
  and `scheduled_stop_after_fixture_ms` records the deliberate stop margin.
  It measures the offline print path, not the field insertion a paste performs.
- The cleanup readiness check mirrors production's pinned receipt and required
  files; it does not parse `runtime.json`'s schema or compile the Core ML
  package. Production can still fail a superficially complete folder at load.
- `cleanup-eval` needs a local checkpoint; a normal install may not have one
  suitable for that command even when it has a cleanup model for the app.
- Scores are only comparable when the corpus, model, settings, build hash,
  platform, and observation boundary match. Report counts and failures, not
  just a single percentage.

## Tests

```sh
python3 scripts/test-dictation-eval.py
```

The 89 tests cover the checked-in corpus and audio reuse, perfect and negative
scorecards, identifier case and boundaries, punctuation position and tokenizer
exclusions, line breaks and sentence case, attempts and failures, missing and
duplicate IDs, malformed observations and corpora, absent and observed latency,
zero F1 on dropped punctuation and all-failed runs, an exact latency partition
across successful/failed/incomplete/unselected attempts, fixture-estimate
validation and known nearest-rank quantiles, offline event-log ingestion,
JSON/Markdown agreement, the synthetic-scope wording, complete v2/v3 cleanup
seeding, fixture copying and environment isolation, the binary safety guard,
macOS permission readiness, the production control wire shape (checked against
`src/control.rs` and `src/control/cli.rs` and exercised through deterministic
stubs), module-style import of the entrypoint, subprocess termination, and
the no-network/no-clipboard import boundary. They never launch the real Hex, open a microphone, play audio, or
read user data.
