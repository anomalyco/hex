# Cleanup schema 3 runtime contract

Live cleanup and `hex dev cleanup-eval` select the decoder from the bundle's
`runtime.json`: schema 2 retains an independent-head Pure comparison path, schema 3 uses the
structural decoder and permanent safety (Pure). Missing schema metadata retains
v2 compatibility; unsupported or malformed schemas fail open.

The live folder is `HEX_CLEANUP_MODEL_DIR`, then the legacy
`HEX_CLEANUP_V2_DIR`, then `<models>/cleanup-v3/`. The default is
CleanupTaggerV3.1, pinned to release `model-cleanup-tagger-3` (schema 3, Pure).
The macOS and ONNX archives install atomically into `cleanup-v3/` on demand;
existing `cleanup-v2/` installs are left untouched. Overrides never trigger a
download. A changed bundle takes effect on the next model load (restart Hex or
turn cleanup off and on to release an already-warm model). The same worker owns either model, retains idle
unloading and per-request deadlines, and keeps the entire raw transcript if
any line fails. Live requests carry the current transcription model's ASR
family and dictation style; Parakeet models use `parakeet`, Apple Speech uses
`apple`, and other recognizers use the conservative punctuated `qwen3` policy.

## Export two inputs and five named outputs

A bundle contains `tokenizer.json`, `runtime.json`, and the platform model:

- Core ML: `CleanupTaggerV3.mlpackage`, loaded with `.cpuOnly`.
- Tract: `cleanup_tagger_v3.int8.onnx`, using weight-only INT8 folding.
- Schema 2 bundles keep their existing names and independent-head decoder.

The inputs are `input_ids` and `attention_mask`, each `[1,T]`. ONNX receives
`int64`; the Core ML bridge receives `int32`. Every supplied position has mask
1; windows are unpadded. There is no prosody input.

Outputs must have these exact names, axes, widths, and finite float values:

| Name | Shape | Meaning |
| --- | --- | --- |
| `action_logits` | `[1,T,15]` | Action CRF emissions |
| `left_punct_proj` | `[1,T,64]` | Left survivor projection |
| `right_punct_proj` | `[1,T,64]` | Right survivor projection |
| `case_logits` | `[1,T,4]` | Case delta logits |
| `span_logits` | `[1,T,11]` | ITN BIO emissions |

The runtime uses the first BPE token of each atom. It stitches emissions before
decoding one global CRF path. Core ML uses at most 512 tokens; Tract uses at
most 256. Adjacent windows overlap by 16 atoms, or as many as fit while making
progress. The score furthest from either window edge wins; ties retain the
earlier window.

## Preserve the exact source surface when atomizing

`src/dictation/cleanup/v2/atoms.rs` is the atomization reference:

- Preserve leading whitespace separately.
- Split at whitespace, attached U+2014/U+2013 dashes, internal `--`, CJK
  ideographs, and full-width punctuation.
- Keep ordinary ASCII punctuation attached to its word.
- Keep URLs containing `://`, email tokens containing `@`, and leading `--`
  flags opaque.
- Store each atom as exact `core` and `trailing_sep` byte slices. Dashes belong
  to the separator of the preceding atom.
- Feed `core + trailing_sep.trim_end()` to BPE. NFC is applied only inside BPE,
  never to the source slices.

For example, `So—um—the` has cores `So`, `um`, `the`, with separators `—`, `—`,
and empty. Concatenating the leading slice and every core/separator pair is
byte-identical to the input. The Unicode roundtrip test checks every scalar.

When `prefix_tokens` is true, register these five added tokens:

```text
<asr:qwen3> <asr:parakeet> <asr:apple> <style:prose> <style:casual>
```

Each window is `[CLS] <asr:...> <style:...> atoms... [SEP]`. Prefix positions
consume token capacity but produce no atoms. Missing prefix IDs refuse load.
With `prefix_tokens: false`, no prefixes are inserted.

## Write weights and ordered labels into runtime.json

Required keys:

