use super::*;
use crate::app_settings::{
    AppSettings, ExtraDictationMode, HotkeyBinding, HotkeyKey, HotkeyModifiers, KeyboardModelChoice,
};
use crate::desktop::host::{DesktopGrantedShortcut, DesktopShortcuts};
use crate::dictation::ShortcutMode;
use crate::rune_ui::platform::{Capabilities, Os};

fn parts(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn ui_for(caps: Capabilities, shortcuts: DesktopShortcuts, settings: AppSettings) -> Ui {
    let mut ui = crate::rune_ui::scenes::fixture(shortcuts);
    ui.settings = settings;
    ui.platform.caps = caps;
    ui.platform.wayland = caps.os == Os::Linux;
    ui
}

fn mac(settings: AppSettings) -> Ui {
    ui_for(Capabilities::MACOS, DesktopShortcuts::Registered, settings)
}

fn catalogue(ui: &Ui) -> Vec<Entry> {
    let mut rows = Vec::new();
    append(ui, &mut rows);
    rows
}

fn find<'a>(rows: &'a [Entry], action: &str) -> Option<&'a Entry> {
    rows.iter().find(|entry| entry.action == action)
}

fn get<'a>(rows: &'a [Entry], action: &str) -> &'a Entry {
    find(rows, action).unwrap_or_else(|| {
        panic!(
            "missing action {action:?} in {:?}",
            rows.iter().map(|entry| entry.action).collect::<Vec<_>>()
        )
    })
}

fn binding(key: &str) -> HotkeyBinding {
    HotkeyBinding {
        modifiers: HotkeyModifiers::option(),
        key: Some(HotkeyKey::named(key)),
    }
}

fn keyed_settings() -> AppSettings {
    let mut settings = AppSettings::default();
    settings.dictation_hotkey = binding("j");
    settings
}

#[test]
fn preview_rows_follow_the_live_dictation_trigger_mode() {
    let mut settings = keyed_settings();
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(
        get(&rows, "Dictate").keys,
        settings.dictation_hotkey.keycaps()
    );
    assert_eq!(get(&rows, "Dictate").gesture, "Hold");
    assert_eq!(
        get(&rows, "Dictate hands-free").keys,
        settings.dictation_hotkey.keycaps()
    );
    assert_eq!(get(&rows, "Dictate hands-free").gesture, "Double-tap");
    assert_eq!(
        get(&rows, "Dictate without processing").keys,
        Vec::<String>::new(),
        "an enabled action with no binding shows Not assigned"
    );
    assert_eq!(get(&rows, "Dictate without processing").gesture, "");

    settings.double_tap_lock = false;
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Dictate").gesture, "Hold");
    assert!(find(&rows, "Dictate hands-free").is_none());

    settings.double_tap_lock = true;
    settings.double_tap_only = true;
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Dictate hands-free").gesture, "Double-tap");
    assert!(find(&rows, "Dictate").is_none());

    settings.shortcut_mode = ShortcutMode::Toggle;
    settings.double_tap_only = false;
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Dictate hands-free").gesture, "Tap");
    assert!(find(&rows, "Dictate").is_none());

    // Labs › Tap or hold adds push-to-talk to Toggle mode on Mac and Linux.
    settings.labs.tap_or_hold = true;
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Dictate").gesture, "Hold");
    assert_eq!(get(&rows, "Dictate hands-free").gesture, "Tap");
    let rows = catalogue(&ui_for(
        Capabilities::WINDOWS,
        DesktopShortcuts::Registered,
        settings,
    ));
    assert_eq!(get(&rows, "Dictate hands-free").gesture, "Tap");
    assert!(find(&rows, "Dictate").is_none());
}

#[test]
fn paste_last_has_tap_and_hold_only_on_mac() {
    let mut settings = keyed_settings();
    settings.paste_last_hotkey = Some(binding("v"));

    let rows = catalogue(&mac(settings.clone()));
    let paste = get(&rows, "Paste last dictation");
    let browse = get(&rows, "Browse recent dictations");
    assert_eq!(paste.gesture, "Tap");
    assert_eq!(browse.gesture, "Hold");
    assert_eq!(paste.keys, binding("v").keycaps());
    assert_eq!(browse.keys, binding("v").keycaps());

    let linux = ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings.clone(),
    );
    let rows = catalogue(&linux);
    let paste = get(&rows, "Paste last dictation");
    assert_eq!(paste.gesture, "");
    assert_eq!(paste.keys, binding("v").keycaps());
    assert!(find(&rows, "Browse recent dictations").is_none());

    settings.paste_last_hotkey = None;
    let rows = catalogue(&mac(settings));
    assert!(get(&rows, "Paste last dictation").keys.is_empty());
    assert!(get(&rows, "Browse recent dictations").keys.is_empty());
}

