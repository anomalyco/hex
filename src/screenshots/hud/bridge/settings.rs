//! Settings mapping for the production HUD bridge. Camera selection and frame
//! preferences persist through Screenshots' `record_camera` and
//! `record_camera_frame` keys; camera activation never persists.

use crate::app_settings::ScreenshotSettings;
use crate::rune_ui::capture_capsule::hud::contract::HudOption;

use super::super::settings::{HudSettings, normalize_camera_frame, normalize_camera_setting};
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
        camera: normalize_camera_setting(&settings.record_camera),
        camera_frame: normalize_camera_frame(&settings.record_camera_frame),
    }
}

pub(super) fn apply_preference(settings: &mut ScreenshotSettings, preference: &HudPreference) {
    match preference {
        HudPreference::RecordKind(kind) => settings.record_kind = *kind,
        HudPreference::ShowClicks(on) => settings.show_clicks = *on,
        HudPreference::ShowShortcuts(on) => settings.show_shortcuts = *on,
        HudPreference::Microphone(id) => settings.record_microphone = id.clone(),
        HudPreference::SystemAudio(on) => settings.record_system_audio = *on,
        HudPreference::Camera(id) => {
            settings.record_camera = normalize_camera_setting(id);
        }
        HudPreference::Video(option) => match option {
            HudOption::OneX(on) => settings.scale_to_1x = *on,
            HudOption::MaxResolution(size) => settings.max_resolution = *size,
            HudOption::Fps(fps) => settings.frame_rate = *fps,
            HudOption::Codec(codec) => settings.record_codec = *codec,
            HudOption::Quality(quality) => settings.quality = *quality,
            HudOption::CameraFrame(frame) => {
                settings.record_camera_frame =
                    crate::app_settings::normalize_record_camera_frame(frame.id());
            }
        },
    }
}

/// Persist one user choice immediately through the existing bounded
/// screenshot-choice saver (queue choice for `screenshot_settings`, then save
/// in order on its single worker).
pub(super) fn persist(preference: HudPreference) {
    crate::rune_ui::capture_capsule::toolbar::remember("recording HUD", move |settings| {
        apply_preference(settings, &preference);
    });
}
