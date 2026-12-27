# Intel Mac, Linux, and Windows

Blood Hex is macOS-first, with a pure cross-platform Blood core (`src/`, `libs/hex_dsp/`, `libs/hex_asr/`, `libs/hex_net/`, binary root `cmd/hex/`),
upstream `pkg/ui` windowing, and thin per-OS host bridges under `libs/hex_host/` (pure-Blood `@target`-gated `@export` modules alongside small C/ObjC shims).
All platforms share the same C ABI declared in `libs/hex_host/mac/hex_host.h` and bound in
`libs/hex_host/host.blood` (the `hex_mac_*` and `hex_asr_*` symbol names are kept to avoid
churning `src/host/*.blood` while the ports stabilize).

## Platform status

| Platform | Status | Notes |
|---|---|---|
| macOS `arm64` | Production / daily driver | Full feature set, Metal ASR, CoreML cleanup v3, Liquid Glass HUD. |
| macOS `x86_64` (Intel) | Host & build script ready | All 39 `libs/hex_host/mac/*.{c,m}` pass `clang -arch x86_64 -Wall -Wextra -Werror`. Build `x86_64` `transcribe.cpp` libs, then run `./scripts/build.sh --arch x86_64`. |
| Linux `x86_64` | Builds, links & passes full test suite, real Parakeet ASR, headless E2E, and Lavapipe renders (213/213 `hex_mac_*` ABI symbols: 149 Blood + 64 C; 77 stubs) | Verified on Blood 0.0.23 + `transcribe.cpp` `7e3eca5` (CPU) + `wgpu-native` `v29.0.1.1` + `pkg/ui` Linux (`f3fc22cb0b` `win2` snapshot) on Mesa Lavapipe: `scripts/test.sh` (777/777 Blood tests incl. `tools/icon`, 0 `blood lint` findings, plus `test_linux_host.c` under ASan/UBSan with `-Wall -Wextra -Werror`, also clean under `gcc` 13.3), `color-lint` (0 findings), `libhex_dsp.so` (56/56 exports, 45/45 poisoned, 512/512 sims, 500 GGUF fuzz trials via C11 ASan/UBSan `c_test.c`), `blood-hex` + `.build/resources/` staging and installed-prefix `ldd`/resource check (0 missing libs, no `.toolchain` path in `RUNPATH`), real Parakeet 0.6B Q8_0 ASR (offline, streaming, `--voice-pcm`, `--headless-daemon` + `ctl transcribe` -> `bsqlite` FTS5, 1 s silence = empty), `--setting` + `--import-hex` + `--history`, SNI tray `Properties`/`Introspectable`, honest capability gating for unsupported overlays/controls, and 2x `--headless-render` (no synthetic macOS traffic lights) in both stock `win2` fallback mode and with `anomalyco/blood#7029` (R3 `86383555`, unmerged) scratch-patched for async WGSL shader reload and invalid-WGSL rollback. 77 stubs remain in `libs/hex_host/linux_stubs.blood`; live X11/Wayland sessions and real audio/input/GPU hardware remain unverified. |
| Linux `arm64` | Scripts wired, unverified | `scripts/install-toolchain.sh` installs `blood-0.0.23-linux-arm64.tar.gz` and `wgpu-linux-aarch64-release.zip` (`v29.0.1.1`), and `scripts/build-transcribe.sh linux-arm64` exists (without x86 AVX2/FMA/F16C flags); not yet verified on `aarch64`. |
| Windows `x86_64` | Builds, links & passes full test suite and headless/ASR smoke tests (213/213 `hex_mac_*` ABI symbols: 69 Blood + 144 C; 41/41 overlays & editors wired) | Verified on Blood 0.0.23 + `transcribe.cpp` (Vulkan + CPU, delay-loaded `vulkan-1.dll`) + `pkg/ui` Win32/D3D12 (`f3fc22cb0b`): `blood-hex.exe` (`/SUBSYSTEM:WINDOWS`, stamped `IDI_APP`, `VERSIONINFO`, `RT_MANIFEST`), `blood-hex.com` (CUI shim, `KERNEL32.dll` only), and `hex_dsp.dll` build and stage via `scripts/build.sh`; `blood check --all-errors`, `scripts/test.sh` (workspace tests, 0 lint findings, 12/12 C11 host test suites), `scripts/verify-dsp.sh`, `--transcribe-wav` (Vulkan, `--stream`, and `GGML_DISABLE_VULKAN=1` CPU fallback with `vulkan-1.dll` unloaded), `--headless-daemon` + `ctl.sh`/`ctl.ps1`, and `--headless-render` all pass. Only 20 stubs remain in `libs/hex_host/win_stubs.blood` (13 CoreML cleanup v3, 3 Slack AX speakers, 4 calendar). |