#[test]
fn annotate_rows_follow_tap_hold_and_gate_on_enabled() {
    #[cfg(hex_capture)]
    {
        let mut settings = keyed_settings();
        settings.capture.hotkey = binding("s");
        let rows = catalogue(&mac(settings.clone()));
        let start = get(&rows, "Start or finish an annotation");
        let draw = get(&rows, "Draw while recording");
        assert_eq!(start.gesture, "Tap");
        assert_eq!(draw.gesture, "Hold");
        assert_eq!(start.keys, binding("s").keycaps());
        assert_eq!(draw.keys, binding("s").keycaps());

        settings.capture.enabled = false;
        let rows = catalogue(&mac(settings));
        assert!(find(&rows, "Start or finish an annotation").is_none());
        assert!(find(&rows, "Draw while recording").is_none());
    }
}

#[test]
fn cancel_follows_the_mode_lab_and_platform() {
    let mut settings = keyed_settings();
    settings.cancel_hotkey = binding("c");

    // Mac Hold captures still take Escape once the hold threshold has passed.
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Cancel dictation").keys, parts(&["Esc"]));
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings.clone(),
    ));
    assert!(find(&rows, "Cancel dictation").is_none());

    settings.shortcut_mode = ShortcutMode::Toggle;
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings.clone(),
    ));
    assert_eq!(get(&rows, "Cancel dictation").keys, binding("c").keycaps());
    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(get(&rows, "Cancel dictation").keys, binding("c").keycaps());

    settings.shortcut_mode = ShortcutMode::Hold;
    settings.labs.cancel_any_mode = true;
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings,
    ));
    assert_eq!(get(&rows, "Cancel dictation").keys, binding("c").keycaps());
}

#[test]
fn labs_actions_hide_until_enabled_and_show_unbound() {
    let mut settings = keyed_settings();
    settings.raw_dictation_hotkey = Some(binding("r"));
    settings.second_dictation_hotkey = Some(binding("b"));
    settings.model_switch_other = Some(KeyboardModelChoice {
        model: settings.transcription.model,
        language: "en".into(),
    });
    settings.model_switch_hotkey = Some(binding("m"));
    settings.meetings.enabled = true;
    settings.meetings.hotkey = Some(binding("g"));
    settings.terminal_paste_hotkey = Some(binding("t"));
    settings.typed_text_hotkey = Some(binding("y"));
    settings.labs.second_dictation_shortcut = true;
    settings.labs.model_switch_shortcut = true;
    settings.labs.meeting_shortcut = true;
    settings.labs.terminal_paste_shortcut = true;
    settings.labs.typed_text = true;

    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(
        get(&rows, "Second dictation shortcut").keys,
        binding("b").keycaps()
    );
    assert_eq!(
        get(&rows, "Switch speech models").keys,
        binding("m").keycaps()
    );
    assert_eq!(
        get(&rows, "Start or stop a meeting recording").keys,
        binding("g").keycaps()
    );
    assert!(find(&rows, "Terminal paste shortcut").is_none());
    assert!(find(&rows, "Transform typed text").is_none());

    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings.clone(),
    ));
    assert_eq!(
        get(&rows, "Terminal paste shortcut").keys,
        binding("t").keycaps()
    );
    assert_eq!(
        get(&rows, "Transform typed text").keys,
        binding("y").keycaps()
    );
    assert!(find(&rows, "Second dictation shortcut").is_some());
    assert_eq!(
        get(&rows, "Start or stop a meeting recording").keys,
        binding("g").keycaps()
    );

    // Unbound optional actions stay listed as Not assigned.
    let mut unbound = settings.clone();
    unbound.second_dictation_hotkey = None;
    unbound.model_switch_hotkey = None;
    unbound.meetings.hotkey = None;
    unbound.typed_text_hotkey = None;
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        unbound,
    ));
    for action in [
        "Second dictation shortcut",
        "Switch speech models",
        "Start or stop a meeting recording",
        "Transform typed text",
    ] {
        assert!(get(&rows, action).keys.is_empty(), "{action}");
    }

    // Model switch needs its other model before it is available at all.
    settings.model_switch_other = None;
    let rows = catalogue(&mac(settings.clone()));
    assert!(find(&rows, "Switch speech models").is_none());

    // Meetings disabled hides its shortcut even with the Lab on.
    settings.meetings.enabled = false;
    let rows = catalogue(&mac(settings.clone()));
    assert!(find(&rows, "Start or stop a meeting recording").is_none());

    // Labs off hides all of these actions entirely.
    let mut off = keyed_settings();
    off.meetings.enabled = true;
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        off,
    ));
    for action in [
        "Second dictation shortcut",
        "Switch speech models",
        "Start or stop a meeting recording",
        "Terminal paste shortcut",
        "Transform typed text",
    ] {
        assert!(find(&rows, action).is_none(), "{action}");
    }
}

