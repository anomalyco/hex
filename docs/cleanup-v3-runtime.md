# Cleanup schema 3 runtime contract

Schema 3 is an additive, offline decoder for checkpoint evaluation. The live
cleanup path still uses schema 2. This document tells the trainer how to export
a bundle accepted by `hex dev cleanup-eval`; it does not authorize publishing
or graduating a model.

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
ITN formats only intact surviving runs accepted by its closed grammar.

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

On Qwen3/Apple, non-seams permit only KEEP_RAW. Deletion seams also permit
STRIP_PUNCT, SET_PERIOD, and SET_QUESTION. On Parakeet, an unpunctuated non-seam
also permits SET_COMMA/PERIOD/QUESTION; existing punctuation is preserved.
Parakeet deletion seams permit all nine classes.

CAP_FIRST and LOWER_FIRST affect Unicode scalar zero only. ALL_CAPS explicitly
affects the whole core. Protected code/path surfaces suppress punctuation and
case edits. An ITN run uses its final source atom's left projection and its
first source atom's case logits.

## Pure bypasses legacy repair but retains permanent safety

Pure runs atomic deletion vetoes for protected terms, digits, URLs, paths,
code-like surfaces, CJK, and negations, plus the right-context quotative `like`
check. Exact repeated prefixes can be exempt, including a model-tagged filler
bridge; protected material in the bridge is still vetoed. Only structurally
paired reparandum/cue states receive the correction exemption. Independent
v2 DELETE_CORRECTION predictions do not.

An all-delete line is restored. Lossless rendering and deterministic ITN,
clock, vocabulary, email, and developer-token normalization remain. Pure
bypasses the legacy action/seam guards, stutter lists, and punctuation rescue.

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

Schema 2 supports `--guard-mode shipped` and `pure` through the same rendering
pipeline used by live dictation. Schema 3 supports only Pure; requesting
Shipped produces a fail-open trace. Debug builds may select live v2 Pure with
`HEX_CLEANUP_GUARD_MODE=pure`.

No v3 checkpoint, download installer, or live v3 selection is included here.
The next integration must carry real ASR/style metadata and pass checkpoint
quality and cross-platform parity gates before live use.
## Linux four-thread measurements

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