## Shared data & model paths

`shared_hex_data_dir_env()` in `src/model/download.blood` matches regular Hex (`HEX_APPLICATION_SUPPORT_DIR` overrides all):

- **macOS:** `~/Library/Application Support/hex`
- **Linux:** `$XDG_DATA_HOME/hex` (when absolute), else `~/.local/share/hex`
- **Windows:** `%APPDATA%/hex` (else `%USERPROFILE%/AppData/Roaming/hex`) for roaming data; `shared_hex_local_dir_env()` uses `%LOCALAPPDATA%/hex` (else `%USERPROFILE%/AppData/Local/hex`) for machine-local models

## Building `transcribe.cpp` static libs

Static archives are never committed (`.build/` and `libs/hex_host/vendor/` are gitignored).
When `BLOOD_HEX_TOOLCHAIN_URL` (or `BLOOD_HEX_TOOLCHAIN_REPO` + `BLOOD_HEX_TOOLCHAIN_TAG`) is set,
`scripts/install-toolchain.sh` downloads and SHA-256-verifies the pinned prebuilt bundles on
macOS `arm64` (`7547c1c`, `--print-transcribe-pin`, carrying the Parakeet Mel/decoder hooks and pruned `.metallib`s)
and Windows `x86_64` (`7e3eca5` Vulkan + CPU, `--print-transcribe-win-pin`). Without a prebuilt mirror,
Windows falls back to building from source when `VULKAN_SDK` and `cmake` are present. For Linux, Intel Mac,
or rebuilding from source, use `scripts/build-transcribe.sh`
(pinned to reachable `anomalyco/transcribe.cpp` commit `7e3eca5`, matching `scripts/install-toolchain.sh --print-transcribe-source-ref`):

```sh
./scripts/build-transcribe.sh macos-arm64 --install
./scripts/build-transcribe.sh macos-x86_64 --install
./scripts/build-transcribe.sh linux-x86_64 --install          # CPU (AVX2/FMA/F16C)
./scripts/build-transcribe.sh linux-x86_64 --vulkan --install # optional Vulkan backend
./scripts/build-transcribe.sh linux-arm64 --install             # CPU (not yet verified on aarch64)
./scripts/build-transcribe.sh windows-x86_64 --vulkan --install # Vulkan + CPU (optional rebuild from source; needs VULKAN_SDK)
./scripts/build-transcribe.sh windows-x86_64 --install          # standalone CPU-only archive (not accepted by build.sh)
```

On Windows, run from Git Bash with CMake and Visual Studio 2022 Build Tools (`VC.Tools.x86.x64`);
when `ninja` is on `PATH`, the script loads `vcvars64.bat` automatically via `vswhere.exe` and
builds with `cl.exe` (otherwise it falls back to CMake's default Visual Studio generator with
`-A x64`). Archives are built with `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreadedDLL` (`/MD`) to match
Blood 0.0.23 (`-fms-runtime-lib=dll`, `/NODEFAULTLIB:libcmt`), producing `transcribe.lib`,
`ggml.lib`, `ggml-cpu.lib`, `ggml-base.lib`, and (with `--vulkan`) `ggml-vulkan.lib` plus a copied
`vulkan-1.lib` import library so Blood's package-confined `-Lvendor/transcribe/lib` resolves it
without an absolute SDK path. Static C consumers on Windows must pass `-DTRANSCRIBE_STATIC` (and
`-D_CRT_SECURE_NO_WARNINGS` for `asr_shim.c`) and link `advapi32` (plus `vulkan-1` and `delayimp`
for Vulkan).

