# Mobile core verification

Checks `libs/hex/core` the way a mobile host would link it. `probe/` is a verification-only
C ABI over `hex.core`. It is built as a static library and linked into small C hosts.

```sh
scripts/verify-mobile-core.sh                          # strict, as a release must pass
scripts/verify-mobile-core.sh --allow-known-upstream   # development only
bun test tools/verify_mobile_core/                     # tests of the harness itself
```

Needs Bun, a C compiler, `nm`, and the pinned Blood toolchain. Output goes to `.build/mobile-core/`.

## Gates

| Gate | Command | Fails when |
|---|---|---|
| Imports and strings | `scan FILE` | The library imports a banned call, or any section holds a private API name, a runtime knob, or a research identifier from the iOS privacy audit. |
| Size | `size FILE [--baseline FILE] [--max-bytes N]` | The stripped binary grows by more than 2,000,000 bytes. Prints the delta and `__TEXT`, `__DATA`, and TLS. |
| Surface | `surface --host BIN` | Any part of the core is missing from the linked library or answers wrongly. Runs even with `--cases`. |
| Limits | `limits --host BIN` | A valid `.hexwords` document of exactly 8 MiB is not read, or one byte more is not refused as `tooLarge`. Both are generated in memory and run even with `--cases`. |
| Replay | `replay --host BIN [--cases FILE] [--reference FILE] [--out FILE]` | Any answer differs from the expected one, or the core traps. |
| Memory | `mem --host BIN` | Footprint keeps growing under steady work, or `blood_thread_leave()` leaves more than 2 MiB behind after a 32 MiB burst. |

An import counts as resolved only when some member of the archive defines exactly the same
name as a global symbol. A local definition of that name in another member does not hide it.

The scan denies these imports, with or without the leading underscore of Mach-O:
`getentropy`, `__getdirentries64`, `proc_pid*`, `__ulock_*`, `fdatasync`, `syscall`, `system`,
`popen`, `fork`, `vfork`, `exec*`, `posix_spawn*`, `dlopen`, `abort`, `exit`, `pthread_create`,
the `stat` family, and `UIApplication`. It also denies the strings `proc_pidinfo`,
`getdirentries64`, `__ulock_`, `FSEventStream`, `SecTrustSettings`, `PrivateFrameworks`,
`UIApplication`, and the research identifiers such as `Research*`. Every byte of the file is
searched, as `strings -a` would, so literals outside `__cstring` are found too.

Some findings come from the Blood runtime itself and fail in the default strict mode: the
`dlsym` and `pthread_atfork` imports, the `proc_pid_rusage` string on Apple targets, and the
`BLOOD_PROFILE_` and `BLOOD_RT_` runtime knobs. On Linux only, the `fstat` and `syscall`
imports count as runtime findings too. `--allow-known-upstream` tolerates only those, and
every other denied import or string still fails. A release job must never pass that flag.

On macOS the scan and size gates use an `ios-arm64` library linked as an app extension, and
memory is `phys_footprint`. On Linux they use the host library, and memory is anonymous
resident memory.

## Surface

The probe calls every part of `hex.core`: the BPE tokenizer and its cache codec, the config
reader, window stitching, the decoder with its safety, number, and post-processing passes, the
language policy, and the `.hexwords` reader and writer. All of them are reached through
`hex_probe_call` with input chosen at run time, so dead stripping keeps them in the measured
binary. `surface.jsonl` holds fixed cases for each operation, and the memory workload includes
the window and `.hexwords` paths.

## Cases

`cases.jsonl` holds one case per line. The shape follows Crucible cases, and unknown fields
are rejected.

```json
{"id":"post-001","split":"public","input":{"op":"decode","text":"at 2.30"},"expected":"at 2:30"}
```

Operations: `atoms` (text), `decode` (text, optional `states` and `spans` per atom, optional
`itn`), `numbers_only` (text), and `is_english` (lang, model). `decode` forces one action state
and one span state per atom, and an omitted list means 0 for every atom.

The other operations are `draft_matches` (lang, model), `tokenize` (text, optional `tokenizer`
JSON), `config` (optional `config` JSON, `max_tokens`, `itn`), `windows` (the fields of
`decode` plus `asr`, `tokenizer`, `config`, `max_tokens`, and `overlap`), `hexwords_read`
(text), and `hexwords_write` (`vocabulary` and `replacements` lists). Without a `tokenizer` or
`config`, small built-in ones are used. A loader that refuses its input answers `{"error": ...}`.

The host grows its request and reply buffers as needed, up to 64 MiB each. That holds an 8 MiB
document even when JSON escaping turns every byte into six. A longer request stops the run with
exit code 5, and a longer reply fails only its own case.

To compare against another implementation, record its answers as `{"caseId": ..., "output": ...}`
lines and pass them with `--reference`. The `--out` file of a run has that shape.

`replay.ts` exports `harness`, `verify`, and `play`, which match Crucible's `Harness.fn`,
`verify`, and `Play.fn`.

Before judging anything, the replay proves that expected answers pass and that a corrupted
answer fails. The scan does the same with planted strings and imports.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Passed |
| 1 | A gate failed |
| 2 | Nothing to judge |
| 3 | Over the size budget |
| 4 | Bad arguments or cases, or a control failed |
| 5 | A tool or build failed |
