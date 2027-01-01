# HexCore for iOS

Build with `scripts/build-xcframework.sh` after installing the workspace packages.
Set `BLOOD_HEX_BLOOD` to the Blood 0.0.30 executable if the workspace pin differs.
The script checks the generated ABI, compiles the bridge with App Extension
restrictions, tests `import HexCore` and writes the framework, a tarball,
a stripped link probe (`HexCore.appex`) and `SHA256SUMS.txt` in `.build/HexCore/`. Link the static framework once, without
embedding. The deployment target is iOS 18.0 or newer on arm64 device or simulator.

**Distribution blocked:** the Blood 0.0.30 runtime still imports `getentropy`
and `dlsym` and contains `proc_pid_rusage` after dead stripping. Keep this build
out of TestFlight and the App Store. Recheck the archive and final extension
with `blood-dev ci ios-audit check FILE --minos 18.0 --extension --strict` using
a version that includes the iOS audit command.

## Deterministic dictation text

Call `hex_text_process(raw, raw_len, config, config_len, out, capacity, &action)`
with UTF-8 byte counts and a writable `uint8_t` action. Use disjoint buffers.
A zero-length buffer may be null. A nonnegative result is the required UTF-8
byte count without a terminator. If it exceeds capacity, the output is
untouched: allocate that many bytes and repeat with identical inputs. Check
`hexm_last_trap_code()` after every call, including zero-length results.
Action 0 means insert the returned text. Action 1 means undo the last dictation
(no text); apply the action once, after the final successful call.

Omit config for shared whitespace, sentence and stutter processing. Otherwise
pass a JSON object. All fields are optional. For example:

```json
{"replacements":[["open code","OpenCode"]],"spoken_symbols":true,"caret_prefix":"try"}
```

- `replacements`: ordered whole-word pairs of find and replacement strings.
- `commands`: enables scratch/undo and spoken formatting. `spoken_symbols`,
  `spoken_formatting`, `remove_fillers`, `tech_words` and `strip_period` are
  independent switches. All switches default to false.
- `app_mode`: `code`, `casual` or `prose`. `style`: `verbatim`, `polished`,
  `casual` or `notes`, with optional boolean `cjk_spacing`.
- `caret_prefix`: text immediately before insertion, used for spacing and case.

Invalid input returns -3 without writing either output. Each input is limited
to 256 KiB. Use at most 1024 rules, with nonblank matches and at most 4 MiB
for the product of transcript bytes and longest replacement bytes. Unknown or
duplicate keys, invalid JSON, types and UTF-8 are rejected. The host owns
translation, optional Cleanup v3 inference and insertion.

## Inference worker

Provide the three compiled graphs and vocabulary described in `ios/hex_coreml.h`.
Use `hx_load` for Blood mel, or `hx_load_with_mel` with `HX_MEL_COREML`
for the optional `Preprocessor.mlmodelc` graph. Load once per worker. Pass matching V2 or V3 assets explicitly.
The input is finite, normalized, mono float32 PCM at 16 kHz. Convert other
sample rates in the host. The shared FP32 mel frontend can differ numerically
from a quantized preprocessor graph.

1. Call `hx_begin` and `hex_core_start(generation, modelRevision, settingsRevision, 0)`
   for each utterance. Use a unique nonzero generation and increasing revisions.
   Keep immutable PCM for replay (up to one hour). Check for null handles, negative
   results and `hexm_last_trap_code()` after raw ABI calls. Abort on a trap.
2. Drive `hex_core_step` with that generation and two disjoint eight-word buffers.
   For `HX_PCM`, pass a packet sequence starting at one and the **added** sample
   count in `a` and `b`. Replay from `out[0]` on `HX_GAP`. `HX_TOUCH_STOP` and
   `HX_DRAG_AWAY` only prepare and dismiss. `HX_STOP` requests `HX_FLUSH`;
   acknowledge with `HX_FLUSHED` carrying final sequence and total samples.
   Use `HX_TIMEOUT` for a missing flush or packet.
3. For `HX_RUN`, save all eight words of the output tag. Send PCM `[tag[2], tag[3])`
   to `hx_window` on the worker. Send `HX_COMPLETED` with the original tag and
   `hex_core_stride` of that slice in `a`, or `HX_FAILED` with the same tag.
   Full windows cover 238080 samples (14.88 s); a quiet frame determines overlap.
   Pause speculation is off by default. To opt in, pass a threshold of 300 to
   60000 ms at start and send `HX_PAUSE` with total and trailing silent samples.
4. Only `HX_MERGE` and `HX_COMMIT_TAIL` authorize `hx_merge` with the returned
   tag. Send `HX_PUMP` after a merge. For `HX_COMMIT_TAIL` after merging, or
   `HX_COMMIT` directly, call `hx_commit` with the sealed sample count. Clips
   shorter than 320 samples commit empty. Reserve four spare bytes for UTF-8.
5. `HX_RECONFIGURE` takes new model and settings revisions. On `HX_RESET`,
   retire outstanding work, call `hx_begin` on the selected model and pump from
   sample zero. On cancellation, call `hx_cancel` and send `HX_CANCEL`. Discard
   output on `HX_CANCELLED` or `HX_ERROR`. Drop the session with `hex_core_drop`
   on every terminal path. Free the model at shutdown, then call `hexm_thread_leave`
   on the worker before it exits.

`hex_mobile.h` is compiler-generated. The low-level mel and TDT calls own separate
handles; use `hex_tdt_reset` between utterances. `hex_tdt_decode` takes a live
bridge context for its synchronous callback and is internal to `hx_window`.
`hex_core_probe` is an ABI diagnostic: it reads a v1 `.hexwords` vocabulary and
runs the shared Cleanup v3 decoder on synthetic zero logits. Its output only
tests interoperability and stack use.
