//! Global, configurable shortcuts: the named shortcut slots, Labs › More
//! dictation shortcuts, Caps Lock dictation, and the screenshot and
//! screen-recording bindings. Fixed local keys live in `contextual`.

use super::super::shortcut_mode::Trigger;
use super::{Entry, Ui};
use crate::app_settings::{HotkeyBinding, MAX_EXTRA_DICTATION_SHORTCUTS};
use crate::desktop::host::DesktopShortcuts;
use crate::labs::Feature;
#[cfg(hex_capture)]
use crate::policy::{Lock, Policy};
use crate::rune_ui::platform::Os;

const DICTATION: &str = "Dictation";
const PASTE: &str = "Paste and recover text";
const ANNOTATE: &str = "Annotate";
const MEETINGS: &str = "Meetings";
const SCREENSHOTS: &str = "Screenshots";
const SCREEN_RECORDING: &str = "Screen recording";

/// Stable ids and labels for the four dynamic extra-dictation rows.
const EXTRA_IDS: [&str; MAX_EXTRA_DICTATION_SHORTCUTS] = [
    "shortcuts-extra-dictation-1",
    "shortcuts-extra-dictation-2",
    "shortcuts-extra-dictation-3",
    "shortcuts-extra-dictation-4",
];
const EXTRA_ACTIONS: [&str; MAX_EXTRA_DICTATION_SHORTCUTS] = [
    "Extra shortcut 1",
    "Extra shortcut 2",
    "Extra shortcut 3",
    "Extra shortcut 4",
];

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    // Without a shortcuts portal, Hex registers no global keys at all: the
    // desktop runs its `hex` commands. Local keys still work.
    if !ui.records_shortcuts() {
        return;
    }
    let settings = &ui.settings;

    // Dictation
    let dictation_keys = keys_for(ui, Some("Dictation"), Some(&settings.dictation_hotkey));
    match Trigger::of(settings) {
        Trigger::HoldOrDoubleTap => {
            rows.push(Entry::new(
                "shortcuts-dictate-hold",
                DICTATION,
                "Dictate",
                "Hold",
                dictation_keys.clone(),
                "hold to dictate release to finish",
            ));
            rows.push(Entry::new(
                "shortcuts-dictate-hands-free-double-tap",
                DICTATION,
                "Dictate hands-free",
                "Double-tap",
                dictation_keys,
                "toggle",
            ));
        }
        Trigger::Hold => rows.push(Entry::new(
            "shortcuts-dictate-hold",
            DICTATION,
            "Dictate",
            "Hold",
            dictation_keys,
            "hold to dictate release to finish",
        )),
        Trigger::Tap => {
            // Labs › Tap or hold adds push-to-talk to Toggle mode on Mac and
            // Linux.
            if enabled(ui, Feature::TapOrHold) {
                rows.push(Entry::new(
                    "shortcuts-dictate-hold",
                    DICTATION,
                    "Dictate",
                    "Hold",
                    dictation_keys.clone(),
                    "hold to dictate release to finish",
                ));
            }
            rows.push(Entry::new(
                "shortcuts-dictate-hands-free-tap",
                DICTATION,
                "Dictate hands-free",
                "Tap",
                dictation_keys,
                "toggle",
            ));
        }
        Trigger::DoubleTap => rows.push(Entry::new(
            "shortcuts-dictate-hands-free-double-tap",
            DICTATION,
            "Dictate hands-free",
            "Double-tap",
            dictation_keys,
            "toggle",
        )),
    }

    if enabled(ui, Feature::CapsLockDictation) {
        rows.push(Entry::new(
            "shortcuts-caps-lock-dictation",
            DICTATION,
            "Start or stop dictation",
            "",
            vec!["Caps Lock".to_owned()],
            "caps lock toggle",
        ));
    }

    if let Some(keys) = cancel_keys(ui) {
        rows.push(Entry::new(
            "shortcuts-cancel-dictation",
            DICTATION,
            "Cancel dictation",
            "",
            keys,
            "discard abort",
        ));
    }

    rows.push(Entry::new(
        "shortcuts-dictate-without-processing",
        DICTATION,
        "Dictate without processing",
        "",
        keys_for(
            ui,
            Some("Dictate without processing"),
            settings.raw_dictation_hotkey.as_ref(),
        ),
        "raw verbatim",
    ));

    if enabled(ui, Feature::ModelSwitchShortcut) && settings.model_switch_other.is_some() {
        rows.push(Entry::new(
            "shortcuts-switch-speech-models",
            DICTATION,
            "Switch speech models",
            "",
            keys_for(
                ui,
                Some("Model switch shortcut"),
                settings.model_switch_hotkey.as_ref(),
            ),
            "model switch",
        ));
    }

    if enabled(ui, Feature::SecondDictationShortcut) {
        rows.push(Entry::new(
            "shortcuts-second-dictation",
            DICTATION,
            "Second dictation shortcut",
            "",
            keys_for(
                ui,
                Some("Second dictation shortcut"),
                settings.second_dictation_hotkey.as_ref(),
            ),
            "second shortcut dictate",
        ));
    }

    if enabled(ui, Feature::MoreDictationShortcuts) {
        for index in 0..settings
            .extra_dictation_hotkeys
            .len()
            .min(MAX_EXTRA_DICTATION_SHORTCUTS)
        {
            let binding = settings.extra_dictation_hotkeys[index].binding.as_ref();
            rows.push(Entry::new(
                EXTRA_IDS[index],
                DICTATION,
                EXTRA_ACTIONS[index],
                mode_gesture(settings.extra_dictation_mode(index)),
                keys_for(ui, None, binding),
                "extra dictation shortcut",
            ));
        }
    }

    if enabled(ui, Feature::TerminalPasteShortcut) {
        rows.push(Entry::new(
            "shortcuts-terminal-paste",
            DICTATION,
            "Terminal paste shortcut",
            "",
            keys_for(
                ui,
                Some("Terminal paste shortcut"),
                settings.terminal_paste_hotkey.as_ref(),
            ),
            "terminal dictation ctrl shift v",
        ));
    }

    if enabled(ui, Feature::TypedText) {
        rows.push(Entry::new(
            "shortcuts-transform-typed-text",
            DICTATION,
            "Transform typed text",
            "",
            keys_for(
                ui,
                Some("Transform typed text"),
                settings.typed_text_hotkey.as_ref(),
            ),
            "typed text rewrite selection",
        ));
    }

    if enabled(ui, Feature::Translate) {
        rows.push(Entry::new(
            "shortcuts-translate",
            DICTATION,
            "Translate",
            "Hold",
            settings
                .translate_hotkey
                .as_ref()
                .map(HotkeyBinding::keycaps)
                .unwrap_or_default(),
            "translation translate dictation",
        ));
    }

    // Paste and recover text
    let paste_keys = keys_for(
        ui,
        Some("Paste last dictation"),
        settings.paste_last_hotkey.as_ref(),
    );
    let paste_gesture = if is_mac(ui) { "Tap" } else { "" };
    rows.push(Entry::new(
        "shortcuts-paste-last-dictation",
        PASTE,
        "Paste last dictation",
        paste_gesture,
        paste_keys.clone(),
        "",
    ));
    if is_mac(ui) {
        rows.push(Entry::new(
            "shortcuts-browse-recent-dictations",
            PASTE,
            "Browse recent dictations",
            "Hold",
            paste_keys,
            "history paste",
        ));
    }

    // Annotate
    #[cfg(hex_capture)]
    if annotate_on(ui) {
        let keys = keys_for(ui, Some("Annotate"), Some(&settings.capture.hotkey));
        rows.push(Entry::new(
            "shortcuts-start-or-finish-annotation",
            ANNOTATE,
            "Start or finish an annotation",
            "Tap",
            keys.clone(),
            "",
        ));
        rows.push(Entry::new(
            "shortcuts-draw-while-recording",
            ANNOTATE,
            "Draw while recording",
            "Hold",
            keys,
            "",
        ));
        if enabled(ui, Feature::AnnotateReplay) {
            rows.push(Entry::new(
                "shortcuts-replay-annotate",
                ANNOTATE,
                "Replay last 15 s",
                "",
                settings
                    .capture
                    .replay_hotkey
                    .as_ref()
                    .map(HotkeyBinding::keycaps)
                    .unwrap_or_default(),
                "annotate last 15 seconds replay narrate",
            ));
        }
    }

    // Meetings
    if ui.platform.caps.meetings
        && settings.meetings.enabled
        && enabled(ui, Feature::MeetingShortcut)
    {
        rows.push(Entry::new(
            "shortcuts-meeting-recording",
            MEETINGS,
            "Start or stop a meeting recording",
            "",
            keys_for(
                ui,
                Some("Meeting shortcut"),
                settings.meetings.hotkey.as_ref(),
            ),
            "meeting record",
        ));
    }

    // Screenshots
    if enabled(ui, Feature::Screenshots) {
        rows.push(Entry::new(
            "shortcuts-screenshot-toolbar",
            SCREENSHOTS,
            "Open capture toolbar",
            "",
            keys_for(ui, None, Some(&settings.screenshots.hotkey)),
            "screenshot capture picker",
        ));
        if crate::dev_build::is_dev_build() {
            for (id, action, binding, aliases) in [
                (
                    "shortcuts-screenshot-area",
                    "Capture area",
                    settings.screenshots.area_hotkey.as_ref(),
                    "screenshot area",
                ),
                (
                    "shortcuts-screenshot-window",
                    "Capture window",
                    settings.screenshots.window_hotkey.as_ref(),
                    "screenshot window",
                ),
                (
                    "shortcuts-screenshot-screen",
                    "Capture full screen",
                    settings.screenshots.screen_hotkey.as_ref(),
                    "screenshot screen display",
                ),
                (
                    "shortcuts-screenshot-history",
                    "Show screenshot history",
                    settings.screenshots.history_hotkey.as_ref(),
                    "screenshot history overlay",
                ),
                (
                    "shortcuts-screenshot-copy-text",
                    "Copy text",
                    settings.screenshots.text_hotkey.as_ref(),
                    "screenshot ocr text",
                ),
            ] {
                rows.push(Entry::new(
                    id,
                    SCREENSHOTS,
                    action,
                    "",
                    keys_for(ui, None, binding),
                    aliases,
                ));
            }
        }
        if let Some(binding) = settings.active_screenshot_annotate_hotkey() {
            rows.push(Entry::new(
                "shortcuts-screenshot-annotate",
                SCREENSHOTS,
                "Start Annotate from unified capture",
                "",
                binding.keycaps(),
                "unified capture annotate",
            ));
        }
    }

    // Screen recording
    if enabled(ui, Feature::ScreenRecording)
        && (is_mac(ui) || settings.screenshots.record_save_file)
    {
        rows.push(Entry::new(
            "shortcuts-screen-recording",
            SCREEN_RECORDING,
            "Record screen",
            "",
            keys_for(
                ui,
                Some("Screen recording"),
                settings.screenshots.record_hotkey.as_ref(),
            ),
            "screen recording video movie",
        ));
    }
}

