# release

Standalone Release v1 desktop auto-updater for Blood (`namespace release`). Zero external package dependencies and zero GUI dependencies.

Verifies updates using HTTPS, strict manifest validation, exact file size and constant-time SHA-256 over the exact bytes unpacked, a pure-Blood single-disk ZIP32 audit, `Info.plist` bundle ID and version checks, pinned macOS `codesign` requirements, and atomic `renamex_np(RENAME_SWAP)` promotion with rollback.

## Installation

This package is vendored as the `vendor/release` workspace member (Blood `v0.0.23`). Depend on it from a workspace package's `package.blood`:

```blood
Package {
    name: "my-app"
    deps: [
        Dep {
            name: "release"
            caps: [.Clock, .Fs, .Process, .Random]
            allow_ffi: true
        }
    ]
}
```

## Quickstart

`Config` has no default host, app name, or signing identity. Point `base_url` at any Release v1 host such as `https://anoma.ly/release` or your own server:

```blood
let config = release.Config {
    base_url: "https://anoma.ly/release",
    app: "my-app",
    artifact: "desktop",
    channel: "stable",
    version: "1.0.0",
    target: release.current_target(),
    bundle_name: "MyApp.app",
    signing: release.SigningPolicy.Notarized {
        bundle_id: "com.example.myapp",
        team_id: "AB12CD34EF",
    },
}

// 1. Check the manifest (rollout_bucket is kept strictly local; never sent).
let install = config.install("direct", 42)
let decision = release.fetch_decision(config, install, "/tmp/my-app-scratch")?

// 2. Stage a direct download beside the running bundle.
if decision is .Install { download, .. } {
    let stage = release.download_and_stage(
        config,
        download,
        "/Applications/MyApp.app",
        "/tmp/my-app-scratch",
    )?

    // 3. Swap atomically (or use `apply_if` / `apply_when_idle` with an `IdleGate`).
    let outcome = release.apply(mut stage) catch {
        e => {
            if e is .Rollback {
                // Record `stage.stage_dir()` for manual recovery; `discard` refuses to delete it.
            }
            let _ = try release.discard(move stage)
            fail e
        }
    }
    release.discard(move stage)?
    // Prompt the user to restart when `outcome is .Applied`.
}
```

### Custom Hosts & Mount Paths

- `base_url: "https://anoma.ly/release"` fetches `https://anoma.ly/release/<app>/<artifact>/<channel>.json` and expects target paths under `/release/<app>/files/<sha256>/<filename>`.
- `base_url: "https://updates.example.com"` fetches `https://updates.example.com/<app>/<artifact>/<channel>.json` and expects target paths under `/<app>/files/<sha256>/<filename>`.
- `base_url` requires `https://` and rejects credentials, query strings, fragments, empty ports, `:0`, backslashes, control characters, and `.` / `..` segments. Set `allow_insecure_loopback: true` strictly for `http://` against `localhost`, `127.0.0.1`, or `[::1]` in tests (redirects are disabled on loopback HTTP).
- `app`, `artifact`, and `channel` must match the Release v1 identifier rule `^[a-z][a-z0-9-]{0,31}$`.

## UI State (`Status`)

Store `release.Status` directly in application state without importing any I/O or UI package:

```blood
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available(Download),
    Downloading { bytes: u64, total: u64 },
    ReadyToRestart { version: str },
    Notify { message: str },
    SwitchChannel { channel: str },
    Error(UpdateError),
}
```

Use `Status.from_decision(decision)`, `Status.progress(bytes, total)`, and `Status.from_promotion(outcome, version, current)`. Channel switches produce `SwitchChannel` so the UI asks the user before switching.

## Services

Bind the standard host layers at your application root (`std.sys.SystemFs`, `std.sys.FsSys`, `std.sys.SystemProcess`, `std.sys.Random.Live`, `std.sys.SystemClock`, `std.os.Libc`) plus `release.DarwinSys` and `release.SystemDarwin` for `apply*`. On non-macOS targets, `DarwinSys` is gated with `@target(os = "macos")` and `SystemDarwin.exchange` fails with `ENOSYS`.

For `apply_when_idle(mut stage, release.IDLE_GAP_NS)`, provide a custom `release.IdleGate` layer (or `release.AlwaysIdle`).

## Test Vectors & Provenance

`testdata/{semver,manifests,decisions}.json` are verbatim Release v1 protocol vectors. As in the full-archive Rust client, optional `target.patches` entries are ignored during decision comparison.

## Verification

From the repository root with Blood `v0.0.23` bootstrapped:

```sh
.toolchain/blood-0.0.23 --db .blood/store test vendor/release/
```
