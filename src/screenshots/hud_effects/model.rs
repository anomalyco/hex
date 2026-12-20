//! Sanitized effect data and bounds for HUD recording.
//!
//! Stored events reuse the `scrawl_capture::hud_fx` contract types
//! (`ClickEvent`, `KeyEvent`, `StrokeEvent`, `Effects`, `Timeline`), so
//! conversion is lossless and keys can never carry free-form text. Events use
//! host Mach nanoseconds; positions are selection-local points clipped to the
//! target; `ttl_ms == 0` is persistent Draw ink and `900` is timed Shift ink.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

use scrawl_capture::hud_fx::{CameraTrack, Effects as HudFxEffects, Theme, Timeline, TimelineSpec};
pub(crate) use scrawl_capture::hud_fx::{ClickEvent, KeyEvent, StrokeEvent};
use serde::{Deserialize, Serialize};

use super::geometry::SelectionRect;

/// Version of the internal sanitized effects data (`Timeline` has its own
/// `TIMELINE_VERSION`).
pub(crate) const EFFECTS_SCHEMA_VERSION: u32 = 1;

/// Click pulse lifetime in live display and CSS motion (500 ms visual pulse,
/// removed at 520 ms).
pub(crate) const CLICK_PULSE_MS: u64 = 520;
/// Shortcut label lifetime.
pub(crate) const KEY_LABEL_MS: u64 = 900;
/// Timed Shift-ink lifetime; persistent Draw uses `ttl_ms = 0`.
pub(crate) const SHIFT_INK_TTL_MS: u64 = 900;
/// Ink stroke width in points (compositor draws it in the danger/red token).
pub(crate) const INK_WIDTH_PT: f32 = 3.0;

/// Bounded recording and queue caps. Reaching a cap increments the matching
/// `dropped` counter; it never grows the queue or stored data without bound.
pub(crate) const MAX_CLICKS: usize = 2_048;
pub(crate) const MAX_KEYS: usize = 2_048;
pub(crate) const MAX_STROKES: usize = 512;
pub(crate) const MAX_POINTS_PER_STROKE: usize = 1_024;
pub(crate) const MAX_TOTAL_STROKE_POINTS: usize = 32_768;
pub(crate) const QUEUE_CAPACITY: usize = 256;

/// Pointer sampling threshold and smallest valid ink stroke, in points.
pub(crate) const MIN_POINT_STEP_PT: f64 = 1.5;
pub(crate) const MIN_STROKE_SPAN_PT: f64 = 2.0;

/// Events older than this relative to the worker's receive time, or further
/// in the future than the tolerance, are treated as stale and dropped.
pub(crate) const MAX_EVENT_AGE_NS: u64 = 5_000_000_000;
pub(crate) const FUTURE_TOLERANCE_NS: u64 = 250_000_000;

/// Which effect layers are enabled or were captured for a take.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct EffectMask {
    pub(crate) clicks: bool,
    pub(crate) keys: bool,
    pub(crate) drawing: bool,
}

impl EffectMask {
    #[cfg(test)]
    pub(crate) const NONE: Self = Self {
        clicks: false,
        keys: false,
        drawing: false,
    };

    pub(crate) fn merge(&mut self, other: Self) {
        self.clicks |= other.clicks;
        self.keys |= other.keys;
        self.drawing |= other.drawing;
    }
}

/// Explicit overflow counts. Privacy rejections (typing, repeats, secure
/// input, unknown context) are never counted or logged.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct DroppedCounts {
    pub(crate) clicks: u64,
    pub(crate) keys: u64,
    pub(crate) strokes: u64,
    pub(crate) points: u64,
    /// Events dropped because the bounded tap-to-worker queue was full.
    pub(crate) queue: u64,
}

impl DroppedCounts {
    pub(crate) fn add_queue(&mut self, dropped: u64) {
        self.queue = self.queue.saturating_add(dropped);
    }
}

/// Sanitized effect data for one take. Events use the `scrawl_capture::hud_fx`
/// contract types; the surrounding metadata carries only target bounds, layer
/// gates, and overflow counts, never typed text, Unicode from events, key
/// codes, event logs, window titles, or source paths.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct EffectsData {
    pub(crate) version: u32,
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) start_host_ns: u64,
    pub(crate) stop_host_ns: u64,
    pub(crate) target: SelectionRect,
    /// Layers enabled at any point during the take.
    pub(crate) enabled: EffectMask,
    /// Layers actually captured: clicks/keys enabled during the take, drawing
    /// with at least one stroke or the live Draw mode used.
    pub(crate) captured: EffectMask,
    pub(crate) dropped: DroppedCounts,
    pub(crate) clicks: Vec<ClickEvent>,
    pub(crate) keys: Vec<KeyEvent>,
    pub(crate) strokes: Vec<StrokeEvent>,
}

impl EffectsData {
    /// The sanitized event payload for the compositor.
    pub(crate) fn hud_fx_effects(&self) -> HudFxEffects {
        HudFxEffects {
            clicks: self.clicks.clone(),
            keys: self.keys.clone(),
            strokes: self.strokes.clone(),
        }
    }

    /// Builds the self-contained timeline for `effects.json`. Host wiring
    /// supplies the clean movie's host-clock origin, recording spec, resolved
    /// theme tokens, and camera timing (camera is assembled by host wiring).
    pub(crate) fn hud_fx_timeline(
        &self,
        clean_start_ns: u64,
        spec: TimelineSpec,
        theme: Theme,
        camera: Option<CameraTrack>,
    ) -> Timeline {
        Timeline {
            version: scrawl_capture::hud_fx::TIMELINE_VERSION,
            clean_start_ns,
            spec,
            theme,
            camera,
            effects: self.hud_fx_effects(),
        }
    }

    #[cfg(test)]
    pub(crate) fn to_json_vec(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }

    fn write_private_json(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    /// Writes the complete `Timeline` as `effects.json`, owner-only (0600).
    pub(crate) fn write_hud_fx_timeline(
        &self,
        path: &Path,
        clean_start_ns: u64,
        spec: TimelineSpec,
        theme: Theme,
        camera: Option<CameraTrack>,
    ) -> io::Result<()> {
        let timeline = self.hud_fx_timeline(clean_start_ns, spec, theme, camera);
        timeline
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        let bytes = serde_json::to_vec(&timeline)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        Self::write_private_json(path, &bytes)
    }
}

/// Live display thumbnail of active effects; Rune's overlay draws the pointer
/// and uses these lifetimes/positions for pulses, labels, and ink. Labels for
/// live keys are `event.shortcut.label()`; `ttl_ms == 0` strokes persist.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LiveEffects {
    pub(crate) clicks: Vec<ClickEvent>,
    pub(crate) keys: Vec<KeyEvent>,
    pub(crate) strokes: Vec<LiveStroke>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveStroke {
    pub(crate) host_ns: u64,
    pub(crate) ttl_ms: u64,
    pub(crate) points: Vec<[f64; 2]>,
    pub(crate) active: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EffectsError {
    InvalidTarget,
    AlreadyActive,
    WorkerUnavailable,
}