#[test]
fn translate_and_replay_follow_their_availability() {
    let mut settings = keyed_settings();
    settings.labs.translate = true;
    settings.translate_hotkey = Some(binding("t"));
    let rows = catalogue(&mac(settings.clone()));
    let translate_available = crate::dev_build::is_dev_build()
        && cfg!(target_os = "macos")
        && Feature::Translate.on_this_os();
    if translate_available {
        let translate = get(&rows, "Translate");
        assert_eq!(translate.gesture, "Hold");
        assert_eq!(translate.keys, binding("t").keycaps());
    } else {
        assert!(find(&rows, "Translate").is_none());
    }
    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings,
    ));
    assert!(find(&rows, "Translate").is_none());

    #[cfg(hex_capture)]
    {
        let mut settings = keyed_settings();
        settings.labs.annotate_replay = true;
        settings.capture.enabled = true;
        settings.capture.replay_hotkey = Some(binding("r"));
        let rows = catalogue(&mac(settings.clone()));
        let replay_available =
            Feature::AnnotateReplay.on_this_os() && Feature::AnnotateReplay.shipped();
        if replay_available {
            let replay = get(&rows, "Replay last 15 s");
            assert_eq!(replay.keys, binding("r").keycaps());
        } else {
            assert!(find(&rows, "Replay last 15 s").is_none());
        }
        settings.capture.enabled = false;
        let rows = catalogue(&mac(settings));
        assert!(find(&rows, "Replay last 15 s").is_none());
    }
}

#[test]
fn extras_and_caps_lock_are_mac_only_and_numbered() {
    let mut settings = keyed_settings();
    settings.labs.caps_lock_dictation = true;
    settings.labs.more_dictation_shortcuts = true;
    settings
        .extra_dictation_hotkeys
        .push(crate::app_settings::ExtraDictationHotkey {
            binding: Some(binding("1")),
            mode: ExtraDictationMode::Tap,
            dictation_mode: None,
        });
    settings
        .extra_dictation_hotkeys
        .push(crate::app_settings::ExtraDictationHotkey::default());

    let rows = catalogue(&mac(settings.clone()));
    let caps = get(&rows, "Start or stop dictation");
    assert_eq!(caps.keys, parts(&["Caps Lock"]));
    assert_eq!(caps.gesture, "");
    let first = &rows
        .iter()
        .find(|entry| entry.id == "shortcuts-extra-dictation-1")
        .expect("first extra shortcut");
    assert_eq!(first.action, "Extra shortcut 1");
    assert_eq!(first.gesture, "Tap");
    assert_eq!(first.keys, binding("1").keycaps());
    let second = &rows
        .iter()
        .find(|entry| entry.id == "shortcuts-extra-dictation-2")
        .expect("second extra shortcut");
    assert_eq!(second.action, "Extra shortcut 2");
    assert_eq!(second.gesture, "Hold or double-tap");
    assert!(second.keys.is_empty());

    let rows = catalogue(&ui_for(
        Capabilities::LINUX,
        DesktopShortcuts::Registered,
        settings,
    ));
    assert!(find(&rows, "Start or stop dictation").is_none());
    assert!(
        rows.iter()
            .all(|entry| !entry.id.starts_with("shortcuts-extra-dictation-"))
    );
}

