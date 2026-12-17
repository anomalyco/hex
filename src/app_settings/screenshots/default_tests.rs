use super::*;

fn dev_mac_defaults() -> bool {
    cfg!(target_os = "macos") && crate::dev_build::is_dev_build()
}

#[test]
fn missing_fields_take_build_defaults_and_saved_customs_and_nulls_stay() {
    let fresh = ScreenshotSettings::default();
    let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(missing.hotkey, fresh.hotkey);
    assert_eq!(missing.record_hotkey, fresh.record_hotkey);
    assert_eq!(missing.text_hotkey, fresh.text_hotkey);
    assert_eq!(missing.area_hotkey, fresh.area_hotkey);
    assert_eq!(missing.window_hotkey, fresh.window_hotkey);
    assert_eq!(missing.screen_hotkey, fresh.screen_hotkey);
    assert_eq!(missing.history_hotkey, fresh.history_hotkey);
    assert!(!missing.confirm_delete);
    if dev_mac_defaults() {
        assert!(missing.area_hotkey.is_some());
        assert!(missing.window_hotkey.is_some());
        assert!(missing.screen_hotkey.is_some());
        assert!(missing.history_hotkey.is_some());
    } else {
        assert!(missing.area_hotkey.is_none());
        assert!(missing.window_hotkey.is_none());
        assert!(missing.screen_hotkey.is_none());
        assert!(missing.history_hotkey.is_none());
    }

    // Saved old defaults and custom bindings stay exactly as saved, even
    // on a dev build whose fresh defaults use different chords.
    let old_toolbar = HotkeyBinding::screenshot_stable_default();
    let custom = HotkeyBinding {
        modifiers: HotkeyModifiers {
            control: Some(ModifierSide::Either),
            shift: Some(ModifierSide::Either),
            ..HotkeyModifiers::default()
        },
        key: Some(HotkeyKey {
            code: 26,
            label: "7".into(),
        }),
    };
    let saved: ScreenshotSettings = serde_json::from_value(serde_json::json!({
        "hotkey": serde_json::to_value(&old_toolbar).unwrap(),
        "area_hotkey": serde_json::to_value(&custom).unwrap(),
    }))
    .unwrap();
    assert_eq!(saved.hotkey, old_toolbar);
    assert_eq!(saved.area_hotkey, Some(custom));
    // Fields absent from the saved file take the build's fresh defaults.
    assert_eq!(saved.record_hotkey, fresh.record_hotkey);
    assert_eq!(saved.text_hotkey, fresh.text_hotkey);
    assert_eq!(saved.window_hotkey, fresh.window_hotkey);
    assert_eq!(saved.screen_hotkey, fresh.screen_hotkey);
    assert_eq!(saved.history_hotkey, fresh.history_hotkey);
    assert!(!saved.confirm_delete);

    // Explicit null Off wins over fresh defaults on every build.
    let explicit_off: ScreenshotSettings = serde_json::from_str(
            r#"{"record_hotkey":null,"text_hotkey":null,"area_hotkey":null,"window_hotkey":null,"screen_hotkey":null,"history_hotkey":null}"#,
        )
        .unwrap();
    assert!(explicit_off.record_hotkey.is_none());
    assert!(explicit_off.text_hotkey.is_none());
    assert!(explicit_off.area_hotkey.is_none());
    assert!(explicit_off.window_hotkey.is_none());
    assert!(explicit_off.screen_hotkey.is_none());
    assert!(explicit_off.history_hotkey.is_none());
    let round_trip: ScreenshotSettings =
        serde_json::from_value(serde_json::to_value(&explicit_off).unwrap()).unwrap();
    assert_eq!(round_trip, explicit_off);
}

#[test]
#[cfg(target_os = "macos")]
fn macos_dev_defaults_bind_control_option_command_1_through_7() {
    assert!(crate::dev_build::is_dev_build());
    let defaults = ScreenshotSettings::default();
    let record = defaults.record_hotkey.as_ref().expect("recording");
    let text = defaults.text_hotkey.as_ref().expect("copy text");
    let area = defaults.area_hotkey.as_ref().expect("area");
    let window = defaults.window_hotkey.as_ref().expect("window");
    let screen = defaults.screen_hotkey.as_ref().expect("full screen");
    let history = defaults.history_hotkey.as_ref().expect("history");
    let chords = [
        (&defaults.hotkey, 18, "1"),
        (area, 19, "2"),
        (text, 20, "3"),
        (window, 21, "4"),
        (screen, 23, "5"),
        (history, 22, "6"),
        (record, 26, "7"),
    ];
    for (binding, code, label) in chords {
        assert_eq!(
            binding.key.as_ref().map(|key| key.code),
            Some(code),
            "{label}"
        );
        assert_eq!(
            binding.key.as_ref().map(|key| key.label.as_str()),
            Some(label),
            "{label}"
        );
        assert_eq!(binding.modifiers.control, Some(ModifierSide::Either));
        assert_eq!(binding.modifiers.option, Some(ModifierSide::Either));
        assert_eq!(binding.modifiers.command, Some(ModifierSide::Either));
        assert!(binding.modifiers.shift.is_none(), "{label}");
        assert!(!binding.modifiers.function, "{label}");
    }
    assert_eq!(defaults.hotkey, HotkeyBinding::screenshot_default());
    assert_eq!(
        defaults.area_hotkey,
        HotkeyBinding::screenshot_area_default()
    );
    assert_eq!(
        defaults.text_hotkey,
        Some(HotkeyBinding::screenshot_text_default())
    );
    assert_eq!(
        defaults.window_hotkey,
        HotkeyBinding::screenshot_window_default()
    );
    assert_eq!(
        defaults.screen_hotkey,
        HotkeyBinding::screenshot_screen_default()
    );
    assert_eq!(
        defaults.history_hotkey,
        HotkeyBinding::screenshot_history_default()
    );
    assert_eq!(
        defaults.record_hotkey,
        Some(HotkeyBinding::screenshot_record_default())
    );
    let all = [
        &defaults.hotkey,
        area,
        text,
        window,
        screen,
        history,
        record,
    ];
    for (index, left) in all.iter().enumerate() {
        for right in all.iter().skip(index + 1) {
            assert!(!left.overlaps(right));
        }
    }

    // Resetting clears bindings to this build's defaults.
    let mut reset = AppSettings {
        screenshots: defaults.clone(),
        ..AppSettings::default()
    };
    for slot in [
        HotkeySlot::Screenshot,
        HotkeySlot::ScreenshotArea,
        HotkeySlot::ScreenshotText,
        HotkeySlot::ScreenshotWindow,
        HotkeySlot::ScreenshotScreen,
        HotkeySlot::ScreenshotHistory,
        HotkeySlot::ScreenshotRecord,
    ] {
        slot.turn_off(&mut reset);
        slot.reset(&mut reset);
    }
    assert_eq!(reset.screenshots, defaults);
}

