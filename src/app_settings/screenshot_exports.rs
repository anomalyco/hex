//! Screenshots settings re-exported from the app settings namespace.

#[allow(unused_imports)]
#[cfg(test)]
pub use super::screenshots::SCREENSHOT_HISTORY_DAYS;
#[allow(unused_imports)]
pub use super::screenshots::{
    DEFAULT_REDACTION_STRENGTH, ExportSize, MAX_RECORD_CAMERA_ID_LEN, MaxResolution,
    RECORD_CAMERA_FRAME_CHOICES, RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind,
    RecordingCodec, RecordingQuality, SCREENSHOT_FRAME_RATES, SCREENSHOT_TIMER_SECONDS,
    ScreenshotCorner, ScreenshotDestination, ScreenshotFormat, ScreenshotRedaction,
    ScreenshotSettings, ScreenshotStackOrder, ScreenshotToolbar, canonical_record_camera,
    mark_capture_intro_seen, normalize_record_camera, normalize_record_camera_frame,
    screen_recording_on, screenshot_annotate_hotkey, screenshot_area_hotkey,
    screenshot_history_hotkey, screenshot_hotkey, screenshot_record_hotkey,
    screenshot_screen_hotkey, screenshot_settings, screenshot_text_hotkey,
    screenshot_text_hotkey_label, screenshot_window_hotkey, try_claim_capture_intro_seen,
};
#[cfg(target_os = "macos")]
pub use super::screenshots::{
    pending_screenshot_choices, queue_screenshot_choice, settle_screenshot_choices,
};
