//! Validation for screenshot and recording output choices shared by CLI
//! settings and the window: a capture cannot have every output disabled.

use super::{ControlError, invalid};
use crate::app_settings::{ScreenshotDestination, ScreenshotSettings};

/// Rejects a screenshot or recording configuration with no usable output.
pub(super) fn check(name: &str, settings: &ScreenshotSettings) -> Result<(), ControlError> {
    match name {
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