/// The Wayland shortcuts portal decides the trigger it actually gives a
/// binding, which can differ from the saved key; elsewhere the saved binding
/// is what Hex registers. A grant with no trigger and `unconfirmed` set
/// (Hyprland) still shows the saved key, as Settings does; an explicit
/// refusal has no active key and must not fall back to it. An unbound
/// optional action has no keys.
fn keys_for(ui: &Ui, portal_name: Option<&str>, binding: Option<&HotkeyBinding>) -> Vec<String> {
    if let Some(name) = portal_name
        && let Some(keys) = portal_trigger(ui, name)
    {
        return keys;
    }
    binding.map(HotkeyBinding::keycaps).unwrap_or_default()
}

/// The display parts of the trigger a Wayland desktop granted `name`, or an
/// empty list when the desktop explicitly refused it. `None` when there is no
/// portal answer to apply: not Wayland, an unconfirmed grant, or a partial
/// grant that never listed the shortcut.
fn portal_trigger(ui: &Ui, name: &str) -> Option<Vec<String>> {
    let DesktopShortcuts::Portal(granted) = ui.shortcuts()? else {
        return None;
    };
    let shortcut = granted.iter().find(|shortcut| shortcut.name == name)?;
    let Some(trigger) = shortcut.trigger.as_deref() else {
        return (!shortcut.unconfirmed).then(Vec::new);
    };
    let parts: Vec<String> = trigger
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    if parts.is_empty() {
        Some(vec![trigger.trim().to_owned()])
    } else {
        Some(parts)
    }
}