#[test]
fn stable_and_non_mac_defaults_keep_previous_capture_shortcuts() {
    #[cfg(target_os = "macos")]
    let _stable = crate::dev_build::pretend_stable();
    let defaults = ScreenshotSettings::default();
    assert_eq!(defaults.hotkey, HotkeyBinding::screenshot_stable_default());
    assert_eq!(defaults.hotkey, HotkeyBinding::screenshot_default());
    assert!(defaults.area_hotkey.is_none());
    assert!(defaults.window_hotkey.is_none());
    assert!(defaults.screen_hotkey.is_none());
    assert!(defaults.history_hotkey.is_none());
    assert!(HotkeyBinding::screenshot_area_default().is_none());
    assert!(HotkeyBinding::screenshot_window_default().is_none());
    assert!(HotkeyBinding::screenshot_screen_default().is_none());
    assert!(HotkeyBinding::screenshot_history_default().is_none());
    if cfg!(target_os = "macos") {
        assert_eq!(defaults.hotkey.key.as_ref().map(|key| key.code), Some(21));
        assert!(defaults.hotkey.modifiers.command.is_some());
        assert!(defaults.hotkey.modifiers.shift.is_some());
        assert_eq!(
            defaults.record_hotkey,
            Some(HotkeyBinding::screenshot_record_stable_default())
        );
        assert_eq!(
            defaults.record_hotkey,
            Some(HotkeyBinding::screenshot_record_default())
        );
        assert_eq!(
            defaults.text_hotkey,
            Some(HotkeyBinding::screenshot_text_stable_default())
        );
        assert_eq!(
            defaults.text_hotkey,
            Some(HotkeyBinding::screenshot_text_default())
        );
    } else {
        assert!(defaults.record_hotkey.is_none());
        assert_eq!(
            defaults.text_hotkey,
            Some(HotkeyBinding::screenshot_text_stable_default())
        );
        assert_eq!(
            defaults.text_hotkey,
            Some(HotkeyBinding::screenshot_text_default())
        );
    }

    // Resetting in a stable/non-Mac environment returns the same defaults.
    let mut reset = AppSettings {
        screenshots: defaults.clone(),
        ..AppSettings::default()
    };
    for slot in [
        HotkeySlot::Screenshot,
        HotkeySlot::ScreenshotArea,
        HotkeySlot::ScreenshotText,
        HotkeySlot::ScreenshotWindow,
        HotkeySlot::ScreenshotScreen,
        HotkeySlot::ScreenshotHistory,
        HotkeySlot::ScreenshotRecord,
    ] {
        slot.turn_off(&mut reset);
        slot.reset(&mut reset);
    }
    assert_eq!(reset.screenshots, defaults);
}

#[test]
#[cfg(all(target_os = "macos", hex_capture))]
fn dev_default_collision_waits_for_the_saved_shortcut_that_owns_the_chord() {
    let mut settings = AppSettings::default();
    let area_default = HotkeyBinding::screenshot_area_default().expect("dev area default");
    settings.dictation_hotkey = area_default.clone();
    settings.screenshots.area_hotkey = Some(area_default);
    settings.labs.screenshots = true;
    assert_eq!(settings.active_screenshot_area_hotkey(), None);
    assert_eq!(
        settings.dictation_hotkey,
        HotkeyBinding::screenshot_area_default().unwrap()
    );
    assert_eq!(
        settings.active_screenshot_hotkey(),
        Some(&settings.screenshots.hotkey)
    );

    let toolbar_default = HotkeyBinding::screenshot_default();
    settings.raw_dictation_hotkey = Some(toolbar_default);
    assert_eq!(settings.active_screenshot_hotkey(), None);
    assert_eq!(
        settings.raw_dictation_hotkey,
        Some(HotkeyBinding::screenshot_default())
    );
}
