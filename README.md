<img src="docs/preview/icon.png" width="92" alt="Two garnet hexagons around a red glass center">

# Blood Hex

Hold **Option** to dictate, watch the words appear, then release to paste into the focused app. Blood Hex is the next-generation rewrite of Hex in [Blood](https://github.com/anomalyco/blood), using native GPU rendering (Metal on macOS, D3D12 on Windows, WebGPU/Vulkan on Linux) and [transcribe.cpp](https://github.com/anomalyco/transcribe.cpp) for local speech recognition.

> This is the `blood` branch (Hex 4 beta). Looking for Hex 3 (Rust)? See the [`dev` branch](https://github.com/anomalyco/hex/tree/dev).

## Download the beta

Grab the latest beta builds and release notes at [anoma.ly/hex/blood](https://anoma.ly/hex/blood/) (macOS Apple silicon 15+, Windows x64, and Linux x64/arm64).

On macOS:

1. Open the signed, notarized DMG and drag **Hex.app** to Applications. Existing models already in Hex's local library (`~/Library/Application Support/hex/models`) are reused automatically.
2. Open the app (Settings opens on first launch). If no speech model is installed yet, choose **Parakeet 0.6B** (or **Cohere Transcribe 2.0**) in **General → Speech model** to download and verify it in-app. Allow Microphone, Accessibility, and Input Monitoring when prompted.
3. In a blank note, hold **Option**, speak a sentence, and release. For hands-free dictation, click the lock while speaking, let go of the key, then click **✓** to finish. **×** cancels.

## Shortcuts, appearance, and history

In **General → Dictation shortcut**, click the keys and press a new shortcut. Release all modifiers to save a modifier-only shortcut. A modified key or a function key saves immediately. Press **Esc** to cancel.

With a modifier-only shortcut like **⌘⇧**, capture starts immediately. The start sound waits for speech or a 350 ms hold, whichever comes first. Complete another shortcut before then and both the start and cancel sounds stay silent.

<img src="docs/preview/shortcut.png" width="528" alt="Left Option has risen while Right Option is still pressed. Both belong to the shortcut.">

In **Appearance** (⌘2), choose **Standard** for neutral keys or **Blood** for a garnet reflection when you press a key. Hover over the shelf to preview an icon, click to choose, or drag across the shelf and release on your favorite (release outside to cancel). **Ruby** is the default, alongside **Classic**, **Garnet**, **Capillary**, and **Eclipse**.

**History** lets you search, copy, and delete dictations, or set how long to keep them. Blood Hex stores its history and recordings separately from Hex 3 in `~/.blood-hex`.

## Meetings

Open **Meetings…** in the menu bar to record a call and search the transcript locally on your Mac. See [docs/MEETINGS.md](docs/MEETINGS.md) for call detection, retention, exports, and recovery.

## Live Words can use a different model from the final paste

Parakeet alone is enough. To try both, download **Cohere Transcribe 2.0**, select it in **General → Speech model**, and turn on **Appearance → Live Words**.

```mermaid
flowchart LR
    A[Microphone] -->|While you speak| P[Parakeet]
    P --> L[Live Words]
    A -->|Complete recording| C[Cohere Transcribe 2.0]
    C --> T[Final text] --> F[Paste]
```

Only the final text gets pasted. The captions can change as you speak.

## How it compared in everyday use

![Median post-capture time to paste: Blood Hex 96 ms vs. Hex 105 ms for Parakeet, and 128 vs. 196 ms for Cohere.](docs/preview/matched-models.png)

Each pair used the same final model and differed by at most 250 ms of audio. The recordings and builds varied. These numbers exclude the release tail.

## Build from source

`scripts/install-toolchain.sh` downloads and SHA-256-verifies Blood `0.0.30` and the pinned `pkg/*` packages directly from [anomalyco/blood](https://github.com/anomalyco/blood) (no GitHub token required). The `release` auto-updater package is vendored in `vendor/release/`.

### Linux (`x86_64` / `arm64`)

Install Clang 19+, CMake, `git`, `curl`, `unzip`, a Vulkan driver, and the Wayland/XCB/xkbcommon/FreeType/HarfBuzz/Fontconfig dev headers (exact package lists in [docs/linux-and-windows.md](docs/linux-and-windows.md)):

```sh
bash scripts/install-toolchain.sh
bash scripts/bootstrap.sh
./scripts/build-transcribe.sh linux-x86_64 --install
./scripts/test.sh
./scripts/build.sh --release --fast
```

### Windows (`x86_64`)

From Git Bash with LLVM Clang (`lld-link`), Visual Studio 2022 Build Tools (`VC.Tools.x86.x64`) + Windows 10/11 SDK, CMake, and the Vulkan SDK (`VULKAN_SDK` set; or set `BLOOD_HEX_TOOLCHAIN_URL` to fetch the pinned prebuilt `transcribe.cpp` bundle):

```sh
bash scripts/install-toolchain.sh
bash scripts/bootstrap.sh
bash scripts/test.sh
bash scripts/build.sh --release --fast
```

PowerShell wrappers (`scripts/install-toolchain.ps1`, `scripts/build.ps1`, `scripts/ctl.ps1`) forward directly to Git Bash.

### macOS (Apple silicon, macOS 15+)

Use Apple Clang 17 or newer, or upstream Clang 18 or newer.

Set `BLOOD_HEX_CODESIGN_ID` to a persistent local code-signing identity (or create a `"Blood Hex Local Dev"` certificate in Keychain) so macOS keeps your TCC permissions across rebuilds. The macOS host links the pinned `transcribe.cpp` sidecar with Parakeet Mel/decoder hooks and pruned `.metallib`s; point `BLOOD_HEX_TOOLCHAIN_URL` (or `BLOOD_HEX_TOOLCHAIN_REPO` + `BLOOD_HEX_TOOLCHAIN_TAG`) at a mirror serving that SHA-256-pinned archive, or install a local build via `./scripts/build-transcribe.sh macos-arm64 --src <dir> --install`:

```sh
bash scripts/install-toolchain.sh
bash scripts/bootstrap.sh
./scripts/test.sh
./scripts/build.sh --dev
./scripts/run.sh
```

The isolated dev build stores its data in `~/.blood-hex-dev`. For platform status, Intel Mac builds, and remaining parity notes, see [docs/linux-and-windows.md](docs/linux-and-windows.md).

## License

[MIT](LICENSE). Third-party notices and on-demand model licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