For Intel Mac, then build with:

```sh
./scripts/build.sh --arch x86_64 --unsigned
```

## Building and testing on Linux

Most of the Linux host lives in pure Blood under `libs/hex_host/linux_{util,runtime,paste,net,ui,icon,stubs}.blood`
(every `@export` and `extern service` guarded with `@target(os: "linux")`, keeping `hex_host` strictly `.Net`-free):
clipboard/paste, `curl` + `flock` + `std.crypto.Sha256` model downloads, XDG autostart/trash/desktop actions,
descriptor-relative atomic writes (`std.os.DirFd`), screen capture/OCR/recording, file dialogs, JSC status/fingerprinting,
a pure-Blood PNG icon loader and premultiplied resizer (`linux_icon.blood`, serving `hex_mac_icon_rgba` for 8-bit
non-interlaced color types 0/2/4/6 with CRC-32 + `std.compress.deflate.inflate_zlib` and no-symlink bounded reads),
and 77 macOS-only capability stubs (`linux_stubs.blood`).

Only four C11 files remain under `libs/hex_host/linux/` (`audio_linux.c`, `hotkey_linux.c`, `runtime_linux.c`,
and `util_linux.c`) for PipeWire/Pulse/ALSA audio, X11/evdev hotkeys, clocks/UI wake, the Blood state anchor,
and optional `dlopen` bridges (`libX11`, `libXtst`, and variadic `libdbus-1` StatusNotifierItem). They compile
with standard `clang` or `gcc` (C11, `-D_GNU_SOURCE -Wall -Wextra -Werror -pthread`) and zero exotic `-dev` headers.

### Build dependencies (Linux UI + `wgpu-native` v29)

To compile the native `pkg/ui` Wayland/X11 + Vulkan renderer (rather than a headless-test-only
build), install **Clang 19+** (required for C23 `#embed` in `pkg/ui/linux/shaders_wgsl.h`), a
**Vulkan driver**, and the development packages for **Wayland**, **XCB**, **xkbcommon**,
**FreeType**, **HarfBuzz**, and **Fontconfig** (plus `git`, `cmake`, `curl`, and `unzip` for
toolchain and `transcribe.cpp` setup):

- **Arch Linux:** `pacman -S clang git cmake curl unzip wayland libxcb libxkbcommon freetype2 harfbuzz fontconfig vulkan-icd-loader` plus a Vulkan driver (`vulkan-radeon`, `vulkan-intel`, `nvidia-utils`, or `vulkan-swrast` for software rendering).
- **Debian / Ubuntu:** `apt install clang-19 git cmake curl unzip libwayland-dev libxcb1-dev libxkbcommon-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev mesa-vulkan-drivers` (any `clang-19` through `clang-24` is auto-detected when unversioned `clang` is older than 19).

`scripts/install-toolchain.sh` automatically downloads, SHA-256-verifies, and unpacks the pinned
`gfx-rs/wgpu-native` `v29.0.1.1` release (`linux-x86_64` and `linux-arm64`) into
`.toolchain/wgpu-native-v29.0.1.1/` (idempotent via `.sha256`; set `BLOOD_HEX_SKIP_WGPU=1` to skip).
Because Blood clears `CPATH` and `C_INCLUDE_PATH` when compiling native packages, `scripts/build.sh`
generates `.build/wgpu-cc` and exports `BLOOD_CC` (when `BLOOD_CC` is unset and
`BLOOD_HEX_NO_WGPU` is not `1`), passing `-DUI_LINUX_HAS_WGPU=1 -I<prefix>/include` and (only when
linking) `-L<prefix>/lib -Wl,-rpath,$ORIGIN -Wl,-rpath,$ORIGIN/../lib` (omitting the build-tree `.toolchain` path from `RUNPATH`; upstream `pkg/ui/package.blood` also appends `/usr/local/lib`), copies
`libwgpu_native.so` next to `.build/blood-hex`, and stages `.build/resources/{icons,sounds,shaders,LICENSE,THIRD_PARTY_NOTICES.md}`
(including `pkg/ui/linux/shaders.wgsl.inc` and `shaders/{hex_hud,keycap,app_icon}.wgsl`, plus
`resources/icons/onboarding/guide.wgsl` under `icons/onboarding/`). When
`libs/hex_host/vendor/transcribe/lib/libggml-vulkan.a` is present (from
`./scripts/build-transcribe.sh linux-x86_64 --vulkan --install`), `.build/wgpu-cc` also injects
`-lggml-vulkan -lvulkan` immediately after `-lggml` (before `-lggml-base` and `-lstdc++`) on link
invocations only, leaving CPU-only builds and `-c` compiles untouched. Set `BLOOD_HEX_NO_WGPU=1` to
omit `wgpu-native` flags for a headless-test-only build (the wrapper still handles `libggml-vulkan.a`
if installed), or set `BLOOD_CC` to supply your own compiler wrapper.

