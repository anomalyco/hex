//! Persisted Screenshots recording preferences as the HUD controller sees
//! them. The bridge maps `ScreenshotSettings` into [`HudSettings`] and
//! consumes [`HudPreference`] side effects to persist user choices.
//!
//! Camera is deferred: no camera preference or frame is read, written, or
//! represented here. The controller keeps camera disabled always.

use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::rune_ui::capture_capsule::hud::contract::{HudOptions, HudVisibility};

/// The record hotkey consumes repeated presses for this long after the
/// engine-acked start (the existing 450 ms accidental-repeat guard).
pub(crate) const STOP_DEBOUNCE_NS: u64 = 450_000_000;

/// Persisted HUD settings, with `show_clicks` and `show_shortcuts` defaulting
/// on. Per-take effects (`clicks`, `keys`, `draw`) are deliberately absent:
/// they live only on [`crate::rune_ui::capture_capsule::hud::contract::HudSnapshot`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudSettings {
    pub(crate) show_clicks: bool,
    pub(crate) show_shortcuts: bool,
    pub(crate) target: RecordKind,
    pub(crate) options: HudOptions,
    pub(crate) microphone: String,
    pub(crate) system_audio: bool,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            show_clicks: true,
            show_shortcuts: true,
            target: RecordKind::Area,
            options: HudOptions::default(),
            microphone: RECORD_MICROPHONE_DEFAULT.to_owned(),
            system_audio: false,
        }
    }
}

impl HudSettings {
    /// Canonicalize the textual microphone choice without touching any
    /// per-take state.
    pub(crate) fn normalized(mut self) -> Self {
        self.microphone = normalize_microphone_setting(&self.microphone);
        self
    }

    pub(crate) fn visibility(&self) -> HudVisibility {
        HudVisibility {
            show_clicks: self.show_clicks,
            show_shortcuts: self.show_shortcuts,
        }
    }
}

/// Normalize `record_microphone`: empty or case-insensitive `none` is off;
/// `default` is the system default; every other non-empty value is a device
/// name, trimmed.
pub(crate) fn normalize_microphone_setting(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case(RECORD_MICROPHONE_NONE) {
        RECORD_MICROPHONE_NONE.to_owned()
    } else if value.eq_ignore_ascii_case(RECORD_MICROPHONE_DEFAULT) {
        RECORD_MICROPHONE_DEFAULT.to_owned()
    } else {
        value.to_owned()
    }
}

/// Trim, drop empty, and de-duplicate device names while preserving their
/// real order.
pub(crate) fn normalize_names(names: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        let trimmed = name.trim();
        if trimmed.is_empty() || out.iter().any(|existing| existing == trimmed) {
            continue;
        }
        out.push(trimmed.to_owned());
    }
    out
}
