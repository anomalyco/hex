# Blood Hex

Native voice dictation and transcription app written in **Blood** (`anomalyco/hex`, `blood` branch; Hex 3 in Rust lives on `dev`). Open pull requests for Blood Hex against `blood`.

## Quick Start

```sh
./scripts/install-toolchain.sh  # downloads + SHA-256-verifies Blood v0.0.30 and pinned pkg/* from anomalyco/blood
./scripts/bootstrap.sh          # links Blood v0.0.30 (bundled std-store), syncs pkg/*, checks transcribe.cpp & signing
./scripts/test.sh               # line budget (<=800), optional color-lint (0), workspace tests, blood lint (0), native host suites
./scripts/build.sh --dev        # compiles staged binary & signs isolated Blood Hex Dev.app on macOS
./scripts/run.sh                # launches isolated dev build (~/.blood-hex-dev, never disturbs Hex)
./scripts/ctl.sh state          # headless control socket (state|mode|level|screenshot|transcribe|history|reload-shaders|quit)
BLOOD_TOOLCHAIN=local .toolchain/blood-0.0.30 check  # semantic store inspection (check, test, lint, show, map)
```

On Linux, also run `./scripts/build-transcribe.sh linux-x86_64 --install` (or `linux-arm64`) before testing or building. See [docs/linux-and-windows.md](docs/linux-and-windows.md) for Linux, Windows, and Intel Mac details. `evals/annotate` is a separate private-data-free Annotate evaluation package.

## Related Repositories

| Repo | Role |
|---|---|
| `anomalyco/hex` (`dev`) | Hex 3 (Rust) UX and numerical reference (`anomaly.hex`). Local GGUF models live in `~/Library/Application Support/hex/models/` on macOS. |
| `anomalyco/blood` | Blood compiler (`v0.0.30`), `std/`, and shared packages (`pkg/{abi,objc,ui,bsqlite,verify,color,gpu,motion,image}`). |
| `anomalyco/transcribe.cpp` | Local speech recognition engine (Metal, Vulkan, and CPU backends). |

## Architecture Boundaries

- **`libs/hex/dsp/` (pure Blood, `caps: [.Scheduler]`, cross-platform):** zero OS dependencies (only `.Scheduler` for `PoolTasks`; no FS/Net/Env/Process), `@budget(max_heap_allocs: 0)` on hot paths, `std.simd.f32x4`, `@repr(C, nopad) @derive(abi.C)` C-ABI exports (`hex_dsp.h`, `--emit cdylib`). Owns SPSC ring framing, DC-removed level/peak meters, adaptive noise-floor pause segmentation, resampling to 16 kHz mono, and pure-Blood NeMo log-Mel spectrogram.
- **`libs/hex/asr/` (pure Blood, `caps: []`):** ASR worker, job queue, cancellation, coalescing, and vocabulary; callers supply `AsrEngine`. `libs/hex/host/asr_bridge.blood` adapts it to `transcribe.cpp`.
- **`libs/hex/core/` (pure Blood, `caps: []`):** single-threaded dictation core shared with mobile, including Cleanup v3, transcript processing, spoken formatting, and vocabulary. DSP also uses its UTF-8 text primitives. No OS access, threads, FFI, or UI.
- **`libs/hex/net/` (pure Blood, `caps: []`):** loopback-only control socket, local API, and HTTP client/server services. Only `cmd/hex` provides `hex.net.Live`.
- **`libs/hex/host/` (thin OS shims):** per-OS host bridges (`mac/` via `pkg/objc` + ObjC, `linux/`, `windows/`) compiled with `-Wall -Wextra -Werror`. Zero business logic.
- **`vendor/release/` (vendored Blood package):** standalone Release v1 desktop auto-updater (`namespace release`).
- **`cmd/hex/` (binary root):** the only package holding `.Net`; wires `hex.net.Live` and host layers into the `hex` core so `src/` stays `.Net`-free.
- **`src/` (pure cross-platform Blood, single `hex` namespace, `.Net`-free):** grouped into `src/<area>/` subfolders (`live/`, `meeting/`, `host/`, `onboarding/`, ...). The `src/*.blood` glob in `src/package.blood` already crosses `/`; never write `src/**/*.blood`. Owns the dictation state machine, shortcut chord decoder, streaming deadline policy, desktop text settings, paste settle gate, `pkg/bsqlite` history/settings, and `Capabilities`-gated views (never call OS APIs directly; missing capabilities omit UI rather than faking it). Only `src/host/*.blood` touches `hex.host` (enforced by `src/core_purity_tests.blood`).
- **Never fork `pkg/ui`:** `pkg/` is gitignored and synced from pinned upstream `anomalyco/blood` commits; send cross-platform UI fixes upstream to `anomalyco/blood`.
- **Strict `caps:`:** `src/package.blood` omits `.Net` (only tests may use it), so the compiler refuses ambient network access in the core.

## Invariants & Conventions

- **Blood `0.0.30` idioms:** strict ownership (zero `.copy()`; use `move`, views, or `.clone()`), explicit `pub`/`priv` on every def, `.len()` (never field `.len`), zero semicolon-packed lines across `cmd/`, `src/`, `libs/`, and `tools/` (enforced by `src/core_purity_tests.blood`), positional `.Some(x)` / `.None` / `.Ok(x)` / `.Err(e)`, inferred integer literals, char literals (`'\n'`, `'a'`), bare `@prelude` types, and linear handles closed via `defer`.
- **User-cache store:** Blood `0.0.30` uses its user-cache store and auto-syncs disk edits on `check`/`test`/`build`/`lint`, honoring `BLOOD_DB` and `BLOOD_CACHE_DIR` natively.
- **Persistent macOS codesigning (TCC rule):** never launch an unsigned or ad-hoc `.app` locally — ad-hoc CDHashes force macOS to re-prompt for Microphone, Accessibility, and Input Monitoring on every rebuild. Set `BLOOD_HEX_CODESIGN_ID` (or `BLOOD_HEX_SIGN_IDENTITY` / `CODESIGN_IDENTITY`), or create a local `"Blood Hex Local Dev"` certificate in Keychain; `build.sh` falls back to `"Blood Hex Local Dev"` and then the first available `Developer ID Application:` identity. Pass `--unsigned` only for non-launched CI artifacts. Stage `blood build` outside `.app/Contents/MacOS/` so `.publish.lock` never breaks `codesign`.
- **Isolated Dev build:** `Blood Hex Dev.app` (`com.kitlangton.blood-hex.dev`, `~/.blood-hex-dev`, separate control socket and hotkey) leaves installed `Hex` (`anomaly.hex`) untouched.
- **Headless debugging & silent audio:** never wake displays, steal focus, or play real audio in tests. Use `--headless-daemon --socket ...` with `scripts/ctl.sh` and `--audio-fixture clip.wav`.
- **Visual craft & file hygiene:** `<= 800` lines per `.blood`, `.m`, and `.c` file (outside `vendor/`); semantic color tokens only (`color-lint audit src --allow 0`); tie the 120 Hz display link to every active animation/meter flag; keep discrete list selection instant; no sparkle icons anywhere in UI.
- **Benchmarks & parity:** prove `libs/hex/dsp` changes against `transcribe.cpp` numerically (tolerance tests) and with `scripts/verify-dsp.sh` before wiring replacements.
- **Privacy:** no personal recordings, transcripts, local home paths, or private data in commits, fixtures, screenshots, or issues.
