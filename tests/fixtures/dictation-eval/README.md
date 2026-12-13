# Dictation and cleanup eval fixtures

These files are inputs to `scripts/dictation-eval.py`. They are synthetic and
authored for scoring tests; they are not recordings of Hex users and are not
evidence of Hex quality.

- `corpus.json`: 13 short English developer, technical, and conversational
  cases with intended punctuation, identifiers, spoken repairs, and one
  spoken checklist with line breaks.
- `audio-smoke.json`: three unchanged WAVs reused from
  `tests/fixtures/vocabulary/` (see that folder's README and provenance).
- `sample-observations.jsonl`: observations authored to exercise a failed
  attempt, a retry, a missing case, wrong identifier case, misplaced/missing
  punctuation, and a failed correction. No paste latency or fixture timing is
  claimed.
- `sample-run.json`: run metadata for the sample (`stages: asr, final`).
- `expected-scorecard.json`: the known summary for `self-test`, including an
  empty fixture-estimate section because the sample claims no such timing.

Run `python3 scripts/dictation-eval.py self-test` to compare the sample against
the known answers. The main documentation is [`docs/dictation-eval.md`](../../../docs/dictation-eval.md).