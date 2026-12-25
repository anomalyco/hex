//! Fixed and contextual shortcuts: keys whose meaning depends on where they
//! are pressed, rather than on a saved shortcut binding.

use super::{Entry, Ui};

mod annotate;
mod in_hex;
mod keys;
mod lists;
mod meetings;
mod paste_last;
mod screenshots;
mod sending;

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    // Rows within each group keep this append order; `GROUPS` orders the
    // groups themselves.
    screenshots::append(ui, rows);
    annotate::append(ui, rows);
    meetings::append(ui, rows);
    paste_last::append(ui, rows);
    sending::append(ui, rows);
    in_hex::append(ui, rows);
    lists::append(ui, rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac() -> Ui {
        let mut ui = crate::rune_ui::mac_fixture();
        #[cfg(hex_capture)]
        {
            ui.settings.capture.enabled = true;
        }
        ui.settings.meetings.enabled = true;
        ui.settings.paste_last_hotkey =
            Some(crate::app_settings::HotkeyBinding::paste_last_default());
        ui.settings.labs.screenshots = true;
        ui.settings.labs.screen_recording = true;
        ui.settings.labs.unified_capture = true;
        ui.settings.labs.annotate_shortcut_pastes = true;
        ui.settings.labs.annotate_arrow_suggestions = true;
        ui.settings.screenshots.history_enabled = true;
        ui.settings.screenshots.record_hotkey =
            Some(crate::app_settings::HotkeyBinding::screenshot_record_default());
        ui
    }

    fn catalogue(ui: &Ui) -> Vec<Entry> {
        let mut rows = Vec::new();
        append(ui, &mut rows);
        rows
    }

    fn actions_in(rows: &[Entry], group: &str) -> Vec<&'static str> {
        rows.iter()
            .filter(|entry| entry.group == group)
            .map(|entry| entry.action)
            .collect()
    }

    fn entry<'a>(rows: &'a [Entry], action: &str) -> &'a Entry {
        rows.iter()
            .find(|entry| entry.action == action)
            .unwrap_or_else(|| {
                panic!(
                    "missing action {action:?} in {:?}",
                    rows.iter().map(|entry| entry.action).collect::<Vec<_>>()
                )
            })
    }

    #[test]
    fn every_contextual_row_has_a_unique_prefixed_id_and_copy() {
        let ui = mac();
        let rows = catalogue(&ui);
        assert!(!rows.is_empty());
        let mut ids = std::collections::HashSet::new();
        for entry in &rows {
            assert!(entry.id.starts_with("shortcuts-"), "{}", entry.id);
            assert!(ids.insert(entry.id), "duplicate id {}", entry.id);
            assert!(!entry.group.is_empty());
            assert!(!entry.action.is_empty());
        }
    }

    #[test]
    fn preview_groups_keep_their_actions_and_order() {
        let ui = mac();
        let rows = catalogue(&ui);
        assert_eq!(
            actions_in(&rows, "Annotate"),
            vec!["Draw while moving the pointer", "Leave drawing mode"]
        );
        assert_eq!(
            actions_in(&rows, "Meetings"),
            vec!["Save a meeting name or tag", "Cancel editing"]
        );
        assert_eq!(
            actions_in(&rows, "Paste Last picker"),
            vec![
                "Select a dictation",
                "Paste selection",
                "Paste by position with search empty",
                "Switch search scope",
                "Remove a character",
                "Switch between processed and raw text",
                "Copy and close",
                "Clear search, then close",
            ]
        );
        let sending = actions_in(&rows, "Sending an annotation");
        assert_eq!(
            sending[..5].to_vec(),
            vec![
                "Search sessions from suggestions",
                "Select a destination",
                "Send",
                "Send and remember this site",
                "Return to suggestions or close",
            ]
        );
        assert_eq!(
            actions_in(&rows, "In Hex"),
            vec![
                "Find a setting",
                "Focus search",
                "Open a pane by position",
                "Open Settings",
                "Close the window",
                "Minimize",
                "Hide Hex",
                "Quit Hex",
            ]
        );
        let lists = actions_in(&rows, "Lists and dialogs");
        assert_eq!(
            lists[..5].to_vec(),
            vec![
                "Move selection",
                "Activate selection",
                "Move focus forward",
                "Move focus back",
                "Dismiss a dialog or menu",
            ]
        );
    }

    #[test]
    fn every_platform_uses_its_own_primary_key_and_hides_absent_window_keys() {
        let mut ui = mac();
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Find a setting").keys,
            keys::parts(&["⌘", "K"])
        );
        assert_eq!(entry(&rows, "Focus search").keys, keys::parts(&["⌘", "F"]));
        assert_eq!(
            entry(&rows, "Open a pane by position").keys,
            keys::parts(&["⌘", "1–9"])
        );
        assert_eq!(entry(&rows, "Open Settings").keys, keys::parts(&["⌘", ","]));
        assert_eq!(
            entry(&rows, "Close the window").keys,
            keys::parts(&["⌘", "W"])
        );
        assert_eq!(entry(&rows, "Minimize").keys, keys::parts(&["⌘", "M"]));
        assert_eq!(entry(&rows, "Hide Hex").keys, keys::parts(&["⌘", "H"]));
        assert_eq!(entry(&rows, "Quit Hex").keys, keys::parts(&["⌘", "Q"]));

        ui.platform.caps = crate::rune_ui::platform::Capabilities::LINUX;
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Find a setting").keys,
            keys::parts(&["Ctrl", "K"])
        );
        assert_eq!(entry(&rows, "Quit Hex").keys, keys::parts(&["Ctrl", "Q"]));
        for hidden in ["Open Settings", "Close the window", "Minimize", "Hide Hex"] {
            assert!(
                rows.iter().all(|entry| entry.action != hidden),
                "{hidden} should be hidden on Linux"
            );
        }
        assert!(actions_in(&rows, "Paste Last picker").is_empty());

        ui.platform.caps = crate::rune_ui::platform::Capabilities::WINDOWS;
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Find a setting").keys,
            keys::parts(&["Ctrl", "K"])
        );
        for hidden in [
            "Open Settings",
            "Close the window",
            "Minimize",
            "Hide Hex",
            "Quit Hex",
        ] {
            assert!(
                rows.iter().all(|entry| entry.action != hidden),
                "{hidden} should be hidden on Windows"
            );
        }
        assert!(actions_in(&rows, "Paste Last picker").is_empty());
        assert!(!actions_in(&rows, "Sending an annotation").is_empty());
    }

    #[test]
    fn annotate_and_sending_follow_the_shortcut_and_enabled_state() {
        let mut ui = mac();
        #[cfg(hex_capture)]
        {
            use crate::app_settings::{HotkeyBinding, HotkeyKey, HotkeyModifiers};
            let custom = HotkeyBinding {
                modifiers: HotkeyModifiers::default(),
                key: Some(HotkeyKey::named("f9")),
            };
            ui.settings.capture.hotkey = custom;
        }
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Search sessions from suggestions").keys,
            keys::parts(&["F9"])
        );
        assert_eq!(
            entry(&rows, "Paste when the capsule shows Paste").keys,
            keys::parts(&["F9"])
        );

        assert_eq!(
            entry(&rows, "Draw while moving the pointer").keys,
            keys::parts(&[keys::shift(&ui)])
        );
        assert_eq!(
            entry(&rows, "Leave drawing mode").keys,
            keys::parts(&["Esc"])
        );
        assert_eq!(
            entry(&rows, "Search sessions from suggestions").gesture,
            "Tap again"
        );

        // Linux has neither Shift drawing nor the Mac/Windows capture sends.
        ui.platform.caps = crate::rune_ui::platform::Capabilities::LINUX;
        ui.platform.wayland = true;
        let rows = catalogue(&ui);
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Draw while moving the pointer")
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Leave drawing mode")
        );
        assert!(actions_in(&rows, "Sending an annotation").is_empty());

        // X11 receives Escape for drawing, Wayland does not.
        ui.platform.wayland = false;
        let rows = catalogue(&ui);
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Leave drawing mode")
        );

        // Windows draws with Shift and sends.
        ui.platform.caps = crate::rune_ui::platform::Capabilities::WINDOWS;
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Draw while moving the pointer").keys,
            keys::parts(&["Shift"])
        );
        assert_eq!(
            entry(&rows, "Send and remember this site").keys,
            keys::parts(&["Shift", "Enter"])
        );
        // Windows' keyboard hook hands the finished capsule the shortcut too
        // (Labs › Shortcut pastes a capture); arrow keys stay macOS's.
        assert_eq!(
            entry(&rows, "Paste when the capsule shows Paste").gesture,
            "Tap again"
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Choose directly from suggestions")
        );

        // Turning Annotate off removes both contexts.
        #[cfg(hex_capture)]
        {
            ui.settings.capture.enabled = false;
            let rows = catalogue(&ui);
            assert!(actions_in(&rows, "Annotate").is_empty());
            assert!(actions_in(&rows, "Sending an annotation").is_empty());
        }
    }

    #[test]
    fn meeting_contexts_hide_when_meetings_are_off() {
        let mut ui = mac();
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Save a meeting name or tag").keys,
            keys::parts(&["Return"])
        );
        assert_eq!(entry(&rows, "Cancel editing").keys, keys::parts(&["Esc"]));
        assert_eq!(
            actions_in(&rows, "Meeting capsule"),
            vec![
                "Move focus to the meeting capsule controls",
                "Activate the focused meeting capsule control",
                "Cancel a meeting capsule drag",
            ]
        );

        ui.settings.meetings.enabled = false;
        let rows = catalogue(&ui);
        assert!(actions_in(&rows, "Meetings").is_empty());
        assert!(actions_in(&rows, "Meeting capsule").is_empty());
    }

    #[test]
    fn paste_last_picker_only_shows_on_mac_with_a_binding() {
        let mut ui = mac();
        assert_eq!(
            entry(&catalogue(&ui), "Copy and close").keys,
            keys::parts(&["⌘", "C"])
        );
        ui.settings.paste_last_hotkey = None;
        assert!(actions_in(&catalogue(&ui), "Paste Last picker").is_empty());
    }

    #[test]
    fn screenshot_contexts_follow_the_os_labs_and_history() {
        let mut ui = mac();
        let rows = catalogue(&ui);
        assert_eq!(
            entry(&rows, "Capture the full display").keys,
            keys::parts(&["Return"])
        );
        assert_eq!(entry(&rows, "Annotate the target").gesture, "Hold");
        assert_eq!(
            entry(&rows, "Annotate the target").keys,
            keys::parts(&["⇧"])
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Close recording toolbar")
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Start recording the displayed target")
        );
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Close screenshot history")
        );
        assert!(rows.iter().any(|entry| entry.action == "Pick the pen tool"));
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Play or pause a recording")
        );

        // A stable build hides history; without unified capture the classic
        // recording toolbar returns, and unified capture needs its Lab.
        {
            let _stable = crate::dev_build::pretend_stable();
            ui.settings.labs.unified_capture = false;
            let rows = catalogue(&ui);
            assert!(
                rows.iter()
                    .all(|entry| entry.action != "Close screenshot history")
            );
            assert!(
                rows.iter()
                    .all(|entry| entry.action != "Switch screenshot and recording")
            );
            assert!(
                rows.iter()
                    .all(|entry| entry.action != "Capture the full display")
            );
            assert_eq!(
                entry(&rows, "Close recording toolbar").keys,
                ui.settings
                    .screenshots
                    .record_hotkey
                    .as_ref()
                    .expect("recording shortcut")
                    .keycaps()
            );
            assert!(
                rows.iter()
                    .any(|entry| entry.action == "Start recording the displayed target")
            );
        }
        ui.settings.labs.unified_capture = true;

        // Without history, its keys are hidden.
        ui.settings.screenshots.history_enabled = false;
        let rows = catalogue(&ui);
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Select the previous screenshot in history")
        );
        ui.settings.screenshots.history_enabled = true;

        // Screen recording alone has the recording toolbar and cards, not still tools.
        ui.settings.labs.screenshots = false;
        let rows = catalogue(&ui);
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Start recording the displayed target")
        );
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Close recording toolbar")
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Capture the full display")
        );
        assert!(rows.iter().all(|entry| entry.action != "Pick the pen tool"));
        assert!(rows.iter().any(|entry| entry.action == "Copy a thumbnail"));

        // Screenshots alone has the picker, cards and editor.
        ui.settings.labs.screenshots = true;
        ui.settings.labs.screen_recording = false;
        let rows = catalogue(&ui);
        assert!(
            rows.iter()
                .any(|entry| entry.action == "Switch area and window")
        );
        assert!(rows.iter().any(|entry| entry.action == "Copy a thumbnail"));
        assert!(rows.iter().any(|entry| entry.action == "Pick the pen tool"));
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Start recording the displayed target")
        );
        assert!(
            rows.iter()
                .all(|entry| entry.action != "Play or pause a recording")
        );

        // Both Labs off hides every screenshot context.
        ui.settings.labs.screenshots = false;
        let rows = catalogue(&ui);
        assert!(actions_in(&rows, "Screenshot picker and recording toolbar").is_empty());
        assert!(actions_in(&rows, "Screenshot thumbnails, history and pinned images").is_empty());
        assert!(actions_in(&rows, "Screenshot editor").is_empty());

        // No screenshot context exists on another OS.
        ui.settings.labs.screenshots = true;
        ui.settings.labs.screen_recording = true;
        ui.platform.caps = crate::rune_ui::platform::Capabilities::LINUX;
        let rows = catalogue(&ui);
        assert!(actions_in(&rows, "Screenshot picker and recording toolbar").is_empty());
        assert!(actions_in(&rows, "Screenshot editor").is_empty());
    }

    #[test]
    fn page_groups_follow_the_catalogue_order_without_unknown_tails() {
        let mut ui = mac();
        ui.settings.labs.new_settings_window = true;
        ui.settings.labs.keyboard_shortcuts = true;
        let rows = super::super::entries(&ui);
        let mut groups: Vec<&str> = Vec::new();
        for entry in &rows {
            if groups.last() != Some(&entry.group) {
                groups.push(entry.group);
            }
        }
        assert_eq!(
            groups,
            vec![
                "Dictation",
                "Paste and recover text",
                "Annotate",
                "Meetings",
                "Meeting capsule",
                "Screenshots",
                "Screen recording",
                "Screenshot picker and recording toolbar",
                "Screenshot thumbnails, history and pinned images",
                "Screenshot editor",
                "Paste Last picker",
                "Sending an annotation",
                "In Hex",
                "Lists and dialogs",
                "Recording a shortcut",
            ]
        );
    }
}