#[test]
fn screenshots_and_recording_follow_platform_labs_and_save_file() {
    let mut settings = keyed_settings();
    settings.labs.screenshots = true;
    settings.labs.screen_recording = true;
    settings.screenshots.area_hotkey = Some(binding("2"));
    settings.screenshots.window_hotkey = Some(binding("4"));
    settings.screenshots.screen_hotkey = Some(binding("5"));
    settings.screenshots.history_hotkey = Some(binding("6"));
    settings.screenshots.text_hotkey = None;
    settings.screenshots.record_hotkey = Some(binding("7"));

    let rows = catalogue(&mac(settings.clone()));
    assert_eq!(
        get(&rows, "Open capture toolbar").keys,
        settings.screenshots.hotkey.keycaps()
    );
    assert_eq!(get(&rows, "Capture area").keys, binding("2").keycaps());
    assert_eq!(get(&rows, "Capture window").keys, binding("4").keycaps());
    assert_eq!(
        get(&rows, "Capture full screen").keys,
        binding("5").keycaps()
    );
    assert_eq!(
        get(&rows, "Show screenshot history").keys,
        binding("6").keycaps()
    );
    assert!(get(&rows, "Copy text").keys.is_empty());
    assert_eq!(get(&rows, "Record screen").keys, binding("7").keycaps());
    if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
        let annotate = get(&rows, "Start Annotate from unified capture");
        assert!(!annotate.keys.is_empty());
    }

    // On Windows and Linux, screenshots are absent and Save file gates the
    // recording shortcut.
    for caps in [Capabilities::WINDOWS, Capabilities::LINUX] {
        let rows = catalogue(&ui_for(
            caps,
            DesktopShortcuts::Registered,
            settings.clone(),
        ));
        assert!(find(&rows, "Open capture toolbar").is_none());
        assert_eq!(get(&rows, "Record screen").keys, binding("7").keycaps());
        let mut no_save = settings.clone();
        no_save.screenshots.record_save_file = false;
        let rows = catalogue(&ui_for(caps, DesktopShortcuts::Registered, no_save));
        assert!(find(&rows, "Record screen").is_none());
    }

    // An unbound recording shortcut stays listed as Not assigned.
    settings.screenshots.record_hotkey = None;
    let rows = catalogue(&mac(settings.clone()));
    assert!(get(&rows, "Record screen").keys.is_empty());

    // Labs off hides the groups entirely.
    settings.labs.screenshots = false;
    settings.labs.screen_recording = false;
    let rows = catalogue(&mac(settings));
    assert!(find(&rows, "Open capture toolbar").is_none());
    assert!(find(&rows, "Record screen").is_none());
}

#[test]
fn stable_builds_hide_dev_only_shortcuts() {
    let _stable = crate::dev_build::pretend_stable();
    let mut settings = keyed_settings();
    settings.labs.screenshots = true;
    settings.labs.translate = true;
    settings.translate_hotkey = Some(binding("t"));
    settings.labs.more_dictation_shortcuts = true;
    settings
        .extra_dictation_hotkeys
        .push(crate::app_settings::ExtraDictationHotkey {
            binding: Some(binding("e")),
            mode: ExtraDictationMode::Hold,
            dictation_mode: None,
        });

    let rows = catalogue(&mac(settings));
    assert!(find(&rows, "Open capture toolbar").is_some());
    for hidden in [
        "Capture area",
        "Capture window",
        "Capture full screen",
        "Show screenshot history",
        "Copy text",
        "Translate",
    ] {
        assert!(find(&rows, hidden).is_none(), "{hidden}");
    }
    assert!(find(&rows, "Extra shortcut 1").is_some());
}

