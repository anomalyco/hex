# Windows

The Windows build is a Rune desktop app (a tray process; see
[The app](#the-app)), with WASAPI capture,
local `transcribe.cpp` transcription, a global shortcut, and generation-safe
automatic paste. Its daily-use surface includes live microphone, model, and
shortcut settings, Hold, Tap, and double-tap shortcut modes, Paste Last
Dictation, recording tones, a click-through HUD, retained History, text
replacements, a resident system tray, and per-user Launch at login. Global and
contextual Modes can rewrite completed dictation through the same
deadline-bounded OpenCode processing policy as macOS, then run ordered built-in
or user-defined TypeScript transformations.

The default shortcut is the left **Alt** key alone, the key under your thumb
where Option sits on a Mac ([#2278](https://github.com/anomalyco/hex/issues/2278)).
In **Hold** mode, hold Alt while speaking and release it to transcribe and
paste. In **Toggle** mode, press Alt to start and again to finish, or press
the **Cancel** shortcut (Escape by default) to throw the recording away; Hex
takes that key only while a recording runs. Hold mode has no cancel shortcut
(releasing the hold transcribes and pastes). Alt is the shortcut only while it is held alone: another key, or a modifier
the shortcut doesn't include, joining it
makes an ordinary chord for the app in front (Alt-tab, Alt+F4, Alt+Shift for
the input language, or Ctrl on the way to Ctrl+Alt+V), which cancels the
press before anything is transcribed, and AltGr keeps typing on the layouts
that use it. A mouse click or a modifier joining a hold that is already 300 ms
old keeps recording instead, as on macOS (a modifier that starts another Hex
shortcut, such as Ctrl toward Paste Last, still hands the hold over), and a
click keeps Alt's release swallowed. With Labs › Hold through other keys, a hold that is already a
second old keeps recording through other keys too. Windows opens its
menus on an Alt tap, so Hex swallows Alt's release when nothing joined it,
the way macOS keeps Option from opening its menus. A hold another key or
modifier joined leaves the release to the app, unless Hex swallowed a key of
that chord too (Paste Last's V, say), which brings the mask back. Rebind it in
Settings if you rely on a bare Alt elsewhere. To let another app use the same
key, such as a Discord push-to-talk key, turn on **Share dictation shortcut
with other apps** in General: Hex still reacts to it but passes its
key-down and key-up on, which can also trigger that binding in other apps.
It covers every dictation shortcut: the main one, Dictate without processing,
Second dictation, and Terminal paste. A key Hex swallows while Alt or Windows
is held (Paste Last, Annotate, or the model switch) still masks that release
when shared.
In Hold mode, tap the shortcut twice within
300 ms to lock recording, then press it again to finish. Paste Last defaults to
`Ctrl+Alt+V`. After **Transcribe again › Replace** or **Use this version** on
the last dictation in History, Paste Last pastes the text History now shows, as
on macOS (#4197). Settings changes apply live or through an automatic listener
restart.

The Settings card reads **Enabled** when the shortcut works system-wide in every
app and **Disabled** when it does nothing.

## Install

x86_64 PCs need a 2013 or newer processor with AVX2 (Intel Haswell / AMD Excavator or later); on an older processor Hex shows a message and quits instead of starting.

Download and run the installer for your PC:

- x64: [`HexSetup.exe`](https://anoma.ly/hex/download/windows-x64-setup)
- ARM64: [`HexSetup.exe`](https://anoma.ly/hex/download/windows-arm64-setup)

[anoma.ly/hex](https://anoma.ly/hex/) picks the right one. The
installer needs no administrator rights: it installs for the current user,
adds Hex to the Start menu, to **Settings › Apps** for uninstalling, and
`hex` to PATH for terminals, and opens Hex, whose first run downloads a speech
model. Releases built once
Anomaly's Azure Artifact Signing is configured are Authenticode-signed
([windows-signing.md](windows-signing.md)). Until then, and while a new
publisher builds SmartScreen reputation, SmartScreen may say it protected your
PC; choose **More info**, then **Run anyway**.

**x64** decodes on the GPU through Vulkan 1.2, which a current NVIDIA, AMD, or
Intel graphics driver supplies (`vulkan-1.dll`). With a missing or older
driver, or a Vulkan loader that lists no GPU (a driver whose Vulkan isn't
registered), Hex still starts and decodes on the CPU, and Settings › Speech
engine says so. **ARM64** decodes on the CPU. Both are
self-contained: no Visual C++ Redistributable is required. Hex then keeps
itself current through the signed update feed. Uninstalling removes every
installed version, the shortcut, and Launch at login, and keeps settings and
history in `%APPDATA%\hex` and logs and models in `%LOCALAPPDATA%\hex`.

The installer and the script below create the same managed layout, so either
can replace the other. For a scripted install:

```powershell
powershell -ExecutionPolicy Bypass -Command "iwr https://anoma.ly/hex/files/install-windows.ps1 -OutFile install-windows.ps1; ./install-windows.ps1"
```

Uninstall a script install with `install-windows.ps1 -Uninstall`.

The managed layout is `%APPDATA%\hex\versions\<version>\` holding `hex.exe`,
the app, a GUI program so launching Hex opens no console window, and
`hex.com`, its console entry point, which runs `hex.exe` with the same
arguments, waits for it, and returns its exit code (`hex` and `hex app` only
start the app and return). Shortcuts, Launch at login,
and the Start menu open `hex.exe`. `%APPDATA%\hex\bin\hex.com`, a copy that
runs the version `current-version` names, is on the user's PATH, and a
terminal resolves `hex` to it before any `hex.exe` because PATHEXT lists
`.COM` first. Terminals opened before the install need reopening to see PATH.

## Known Issues

**Discord shows "Playing HEX: Shards of Fate"**
([#445](https://github.com/anomalyco/hex/issues/445)). With game activity
detection on, Discord Desktop matches the running `hex.exe` to the verified game
*HEX: Shards of Fate*. It then shows that game on your profile for as long as
Hex runs. The reporter's local test suggests Discord matches on the executable
name. Hex keeps the name `hex.exe` because the installer, updater, Start Menu
shortcut, and Launch at login all use the managed
`%APPDATA%\hex\versions\<version>\hex.exe` path. The problem has been reported
to Discord. Until Discord fixes its game list, open Discord's
**Settings › Registered Games** (or **Activity Privacy**) and hide the detected
entry, or turn off activity sharing there. Hex works the same either way.

## Streaming Dictation

With Parakeet Unified English on a GPU, Hex streams audio into the model while
the shortcut is held, so release only decodes the last one to two seconds. The
same engine streams on macOS (Metal) and Linux (Vulkan). Each dictation logs
`source=stream` or `source=fallback` in `logs\process.log`; a stream that fails,
stalls past its deadline, or returns nothing falls back to transcribing the
whole clip. CPU devices (including ARM64) always use the whole-clip path. Set
`HEX_STREAMING=0` to force the whole-clip path.

## Requirements For Source Builds

- 64-bit Windows 10 or 11, x64 or ARM64.
- PowerShell 7 or Windows PowerShell 5.1.
- `winget` from Microsoft App Installer.
- Visual Studio C++ Build Tools, CMake, and the stable MSVC Rust toolchain.
- x64: the Vulkan SDK (`VULKAN_SDK` set), for the GPU backend.
- ARM64: Visual Studio's clang-cl and Ninja; ggml's ARM CPU backend refuses
  MSVC. Build with `CC=clang-cl`, `CXX=clang-cl`, `CMAKE_GENERATOR=Ninja`, and
  `TRANSCRIBE_CMAKE_ARGS=-DGGML_NATIVE=OFF -DGGML_OPENMP=OFF`, as
  `.github/workflows/check-windows.yml` does.

`.cargo/config.toml` links the C and C++ runtimes statically. Distributed builds
also set `TRANSCRIBE_CMAKE_ARGS=-DGGML_NATIVE=OFF`; without it ggml tunes its
CPU kernels to the build machine and the binary can crash on older CPUs.

An x64 PC below the release floor (for example Ivy Bridge: AVX and F16C, but no
AVX2) can still build from source. In PowerShell:

```powershell
$env:TRANSCRIBE_CMAKE_ARGS = "-DGGML_NATIVE=OFF -DGGML_SSE42=ON -DGGML_AVX=ON -DGGML_F16C=ON -DGGML_AVX2=OFF -DGGML_BMI2=OFF -DGGML_FMA=OFF"
$env:HEX_X86_BASELINE = "ivybridge"
cargo build --release
```

For an older x64 PC with SSE4.2 but no AVX (for example Westmere or Nehalem),
use `westmere` instead; that build only asks for SSE4.2 at startup:

```powershell
$env:TRANSCRIBE_CMAKE_ARGS = "-DGGML_NATIVE=OFF -DGGML_SSE42=ON -DGGML_AVX=OFF -DGGML_F16C=OFF -DGGML_AVX2=OFF -DGGML_BMI2=OFF -DGGML_FMA=OFF"
$env:HEX_X86_BASELINE = "westmere"
cargo build --release
```

A missing flag fails the build with the full value. After switching between this
build and a normal one, run `cargo clean -p transcribe-cpp-sys` first, so ggml
is configured from scratch. Such a build is not an official release, is slower
on newer CPUs, and never self-updates: every official artifact targets
x86-64-v3 and would not start on that PC.

Run the checked-in setup script from the repository root. It keeps an existing
compatible Visual Studio installation and installs only missing prerequisites.

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup-windows.ps1
```

The script also installs `rustfmt`, Clippy, and rust-analyzer, fetches Cargo
dependencies, and runs `cargo check --all-targets`.

## Smoke Test

List WASAPI inputs and the compute backends visible to `transcribe.cpp`:

```powershell
cargo run -- devices
cargo run -- model devices
```

Install the selected model (with Hex stopped, `model install` downloads and
selects it in this process), load it, and transcribe a WAV file:

```powershell
cargo run -- model install
cargo run -- model check
cargo run -- model transcribe .\sample.wav
```

For Polish, name the multilingual Parakeet model:

```powershell
cargo run -- model install parakeet_v3 --language pl
cargo run -- model check parakeet_v3 --language pl
cargo run -- record --model parakeet_v3 --language pl --copy
```

Open the desktop application after the model is installed:

```powershell
cargo run -- app
```

The Settings card reads **Enabled** when the shortcut works system-wide in every
app and **Disabled** when it does nothing; its button and the tray's
**Enable / Disable Hex** switch between them. Hex enables itself on launch by
default (**Enable on launch**). The microphone records only while you dictate.
Changing the
transcription model, microphone, dictation shortcut, double-tap behavior, or
Paste Last setting automatically restarts the listener; you do not need to
stop it first. Text replacements and feedback volume apply without a model
reload. Mode rules, OpenCode profiles, and ordered transformations are
snapshotted by the output worker and apply to the next completed dictation
without restarting capture. The command-line listener uses the settings saved
by the app:

```powershell
cargo run -- listen --model parakeet_v3 --language pl
```

`record` prewarms the selected model and opens the microphone before prompting.
Press Enter once to start, then again to stop. Captures shorter than 300 ms are
discarded. `--device` accepts a case-insensitive fragment from `devices`.

Runtime data is stored under `%APPDATA%\hex`, except logs and speech models,
which belong to this computer and live in `%LOCALAPPDATA%\hex`: on managed
networks Windows copies the Roaming folder to a server at every sign-in, which
hundreds of megabytes of models would slow down. An older Hex's `logs` and
`models` move there once (`app_paths::machine_local`); while a running Hex
holds them, the Roaming copy stays in use. Observations are in
`logs\live.ndjson`, and native/runtime diagnostics are in `logs\process.log`,
including every panic with its thread and backtrace. A worker that stops
unexpectedly leaves its cause there. `hex.exe` is a GUI program, so a launch
from Explorer, the Start menu, or login opens no console window. Run from a
terminal, it prints startup errors there, then the app leaves the terminal and
has no stdout or stderr.
Successful pasted dictations are retained, subject to the selected retention
window and hard size limits, in `history.json`. Captured audio is never retained
by default.

## Control commands

The `hex` control commands ([docs/cli.md](cli.md)) drive the running tray app
as they do on macOS: `status`, `start`, `quit`, `restart`, `dictation
start|stop|cancel|toggle` (with `stop --print`), `paste-last`, `settings`,
`model`, `window`, `vocabulary`, `history clear`, `check-for-updates`,
`launch-at-login` (the Run key), `onboarding reset`, `logs`, and `commands
init|check`, `annotate`, `meetings record|stop|copy-last`, `history`, and
`mcp`. They reach it through its local API (`local-api.json` in
`%APPDATA%\hex` and the bearer-authenticated `POST /control`). Dictation commands go
to the listener's own loop as a shortcut press would, and `annotate`
start, stop, cancel, and status wait for its capture host. `history`,
`meetings`, and `mcp` work as on macOS. When Labs › Remote dictation is on, `hex status` adds `Local model`,
`Remote model`, and `Use remote` lines ([docs/cli.md](cli.md)); its JSON
status includes the optional `remote` object at `CONTROL_VERSION = 6`.
`hex restart` quits, waits for the drain, and starts `hex app --hidden` again.

## Custom Transformations

The Transformations card in Modes always offers the built-in transformations.
Choose **Set up** there to create `~/.config/hex/hex.config.ts` and load any
transformations registered by that config. Hex runs the config in its embedded
JavaScript engine (QuickJS), so nothing else needs installing.

Transformations run in the displayed order after mode corrections and the
optional OpenCode rewrite. Reordering, adding, or removing them persists in the
global or contextual mode and applies to the next output job. Each
transformation call is limited to one second and the engine to 64 MiB; a
failed step preserves the previous pipeline output. Saving the config reloads
it; a config that fails to load keeps the previous one and shows its error in
the card.

## The App

`hex app` (`--hidden` for a login launch) runs the tray app on Rune. Snapshot
fixtures without starting anything: `hex app -- --snap out.png --scene modes`.

```ts
hex app
├── named event already held -> signal it (the running app shows its window) -> exit
└── becomes the app                                   // windows::rune::open
    ├── the local API's POST /control -> control::host::answer
    ├── runtime thread: WindowsDesktopHost (listener, model preparation, OpenCode, transformations, updater), publishes every 250 ms
    ├── main thread: rune::App's winit loop and the window; rune::Tray runs on its own thread
    ├── --hidden -> windowless start; close -> hide (keep_running)
    ├── tray Show or a relaunch -> AppHandle::open (shows and focuses)
    └── tray Quit / Ctrl-C / restart into an update -> AppHandle::quit -> runtime stops the listener
```

- Quit Hex in the window or the tray stops the listener and ends the app;
  closing the window only hides it.
- The window uses the shared Rune panes (General, Modes,
  History, the transcription picker, first-run setup) with Windows rows:
  Launch at login (the current-user Run key), no terminal-paste row. The
  sidebar footer holds Check for updates, and Download update for unmanaged
  installs. Shortcuts are recorded by
  polling the keyboard with the listener's hook suspended, because modifier-only chords never reach the window as key events.
- Models are prepared in-process through `transcription/preparation`; the
  runtime saves the selection when it is ready and restarts the listener.
- Enable on launch waits until first-run setup is ready (so the tour's
  practice can dictate), or the tour finished without a model.
- The dictation HUD is a Rune overlay (`rune_hud.rs`, shared with Linux): a
  HUD thread steps the shared indicator model and Dot scope, and the
  overlay's compositor draws each frame on the GPU with `rune_hud.wgsl`; Rune shows it in a topmost tool window
  with `WS_EX_NOACTIVATE|WS_EX_TRANSPARENT|WS_EX_LAYERED`, shown with
  `SW_SHOWNOACTIVATE`, 12 pt from the top or 24 pt above the taskbar. The
  same model, shaders, and overlay run on Linux; on Windows it is only
  type-checked.
- The same `App::on_window` hook drops the raw keyboard input winit's event
  loop registers (`windows/raw_input.rs`): Hex reads no device events, and
  raw keyboard input plus Hex's own `WH_KEYBOARD_LL` hook made Windows stop
  calling every app's low-level keyboard hook while a Hex window was in
  front, so NVDA's Insert and Caps Lock commands did nothing there (#3348).
- The listener's watchdog (`windows/input/watchdog.rs`) re-arms the
  keyboard and mouse hooks when the session's input stops reaching them.
  A streak's first line logs the app in front (file name only), whether it
  is elevated (`yes`, `no`, `refused` when Windows will not show Hex its
  token, or `unknown`), and how long the hooks were silent; the recovery
  line logs the streak's length. Only when the window's token says
  elevated and Hex's says not does the watchdog log that once and skip the
  re-arm, since Windows keeps that input from Hex's hooks. A refused token
  proves no extra rights (anti-cheat, protected processes, another
  account), so it re-arms as before (#3633).
- The window gets the executable's icon from Rune's `App::on_window` hook
  (its HWND through `WindowHandle::with_raw_handle`) for the taskbar,
  Alt-Tab, and the caption. The native title bar keeps its icon and title,
  blended into the window: DWM paints the caption the theme's `bg_deep`
  (`DWMWA_CAPTION_COLOR`; Windows 10 has no caption colour and keeps DWM's
  own dark or light caption from `DWMWA_USE_IMMERSIVE_DARK_MODE`, and builds
  before 19041 keep the OS caption) and draws its text and buttons in the
  window's light or dark mode. The view re-applies both when the window's
  theme changes, and a window subclass re-applies that caption after a
  `WM_SETTINGCHANGE` while Appearance forces a theme different from the OS:
  winit repaints the frame from the OS theme on each one, and only reports
  `ThemeChanged` when the OS theme actually changed. The subclass removes
  itself when the window is destroyed.
- Without a tray (creation failed) closing the window quits Hex.

Automated checks do not replace physical smoke checks on native x64 and ARM64
Windows hardware before stable releases. To cross-check Windows targets from
Linux without a Windows host, use [cargo-xwin](https://github.com/rust-cross/cargo-xwin):

```sh
rustup target add x86_64-pc-windows-msvc && cargo install cargo-xwin
# clang-cl, lld-link, and llvm-lib must be on PATH (llvm-lib can be a
# symlink to rustup's llvm-tools llvm-ar).
mkdir -p /tmp/no-transcribe/lib
echo '{"libraries":[],"shared":false}' > /tmp/no-transcribe/lib/transcribe-link.json
# TRANSCRIBE_DIR skips the transcribe.cpp/Vulkan CMake build; nothing links in check.
TRANSCRIBE_DIR=/tmp/no-transcribe cargo xwin clippy --target x86_64-pc-windows-msvc \
  --all-targets -- -D warnings
```

For ARM64, add the `aarch64-pc-windows-msvc` target and set
`XWIN_CROSS_COMPILER=clang`: ring's aarch64 build forces the GNU-style
`clang` driver, which rejects the clang-cl `/imsvc` flags cargo-xwin passes
by default. Also set `CARGO_FEATURE_NO_NEON=1`: blake3 (through Rune) builds
NEON C that the xwin sysroot's `arm64_neon.h` macros break under that driver.

That checks every Rust path, including Rune, wgpu's DX12 and Vulkan
backends, and the Windows modules; it compiles C build scripts (ring) for
the target but never links, builds transcribe.cpp, or runs anything.

## Local Transcription Service

The running desktop app publishes the same local API (`local-api.json` in
`%APPDATA%\hex`) as macOS and Linux, including `/control` and `/dictations`
for the TypeScript SDK's `connect()`, so `hex` control commands and SDK
desktop capture work on Windows while Hex runs and listens.

`hex service` and `hex service --embedded` also exist on Windows, but they
run the transcription-only local API without the desktop listener:
`/control` answers `404 control-unavailable`, `/dictations` answers
`404 service-capture-unavailable`, `/streams` is unavailable, and
`/capabilities` reports `serviceCapture: false` and `streams: false`.
`service --embedded` does not publish discovery and prints its endpoint and
token on stdout. Outside macOS there is no bundled native helper yet; SDK
hosts pass `command: ["hex", "service", "--embedded"]` as in the
[SDK README](../sdk/typescript/README.md).

## macOS Parity

The target is product and visual parity with macOS, using native Windows
adapters where the operating-system APIs differ. A direct copy of AppKit,
CoreAudio event taps, Metal, `SMAppService`, Accessibility, or
ScreenCaptureKit code would not run on Windows; the Windows implementation must
preserve the same user contract through Win32, WASAPI, Rune (wgpu), the
current-user startup registry, UI Automation, and Windows capture APIs.

| Area | Windows status |
| --- | --- |
| Local hold-to-dictate, Toggle mode, timestamped boundaries, paste | Implemented |
| Live model, shortcut, and microphone selection | Implemented |
| Double-tap lock and Paste Last Dictation | Implemented |
| Clipboard preservation and generation-safe restoration | Implemented |
| Focused-window screenshot and local OCR (Labs, `labs.local_ocr`) | Implemented, off by default on every OS: Windows.Graphics.Capture (`crates/capture/src/win/media_once.rs`) takes one foreground-window frame into memory as a bounded JPEG (long edge 1280, no upscale), scaled on the CPU; local PP-OCRv6 OCR runs on this device and adds text to prompt-reading local models within the 500-character prompt budget, recorded as `ocr_prompt` on the History entry and never logged. OCR is strictly local-only and never attached to remote dictation requests. No picker, permission prompt, file, or full-screen fallback |
| Recording tones and click-through recording/processing HUD | Implemented; a CPU port of the macOS Metal shader drawn in a Rune overlay, never run on Windows |
| History retention, list, detail, search, copy, delete, and clear | Implemented |
| Text replacements | Implemented in the Windows Modes pane using the shared phrase-boundary replacement engine |
| Application picker in Modes | Implemented; lists Start menu shortcuts, App Paths, and apps with an open window, with each executable's icon; "Choose a file…" opens the native dialog through `rune::FileDialogs` |
| Interface language | Implemented on every OS; English, Polish, Simplified and Traditional Chinese, Japanese, German, Spanish, Ukrainian, Portuguese (Brazil), French, Russian, Hungarian, Turkish, Italian, and Dutch |
| Resident tray and Launch at login | Implemented; the tray menu (shared with Linux) has Paste last dictation, the speech-model picker, and the recording state |
| Application modes with per-mode corrections, OpenCode rewriting, and transformations | Implemented on the shared ordered processing policy; global and contextual profiles persist their own corrections, model, reasoning variant, deadline, and ordered built-in/TypeScript transformations, while modes match by application name — physical end-to-end paste/UI validation remains |
| Vocabulary as Whisper and Qwen3-ASR's context prompt | Implemented |
| Mode vocabulary in local transcription (Labs, `labs.mode_vocabulary`) | Implemented, off by default: a shortcut dictation pins the vocabulary of the mode matching the foreground app at the press, and local transcription hears it ahead of the shared list, as macOS always does. The browser page is not read at the press, so a mode matched only by website adds none. Programmatic `/dictations` and Meetings hear the shared list alone |
| Release microphone while idle | Implemented; mutually exclusive with audio pre-roll, as documented in Settings |
| Digital-silence recovery | Implemented; a dictation whose every sample is zero reopens the microphone, and that device's next opens try the other capture path (cpal's default format, or the direct WASAPI mix-format path) for the rest of the session (#3228) |
| Interrupted dictation keep | Implemented; a shortcut dictation whose microphone stops mid-recording keeps the audio heard before the loss, transcribes it, saves it to History, and copies it instead of pasting, as on macOS. One with nothing worth keeping plays the error sound and shows the HUD's failed state (#3629) |
| While-dictating audio control (mute other apps or pause media) | Implemented via WASAPI session volumes and GSMTC |
| Signed automatic self-update for managed installs | Implemented for x64 and ARM64; the same ed25519 key and `https://anoma.ly/hex/files` origin as Linux, one feed per architecture, activating into a user-local versions directory. Checks 10 s after launch and every 6 h (or Check for updates); a staged update shows Restart to update in the tray menu and the window's sidebar footer, and the tray tooltip says an update is available. Source builds keep the GitHub release link (Download update); CI test builds never check |
| Web-domain mode rules and browser context via UI Automation | Implemented; the page URL comes from the browser's UIA document element, bounded so a hung provider degrades to application-only context. Meeting detection reads the microphone-holding browser's own windows the same way (titles first, then document addresses, one read in flight within a 2 s deadline, never searching a page's content), so a Meet or Teams page is named by its site |
| Focused-window screenshot for remote transcription | Implemented with Windows.Graphics.Capture (`crates/capture/src/win/media_once.rs`): one frame of the foreground window's root owner into memory at the dictation shortcut's press, scaled so its long edge is at most 1280 pixels without upscaling, with no picker, permission prompt, file, or full-screen fallback. It is sent only when the card's Screenshot opt-in is on and the selected remote model accepts images; otherwise the request is audio-only. Its one-shot path reads the frame back through a staging texture and scales it on the CPU, so it needs no D3D11 video processor and never enters the Annotate recorder's device, scaler, or session. The WGC frame capture path was checked on 2026-11-30 on Windows 10 LTSC 21H2 (19044) with the Microsoft Basic Render Driver (WARP, no GPU): 60x40 and 101x63 windows, a 400x300 window captured while another was in front, minimized and hidden windows, and a resize during capture that failed closed; the Hex attachment chain captured a 400x300 JPEG and prepared its request (signed-out run refused locally before sending; signed-in remote submission is not live-verified on Windows on this branch). Not covered: protected or DRM windows, HDR, the Windows 10 capture border, ARM64, and windows larger than the desktop (GDI paints only their on-screen part) |
| Remote Dictation hotwords | Hotkey Remote Dictation always includes canonical Vocabulary terms pinned at capture start from the active mode and shared Vocabulary; there is no **Hotwords** switch. Windows has no Words on screen reader, so no screen terms join. Programmatic `/dictations` stays audio-only |
| Remote Dictation routing | Implemented at parity: local speech and Remote Dictation coexist in General (language row and local Speech model stay visible; choosing a local model never turns `remote_transcription.use_for.dictation` off). `remote_transcription.backend` has four values (`console`, `custom`, `opencode`, `opencode_remote`); `use_for.dictation` and `use_for.annotate` choose routes explicitly. Meetings, `/transcriptions`, `/streams`, drop-transcribe, `hex transcribe`, Screenshots/standalone clips, phone captures, and History's local Transcribe again stay local; turning Labs › Remote dictation off returns all routing to local while preserving saved remote settings. Annotate image input is optional: without image input it sends audio-only to the remote model with no error and no silent local fallback. Remote dictation skips Silero VAD (keeping the pure-math LevelGate) and CleanupTagger; switching dictation to remote parks the local engine to free VRAM and cancels in-flight local preparation, while Meetings and `/streams` lazily reload it |
| Meeting call detection and call site names | Implemented on the shared detector: Windows audio sessions and executables map to the macOS keys, and a browser's call page is read from its windows through UI Automation, with whole-window titles reduced to the page's (Edge's profile and other-tab count removed); not observed on a real Windows call |
| Speaker names (Slack huddles, `meetings.speaker_names`) | Implemented, on by default when Meetings is enabled: while a meeting records a Slack desktop huddle, a helper thread searches Slack's windows (shown, minimized or hidden) through UI Automation for the huddle's tiles every half second, each window asked once through MSAA for its web tree, every look bounded to 400 ms and one look in flight; a late look is recorded as untrusted and names nothing. The tiles feed the shared Slack adapter and naming rules. With `meetings.speaker_names` off no reader starts and Slack is never asked for its tree; not yet observed on a real Windows huddle |
| Google Meet speaker names (Labs, `labs.meet_app_speaker_names`) | Implemented, off by default: with Speaker names on, a recording whose call app is Chrome, Edge or Brave reads only the browser's windows titled `Google Meet` (the installed Google Meet app, never a browser tab), each nudged once through MSAA, and reads the whole small page from the window's `Chrome_RenderWidgetHostHWND` child every half second under the same 400 ms budget. Meet's tiles carry no DOM ids, so the shared Google Meet adapter goes by Meet's class names and layout, names people by the name their tile shows (two remote people with one name merge), tells the user's own tile by its place, and names nobody when the shape stops matching. Read against a contributor's capture of the 2-person layout; grid layout, screen sharing and a minimized window are not yet observed |
| Proxy sign-in with the Windows account (Labs, `labs.windows_proxy_sign_in`) | Implemented, off by default (#4131): an HTTP proxy's 407 offering `Negotiate` or `NTLM` gets the signed-in user's SSPI sign-in and the CONNECT is retried; see [`downloads.md`](downloads.md). Tested against a scripted proxy; the Windows sign-in code is not yet built or observed on Windows |
| Organization feature locks (`DisableMeetings`, `DisableAnnotate`, `DisableOpenCodeProcessing`, `DisableTransforms`, `RestrictTransformsToLoopback`, `DisableLabs`) | Implemented (#4345): nonzero DWORDs under `HKLM\SOFTWARE\Policies\Anomaly\Hex` (machine-wide only; `HKCU` is ignored), read once at launch, enforced as on macOS; see `site/public/docs/admin.md` |
| Managed installer with Start Menu integration and clean uninstall | Implemented as `.github/release/install-windows.ps1`; it creates the self-updating versions layout, and updates retarget the managed shortcut, Desktop shortcuts and taskbar pins pointed at an old `versions\<version>\hex.exe` (and an icon from that version), and the Launch-at-login entry |
| First-run onboarding | Implemented; a fresh install picks a dictation language, downloads its recommended model with live progress, and starts listening only once setup is recorded — the shared first-run story, with a Microphone page only while the privacy switch is off and the practice game on the real shortcut |
| Activity pane with the live session and recent dictations | Implemented in developer builds; the shared read-only pane (phases and timing; the event log keeps no dictated text) |
| Developer Meetings and live drafts | Missing |
| Local transcription API and public TypeScript SDK host lifecycle on Windows | Implemented: the running desktop app serves `/control` and `/dictations` for `sdk.connect()`, and `hex service --embedded` runs the transcription-only direct child; no bundled native helper outside macOS yet (see Local Transcription Service) |
| Streaming finish with whole-clip fallback | Implemented on GPU devices with Parakeet Unified English |

Settings live in `%APPDATA%\hex\settings.json`, the same file macOS and
Linux use.

The Windows window uses the shared design system
([design-system.md](design-system.md)): the same Rune panes as macOS and
Linux under the native title bar. Mode processing, OpenCode rewriting, and transformations run
through the same `dictation/processor` and `personal_commands` modules as
macOS, and Windows reaches the running OpenCode service the same way: its
registration file and loopback HTTP, never a CLI. Like macOS,
an unset OpenCode model in a mode tries the ranked recommended models before
the OpenCode default, while meeting notes with no chosen model ask only
OpenCode's own default model. An OpenCode service running inside WSL2 is
found only with Labs › OpenCode in WSL on: WSL2 forwards its loopback URL, and
the lab adds
the default distribution's registration and a Linux workspace path for
`x-opencode-directory`. With the lab on, a WSL service that answers is used
ahead of a Windows one; the Windows service is used when WSL answers nothing.
Annotate's capture sends use the same service: the summary header and the
prompt's "Recorded at" line both name the capture folder as a Linux `/mnt/…`
path. Annotate's Copy and Paste keep the Windows path in the header and add
an "Open the folder at /mnt/…" line under it while that service answers.
Off, Hex reads only the Windows registration and an OpenCode in WSL isn't found.
Remaining panes should be added only with their complete Windows behavior;
empty look-alike screens do not count as parity.

## Current Port Boundary

The Windows listener preserves physical press/release timestamps, keeps audio
capture off the transcription and paste worker, and restores the previous
clipboard only when no newer clipboard change supersedes it. A paste waits for
Shift, Alt, and Windows to come up, at most 2 s unless a dictation shortcut is
still held.
`check-windows` builds and tests the optimized MSVC release for x64 and ARM64
in Release's check and stable channels; pull requests only compile x64. The remaining code
parity slice is the developer-only Meetings surface after the physical matrix
is green. Shared
first-run onboarding, complete OpenCode mode rewriting controls, and the bounded
TypeScript transformation host already ship. Windows releases are built for
x64 and ARM64 by
[`release.yml`](../.github/workflows/release.yml) with
[`scripts/build-windows.sh`](../scripts/build-windows.sh), Authenticode-signed,
and published to the Anomaly release service with the other platforms
(`docs/releasing.md`); [`.github/release/install-windows.ps1`](../.github/release/install-windows.ps1)
installs from its stable manifest. Users install
with the command under [Install](#install).
