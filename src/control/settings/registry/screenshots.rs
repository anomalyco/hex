//! Screenshot and screen recording settings keys, split from the main
//! registry to keep each source file under the code-shape cap.

use super::{Key, Kind, dev, key, optional};
use crate::app_settings::{HotkeySlot, ScreenshotFormat};

pub(in crate::control::settings) const SCREENSHOT_KEYS: &[Key] = &[
    key(
        "screenshots.hotkey",
        Kind::Shortcut(HotkeySlot::Screenshot),
        "Labs: opens the capture toolbar; control+option+command+1 by default in dev builds, \
         command+shift+4 in stable builds (macOS, with labs.screenshots)",
    ),
    optional(
        "screenshots.record_hotkey",
        Kind::Shortcut(HotkeySlot::ScreenshotRecord),
        "Labs: starts or stops a screen recording; control+option+command+7 by default in \
         macOS dev builds, command+shift+5 in stable macOS builds, and unbound by default on \
         Windows and Linux; none turns it off (with labs.screen_recording, independent of \
         Annotate and Screenshots)",
    ),
    Key {
        key: "screenshots.text_hotkey",
        kind: Kind::Shortcut(HotkeySlot::ScreenshotText),
        optional: true,
        read_only: None,
        dev_build: true,
        about: "Dev: copies on-screen text with OCR, control+option+command+3 by default; none turns it off (macOS, dev builds)",
    },
    Key {
        key: "screenshots.area_hotkey",
        kind: Kind::Shortcut(HotkeySlot::ScreenshotArea),
        optional: true,
        read_only: None,
        dev_build: true,
        about: "Dev: captures an area directly, without opening the capture toolbar; control+option+command+2 by default, none turns it off (macOS, dev builds)",
    },
    Key {
        key: "screenshots.window_hotkey",
        kind: Kind::Shortcut(HotkeySlot::ScreenshotWindow),
        optional: true,
        read_only: None,
        dev_build: true,
        about: "Dev: opens a highlighted window picker; control+option+command+4 by default, none turns it off (macOS, dev builds)",
    },
    Key {
        key: "screenshots.screen_hotkey",
        kind: Kind::Shortcut(HotkeySlot::ScreenshotScreen),
        optional: true,
        read_only: None,
        dev_build: true,
        about: "Dev: captures the display under the pointer at once; control+option+command+5 by default, none turns it off (macOS, dev builds)",
    },
    Key {
        key: "screenshots.history_hotkey",
        kind: Kind::Shortcut(HotkeySlot::ScreenshotHistory),
        optional: true,
        read_only: None,
        dev_build: true,
        about: "Dev: toggles the private screenshot history overlay; control+option+command+6 by default, none turns it off (macOS, dev builds)",
    },
    optional(
        "screenshots.folder",
        Kind::Path,
        "Labs: folder screenshots and screen recordings are saved to; none uses ~/Pictures/Hex \
         (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.scale_to_1x",
        Kind::Bool,
        "Labs: record a Retina display at its size in points, a quarter of the pixels; \
         off by default (macOS)",
    ),
    key(
        "screenshots.max_resolution",
        Kind::Choice(&["original", "1440p", "1080p", "720p"]),
        "Labs: the largest a screen recording is, by its long edge (2560, 1920, or 1280 \
         pixels); original (the default) keeps its size (macOS)",
    ),
    key(
        "screenshots.frame_rate",
        Kind::NumberChoice(&["30", "60"]),
        "Labs: a screen recording's frames a second; 60 by default (macOS)",
    ),
    key(
        "screenshots.quality",
        Kind::Choice(&["high", "medium", "low"]),
        "Labs: how much detail a screen recording keeps; high (the default) keeps small \
         text crisp (macOS)",
    ),
    key(
        "screenshots.record_codec",
        Kind::Choice(&["h264", "hevc"]),
        "Labs: what a screen recording is encoded as: h264 (the default) plays in every \
         browser and chat app, at up to 4K; hevc is smaller and keeps a 5K display's pixels \
         (macOS)",
    ),
    key(
        "screenshots.export_size",
        Kind::Choice(&["original", "1080p", "720p"]),
        "Labs: the size the screenshot editor exports a recording at; original (the \
         default) copies it as recorded (macOS)",
    ),
    optional(
        "screenshots.export_folder",
        Kind::Path,
        "Labs: the folder the screenshot editor's Save panel last saved to; none starts it in \
         screenshots.folder (macOS)",
    ),
    key(
        "screenshots.record_kind",
        Kind::Choice(&["area", "window", "screen"]),
        "Labs: what screen recording captures (area, window, or screen), as last chosen in \
         the recording toolbar or unified capture bar; area by default (macOS)",
    ),
    key(
        "screenshots.record_microphone",
        Kind::Text,
        "Labs: the microphone a screen recording keeps: none, default (the one dictation \
         uses, the default), or on macOS an input device's name (macOS, Windows, Linux)",
    ),
    key(
        "screenshots.record_system_audio",
        Kind::Bool,
        "Labs: a screen recording also keeps what the computer plays, through the Screen \
         Recording grant it already has; off by default (macOS)",
    ),
    dev(
        "screenshots.format",
        Kind::Choice(&[ScreenshotFormat::Png.id(), ScreenshotFormat::Jpeg.id()]),
        "Still image format: png (default) or jpeg at screenshots.jpeg_quality (macOS, dev builds)",
    ),
    dev(
        "screenshots.jpeg_quality",
        Kind::Integer { min: 1, max: 100 },
        "Dev: a JPEG screenshot's quality from 1 to 100; 90 by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.freeze_screen",
        Kind::Bool,
        "Freeze the display while choosing an area or full screen (macOS, dev builds)",
    ),
    dev(
        "screenshots.timer_seconds",
        Kind::NumberChoice(&["0", "2", "3", "5", "10"]),
        "Picker timer delay in seconds; 0 hides the button, default 2 (macOS, dev builds)",
    ),
    dev(
        "screenshots.window_wallpaper",
        Kind::Bool,
        "Show the desktop wallpaper behind a captured window (macOS, dev builds)",
    ),
    dev(
        "screenshots.window_padding",
        Kind::Integer { min: 0, max: 128 },
        "Padding around a captured window in points, from 0 to 128 (macOS, dev builds)",
    ),
    dev(
        "screenshots.window_shadow",
        Kind::Bool,
        "Add a shadow to window screenshots (macOS, dev builds)",
    ),
    dev(
        "screenshots.copy_only",
        Kind::Bool,
        "Copy screenshots without saving a file, card or history entry (macOS, dev builds)",
    ),
    dev(
        "screenshots.image_1x",
        Kind::Bool,
        "Save stills at one pixel per point instead of native resolution (macOS, dev builds)",
    ),
    dev(
        "screenshots.history_enabled",
        Kind::Bool,
        "Keep private screenshot originals and previews locally; off by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.history_days",
        Kind::NumberChoice(&["1", "3", "7", "30"]),
        "Days private screenshot history keeps captures: 1, 3, 7 (default), or 30 (macOS, dev builds)",
    ),
    dev(
        "screenshots.cursor_info",
        Kind::Bool,
        "Show pointer coordinates and selection dimensions while picking; off by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.hide_desktop_icons",
        Kind::Bool,
        "Exclude Finder desktop icons while capturing; off by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.toolbar_position",
        Kind::Choice(&["top", "bottom", "center", "none"]),
        "Where the selection toolbar rests: top (default), bottom, center, or none (macOS, dev builds)",
    ),
    dev(
        "screenshots.stack_corner",
        Kind::Choice(&["bottom_left", "bottom_right", "top_left", "top_right"]),
        "Corner of the quick-access stack: bottom_left (default), bottom_right, top_left, or top_right (macOS, dev builds)",
    ),
    dev(
        "screenshots.save_file",
        Kind::Bool,
        "Save a still screenshot as a file in screenshots.folder; on by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.copy_file",
        Kind::Bool,
        "Copy a still screenshot to the clipboard when captured; on by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.quick_access",
        Kind::Bool,
        "Show quick-access cards for still screenshots; on by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.auto_close",
        Kind::Bool,
        "Close a quick-access card by itself after it rests 30 seconds with the pointer off it and not open in the editor; on by default. Restore Last Capture brings it back (macOS, dev builds)",
    ),
    dev(
        "screenshots.destination",
        Kind::Choice(&["none", "markup", "pin"]),
        "Where a still screenshot opens automatically: none (default), markup, or pin (macOS, dev builds)",
    ),
    dev(
        "screenshots.record_save_file",
        Kind::Bool,
        "Save a recording as a movie file in screenshots.folder; on by default and required on \
         Windows and Linux (macOS, Windows, Linux, dev builds)",
    ),
    dev(
        "screenshots.record_quick_access",
        Kind::Bool,
        "Show quick-access cards for recordings; on by default (macOS, dev builds)",
    ),
    dev(
        "screenshots.record_copy_file",
        Kind::Bool,
        "Copy a recording's movie file when it finishes; off by default (macOS, Windows, Linux, \
         dev builds)",
    ),
    dev(
        "screenshots.record_open_editor",
        Kind::Bool,
        "Open a finished recording in the video editor; off by default (macOS, dev builds)",
    ),
];