| Key | Contract |
| --- | --- |
| `schema_version` | Exactly `3` |
| `max_seq_len` | Integer from 5 through 512, including special tokens |
| `expected_folded_matmuls` | Number of INT8 projection patterns in this export |
| `action_crf.start` | 15 finite scores |
| `action_crf.end` | 15 finite scores |
| `action_crf.trans` | 15 rows of 15 finite scores, indexed `[from][to]` |
| `punct_pair.weight` | 9 rows of 131 finite weights |
| `punct_pair.bias` | 9 finite biases |
| `schema.heads` | The four ordered label arrays below |

The known v2 INT8 export folds 44 projections. Do not copy that count to a v3
export: count its projections, including the pair-projection heads. A mismatch
refuses loading.

Optional keys:

```json
{
  "prefix_tokens": true,
  "decode": {
    "keep_bias": 0.2,
    "min_span_prob": 0.5,
    "min_punct_edit_prob": 0.95,
    "min_nonseam_punct_edit_prob": 0.85,
    "min_case_edit_prob": 0.95,
    "delete_openers": false,
    "use_itn": true
  },
  "decode_by_asr": {}
}
```

Those are the decode defaults. `prefix_tokens` defaults to false. A
`decode_by_asr` entry named `qwen3`, `parakeet`, or `apple` replaces the base
decode object for that ASR. Missing fields in an entry use the defaults above,
not the base object's values. Probability thresholds must be finite in `[0,1]`.

Exact `schema.heads`:

```json
{
  "action": [
    "KEEP", "B_OPENER", "I_OPENER", "S_FILLER",
    "B_FILLER", "I_FILLER", "E_FILLER",
    "S_RESTART", "B_RESTART", "I_RESTART", "E_RESTART",
    "B_REPARANDUM", "I_REPARANDUM", "B_CUE", "I_CUE"
  ],
  "punct_edit": [
    "KEEP_RAW", "STRIP_PUNCT", "SET_COMMA", "SET_PERIOD",
    "SET_QUESTION", "SET_EXCLAMATION", "SET_COLON",
    "SET_NEWLINE", "SET_BULLET"
  ],
  "case_edit": ["KEEP_RAW", "CAP_FIRST", "LOWER_FIRST", "ALL_CAPS"],
  "span": [
    "O", "B_NUMBER", "I_NUMBER", "B_EMAIL", "I_EMAIL",
    "B_URL", "I_URL", "B_CODE", "I_CODE", "B_UNIT", "I_UNIT"
  ]
}
```

## Train with the same hard CRF constraints

The valid start states are `KEEP`, `B_OPENER`, `S_FILLER`, `B_FILLER`,
`S_RESTART`, `B_RESTART`, and `B_REPARANDUM`.

- `B_FILLER` and `I_FILLER` can only advance to `I_FILLER` or `E_FILLER`.
- `B_RESTART` and `I_RESTART` can only advance to `I_RESTART` or `E_RESTART`.
- `B_REPARANDUM` and `I_REPARANDUM` can only advance to `I_REPARANDUM` or `B_CUE`.
- `B_OPENER` and `I_OPENER` can continue to `I_OPENER` or any valid start.
- `B_CUE` and `I_CUE` can continue to `I_CUE` or any valid start.
- Other states can advance only to a valid start.
- Unfinished filler, restart, and reparandum states cannot end a sequence.

The runtime applies negative infinity to illegal transitions. Export finite
learned weights, not serialized infinities. `keep_bias` is subtracted once at
each `KEEP -> non-KEEP` transition. BOS counts as a virtual KEEP.

For each maximal contiguous non-KEEP interval `[a,b]` in the Viterbi path, the
gate computes the joint posterior that **every** position in that interval is
non-KEEP. It sums all such legal state paths, with unrestricted context outside
the interval. It does not multiply token marginals. If that probability is
below `min_span_prob`, the whole interval becomes KEEP.

The 11-state span decoder uses zero transition weights with hard BIO masks:
an `I_KIND` may only follow `B_KIND` or `I_KIND`, and cannot start a sequence.
Each Viterbi BIO run must clear `min_span_prob` by its marginal span posterior;
runs below the floor revert to `O`. ITN formats only intact surviving runs
accepted by its closed grammar.

