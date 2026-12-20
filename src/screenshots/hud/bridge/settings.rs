//! Settings mapping for the production HUD bridge. Camera preferences and
//! camera-frame choices are deferred and deliberately absent: the bridge
//! never reads or writes them.

use crate::app_settings::ScreenshotSettings;
use crate::rune_ui::capture_capsule::hud::contract::HudOption;

use super::super::settings::HudSettings;
use super::super::state::HudPreference;

pub(super) fn hud_settings_from_settings(settings: &ScreenshotSettings) -> HudSettings {
    HudSettings {
        show_clicks: settings.show_clicks,
        show_shortcuts: settings.show_shortcuts,
        target: settings.record_kind,
        options: crate::rune_ui::capture_capsule::hud::contract::HudOptions::from_settings(
            settings,
        ),
        microphone: settings.record_microphone.clone(),
        system_audio: settings.record_system_audio,
    }
}

pub(super) fn apply_preference(settings: &mut ScreenshotSettings, preference: &HudPreference) {
    match preference {
        HudPreference::RecordKind(kind) => settings.record_kind = *kind,
        HudPreference::ShowClicks(on) => settings.show_clicks = *on,
        HudPreference::ShowShortcuts(on) => settings.show_shortcuts = *on,
        HudPreference::Microphone(id) => settings.record_microphone = id.clone(),
        HudPreference::SystemAudio(on) => settings.record_system_audio = *on,
        HudPreference::Video(option) => match option {
            HudOption::OneX(on) => settings.scale_to_1x = *on,
            HudOption::MaxResolution(size) => settings.max_resolution = *size,
            HudOption::Fps(fps) => settings.frame_rate = *fps,
            HudOption::Codec(codec) => settings.record_codec = *codec,
            HudOption::Quality(quality) => settings.quality = *quality,
            // Camera is deferred: never persist a camera frame preference.
            HudOption::CameraFrame(_) => {}
        },
    }
}

/// Persist one user choice immediately through the existing bounded
/// screenshot-choice saver (queue choice for `screenshot_settings`, then save
/// in order on its single worker).
pub(super) fn persist(preference: HudPreference) {
    if matches!(&preference, HudPreference::Video(HudOption::CameraFrame(_))) {
        return;
    }
    crate::rune_ui::capture_capsule::toolbar::remember("recording HUD", move |settings| {
        apply_preference(settings, &preference);
    });
}