#[test]
fn wayland_portal_grants_override_saved_keys_and_hide_cancel() {
    let mut settings = keyed_settings();
    settings.paste_last_hotkey = Some(binding("v"));
    settings.raw_dictation_hotkey = Some(binding("r"));
    settings.second_dictation_hotkey = Some(binding("b"));
    settings.typed_text_hotkey = Some(binding("t"));
    settings.shortcut_mode = ShortcutMode::Toggle;
    settings.cancel_hotkey = binding("c");
    settings.meetings.enabled = true;
    settings.meetings.hotkey = Some(binding("g"));
    settings.labs.second_dictation_shortcut = true;
    settings.labs.meeting_shortcut = true;
    settings.labs.typed_text = true;

    let portal = DesktopShortcuts::Portal(vec![
        DesktopGrantedShortcut {
            name: "Dictation".into(),
            trigger: Some("F12".into()),
            unconfirmed: false,
        },
        DesktopGrantedShortcut {
            name: "Paste last dictation".into(),
            trigger: Some("Ctrl+Alt+V".into()),
            unconfirmed: false,
        },
        DesktopGrantedShortcut {
            name: "Dictate without processing".into(),
            trigger: Some("F11".into()),
            unconfirmed: false,
        },
        DesktopGrantedShortcut {
            name: "Transform typed text".into(),
            trigger: Some("F10".into()),
            unconfirmed: false,
        },
        DesktopGrantedShortcut {
            name: "Meeting shortcut".into(),
            trigger: None,
            unconfirmed: false,
        },
    ]);
    let ui = ui_for(Capabilities::LINUX, portal, settings);
    let rows = catalogue(&ui);
    assert_eq!(get(&rows, "Dictate hands-free").keys, parts(&["F12"]));
    assert!(find(&rows, "Dictate").is_none());
    assert_eq!(
        get(&rows, "Paste last dictation").keys,
        parts(&["Ctrl", "Alt", "V"])
    );
    assert_eq!(
        get(&rows, "Dictate without processing").keys,
        parts(&["F11"])
    );
    assert_eq!(get(&rows, "Transform typed text").keys, parts(&["F10"]));
    // A shortcut missing from a partial grant still falls back to the saved
    // key; an explicit refusal does not, and the portal never holds Escape
    // for cancel.
    assert_eq!(
        get(&rows, "Second dictation shortcut").keys,
        binding("b").keycaps()
    );
    assert!(
        get(&rows, "Start or stop a meeting recording")
            .keys
            .is_empty()
    );
    assert!(find(&rows, "Cancel dictation").is_none());
}

#[test]
fn commands_mode_has_no_configurable_shortcuts() {
    let settings = keyed_settings();
    let ui = ui_for(Capabilities::LINUX, DesktopShortcuts::Commands, settings);
    assert!(catalogue(&ui).is_empty());
}

#[test]
fn ids_are_stable_unique_and_groups_are_v3_plus_screenshots() {
    let mut settings = keyed_settings();
    settings.labs.caps_lock_dictation = true;
    settings.labs.second_dictation_shortcut = true;
    settings.labs.more_dictation_shortcuts = true;
    settings.labs.model_switch_shortcut = true;
    settings.labs.meeting_shortcut = true;
    settings.labs.terminal_paste_shortcut = true;
    settings.labs.typed_text = true;
    settings.labs.translate = true;
    settings.labs.screenshots = true;
    settings.labs.screen_recording = true;
    settings.labs.annotate_replay = true;
    settings.model_switch_other = Some(KeyboardModelChoice {
        model: settings.transcription.model,
        language: "en".into(),
    });
    settings.meetings.enabled = true;
    #[cfg(hex_capture)]
    {
        settings.capture.enabled = true;
    }
    settings.extra_dictation_hotkeys = vec![
        crate::app_settings::ExtraDictationHotkey::default(),
        crate::app_settings::ExtraDictationHotkey::default(),
        crate::app_settings::ExtraDictationHotkey::default(),
        crate::app_settings::ExtraDictationHotkey::default(),
    ];

    let rows = catalogue(&mac(settings));
    let allowed = [
        DICTATION,
        PASTE,
        ANNOTATE,
        MEETINGS,
        SCREENSHOTS,
        SCREEN_RECORDING,
    ];
    let mut ids = std::collections::HashSet::new();
    for entry in &rows {
        assert!(entry.id.starts_with("shortcuts-"), "{}", entry.id);
        assert!(ids.insert(entry.id), "duplicate id {}", entry.id);
        assert!(allowed.contains(&entry.group), "{}", entry.group);
        assert!(!entry.action.is_empty(), "{}", entry.id);
    }
    for id in EXTRA_IDS {
        assert!(ids.contains(id));
    }
}
