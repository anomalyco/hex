//! `hex screenshot annotate <file>`: a PNG or JPEG another app hands Hex
//! enters the screenshot path as if Hex had just taken it, so it gets a
//! history entry and opens in the editor, whose Copy, Save and Send then
//! work as on any shot.
//!
//! The file itself is only read: the editor gets the encoded bytes, never
//! the path, so saving there can't overwrite the original. Save to folder,
//! Copy and the quick-access card stay off whatever After capture says: the
//! image already exists, so filing a second copy, replacing the clipboard,
//! or flying a card in beside the editor would only get in the way.

use std::path::Path;

use crate::app_settings::{ScreenshotDestination, ScreenshotSettings};
use crate::rune_ui::screenshot_thumbnail::editor::export::decode_pixels;

use super::after_capture::{self, DeliveryAction, StillPlacement};

/// The largest file read: well past a 16K screenshot as an uncompressed PNG.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Opens the PNG or JPEG at `path` in the screenshot editor as a new shot.
/// Must run on a worker thread: delivery opens the editor on this thread.
pub(crate) fn annotate_file(path: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(crate::labs::screenshots(), "Labs › Screenshots is off");
    let bytes = read(path)?;
    let ([width, height], rgba, scale) = decode_pixels(&bytes).map_err(|error| {
        anyhow::anyhow!(
            "{} isn't a PNG or JPEG Hex can read: {error:#}",
            path.display()
        )
    })?;
    let image = capture_core::Image {
        width,
        height,
        rgba,
    };
    let settings = settings(crate::app_settings::screenshot_settings().for_still());
    let (display_id, screen) = super::display_under_pointer();
    let placement = StillPlacement {
        display_id,
        screen,
        capture: None,
    };
    let board = objc2_app_kit::NSPasteboard::generalPasteboard();
    let report = after_capture::deliver_still_to_board(
        &image,
        f64::from(scale),
        &settings,
        placement,
        &board,
        true,
    )?;
    anyhow::ensure!(
        report.succeeded(DeliveryAction::Markup),
        "the screenshot editor didn't open"
    );
    tracing::info!(target: "hex::screenshots", width, height,
        artifact = %report.artifact_id, history = report.succeeded(DeliveryAction::History),
        "screenshot imported for markup");
    Ok(())
}

fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| anyhow::anyhow!("couldn't read {}: {error}", path.display()))?;
    anyhow::ensure!(metadata.is_file(), "{} isn't a file", path.display());
    anyhow::ensure!(
        metadata.len() <= MAX_BYTES,
        "{} is larger than {} MB",
        path.display(),
        MAX_BYTES / (1024 * 1024)
    );
    std::fs::read(path)
        .map_err(|error| anyhow::anyhow!("couldn't read {}: {error}", path.display()))
}

/// After capture for an imported still: the editor always, history as the
/// person set it, and nothing that would file, copy, or show it again.
fn settings(mut settings: ScreenshotSettings) -> ScreenshotSettings {
    settings.copy_only = false;
    settings.save_file = false;
    settings.copy_file = false;
    settings.quick_access = false;
    settings.destination = ScreenshotDestination::Markup;
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenshots::after_capture::StillPlan;

    #[test]
    fn an_imported_still_opens_the_editor_and_keeps_history_as_set() {
        for history_enabled in [false, true] {
            let saved = ScreenshotSettings {
                copy_only: true,
                save_file: true,
                copy_file: true,
                quick_access: true,
                destination: ScreenshotDestination::Pin,
                history_enabled,
                ..Default::default()
            };
            let plan = StillPlan::from_settings(&settings(saved));
            assert!(!plan.legacy_copy_only);
            assert!(!plan.save && !plan.copy && !plan.quick_access);
            assert_eq!(plan.destination, after_capture::DestinationChoice::Markup);
            assert_eq!(plan.history, history_enabled);
        }
    }

    #[test]
    fn a_missing_or_oversized_file_is_refused_before_decoding() {
        let dir = std::env::temp_dir().join(format!("hex-annotate-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read(&dir.join("missing.png")).is_err());
        assert!(read(&dir).is_err());
        let big = dir.join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MAX_BYTES + 1).unwrap();
        assert!(read(&big).unwrap_err().to_string().contains("larger than"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
