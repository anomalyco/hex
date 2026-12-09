use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Coordinates in `Stroke::pts` are scaled to `0..=10_000` (1/10000 of target width/height).
pub const SCALE: i32 = 10_000;

/// Pause longer than this (ms) between strokes starts a new `Mark`.
pub const MARK_GAP_MS: u64 = 1_200;

/// Maximum strokes grouped into a single `Mark`.
pub const MAX_MARK_STROKES: usize = 6;

/// How long a laser trail remains visible on screen (ms).
pub const LASER_MS: u64 = 420;

/// Keyframes any capture may fill from ordinary events.
pub const BASE_KEYFRAMES: usize = 6;

/// Ordinary keyframe budget ceiling. Distinct marked screens may overflow it so ink is never lost.
pub const MAX_KEYFRAMES: usize = 12;

/// Keyframes a capture of this length may use: `BASE_KEYFRAMES` up to 40 s, then one more per
/// 20 s, up to `MAX_KEYFRAMES` at 2:20. This is a soft limit for distinct marked screens.
pub fn keyframe_budget(duration_ms: u64) -> usize {
    (BASE_KEYFRAMES + duration_ms.saturating_sub(20_000) as usize / 20_000).min(MAX_KEYFRAMES)
}

/// Formats milliseconds as `M:SS` (e.g. `0:04`, `1:23`).
pub fn format_clock(ms: u64) -> String {
    let total_seconds = ms / 1_000;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

/// Formats a recording's length as `H:MM:SS` once it reaches an hour, and
/// `M:SS` below that (e.g. `0:04`, `12:07`, `1:00:00`).
pub fn format_length(ms: u64) -> String {
    let seconds = ms / 1_000;
    if seconds < 3_600 {
        return format!("{}:{:02}", seconds / 60, seconds % 60);
    }
    format!(
        "{}:{:02}:{:02}",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    )
}

/// Parses a `M:SS` or `SS` or `SS.mmm` string into milliseconds.
pub fn parse_clock_ms(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    if let Some((mins, secs)) = trimmed.split_once(':') {
        let minutes: u64 = mins.parse().ok()?;
        let seconds: f64 = secs.parse().ok()?;
        // Minutes are only bounded by the input, so absurd ones read as no
        // time instead of overflowing the millisecond clock.
        minutes
            .checked_mul(60_000)?
            .checked_add(seconds_ms(seconds)?)
    } else if let Some(ms_str) = trimmed.strip_suffix("ms") {
        ms_str.trim().parse().ok()
    } else {
        seconds_ms(trimmed.strip_suffix('s').unwrap_or(trimmed).parse().ok()?)
    }
}

/// A seconds value as milliseconds, refusing what the clock can't hold: NaN,
/// infinities, negatives, and anything at or past `u64`'s own range.
fn seconds_ms(seconds: f64) -> Option<u64> {
    let ms = (seconds * 1_000.0).round();
    (ms.is_finite() && ms >= 0.0 && ms < u64::MAX as f64).then_some(ms as u64)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrawlBundle {
    pub version: u32,
    pub id: String,
    pub created_at_ms: u64,
    pub duration_ms: u64,
    pub target: TargetInfo,
    pub transcript: TranscriptData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub strokes: Vec<Stroke>,
    pub marks: Vec<Mark>,
    pub events: Vec<InteractionEvent>,
    pub keyframes: Vec<Keyframe>,
    pub contact_sheet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    /// When the video starts on the bundle's clock (ms): video time = bundle time − this.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub video_offset_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    /// Where the capture's audio stops on the bundle's clock (ms), when Hex had to stop
    /// keeping it (a streamed capture's disk guard, or a failed write). Everything after
    /// it is silence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_stopped_at_ms: Option<u64>,
    /// Where the pictures came from when it isn't this Mac's screen (`"iphone"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceInfo>,
    /// App-defined values when the recording started (ScrawlKit `Scrawl.context`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context: BTreeMap<String, String>,
    /// Changes to `context` during the recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_changes: Vec<ContextChange>,
    /// Which screen the app said it was on, and when (ScrawlKit `Scrawl.screen`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<ScreenSpan>,
    /// Screen mode: the on-screen windows over time, front to back, stored only when they
    /// change. Titles stay here and never go into the summary or the clipboard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<WindowSnapshot>,
    /// Screen mode: the cursor at up to 15 Hz while it moves, as `[t, x, y]` (normalized).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cursor: Vec<CursorSample>,
    /// Screen mode: how the keyframes were cropped (`frames/` and the contact sheet are cropped;
    /// the full frames are kept beside them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autocrop: Option<AutocropInfo>,
    /// Optional directory of un-inked keyframe plates (`frames-clean/`) for non-destructive ink
    /// editing after the source movie has been pruned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean_frames: Option<String>,
    /// The OpenCode session a Mac capture of a dev site was sent to (`routing`), so `scrawl send`
    /// recovers to the same place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    /// Why the capture has no picture of the screen ("Screen Recording is off for Hex"), when
    /// it recorded no frame: it carries its voice and marks alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_screen: Option<String>,
    /// Additive v1.x fields written by newer builds (such as non-destructive `inkEdits` layers),
    /// preserved across destination updates and re-transcription without a v2 format break.
    #[serde(default, flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    pub session: String,
    #[serde(default)]
    pub title: String,
    /// `"sdk"` (the page registered through `/sdk.js`) or `"localhost"` (matched by the port's
    /// process directory).
    pub via: String,
    /// The browser tab the capture was of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The project directory the session was chosen by, when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutocropInfo {
    /// What the keyframes were cropped to, for the summary (app names, never window titles).
    pub label: String,
    /// The uncropped keyframes, with the same file names as `frames/`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub full_frames: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub full_contact_sheet: String,
    /// One per keyframe, in keyframe order.
    pub crops: Vec<KeyframeCrop>,
    /// The regions each keyframe changed since the previous one (normalized `[x0, y0, x1, y1]`),
    /// kept because they are one of the crop's inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Vec<[f32; 4]>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyframeCrop {
    pub index: usize,
    /// In capture points.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub kind: CropKind,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
}

impl KeyframeCrop {
    /// The crop normalized to the capture.
    pub fn rect(&self, frame: &TargetFrame) -> [f32; 4] {
        let (w, h) = (frame.width.max(1.0), frame.height.max(1.0));
        [
            (self.x / w) as f32,
            (self.y / h) as f32,
            ((self.x + self.width) / w) as f32,
            ((self.y + self.height) / h) as f32,
        ]
    }
}

impl ScrawlBundle {
    /// Formats emitted by the annotation writer, including legacy bundles.
    pub fn contact_sheet_mime(&self) -> Option<&'static str> {
        match self.contact_sheet.as_str() {
            "contact-sheet.webp" => Some("image/webp"),
            "contact-sheet.png" => Some("image/png"),
            _ => None,
        }
    }

    /// The screen the app was on at `t_ms`, if it said.
    pub fn screen_at(&self, t_ms: u64) -> Option<&str> {
        self.screens
            .iter()
            .rev()
            .find(|span| span.t0 <= t_ms && (t_ms < span.t1 || span.t1 >= self.duration_ms))
            .map(|span| span.name.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenSpan {
    pub t0: u64,
    pub t1: u64,
    pub name: String,
}

impl ScreenSpan {
    /// Turns timed screen changes (`None` when the app stopped naming one) into spans that end at
    /// the next change or at `duration_ms`.
    pub fn from_changes(changes: &[(u64, Option<String>)], duration_ms: u64) -> Vec<Self> {
        let mut sorted = changes.to_vec();
        sorted.sort_by_key(|(t, _)| *t);
        let mut spans: Vec<Self> = Vec::new();
        let mut open: Option<(u64, String)> = None;
        for (t, name) in sorted {
            let t = t.min(duration_ms);
            let name = name.filter(|n| !n.trim().is_empty());
            if open.as_ref().map(|(_, n)| n) == name.as_ref() {
                continue;
            }
            if let Some((t0, name)) = open.take()
                && t > t0
            {
                spans.push(Self { t0, t1: t, name });
            }
            open = name.map(|n| (t, n));
        }
        if let Some((t0, name)) = open
            && (duration_ms > t0 || spans.is_empty())
        {
            spans.push(Self {
                t0,
                t1: duration_ms.max(t0),
                name,
            });
        }
        spans
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextChange {
    pub t: u64,
    pub key: String,
    /// `None` when the key was cleared.
    #[serde(default)]
    pub value: Option<String>,
}

/// The phone behind an `"iphone"` bundle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    /// `"mirror"` for a cabled capture through Scrawl, `"scrawlkit"` for an in-app SDK recording.
    pub capture: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Native video size in pixels.
    pub width: u32,
    pub height: u32,
    /// Screen size in points and its scale, when the recording says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    /// The app's marketing version (`CFBundleShortVersionString`); `app_version` is the build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_short_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInfo {
    pub mode: CaptureMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u32>,
    pub display_id: u32,
    pub frame: TargetFrame,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    Display,
    Window,
    Region,
    /// A phone's own screen; normalized coordinates are phone-screen coordinates.
    Device,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

impl TargetFrame {
    /// Logical size in points (`width` and `height` on macOS/Linux; `width / scale` and
    /// `height / scale` on Windows, where frames are stored in physical pixels).
    pub fn logical_size(self) -> (f64, f64) {
        #[cfg(target_os = "windows")]
        {
            let scale = if self.scale.is_finite() && self.scale > 0.0 {
                self.scale
            } else {
                1.0
            };
            (
                (self.width / scale).max(1.0),
                (self.height / scale).max(1.0),
            )
        }
        #[cfg(not(target_os = "windows"))]
        {
            (self.width.max(1.0), self.height.max(1.0))
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptData {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTiming>,
    /// Word times were spread over detected speech rather than measured by the recognizer,
    /// so they can't place a spoken cue precisely.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
    /// Why there is no transcript although there was audio (no speech model yet, say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<MissingTranscript>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingTranscript {
    /// One plain sentence for the summary.
    pub reason: String,
    /// Scrawl transcribes the bundle again once the speech model is installed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub t0: u64,
    pub t1: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordTiming {
    pub t0: u64,
    pub t1: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stroke {
    pub t0: u64,
    pub t1: u64,
    pub fw: u32,
    pub fh: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub laser: bool,
    /// Flat triples `[x, y, dt_ms, ...]` where `x, y` are in `0..=SCALE` and `dt_ms` is ms since `t0`.
    pub pts: Vec<i32>,
}

impl Stroke {
    /// Moves the stroke `ms` earlier onto a clock that started at `ms`, shifting point `dt_ms`
    /// by any clipped prefix and dropping points before `ms`. Returns `false` if the stroke
    /// ended before `ms` or has no remaining points.
    pub fn rebase(&mut self, ms: u64) -> bool {
        if self.t1 < ms {
            self.pts.clear();
            return false;
        }
        let lost = ms.saturating_sub(self.t0) as i64;
        self.t0 = self.t0.saturating_sub(ms);
        self.t1 = self.t1.saturating_sub(ms);
        if lost > 0 {
            let mut kept = Vec::with_capacity(self.pts.len());
            for chunk in self.pts.as_chunks::<3>().0 {
                let dt = i64::from(chunk[2]) - lost;
                if dt >= 0 {
                    kept.extend_from_slice(&[chunk[0], chunk[1], dt as i32]);
                }
            }
            self.pts = kept;
        }
        !self.pts.is_empty()
    }

    /// Returns normalized `(x, y)` points in `0.0..=1.0`.
    pub fn normalized_points(&self) -> Vec<[f32; 2]> {
        self.pts
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| [c[0] as f32 / SCALE as f32, c[1] as f32 / SCALE as f32])
            .collect()
    }

    /// Returns `(x, y, absolute_t_ms)` points.
    pub fn timed_points(&self) -> Vec<(f32, f32, u64)> {
        self.pts
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                (
                    c[0] as f32 / SCALE as f32,
                    c[1] as f32 / SCALE as f32,
                    self.t0.saturating_add(c[2].max(0) as u64),
                )
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Circle,
    Underline,
    Line,
    Arrow,
    Tap,
    Pin,
    Mark,
    /// A time-only "look here" marker (M in the mirror, or a ScrawlKit marker).
    Flag,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub id: String,
    pub strokes: Vec<usize>,
    pub t0: u64,
    pub t1: u64,
    /// Normalized bounding box `[x0, y0, x1, y1]` in `0.0..=1.0`.
    pub box_norm: [f32; 4],
    pub shape: Shape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InteractionEvent {
    Click {
        t: u64,
        x: f32,
        y: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    Drag {
        t: u64,
        t1: u64,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// `"touch"` for a finger on a phone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
        /// Intermediate positions, for drawing the trail.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        path: Vec<[f32; 2]>,
    },
    Scroll {
        t: u64,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Point {
        t: u64,
        x: f32,
        y: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Key {
        t: u64,
        shortcut: String,
    },
    AppChange {
        t: u64,
        app: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
    },
    /// Something the recorded app reported about itself (ScrawlKit `events[]`).
    AppEvent {
        t: u64,
        label: String,
    },
}

impl InteractionEvent {
    /// Moves the event `ms` earlier onto a clock that started at `ms`. Returns `false` if the
    /// event ended before `ms` and should be dropped.
    pub fn rebase(&mut self, ms: u64) -> bool {
        match self {
            Self::Drag { t, t1, .. } => {
                if *t1 < ms {
                    return false;
                }
                *t = t.saturating_sub(ms);
                *t1 -= ms;
                true
            }
            Self::Click { t, .. }
            | Self::Scroll { t, .. }
            | Self::Point { t, .. }
            | Self::Key { t, .. }
            | Self::AppChange { t, .. }
            | Self::AppEvent { t, .. } => {
                if *t < ms {
                    return false;
                }
                *t -= ms;
                true
            }
        }
    }

    pub fn timestamp_ms(&self) -> u64 {
        match self {
            Self::Click { t, .. }
            | Self::Drag { t, .. }
            | Self::Scroll { t, .. }
            | Self::Point { t, .. }
            | Self::Key { t, .. }
            | Self::AppChange { t, .. }
            | Self::AppEvent { t, .. } => *t,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyframeReason {
    Mark,
    Click,
    Laser,
    SceneChange,
    Speech,
    #[serde(alias = "start")]
    Initial,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
    pub index: usize,
    pub t: u64,
    pub reason: KeyframeReason,
    pub file: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[f32; 2]>,
}

/// Raw RGBA8 frame buffer in memory used for candidate selection and compositing.
///
/// Pixel storage is reference-counted so cloning a frame is zero-copy until a caller mutates
/// pixels through [`Self::rgba_mut`].
#[derive(Clone, Debug)]
pub struct RgbaFrame {
    pub t_ms: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub badge_top_right: bool,
    /// Normalized mark corners anchoring circled numbers, in summary order.
    pub mark_badges: Vec<[f32; 2]>,
}

impl RgbaFrame {
    pub fn new(t_ms: u64, width: u32, height: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
        Self {
            t_ms,
            width,
            height,
            rgba: Arc::new(rgba),
            badge_top_right: false,
            mark_badges: Vec::new(),
        }
    }

    /// Returns mutable access to the pixel buffer, copying on write if shared.
    pub fn rgba_mut(&mut self) -> &mut Vec<u8> {
        Arc::make_mut(&mut self.rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(t0: u64, t1: u64, name: &str) -> ScreenSpan {
        ScreenSpan {
            t0,
            t1,
            name: name.into(),
        }
    }

    #[test]
    fn rgba_frame_clone_shares_storage_and_copies_on_write() {
        let original = RgbaFrame::new(100, 2, 2, vec![10; 16]);
        let mut cloned = original.clone();
        assert!(Arc::ptr_eq(&original.rgba, &cloned.rgba));
        assert_eq!(Arc::strong_count(&original.rgba), 2);

        cloned.rgba_mut()[0] = 99;
        assert!(!Arc::ptr_eq(&original.rgba, &cloned.rgba));
        assert_eq!(Arc::strong_count(&original.rgba), 1);
        assert_eq!(Arc::strong_count(&cloned.rgba), 1);
        assert_eq!(original.rgba[0], 10);
        assert_eq!(cloned.rgba[0], 99);
    }

    #[test]
    fn clock_times_parse_and_absurd_minutes_do_not_overflow() {
        assert_eq!(parse_clock_ms("0:12"), Some(12_000));
        assert_eq!(parse_clock_ms("1:05"), Some(65_000));
        assert_eq!(parse_clock_ms("12.5"), Some(12_500));
        assert_eq!(parse_clock_ms("90s"), Some(90_000));
        assert_eq!(parse_clock_ms("250ms"), Some(250));
        assert_eq!(parse_clock_ms("-1"), None);
        assert_eq!(parse_clock_ms("soon"), None);
        // NaN, infinities, negatives, and values past the clock's range read
        // as no time in both branches.
        assert_eq!(parse_clock_ms("0:1e300"), None);
        assert_eq!(parse_clock_ms("1e300"), None);
        assert_eq!(parse_clock_ms("0:NaN"), None);
        assert_eq!(parse_clock_ms("inf"), None);
        assert_eq!(parse_clock_ms("0:-1"), None);
        // Minutes that would overflow the millisecond clock read as no time.
        assert_eq!(parse_clock_ms(&format!("{}:00", u64::MAX)), None);
        assert_eq!(parse_clock_ms("184467440737095516:00"), None);
        assert_eq!(
            parse_clock_ms("307445734561825:00"),
            Some(18_446_744_073_709_500_000),
            "a large time that still fits parses"
        );
    }

    #[test]
    fn lengths_read_as_clocks_at_an_hour() {
        assert_eq!(format_length(4_000), "0:04");
        assert_eq!(format_length(754_000), "12:34");
        assert_eq!(format_length(3_599_000), "59:59");
        assert_eq!(format_length(3_600_000), "1:00:00");
        assert_eq!(format_length(28_800_000), "8:00:00");
        assert_eq!(format_length(45_296_000), "12:34:56");
    }

    #[test]
    fn screen_spans_close_at_the_next_change_and_at_the_end() {
        let some = |s: &str| Some(s.to_owned());
        let changes = [
            (5_000, some("Settings")),
            (0, some("Home")),
            // Repeats and blank names don't open spans; `None` closes one.
            (6_000, some("Settings")),
            (8_000, None),
            (9_000, some("  ")),
            (10_000, some("Home")),
            (10_000, some("Detail")),
            (30_000, some("Late")),
        ];
        assert_eq!(
            ScreenSpan::from_changes(&changes, 20_000),
            vec![
                span(0, 5_000, "Home"),
                span(5_000, 8_000, "Settings"),
                span(10_000, 20_000, "Detail"),
            ]
        );
        assert!(ScreenSpan::from_changes(&[], 20_000).is_empty());
    }

    #[test]
    fn old_bundles_load_without_app_context_and_new_ones_round_trip() {
        let old = serde_json::json!({
            "version": 1, "id": "t", "createdAtMs": 0, "durationMs": 20_000,
            "target": {"mode": "device", "app": "OpenCode", "bundleId": "OpenCode", "displayId": 0,
                "frame": {"x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0, "scale": 1.0}},
            "transcript": {"source": "test", "text": "", "segments": []},
            "strokes": [], "marks": [], "events": [], "keyframes": [], "contactSheet": "c.png",
            "source": "iphone",
            "device": {"name": "iPhone", "capture": "scrawlkit", "width": 10, "height": 20,
                "app": "OpenCode", "appVersion": "354"}
        });
        let mut bundle: ScrawlBundle = serde_json::from_value(old).unwrap();
        assert!(bundle.context.is_empty() && bundle.screens.is_empty());
        assert_eq!(bundle.device.as_ref().unwrap().app_short_version, None);
        let json = serde_json::to_value(&bundle).unwrap();
        assert!(json.get("context").is_none() && json.get("screens").is_none());
        assert!(json.get("audioStoppedAtMs").is_none());

        bundle.screens = vec![span(0, 5_000, "Home"), span(5_000, 20_000, "Settings")];
        bundle.context.insert("server".into(), "studio".into());
        bundle.context_changes.push(ContextChange {
            t: 7_000,
            key: "server".into(),
            value: None,
        });
        assert_eq!(bundle.screen_at(0), Some("Home"));
        assert_eq!(bundle.screen_at(5_000), Some("Settings"));
        assert_eq!(bundle.screen_at(20_000), Some("Settings"));
        let json = serde_json::to_value(&bundle).unwrap();
        assert_eq!(json["screens"][1]["name"], "Settings");
        assert_eq!(json["contextChanges"][0]["value"], serde_json::Value::Null);
        let back: ScrawlBundle = serde_json::from_value(json).unwrap();
        assert_eq!(back, bundle);
    }

    #[test]
    fn stroke_and_event_rebase_shift_dt_and_drop_pre_offset_items() {
        let mut before = Stroke {
            t0: 100,
            t1: 400,
            fw: 100,
            fh: 100,
            on: None,
            pin: None,
            laser: false,
            pts: vec![10, 20, 0, 30, 40, 300],
        };
        assert!(!before.rebase(500));

        let mut spanning = Stroke {
            t0: 300,
            t1: 700,
            fw: 100,
            fh: 100,
            on: None,
            pin: None,
            laser: false,
            pts: vec![10, 20, 0, 20, 30, 150, 30, 40, 200, 50, 60, 400],
        };
        assert!(spanning.rebase(500));
        assert_eq!(spanning.t0, 0);
        assert_eq!(spanning.t1, 200);
        assert_eq!(spanning.pts, vec![30, 40, 0, 50, 60, 200]);

        let mut after = Stroke {
            t0: 800,
            t1: 1_000,
            fw: 100,
            fh: 100,
            on: None,
            pin: None,
            laser: false,
            pts: vec![10, 20, 0, 50, 60, 200],
        };
        assert!(after.rebase(500));
        assert_eq!(after.t0, 300);
        assert_eq!(after.t1, 500);
        assert_eq!(after.pts, vec![10, 20, 0, 50, 60, 200]);

        let mut early_click = InteractionEvent::Click {
            t: 450,
            x: 0.5,
            y: 0.5,
            button: None,
            label: None,
            role: None,
        };
        assert!(!early_click.rebase(500));

        let mut spanning_drag = InteractionEvent::Drag {
            t: 400,
            t1: 650,
            x0: 0.2,
            y0: 0.2,
            x1: 0.8,
            y1: 0.8,
            label: None,
            button: None,
            path: Vec::new(),
        };
        assert!(spanning_drag.rebase(500));
        assert_eq!(spanning_drag.timestamp_ms(), 0);
        if let InteractionEvent::Drag { t, t1, .. } = spanning_drag {
            assert_eq!((t, t1), (0, 150));
        }
    }
}

/// The on-screen windows at one moment, front to back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSnapshot {
    pub t: u64,
    pub windows: Vec<WindowEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowEntry {
    pub id: u32,
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    /// `false` for agent apps (menu-bar utilities, overlays such as Cua Driver's full-screen
    /// window) whose windows are rarely what a capture is about.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub regular: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// `[x, y, width, height]` in points from the capture's top-left corner. Windows that hang
    /// off the captured display keep their full size, so `x`/`y` can be negative.
    pub bounds: [i32; 4],
    /// `0` for normal windows, `20` for the Dock, `24` for the menu bar, up to `101` for a
    /// regular app's floating panels and pop-up menus.
    pub layer: i32,
    /// The frontmost app's frontmost normal window.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frontmost: bool,
}

/// `[t_ms, x, y]` with `x, y` normalized to the capture (`0.0..=1.0`), like clicks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CursorSample(pub u64, pub f32, pub f32);

fn yes() -> bool {
    true
}

/// How a keyframe was cropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CropKind {
    /// One window (plus any ink outside it).
    Window,
    /// Two or more windows.
    Windows,
    /// Around the activity inside a window too big to crop to.
    Focus,
    /// Around the activity, with no window to snap to.
    Activity,
    /// No activity: the previous crop, the frontmost window or the screen.
    Fallback,
    /// Not worth cropping.
    Full,
}