/// The cancel key that takes effect now, if any. Toggle mode and Labs ›
/// Cancel in any mode use the saved cancel shortcut. On macOS a held Hold
/// capture also takes Escape once the hold threshold has made the press
/// Hex's. The shortcuts portal never binds Escape, so Wayland has no cancel
/// key to show here.
fn cancel_keys(ui: &Ui) -> Option<Vec<String>> {
    let settings = &ui.settings;
    if matches!(ui.shortcuts(), Some(DesktopShortcuts::Portal(_))) {
        return None;
    }
    if let Some(binding) = settings.active_cancel_hotkey() {
        return Some(binding.keycaps());
    }
    if is_mac(ui)
        && matches!(
            Trigger::of(settings),
            Trigger::Hold | Trigger::HoldOrDoubleTap
        )
    {
        return Some(vec!["Esc".to_owned()]);
    }
    None
}

fn is_mac(ui: &Ui) -> bool {
    ui.platform.caps.os == Os::Macos
}

/// Whether a Labs feature is on in this build, this platform, the current
/// policy, and the live settings. `Feature::saved_on` reads the compile
/// target's OS; the window's capabilities let previews and tests show another
/// platform's rows.
fn enabled(ui: &Ui, feature: Feature) -> bool {
    feature.shipped()
        && feature.on(&ui.settings)
        && feature.managed().is_none()
        && match feature {
            Feature::Screenshots | Feature::MoreDictationShortcuts | Feature::CapsLockDictation => {
                is_mac(ui)
            }
            Feature::Translate | Feature::AnnotateReplay => is_mac(ui) && feature.on_this_os(),
            Feature::TypedText => ui.platform.caps.os == Os::Linux,
            Feature::TerminalPasteShortcut => {
                matches!(ui.platform.caps.os, Os::Linux | Os::Windows)
            }
            Feature::TapOrHold => matches!(ui.platform.caps.os, Os::Macos | Os::Linux),
            Feature::ScreenRecording => cfg!(hex_capture),
            _ => feature.on_this_os(),
        }
}

#[cfg(hex_capture)]
fn annotate_on(ui: &Ui) -> bool {
    ui.settings.capture_on() && !Policy::current().locks(Lock::Annotate)
}

fn mode_gesture(mode: Trigger) -> &'static str {
    match mode {
        Trigger::HoldOrDoubleTap => "Hold or double-tap",
        Trigger::Hold => "Hold",
        Trigger::Tap => "Tap",
        Trigger::DoubleTap => "Double-tap",
    }
}

#[cfg(test)]
#[path = "configurable_tests.rs"]
mod tests;