## Score punctuation between the final survivors

Safety runs before the pair readout. For each surviving left atom and its next
surviving right atom, build these 131 features:

```text
left_punct_proj[left]        64
right_punct_proj[right]      64
deleted_between              1
raw_comma_or_dash            1
deleted_span_had_terminal    1
```

At EOS, use an all-zero right projection. The three flags are float 0 or 1:

- `deleted_between`: at least one atom was deleted between the two survivors,
  including a deleted tail before EOS.
- `raw_comma_or_dash`: the left core ends with a comma, or its separator
  contains U+2014, U+2013, or `--`.
- `deleted_span_had_terminal`: a deleted core ends in `.`, `?`, or `!`, ignoring
  trailing quotes/brackets. An internal URL period does not count.

Compute `weight @ features + bias`, mask illegal edits, then apply softmax.
Use the winning class only when its posterior meets `min_punct_edit_prob`;
otherwise use KEEP_RAW.

On Qwen3/Apple, deletion seams and atoms with existing clause punctuation
permit STRIP_PUNCT, SET_COMMA, SET_PERIOD, and SET_QUESTION. Non-seam edits
use `min_nonseam_punct_edit_prob` (default 0.85, including older bundles that
omit the field); seams use `min_punct_edit_prob`. Unpunctuated non-seams
permit only KEEP_RAW. On Parakeet, an unpunctuated non-seam
also permits SET_COMMA/PERIOD/QUESTION; existing punctuation is preserved.
Parakeet deletion seams permit all nine classes.

CAP_FIRST and LOWER_FIRST affect Unicode scalar zero only. ALL_CAPS explicitly
affects the whole core. CAP_FIRST is suppressed whenever the preceding survivor
did not end a sentence (`BOS`, `\n`, `.`, `?`, `!`, `:`), and non-seam
`SET_PERIOD`/`SET_QUESTION` is suppressed on dangling articles (`the`, `a`,
`an`) or prepositions before auxiliaries without WH-stranding license. When
leading atoms containing an uppercase initial are deleted at a sentence start,
an unlocked non-CLI first survivor promotes to CAP_FIRST unless ALL_CAPS wins;
lines that began lowercase preserve their case decision.
Protected code/path surfaces suppress punctuation and case edits. Plain integers remain deletion-protected and case-locked, but may
change trailing clause punctuation. Decimal/version tokens and other structured
surfaces remain punctuation-locked. An ITN run uses its final source atom's left projection and its
first source atom's case logits.

Both renderers format context-anchored four-digit 24-hour times and split
clock ranges (`from 18 to 20, 30` → `from 18:00 to 20:30`). Year, port,
amount, and count contexts remain literal. Tagged clock spans require an
explicit time marker (`am`/`pm`, `o'clock`, `hours`/`local`/`utc`/`gmt`) or an
unpunctuated preceding time preposition (`at`, `by`, `around`, `until`,
`from`, ...). Partial number spans before scale words (`hundred`, `thousand`,
`million`, `billion`) and standalone ordinals before `one`/`ones` stay prose.

## Pure retains permanent safety; legacy repair is removed

Pure runs deletion vetoes for protected terms, digits, URLs, paths,
code-like surfaces, CJK, and negations (exempting closed-set hyphenated vocal
backchannels `uh-huh`, `mm-hmm`, `uh-uh`), mid-sentence deletions crossing a
sentence terminal (`.`, `?`, `!`) without an exact lexical repeat, clause-final
`[X, "actually."]` corrections, and context vetoes for quotative or grammatical
verb `like`, `like` as a mentioned word or a comparison (`the word like`,
`behave like that`, `like on the screenshot`), `I mean` right after an unpunctuated subordinator (`when`,
`whenever`, `what`, `whatever`, `if`), idiomatic `la la`, and comma-separated
`[object, subject]` pronoun clause boundaries. Leading fillers unmerge from
adjacent restarts, and stacked/suffix exact repeats (including filler bridges)
are exempt when repeated on the right. Structurally paired reparandum/cue
states may replace a protected token only when a matching replacement follows
on the right; independent v2 DELETE_CORRECTION predictions do not.

