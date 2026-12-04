# Overlay CPU probes

Run the CPU-only picker probes with:

```sh
scripts/check overlay_profile --success-output immediate
```

They create no native window, capture no pixels, and open no audio device.
`overlay_profile_first_layout_and_pointer_frames` measures the real picker
view through Rune's offscreen runtime at 2560 × 1440 points, scale 2. It
discards one warmup, reports nine runs, and advances pointer frames at
120 Hz. The first-layout measurement includes CPU layout and paint-list
construction, **not** Metal submission, swapchain creation or presentation.
The other probes measure the picker state's badge update and dock poll.
Timings are diagnostic; the regression gate is the exact number of text
measurements, not a machine-dependent time threshold.

Native metadata calls can be timed separately on a macOS build worker:

```sh
scripts/check overlay_profile_native_queries --run-ignored only --success-output immediate
```

This enumerates pointer/display geometry, selectable windows and input
devices. Window enumeration requires an existing Screen Recording grant;
otherwise the probe reports it skipped. It does not request permission,
record audio or read screen pixels.
The result depends on the worker's desktop, grants and attached devices;
an empty window list is not representative of a populated desktop.

## Measured badge-layout reuse

```sh
scripts/check overlay_profile_badge_cache_comparison --run-ignored only --success-output immediate
```

December 2026, macOS ARM64, unoptimized test build: one warmup and nine
alternating pairs in the same process, 120 pointer updates per sample.
The comparison evicts the one-entry badge cache before each update versus
reusing it; Rune's own text cache stays warm in both arms. These are CPU
microbenchmarks, not release-build frame times.

| Pointer update | Cache evicted p50 | Cache reused p50 | Evicted p10–p90 / max | Reused p10–p90 / max |
| --- | ---: | ---: | ---: | ---: |
| Short title | 2.497 µs | 0.977 µs | 2.450–2.526 / 2.581 µs | 0.972–0.998 / 1.165 µs |
| Long title | 698.062 µs | 0.963 µs | 696.907–702.081 / 710.091 µs | 0.933–0.975 / 0.976 µs |

Before the patch, the long-title regression test counted 226,800 text
measurements for 1,080 updates (210 per update) and failed. After it, the
same test counts zero. The short title fits; the long title is the
280-character fixture in the test.

Other diagnostics: the baseline headless first layout measured 6.730 ms
p50 and its Area pointer frames 519.756 µs p50. The unchanged dock poll
measured 1.781 µs p50. A separate native probe measured pointer/display
lookup at 110.416 µs p50 (one display found), and input-device enumeration
at 2.787 ms p50 (two devices). No before/after speed claim is made for these
unchanged paths. Window enumeration timed out in the initial unpermissioned
probe; the corrected probe checks the grant first and reports a skip.

## Capture-open path audit

On the reviewed revision, `screenshots::open_mode` hands permission checking
to `hex-screenshot-open`, then `unified::stage_session` queues the picker
update. `PickerState::follow` places the display and bar, stages the hidden
pose, and requests show. A subsequent poll fades the scene in.

- Selectable windows load on `capture-picker-windows`; they do not block the
  event tap or the first view. Shift-to-Annotate's unresolved fallback also
  runs off-thread.
- Microphones load on `hex-unified-mics`; the opening bar carries no device
  list until that worker responds.
- Pointer/display discovery and the bar's `NSScreen` metrics still run on the
  UI thread. Display-follow polling is limited to 100 ms and stops during
  a drag or popup menu. `place_on_display` skips unchanged display geometry.
- The picker uses `release_gpu_when_hidden`. This defers GPU allocation even
  with prewarming and recreates the surface on show. CPU-only measurements
  do not justify retaining a full-display Metal surface indefinitely.
- The window badge used to rerun truncation and measurement on every pointer
  event, even within the same window. Its one-entry layout cache now retains
  the source title, font style, available width, fitted label and measured
  width. Pointer anchors and capture targets continue updating every event.

## Other overlay paths reviewed

| Surface | Work and wake behavior |
| --- | --- |
| Capture capsule | Placement on show/replacement; deadlines for countdowns, caret and clock; live meter values; picker sync only when its mode changes. |
| Ink | Target resize only when its rect changes; active/idle cadence is explicit; polls copy ink snapshots while capture exists. |
| Recording dim | Target placement on open, timed fade and hide. |
| Screenshot cards / shutter / Trash | Motion and expiry schedule their next wake; resting geometry is retained. |
| Screenshot editor | Playback and leave deadlines drive polling; hidden GPU resources are released. |
| Meeting capsules / offers | Display reads on placement/drag release; app icons load on workers; waveform and radar have explicit active cadence. |
| Dictation HUD | Native placement is separate from compositor animation; display retargeting is explicit. |
| Paste Last picker | ImageCache decodes images asynchronously and wakes on completion; the view holds per-invocation image handles. |
| Live text | Updates arrive from transcript publications; placement runs only when showing; empty repeated publications are skipped. |

This is a call-path audit, not a measured clean bill of health for those
surfaces. End-to-end hotkey-to-present latency and native GPU retention cost
still require an isolated, permissioned desktop run. Do not report the
CPU-only probe as a measurement of the user's original opening hitch.
