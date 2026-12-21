//! Validation for screenshot and recording output choices shared by CLI
//! settings and the window: a capture cannot have every output disabled.

use super::{ControlError, invalid};
use crate::app_settings::{
    RECORD_CAMERA_FRAME_CHOICES, ScreenshotDestination, ScreenshotSettings, canonical_record_camera,
};
#[cfg(not(target_os = "macos"))]
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};

/// Rejects a screenshot or recording configuration with no usable output, a
/// microphone or camera choice the recorder cannot use, or turning Save off
/// where the portable recorder requires it.
pub(super) fn check(name: &str, settings: &ScreenshotSettings) -> Result<(), ControlError> {
    #[cfg(not(target_os = "macos"))]
    if name == "screenshots.record_save_file" && !settings.record_save_file {
        return Err(invalid(
            name,
            "this OS's recorder needs Save file on: the movie is saved to \
             screenshots.folder before Copy file can use it",
        ));
    }
    match name {
        "screenshots.record_camera" => {
            if canonical_record_camera(&settings.record_camera).is_none() {
                return Err(invalid(
                    name,
                    "expected `default` or a camera's stable ID (at most 256 bytes, no \
                     control characters); camera on/off is chosen per recording",
                ));
            }
        }
        "screenshots.record_camera_frame" => {
            if !RECORD_CAMERA_FRAME_CHOICES.contains(&settings.record_camera_frame.as_str()) {
                return Err(invalid(name, "expected circle, square, or portrait"));
            }
        }
        "screenshots.record_microphone" => {
            #[cfg(not(target_os = "macos"))]
            {
                let microphone = settings.record_microphone.trim();
                if !microphone.is_empty()
                    && !microphone.eq_ignore_ascii_case(RECORD_MICROPHONE_NONE)
                    && !microphone.eq_ignore_ascii_case(RECORD_MICROPHONE_DEFAULT)
                {
                    return Err(invalid(
                        name,
                        "this OS records the dictation microphone or none; choosing an input \
                         device by name is only offered on macOS",
                    ));
                }
            }
        }
        "screenshots.save_file"
        | "screenshots.copy_file"
        | "screenshots.quick_access"
        | "screenshots.destination"
        | "screenshots.copy_only" => {
            let still_ok = settings.copy_only
                || settings.save_file
                || settings.copy_file
                || settings.quick_access
                || settings.destination != ScreenshotDestination::None;
            if !still_ok {
                return Err(invalid(
                    name,
                    "a screenshot needs at least one output: Save file, Copy file, \
                     Show quick access, or an automatic destination",
                ));
            }
        }
        "screenshots.record_save_file"
        | "screenshots.record_quick_access"
        | "screenshots.record_copy_file"
        | "screenshots.record_open_editor" => {
            let recording_ok = settings.record_save_file
                || settings.record_quick_access
                || settings.record_copy_file
                || settings.record_open_editor;
            if !recording_ok {
                return Err(invalid(
                    name,
                    "a recording needs at least one output: Save file, Copy file, \
                     Show quick access, or Open video editor",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}