An all-delete line is restored. Lossless rendering and deterministic ITN,
clock, vocabulary, email, and developer-token normalization remain. Stage 4A/4B removes the legacy action/seam guards, stutter lists, punctuation
rescue, and guarded-renderer-only meridiem relocation. The structural v3
decoder, permanent safety, closed-grammar ITN, clock formatting, and active
post-processing remain. Schema-2 recorded-head/tokenizer parity is retained;
fixtures and tests for the deleted guarded renderer are retired.

## Evaluate NDJSON through Rust

```sh
hex dev cleanup-eval --model-dir ./checkpoint --guard-mode pure --asr qwen3
```

Input, one object per line:

```json
{"id":"seam-1","text":"We can, uh, ship","protected_terms":["useState"],"asr":"qwen3","casual":false}
```

Output contains `id`, `rendered`, `actions` (one array per source line), `trace`,
and `latency_ms`. Per-case ASR/style overrides the CLI defaults. Actions describe
the post-safety decisions. The request deadline is one second after model load;
any line failure returns the entire original transcript and clears actions.

Both schemas support only `--guard-mode pure` (the default). The removed
`shipped` value is rejected by CLI argument validation; there is no live guard
mode environment switch. Explicit schema-2 overrides remain useful for offline
model comparisons, but no longer reproduce the retired guarded runtime.

The default macOS archive is `HexCleanupTagger-3-macos.zip` (30,444,561 bytes,
SHA-256 `7fe0c6d2d0330ad0ed7ceaf82c518cef4c04b12b28dfd12490a7dca9cdc1f603`);
Windows/Linux use `HexCleanupTagger-3-onnx.zip` (26,975,342 bytes,
SHA-256 `e8e468e3e36b45a0c62f6aab136a49ecb0de451e43690f02bffe5303140c42ce`).

## Real-export regression smoke

The opt-in `real_v3_bundle_loads_and_renders_on_both_backends` test loads the
platform runtime and Tract from `HEX_CLEANUP_MODEL_DIR`. On macOS it compares
Core ML and ONNX actions and final text for 30 cases: five inputs across three
ASR policies and both styles. It exercises filler removal, corrections,
protected code/flags, clock formatting, and vocabulary joins. Run it through
`scripts/check real_v3_bundle --run-ignored all --success-output immediate`.
When checks run remotely, set the override on the worker and copy the bundle
there first; neither the bundle nor compiled model belongs in git.

## Historical schema-2 Linux four-thread measurements

The ignored `cleanup_onnx_four_thread_latency_and_parity` test lives in
`real_model_tests.rs` and uses the root Cargo manifest and lockfile:

```sh
HEX_CLEANUP_V2_DIR=/path/to/export \
  cargo test --release --locked --bin hex \
  cleanup_onnx_four_thread_latency_and_parity -- --ignored --nocapture
```

Measured on Linux x86_64, an 8-vCPU AMD EPYC 9554P VM, with Tract 0.23.11 and
the v2 INT8 export SHA-256
`1c7094916de39ec87be6c42ffdb6e8437022af08140ef43e184869c149b14b6b`.
The loader folds exactly 44 projections. The benchmark checks every output
float bit against a single-thread executor, then measures 50 four-thread
inferences after five warmups. Load, optimization, and thread-pool creation
are excluded. Inputs repeat a fixed token sequence with CLS/SEP.

| Tokens | p50 (ms) | p95 (ms) | Four-head bitwise parity |
| --- | --- | --- | --- |
| 32 | 12.327 | 13.988 | Exact |
| 64 | 23.784 | 35.007 | Exact |
| 200 | 78.795 | 90.696 | Exact |
| 256 | 92.948 | 104.504 | Exact |

These results miss the proposed p95 targets of 25 ms at T=64 and 55 ms at
T=200. They establish executor parity and measured latency, not v3 model
quality or a matched before/after speedup.