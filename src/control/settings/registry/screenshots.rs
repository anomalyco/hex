//! Screenshot and screen recording settings keys, split from the main
//! registry to keep each source file under the code-shape cap.

use super::{Key, Kind, key, optional};
use crate::app_settings::{HotkeySlot, RECORD_CAMERA_FRAME_CHOICES, ScreenshotFormat};

pub(in crate::control::settings) const SCREENSHOT_KEYS: &[Key] = &[
    key(
        "screenshots.hotkey",
        Kind::Shortcut(HotkeySlot::Screenshot),
        "Opens the capture toolbar; control+option+command+1 by default (macOS)",
    ),
    optional(
        "screenshots.record_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotRecord),
        "Starts or stops a screen recording; control+option+command+7 by default on macOS, \
         unbound by default on Windows and Linux; none turns it off (macOS, Windows, Linux)",
    ),
    optional(
        "screenshots.text_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotText),
        "Copies on-screen text with OCR, control+option+command+3 by default; none turns it off \
         (macOS)",
    ),
    optional(
        "screenshots.area_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotArea),
        "Captures an area directly, without opening the capture toolbar; control+option+command+2 \
         by default, none turns it off (macOS)",
    ),
    optional(
        "screenshots.window_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotWindow),
        "Opens a highlighted window picker; control+option+command+4 by default, none turns it \
         off (macOS)",
    ),
    optional(
        "screenshots.screen_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotScreen),
        "Captures the display under the pointer at once; control+option+command+5 by default, \
         none turns it off (macOS)",
    ),
    optional(
        "screenshots.history_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotHistory),
        "Toggles the private screenshot history overlay; control+option+command+6 by default, \
         none turns it off (macOS)",
    ),
    optional(
        "screenshots.folder",
        Kind::Path,
        "Folder screenshots and screen recordings are saved to; none uses ~/Pictures/Hex \
         (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.scale_to_1x",
        Kind::Bool,
        "Record a Retina display at its size in points, a quarter of the pixels; \
         off by default (macOS)",
    ),
    key(
        "screenshots.max_resolution",
        Kind::Choice(&["original", "1440p", "1080p", "720p"]),
        "The largest a screen recording is, by its long edge (2560, 1920, or 1280 \
         pixels); original (the default) keeps its size (macOS)",
    ),
    key(
        "screenshots.frame_rate",
        Kind::NumberChoice(&["30", "60"]),
        "A screen recording's frames a second; 60 by default (macOS)",
    ),
    key(
        "screenshots.quality",
        Kind::Choice(&["high", "medium", "low"]),
        "How much detail a screen recording keeps; high (the default) keeps small \
         text crisp (macOS)",
    ),
    key(
        "screenshots.record_codec",
        Kind::Choice(&["h264", "hevc"]),
        "What a screen recording is encoded as: h264 (the default) plays in every \
         browser and chat app, at up to 4K; hevc is smaller and keeps a 5K display's pixels \
         (macOS)",
    ),
    key(
        "screenshots.export_size",
        Kind::Choice(&["original", "1080p", "720p"]),
        "The size the screenshot editor exports a recording at; original (the \
         default) copies it as recorded (macOS)",
    ),
    optional(
        "screenshots.export_folder",
        Kind::Path,
        "The folder the screenshot editor's Save panel last saved to; none starts it in \
         screenshots.folder (macOS)",
    ),
    key(
        "screenshots.record_kind",
        Kind::Choice(&["area", "window", "screen"]),
        "What screen recording captures (area, window, or screen), as last chosen in \
         the recording toolbar or unified capture bar; area by default (macOS)",
    ),
    key(
        "screenshots.record_microphone",
        Kind::Text,
        "The microphone a screen recording keeps: none, default (the one dictation \
         uses, the default), or on macOS an input device's name (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.record_camera",
        Kind::Text,
        "The camera a screen recording uses: default (the system default camera, the \
         default), or a camera's stable ID; it remembers only the selection and never turns \
         the camera on (macOS)",
    ),
    key(
        "screenshots.record_camera_frame",
        Kind::Choice(RECORD_CAMERA_FRAME_CHOICES),
        "The camera overlay's frame shape on the Screenshots recording HUD: circle (the \
         default), square, or portrait (macOS)",
    ),
    key(
        "screenshots.record_system_audio",
        Kind::Bool,
        "A screen recording also keeps what the computer plays, through the Screen \
         Recording grant it already has; off by default (macOS)",
    ),
    key(
        "screenshots.show_clicks",
        Kind::Bool,
        "Show the Click highlights tile on the Screenshots recording HUD; on by \
         default, and only shows or hides the tile, never turns clicks on (macOS)",
    ),
    key(
        "screenshots.show_shortcuts",
        Kind::Bool,
        "Show the Keyboard shortcuts tile on the Screenshots recording HUD; on by \
         default, and only shows or hides the tile, never turns keystrokes on (macOS)",
    ),
    key(
        "screenshots.format",
        Kind::Choice(&[ScreenshotFormat::Png.id(), ScreenshotFormat::Jpeg.id()]),
        "Still image format: png (default) or jpeg at screenshots.jpeg_quality (macOS)",
    ),
    key(
        "screenshots.jpeg_quality",
        Kind::Integer { min: 1, max: 100 },
        "A JPEG screenshot's quality from 1 to 100; 90 by default (macOS)",
    ),
    key(
        "screenshots.freeze_screen",
        Kind::Bool,
        "Freeze the display while choosing an area or full screen (macOS)",
    ),
    key(
        "screenshots.timer_seconds",
        Kind::NumberChoice(&["0", "2", "3", "5", "10"]),
        "Picker timer delay in seconds; 0 hides the button, default 0 (macOS)",
    ),
    key(
        "screenshots.window_wallpaper",
        Kind::Bool,
        "Show the desktop wallpaper behind a captured window (macOS)",
    ),
    key(
        "screenshots.window_padding",
        Kind::Integer { min: 0, max: 128 },
        "Padding around a captured window in points, from 0 to 128 (macOS)",
    ),
    key(
        "screenshots.window_shadow",
        Kind::Bool,
        "Add a shadow to window screenshots (macOS)",
    ),
    key(
        "screenshots.copy_only",
        Kind::Bool,
        "Copy screenshots without saving a file, card or history entry (macOS)",
    ),
    key(
        "screenshots.image_1x",
        Kind::Bool,
        "Save stills at one pixel per point instead of native resolution (macOS)",
    ),
    key(
        "screenshots.history_enabled",
        Kind::Bool,
        "Keep private screenshot originals and previews locally; off by default (macOS)",
    ),
    key(
        "screenshots.history_days",
        Kind::NumberChoice(&["1", "3", "7", "30"]),
        "Days private screenshot history keeps captures: 1, 3, 7 (default), or 30 (macOS)",
    ),
    key(
        "screenshots.cursor_info",
        Kind::Bool,
        "Show pointer coordinates and selection dimensions while picking; off by default (macOS)",
    ),
    key(
        "screenshots.hide_desktop_icons",
        Kind::Bool,
        "Exclude Finder desktop icons while capturing; off by default (macOS)",
    ),
    key(
        "screenshots.toolbar_position",
        Kind::Choice(&["top", "bottom", "center", "none"]),
        "Where the selection toolbar rests: top (default), bottom, center, or none (macOS)",
    ),
    key(
        "screenshots.stack_corner",
        Kind::Choice(&["bottom_left", "bottom_right", "top_left", "top_right"]),
        "Corner of the quick-access stack: bottom_left (default), bottom_right, top_left, or top_right (macOS)",
    ),
    key(
        "screenshots.stack_order",
        Kind::Choice(&["newest_first", "oldest_first"]),
        "Which end of the quick-access stack the newest screenshot rests at: newest_first (default) or oldest_first (macOS)",
    ),
    key(
        "screenshots.save_file",
        Kind::Bool,
        "Save a still screenshot as a file in screenshots.folder; on by default (macOS)",
    ),
    key(
        "screenshots.copy_file",
        Kind::Bool,
        "Copy a still screenshot to the clipboard when captured; on by default (macOS)",
    ),
    key(
        "screenshots.quick_access",
        Kind::Bool,
        "Show quick-access cards for still screenshots; on by default (macOS)",
    ),
    key(
        "screenshots.auto_close",
        Kind::Bool,
        "Close a quick-access card by itself after it rests 30 seconds with the pointer off it and not open in the editor; on by default. Restore Last Capture brings it back (macOS)",
    ),
    key(
        "screenshots.copy_closes",
        Kind::Bool,
        "Close the screenshot editor and dismiss its quick-access card after copying an edited screenshot; on by default (macOS)",
    ),
    key(
        "screenshots.confirm_delete",
        Kind::Bool,
        "Ask before moving a quick-access screenshot card to Trash; off by default (macOS)",
    ),
    key(
        "screenshots.redaction_style",
        Kind::Choice(&["pixelate", "secure", "smooth", "black"]),
        "The redaction style last chosen in the screenshot editor, which the next screenshot \
         starts with while labs.remember_redaction is on; black by default (macOS)",
    ),
    key(
        "screenshots.redaction_strength",
        Kind::Integer { min: 1, max: 100 },
        "The redaction strength last chosen in the screenshot editor, from 1 to 100, which the \
         next screenshot starts with while labs.remember_redaction is on; 40 by default (macOS)",
    ),
    key(
        "screenshots.dismiss_hint_shown",
        Kind::Bool,
        "Remember that the one-time notice on first dismissing a saved quick-access card has shown; off by default (macOS)",
    ),
    key(
        "screenshots.intro_seen",
        Kind::Bool,
        "Whether the Capture intro screen has been dismissed; set after clicking Open Capture settings or taking a first capture (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.destination",
        Kind::Choice(&["none", "markup", "pin"]),
        "Where a still screenshot opens automatically: none (default), markup, or pin (macOS)",
    ),
    key(
        "screenshots.record_save_file",
        Kind::Bool,
        "Save a recording as a movie file in screenshots.folder; on by default and required on \
         Windows and Linux (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.record_quick_access",
        Kind::Bool,
        "Show quick-access cards for recordings; on by default (macOS)",
    ),
    key(
        "screenshots.record_copy_file",
        Kind::Bool,
        "Copy a recording's movie file when it finishes; off by default (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.record_open_editor",
        Kind::Bool,
        "Open a finished recording in the video editor; off by default (macOS)",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::{AppSettings, HotkeyKey};
    use crate::control::settings::{ShortcutRules, apply, get, unavailable};
    use serde_json::Value;

    const NEW_KEYS: [&str; 2] = ["screenshots.show_clicks", "screenshots.show_shortcuts"];
    const CAMERA_KEYS: [&str; 2] = [
        "screenshots.record_camera",
        "screenshots.record_camera_frame",
    ];

    fn rules() -> ShortcutRules {
        ShortcutRules {
            key_named: |name| Ok(HotkeyKey::named(name)),
            rule: |_, _, _| Ok(()),
        }
    }

    fn registered(name: &str) -> &'static Key {
        SCREENSHOT_KEYS
            .iter()
            .find(|key| key.key == name)
            .unwrap_or_else(|| panic!("`{name}` is not registered"))
    }

    #[test]
    fn recording_hud_visibility_settings_are_registered_with_expected_kinds_and_defaults() {
        let clicks = registered("screenshots.show_clicks");
        assert!(matches!(clicks.kind, Kind::Bool));
        assert!(!clicks.optional && !clicks.dev_build);
        assert!(clicks.about.contains("never turns clicks on"));
        assert!(clicks.about.contains("macOS"));

        let shortcuts = registered("screenshots.show_shortcuts");
        assert!(matches!(shortcuts.kind, Kind::Bool));
        assert!(!shortcuts.optional && !shortcuts.dev_build);
        assert!(shortcuts.about.contains("never turns keystrokes on"));
        assert!(shortcuts.about.contains("macOS"));

        let defaults = AppSettings::default();
        assert_eq!(
            get(&defaults, "screenshots.show_clicks").unwrap()[0].value,
            Value::Bool(true)
        );
        assert_eq!(
            get(&defaults, "screenshots.show_shortcuts").unwrap()[0].value,
            Value::Bool(true)
        );
    }

    #[test]
    fn recording_hud_visibility_settings_apply_round_trip() {
        let settings = AppSettings::default();
        let rules = rules();
        for (name, raw, expected) in [
            ("screenshots.show_clicks", "off", false),
            ("screenshots.show_clicks", "on", true),
            ("screenshots.show_shortcuts", "off", false),
            ("screenshots.show_shortcuts", "on", true),
        ] {
            let change = apply(&settings, name, raw, &rules).unwrap();
            assert_eq!(
                get(&change.settings, name).unwrap()[0].value,
                Value::Bool(expected),
                "{name} {raw}"
            );
        }
    }

    #[test]
    fn recording_hud_visibility_settings_are_macos_only() {
        for name in NEW_KEYS {
            assert_eq!(
                crate::labs::Feature::for_settings_key(name),
                Some(crate::labs::Feature::Capture),
                "{name}"
            );
            assert!(
                crate::labs::Feature::Capture
                    .extra_settings_keys()
                    .contains(&name),
                "{name}"
            );
            if cfg!(target_os = "macos") && cfg!(hex_capture) {
                assert!(unavailable(name).is_none(), "{name}");
            } else {
                let error = unavailable(name).expect(name);
                assert_eq!(error.code, "unsupported", "{name}");
            }
        }
    }

    #[test]
    fn camera_settings_are_registered_with_expected_kinds_and_defaults() {
        let camera = registered("screenshots.record_camera");
        assert!(matches!(camera.kind, Kind::Text));
        assert!(!camera.optional && !camera.dev_build);
        assert!(camera.about.contains("stable ID"));
        assert!(camera.about.contains("never turns the camera on"));
        assert!(camera.about.contains("macOS"));

        let frame = registered("screenshots.record_camera_frame");
        match frame.kind {
            Kind::Choice(choices) => assert_eq!(choices, RECORD_CAMERA_FRAME_CHOICES),
            _ => panic!("record_camera_frame must be a choice"),
        }
        assert!(!frame.optional && !frame.dev_build);
        assert!(frame.about.contains("circle"));
        assert!(frame.about.contains("macOS"));

        let defaults = AppSettings::default();
        assert_eq!(
            get(&defaults, "screenshots.record_camera").unwrap()[0].value,
            Value::String("default".into())
        );
        assert_eq!(
            get(&defaults, "screenshots.record_camera_frame").unwrap()[0].value,
            Value::String("circle".into())
        );
    }

    #[test]
    fn camera_settings_apply_round_trip_and_reject_unsafe_values() {
        let settings = AppSettings::default();
        let rules = rules();

        for (raw, expected) in [
            ("default", "default"),
            ("DEFAULT", "default"),
            (" camera-1 ", "camera-1"),
        ] {
            let change = apply(&settings, "screenshots.record_camera", raw, &rules).unwrap();
            assert_eq!(change.settings.screenshots.record_camera, expected);
            assert_eq!(
                get(&change.settings, "screenshots.record_camera").unwrap()[0].value,
                Value::String(expected.into())
            );
        }
        for raw in ["", "   ", "none", "on", "off", "true", "false", "camera\n1"] {
            let error = apply(&settings, "screenshots.record_camera", raw, &rules).unwrap_err();
            assert_eq!(error.code, "invalid-value", "{raw:?}");
        }
        let too_long = "c".repeat(crate::app_settings::MAX_RECORD_CAMERA_ID_LEN + 1);
        assert_eq!(
            apply(&settings, "screenshots.record_camera", &too_long, &rules)
                .unwrap_err()
                .code,
            "invalid-value"
        );

        for raw in ["circle", "square", "portrait", "SQUARE"] {
            let expected = raw.to_ascii_lowercase();
            let change = apply(&settings, "screenshots.record_camera_frame", raw, &rules).unwrap();
            assert_eq!(change.settings.screenshots.record_camera_frame, expected);
            assert_eq!(
                get(&change.settings, "screenshots.record_camera_frame").unwrap()[0].value,
                Value::String(expected)
            );
        }
        for raw in ["round", "none", "on"] {
            let error =
                apply(&settings, "screenshots.record_camera_frame", raw, &rules).unwrap_err();
            assert_eq!(error.code, "invalid-value", "{raw:?}");
        }
    }

    #[test]
    fn camera_settings_are_macos_only() {
        for name in CAMERA_KEYS {
            assert_eq!(
                crate::labs::Feature::for_settings_key(name),
                Some(crate::labs::Feature::Capture),
                "{name}"
            );
            assert!(
                crate::labs::Feature::Capture
                    .extra_settings_keys()
                    .contains(&name),
                "{name}"
            );
            if cfg!(target_os = "macos") && cfg!(hex_capture) {
                assert!(unavailable(name).is_none(), "{name}");
            } else {
                let error = unavailable(name).expect(name);
                assert_eq!(error.code, "unsupported", "{name}");
            }
        }
    }
}