On non-Apple/CPU builds, Parakeet buffered streaming defaults `chunk_ms` to `640` ms (macOS stays at
`1600/80/80`); override with `BLOOD_HEX_BUF_LEFT_MS`, `BLOOD_HEX_BUF_CHUNK_MS`, and
`BLOOD_HEX_BUF_RIGHT_MS` (multiples of `80`).

### Runtime dependencies (optional, probed at runtime)

- **Audio:** `libpulse-simple.so.0` (PipeWire-Pulse or PulseAudio), `libasound.so.2` (ALSA), or `pw-record` / `parec`; `pactl` / `wpctl` for device listing, `.monitor` lookup, and volume; `pw-play` / `paplay` / `aplay` for fallback playback; `playerctl` for media play/pause; `ffmpeg` for audio-file decode to 16 kHz WAV.
- **Hotkeys:** X11 `libX11.so.6` + `libXtst.so.6` (`XRecord`, `XQueryKeymap` fallback), or `/dev/input/event*` (`evdev`, requires `input` group membership on Wayland; tracks modifiers per device and watches `/dev/input` via `inotify` for `IN_CREATE | IN_ATTRIB` hotplug, deduplicated by `st_rdev`).
- **Clipboard & paste:** Wayland `wl-copy` / `wl-paste` + key-chord injection in order `wtype` -> XDG `org.freedesktop.portal.RemoteDesktop` (via optional `libdbus-1.so.3` `dlopen`, no extra daemon or `input` group) -> `ydotool`; X11 `xclip` / `xsel` + `XTest` (`libXtst.so.6`) or `xdotool`. On the first `RemoteDesktop` portal use, the desktop shows a consent prompt (if approval outlasts the 600 ms caller wait, the transcript stays on the clipboard while a background worker finishes `Start` and persists the v2 restore token); the token is stored atomically (`0600`) at `$BLOOD_HEX_HOME/remote-desktop-token`, `$XDG_STATE_HOME/blood-hex/remote-desktop-token`, or `~/.local/state/blood-hex/remote-desktop-token`. KDE Plasma keeps the portal session open (and sends `NotifyKeyboardKeycode` evdev codes), while GNOME and other Wayland desktops close restorable sessions after 15 s idle (and send `NotifyKeyboardKeysym`); non-restorable grants stay open, and ambiguous in-flight or post-press portal failures return without falling back to `ydotool` so chords are never duplicated. Sends `Ctrl+Shift+V` in terminals (override with `BLOOD_HEX_PASTE_SHIFT=0|1`). Screenshot copy and `linux_pb_write_file` (Shot Editor, Captures, status menu, and Paste Picker) write raw `image/png` or `image/jpeg` for regular, non-symlink `.png`/`.jpg`/`.jpeg` files (bounded to 64 MiB, failing closed on invalid/symlinked/oversized images) and fall back to percent-encoded `text/uri-list` for non-image files; MIME/file writes bump the pasteboard change counter.
- **Desktop / tray / capture:** `libdbus-1.so.3` (StatusNotifierItem with live mode-mapped `IconName`/`Title` and `NewIcon`/`NewTitle` signals), `libwayland-client.so.0` (KDE Plasma Wayland focused-app detection via `org_kde_plasma_window_management` v12–v13; works out of the box on Plasma 6.8+, while Plasma 6.7 and older require `X-KDE-Wayland-Interfaces=org_kde_plasma_window_management` in the `.desktop` file, falling through to X11 `WM_CLASS` when `app_id` is empty for legacy XWayland windows), `hyprctl` / `swaymsg` (Wayland active-window JSON via `std.json.Cursor`; `activate_bundle` uses `hyprctl dispatch focuswindow` on Hyprland and never falls through to `wmctrl`/`xdotool` on Wayland), `xdg-open`, `gio` / `trash-put`, `curl` (HTTPS model downloads with `--speed-limit 1024 --speed-time 60` stall detection, exit-code error hints, and `std.crypto.Sha256` verification), `grim` / `maim` / `import` / `scrot` (matching native `0=Screen, 1=Window, 2=Area` modes), `tesseract` (OCR), `wf-recorder` / `ffmpeg` (screen recording), `zenity` / `kdialog` (file dialogs with sanitized extension filters).

