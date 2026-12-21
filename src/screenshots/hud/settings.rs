//! Persisted Screenshots recording preferences as the HUD controller sees
//! them. The bridge maps `ScreenshotSettings` into [`HudSettings`] and
//! consumes [`HudPreference`] side effects to persist user choices.

use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_DEFAULT, HudCameraFrame, HudOptions, HudVisibility,
};

use super::state::HudCameraCatalog;

/// The record hotkey consumes repeated presses for this long after the
/// engine-acked start (the existing 450 ms accidental-repeat guard).
pub(crate) const STOP_DEBOUNCE_NS: u64 = 450_000_000;

/// Persisted HUD settings, with `show_clicks` and `show_shortcuts` defaulting
/// on. Per-take effects (`clicks`, `keys`, `draw`) and camera activation are
/// deliberately absent: they live only on the session snapshot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudSettings {
    pub(crate) show_clicks: bool,
    pub(crate) show_shortcuts: bool,
    pub(crate) target: RecordKind,
    pub(crate) options: HudOptions,
    pub(crate) microphone: String,
    pub(crate) system_audio: bool,
    pub(crate) camera: String,
    pub(crate) camera_frame: HudCameraFrame,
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
            camera: CAMERA_DEFAULT.to_owned(),
            camera_frame: HudCameraFrame::Circle,
        }
    }
}

impl HudSettings {
    /// Canonicalize textual choices without touching per-take state.
    pub(crate) fn normalized(mut self) -> Self {
        self.microphone = normalize_microphone_setting(&self.microphone);
        self.camera = normalize_camera_setting(&self.camera);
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

/// Normalize `record_camera` with the settings owner's canonical rules: empty,
/// `none`, and malformed values fall back to the default camera (turning the
/// camera off is session activation, not a forgotten selection).
pub(crate) fn normalize_camera_setting(value: &str) -> String {
    crate::app_settings::normalize_record_camera(value)
}

/// Normalize `record_camera_frame` to one of Circle/Square/Portrait, falling
/// back to Circle for an unknown saved value.
pub(crate) fn normalize_camera_frame(value: &str) -> HudCameraFrame {
    let normalized = crate::app_settings::normalize_record_camera_frame(value);
    HudCameraFrame::ALL
        .into_iter()
        .find(|frame| frame.id() == normalized)
        .unwrap_or_default()
}

/// Keep a remembered stable camera ID when the authorized catalog still lists
/// it (or when only the default choice is selected). An authorized listing
/// that no longer contains the saved ID falls back to the default camera
/// instead of showing a stale selection.
pub(crate) fn resolve_camera_choice(value: &str, catalog: &HudCameraCatalog) -> String {
    let value = normalize_camera_setting(value);
    if value == CAMERA_DEFAULT {
        return CAMERA_DEFAULT.to_owned();
    }
    if catalog.authorized && !catalog.cameras.iter().any(|id| id == &value) {
        return CAMERA_DEFAULT.to_owned();
    }
    value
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
