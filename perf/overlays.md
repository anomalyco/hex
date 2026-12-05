# Overlay performance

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
update. `PickerState::follow` places the display and bar and requests show. Unified
capture commits its opaque bar on that first frame; the classic picker still
stages its hidden pose and fades in on a subsequent poll.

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


## Picker and overlay lifecycle pass

December 2026, baseline `8020c3b8b`, Rune `ba5908636fc9`. The before and
after CPU probes ran in unoptimized macOS ARM64 test builds on a build
worker. These separate runs were not interleaved and machine load was not
recorded, so the timings are diagnostic rather than a controlled latency
claim. Each timing has nine samples after warmup.

| CPU probe | Before p50 | After p50 | Before p10–p90 / max | After p10–p90 / max |
| --- | ---: | ---: | ---: | ---: |
| First layout | 7,619.417 µs | 7,490.125 µs | 7,262.833–7,770.959 / 7,871.334 µs | 6,734.458–7,799.750 / 8,416.000 µs |
| Area pointer frame | 764.417 µs | 786.362 µs | 722.894–786.143 / 802.758 µs | 762.657–795.653 / 809.082 µs |
| Unchanged dock poll | 2.139 µs | 0.147 µs | not retained | 0.138–0.170 / 0.197 µs |

The dock caches its three translated label widths, invalidating when the
translated strings change. Its exact regression gate is **27,000 → 0 text
measurements over 9,000 warm polls**. First layout and pointer-frame timings
show no established improvement.

### Work and memory regression gates

- **Steady speech:** the offscreen waveform probe counts **60 → 0 view
  rebuilds in one simulated second**, comparing the former `feed(...).changed`
  poll against the compositor-owned poll in the same process. This isolates
  waveform-driven rebuilds; real clock, radar and interaction changes can
  still rebuild the view. GPU drawing continues while the field is active;
  silence parks it. The compositor now drops its painter on GPU release.
- **Expired ink:** 1,200 strokes × 240 points × three i32 values previously
  cloned **3,456,000 bytes of point payload per poll**. With every stroke
  expired, the filtered snapshot clones **0 bytes**. The test compares
  rendered scenes at six times against the unfiltered reference. This is
  cloned payload, not process footprint or retained backend memory; recorded
  strokes remain available for export.
- **Unused dim slots:** closing a never-opened slot no longer enters an exit
  fade. All six slots remain unshown in the state test. This is not a native
  surface-configure measurement.
- **Hidden capsules:** clear the thumbnail on capture hide, and the meeting
  transcript, waveform and radar after exit fade. Release ink keyboard/input
  ownership when drawing ends.
- **Timers:** offer, panel expiry, reminder/countdown refresh and Linux
  availability checks use presentation-owned deadlines and Rune wakes.
  Replacements cancel old work by generation. Copy feedback schedules its
  own expiry.
- **Other corrections:** discarded meetings retain their reconciliation
  marker until the pill closes; recording an offer wakes its controller;
  completed offer handoff releases inherited sizing; Windows reserves radar
  room; X11 monitor discovery refreshes off the UI thread with a five-second
  cache. Destination rows use session IDs.
- Removed the unused capsule field item and disabled meeting transcript/dot
  branches. `State::Ready` and the post-send `Always…` control remain active.

### Native evidence still required

| Native quantity | Before | After |
| --- | --- | --- |
| Surface configures per cold/warm open | Not measured | Not measured |
| Physical footprint / retained GPU memory | Not measured | Not measured |
| Hotkey → first presented frame, cold/warm | Not measured | Not measured |

The first-frame test proves an opaque unified bar in the first CPU commit,
not that the original native opening hitch is eliminated. GPU release policy
is unchanged: the picker releases resources when hidden. Delayed release is
not a portable substitute—on this Rune pin macOS retains prewarmed panels
instead of applying the delay.

For a permissioned, isolated native run, enable DEBUG for
`hex::rune_ui::capture_capsule::picker::presentation`. Each show registers
`after_presented` and logs `elapsed_us`, `configures`, `presents` and the
presentation outcome. That interval starts immediately before the show
request, **not at the hotkey**; include permission, capture-session and
metadata stages separately. A hidden/failed outcome is not a successful
presentation. Compare cold and warm opens, then physical footprint before
open, while shown and after hide. No live display or audio capture was used
for the CPU measurements above.

Verification for this pass: 507 focused tests passed (capture capsule,
meeting capsules, screenshot thumbnail, HUD and accessibility filters);
debug and release Clippy passed with warnings denied; fmt and code-shape
passed. The existing linker emitted its compact-unwind size warning.
These overlays have no Linux scene goldens for the changed opening/native
window behavior; CPU first-frame and layout tests cover the deterministic
contract, while native appearance still needs desktop verification.