### Compile-check and run the Linux host unit tests (ASan + UBSan)

`scripts/test.sh` runs this suite automatically on Linux. To run it directly from the repo root (with `libs/hex_host/vendor/transcribe/include` present, using `clang` or `gcc`):

```sh
clang -std=c11 -D_GNU_SOURCE -DHX_EVDEV_DIR='""' -O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer \
  -Wall -Wextra -Werror -pthread \
  -Ilibs/hex_host/linux -Ilibs/hex_host/mac -Ilibs/hex_host/vendor/transcribe/include \
  libs/hex_host/linux/*.c libs/hex_host/asr_shim.c \
  libs/hex_host/linux/tests/test_linux_host.c -lm -ldl -o /tmp/test_linux_host
/tmp/test_linux_host
```

Run the pure-Blood Linux host unit and export tests (also auto-scanned by `scripts/test.sh`):

```sh
blood --db .blood/store test libs/hex_host/linux_tests.blood
```

### Full Linux binary

```sh
bash scripts/install-toolchain.sh && bash scripts/bootstrap.sh && ./scripts/build-transcribe.sh linux-x86_64 --install && ./scripts/build.sh --release --fast
```

## Building and testing on Windows

The Windows host pairs pure-Blood `@target(os: "windows")` modules (`libs/hex_host/win_{util,runtime,paste,net,script,stubs}.blood`,
including WinHTTP model downloads and `HKCU\...\Run` autostart) with 23 C11 shims under `libs/hex_host/windows/`
plus `libs/hex_host/asr_shim.c` (24 `c_sources` total, compiled with `-std=c11 -O3 -Wall -Wextra -Werror`).
All 41/41 floating overlay, annotation, and editor symbols are wired natively (Paste Picker, Meeting Capsule,
Screen Picker, Thumb Stack, Shot Pin, Recording HUD, Camera PiP, Annotate overlay/capsule/media batch,
Screenshot Editor, and Recording Editor); only 20 stubs remain in `libs/hex_host/win_stubs.blood`
(13 CoreML cleanup v3, 3 Slack AX speakers, and 4 calendar).
`libs/hex_host` stays strictly `.Net`-free. Loopback HTTP, Local API v6, and the control channel live in
pure-Blood `libs/hex_net/` (on Windows, `libs/hex_net/ctl_win.blood` uses `127.0.0.1:0` loopback TCP with
a 256-bit token endpoint file instead of `AF_UNIX`, which Blood 0.0.23 does not yet support on Windows).

Prerequisites: Git for Windows (Git Bash), LLVM Clang 16+ with `lld-link` (and `llvm-rc`, or Windows SDK
`rc.exe`; put on `PATH` or set `BLOOD_CC`), Visual Studio 2022 Build Tools (`VC.Tools.x86.x64`) + Windows
10/11 SDK, and either CMake (plus optional Ninja) and the Vulkan SDK (`VULKAN_SDK`) to build `transcribe.cpp`
from source, or `BLOOD_HEX_TOOLCHAIN_URL` (or `BLOOD_HEX_TOOLCHAIN_REPO` + `BLOOD_HEX_TOOLCHAIN_TAG`) to
fetch the pinned, SHA-256-verified Vulkan + CPU `transcribe.cpp` bundle.

Run from Git Bash (or use the thin pin-free PowerShell wrappers `scripts/install-toolchain.ps1`,
`scripts/build.ps1`, and `scripts/ctl.ps1`):

```sh
# One-command setup and release build
bash scripts/install-toolchain.sh && bash scripts/bootstrap.sh && bash scripts/build.sh --release --fast

# Dev build or release zip (stages .build/blood-hex[-dev]-windows-x86_64/)
bash scripts/build.sh --dev --fast
bash scripts/build.sh --release --fast --zip .build/blood-hex-windows-x86_64.zip

# Optional: rebuild transcribe.cpp from source (kept by install-toolchain.sh unless --force is passed)
./scripts/build-transcribe.sh windows-x86_64 --vulkan --install

# Full workspace Blood tests + lint + all 12 silent C11 host test suites (no make needed)
bash scripts/test.sh

# Standalone hex_dsp.dll + ASan/UBSan C11 ABI torture + 128-seed sims + benchmark
bash scripts/verify-dsp.sh

# Launch isolated dev build (~/.blood-hex-dev, default hotkey custom:ctrl+shift)
bash scripts/run.sh
bash scripts/ctl.sh state
```

Notes on the Windows build:
- **Single Vulkan + CPU binary:** `libs/hex_host/package.blood` links `ggml-vulkan`, `vulkan-1`, and `delayimp` (matching macOS always linking `ggml-metal`), so `build.sh` requires the Vulkan + CPU bundle (installed by `install-toolchain.sh`, or built locally with `--vulkan`). Because Blood 0.0.23 does not yet allowlist `-Wl,/DELAYLOAD:` in `package.blood` `ld_flags`, `build.sh` scopes `_LINK_=/DELAYLOAD:vulkan-1.dll` (`MSYS2_ENV_CONV_EXCL=_LINK_`) strictly to `blood-hex.exe` (and `test.sh` passes `_LINK_="/DELAYLOAD:vulkan-1.dll delayimp.lib"` so pure-Blood test binaries also satisfy `__delayLoadHelper2`). `asr_shim.c` probes for a Vulkan 1.2+ loader before calling `transcribe_init_backends_ex`, so machines without Vulkan (or with `GGML_DISABLE_VULKAN=1`) stay on CPU without loading `vulkan-1.dll`.
- **GUI binary + console shim:** `cmd/hex/package.blood` sets `ld_flags: ["-Wl,/SUBSYSTEM:WINDOWS"]` (kept out of `libs/hex_host` so `blood test` binaries stay console subsystem). `build.sh` compiles `tools/win/cli_shim.c` (`/MT`, `KERNEL32.dll` only) to `blood-hex.com` beside `blood-hex.exe` so terminal calls resolve `.COM` first via `PATHEXT`, and stamps `resources/windows/blood_hex.rc` (`IDI_APP`, `VERSIONINFO`, `RT_MANIFEST`) post-link with `tools/win/stamp_res.c --verify`.
- **Staged directory:** contains `blood-hex.exe`, `blood-hex.com`, `hex_dsp.dll`, `resources/{icons,sounds,windows/*.ico,shaders/*.hlsl,LICENSE,THIRD_PARTY_NOTICES.md}`, and on `--release` copies app-local `vcruntime140.dll`, `vcruntime140_1.dll`, and `msvcp140.dll` from `VC/Redist/MSVC/*/x64/Microsoft.VC143.CRT/` when present (matching Blood 0.0.23's `/MD` runtime).
- **Reproducible C-probe cache:** `build.sh`, `test.sh`, and `verify-dsp.sh` default `SOURCE_DATE_EPOCH=1700000000` on Windows to avoid Blood 0.0.23's `corecrt.h`/`wincrypt.h` C-probe cache poisoning.

## Remaining parity work

### Linux
- **Wayland portals & overlays:** `xdg-desktop-portal` `GlobalShortcuts` (so Wayland users do not need the `input` group for hotkeys), `wl_keyboard.keymap` + `libxkbcommon` per-group keymap resolution for `RemoteDesktop` portal chords (currently KDE sends evdev keycodes and other desktops send keysyms), and packaging the `.desktop` `X-KDE-Wayland-Interfaces=org_kde_plasma_window_management` key for Plasma 6.7 and older, plus `wlr-layer-shell` / `pkg/ui` floating overlays for the HUD, screen picker, and annotation overlay. The pure-Blood **Meeting Capsule**, **Paste Picker**, and **Shot Editor** (backed by `pkg/image` for PNG/JPEG/WebP/GIF/BMP decode and PNG/JPEG export) are now live by default on Linux (and opt-in on macOS/Windows via `BLOOD_HEX_BLOOD_CAPSULE=1`, `BLOOD_HEX_BLOOD_PASTE_PICKER=1`, and `BLOOD_HEX_BLOOD_SHOT_EDITOR=1`). The Paste Picker lazily decodes and downscales real `pkg/image` raster thumbnails (up to 640 px long edge, 32 MiB / 32M px cap, no-symlink, 16-slot LRU GPU texture cache released on eviction and close) with original `W×H` dimensions in the inspector; the Shot Editor downscales only the uploaded GPU preview copy when either axis exceeds 8192 px (preserving full-resolution coordinates and export), cleans up `.bh-tmp-*` files on write or rename failure, and is also routed from the status menu.
- **Full SNI menu & icons:** export `com.canonical.dbusmenu` and custom icon pixmaps on the StatusNotifierItem (currently registers, maps modes `0..6` to freedesktop `IconName`/`Title`, emits `NewIcon`/`NewTitle` signals on mode changes, and handles `Activate` / `SecondaryActivate`, `org.freedesktop.DBus.Properties`, and `org.freedesktop.DBus.Introspectable`).
- **Custom WGSL shaders & upstream `pkg/ui/linux` reload (`anomalyco/blood#7029`):** All four custom shaders are ported to WGSL (`shaders/{hex_hud,keycap,app_icon}.wgsl` and `resources/icons/onboarding/guide.wgsl`, spliced in memory by `src/hud/shaders_wgsl.blood` and staged by `scripts/build.sh`), and `src/icon_fallback.blood` draws geometric vector fallbacks for SF Symbols. On the currently pinned `win2` `pkg/` snapshot (`f3fc22cb0b`), `CAP_SHADER_RELOAD` is unset, so `blood-hex` builds and renders cleanly in fallback mode (without custom HUD optics, 3D keycap bevels, or `guide.wgsl` burn/halo). With `anomalyco/blood#7029` (R3 `86383555`, async `BUSY` -> `OK`/`ERROR` reload on a worker thread) scratch-patched into `pkg/ui/linux/{wgpu_linux.c,shell_linux.c,ui_linux.h}`, all four WGSL shaders compile and render on Mesa Lavapipe (87–226 ms), and `--headless-daemon` `ctl.sh reload-shaders` + `shader-status` handles valid reloads, invalid-WGSL rollback, and subsequent recovery; bump the pinned `pkg/` snapshot once `#7029` merges. (Note: `src/live/app.blood` still logs `hex_hud.metal` on queue failure and `src/cli_cmd.blood` `--help` still prints `Metal`/`menu-bar` on Linux.)
- **Remaining 77 stubbed ops (`libs/hex_host/linux_stubs.blood`):** 6 window list & unsupported screen-recorder knobs, 5 Liquid Glass HUD, 13 CoreML cleanup v3, 8 browser calls / Slack speakers / EventKit calendar, 12 meeting capsule / screen picker / thumbnail stack / pins, 18 recording HUD & annotation overlay/media, and 15 paste picker / editors / camera PiP / file drop.
- **Unverified on real Linux hardware / desktop sessions:** live Wayland/X11/Xvfb windowing and `OverlayHud` compositing, real PipeWire/PulseAudio/ALSA microphone capture and playback, real `evdev`/`XRecord` global hotkeys, real `wl-copy`/`wtype`/`RemoteDesktop` portal/`ydotool`/`xclip`/`XTest` clipboard and paste injection, live desktop D-Bus StatusNotifierItem tray interaction, and hardware Vulkan drivers (only Mesa Lavapipe was exercised). Also still open for follow-up: measuring the sidebar credit line via `WindowHost.measure_text` for arbitrary user fonts, `XInitThreads`/`XSetErrorHandler` around `libX11` queries, `xsel` secret-clipboard target checks, `linux_ui.blood` recorder child reaping, `linux_icon.blood` `tRNS` color-key chunks, and `hotkey_linux.c` `PointerDrag`/`PointerClick` and `reset_caps_lock`.
- **Live-window `ctl screenshot`:** upstream `pkg/ui/linux` (`f3fc22cb0b`) only allocates a readback `target_tex` for headless surfaces (`pkg/ui/linux/wgpu_linux.c:448-468`), and `ui_gpu_save_png` (`:1899-1900`) / `ui_gpu_read_pixels` (`:1879-1880`) return false/`0` when `!g->headless` (and `UI_PRESENT_OFFSCREEN` returns `ENOSYS` on windowed surfaces at `pkg/ui/linux/shell_linux.c:1636-1642`). `--headless-render` and `--headless-daemon` `ctl screenshot` work; live Wayland/X11 window screenshots need upstream `pkg/ui/linux` readback support.
- **AT-SPI context & wake hook:** caret prefix / URL / correction reads via AT-SPI, adding `dbus-1` include paths (`-I/usr/include/dbus-1.0` and multiarch `dbus-1.0/include`) in upstream `pkg/ui/package.blood` so `<dbus/dbus.h>` is detected, and exporting `blood_linux_wake_ui` in upstream `pkg/ui` for instant cross-thread wakeups.
- **Cleanup v3, scripting, calendar, packaging:** ONNX/CPU backend to replace CoreML cleanup v3, `libjavascriptcoregtk` or QuickJS for `hex.config.ts`, `.deb`/AppImage/tarball packaging + auto-updater, and Linux CI.
- **Optional Vulkan link (custom `BLOOD_CC`):** `scripts/build.sh` now auto-links `-lggml-vulkan -lvulkan` via `.build/wgpu-cc` whenever `libs/hex_host/vendor/transcribe/lib/libggml-vulkan.a` exists (needs `libvulkan-dev` / `vulkan-icd-loader`); callers supplying a custom `BLOOD_CC` or invoking `blood build` directly still need upstream optional `linux: Link` support in `package.blood`.
- **Linux `arm64`:** `scripts/install-toolchain.sh` and `scripts/build-transcribe.sh linux-arm64` are wired; verify `libs/hex_host/linux/` + `pkg/ui/linux` on `aarch64`.

### Windows (`libs/hex_host/windows/`)
- **Upstream `pkg/ui/win` snapshot bump:** pinned `f3fc22cb0b` renders unmapped icons as `•` placeholders and leaves `CAP_SHADER_RELOAD` off (so staged `resources/shaders/*.hlsl` and `guide.hlsl` are not yet compiled at runtime). Bumping `pkg/` brings Fluent icons, HLSL shader reload, and DirectComposition fixes.
- **Upstream Blood & `pkg/bsqlite` items:** allowlist `-Wl,/DELAYLOAD:<name>.dll` (and custom `.rc`/`.res` resources) in `windows: Link` so `_LINK_` and post-link `stamp_res.exe` can retire; raise or bypass the 16 MiB test verdict cache limit triggered by `ggml-vulkan.lib` (56 MB) and `transcribe.lib` (47 MB); support concurrent non-exclusive WAL readers on Windows (`pkg/bsqlite/storage/snapshot_guard.blood:544` currently returns `Error.Busy` while a writer holds `-shm`, so `blood-hex.com router` falls back to the default router dir while the live app holds `history.sqlite` open).
- **Windows UI & feature parity:** all 41/41 native floating overlays and editors are now wired into `blood-hex.exe`, leaving 20 stubs in `libs/hex_host/win_stubs.blood` (13 CoreML cleanup v3, 3 Slack AX speakers, and 4 calendar). Remaining work: non-CoreML cleanup v3, Slack speaker detection, calendar integration, `hex.config.ts` JS runtime, and Windows-native keycap labels/copy (`Alt`/`Ctrl`/`Win` instead of `⌥`/`⌘`, and `backend=` reporting in `src/cli_cmd.blood` which currently prints `metal` whenever GPU is requested).
- **Packaging, signing, and CI:** installer/auto-updater, Authenticode signing, and a Windows CI workflow (separate `.github/` PR).
