use super::*;

fn hidden_tile_visibility() -> ScreenshotSettings {
    ScreenshotSettings {
        show_clicks: false,
        show_shortcuts: false,
        ..ScreenshotSettings::default()
    }
}

#[test]
fn recording_hud_visibility_defaults_on_for_both_tiles() {
    for settings in [
        ScreenshotSettings::default(),
        ScreenshotSettings::stable_defaults(),
    ] {
        assert!(settings.show_clicks);
        assert!(settings.show_shortcuts);
    }
}

#[test]
fn recording_hud_visibility_loads_backward_compatibly_and_round_trips() {
    // Older files have none of these keys, so both tiles stay visible even
    // though effects still start off every take.
    let legacy: ScreenshotSettings = serde_json::from_str(r#"{"quality":"low"}"#).unwrap();
    assert_eq!(legacy.quality, RecordingQuality::Low);
    assert!(legacy.show_clicks);
    assert!(legacy.show_shortcuts);

    let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
    assert!(missing.show_clicks);
    assert!(missing.show_shortcuts);

    let custom = hidden_tile_visibility();
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(json["show_clicks"], false);
    assert_eq!(json["show_shortcuts"], false);
    assert_eq!(
        serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
        custom
    );
}

#[test]
fn visibility_preferences_never_serialize_click_or_key_capture_enabled_state() {
    let json = serde_json::to_value(ScreenshotSettings::default()).unwrap();
    assert_eq!(json["show_clicks"], true);
    assert_eq!(json["show_shortcuts"], true);
    for field in [
        "clicks_enabled",
        "keys_enabled",
        "click_capture",
        "key_capture",
        "show_clicks_enabled",
        "shortcuts_enabled",
    ] {
        assert!(json.get(field).is_none(), "{field}");
    }
}

#[test]
fn effective_settings_keep_hud_visibility_in_stable_and_reset_it_off_macos() {
    let saved = hidden_tile_visibility();
    for dev_build in [false, true] {
        let effective = effective_screenshot_settings(saved.clone(), dev_build);
        if cfg!(target_os = "macos") {
            assert!(!effective.show_clicks);
            assert!(!effective.show_shortcuts);
        } else {
            assert!(effective.show_clicks);
            assert!(effective.show_shortcuts);
        }
    }

    let still = saved.for_still();
    assert!(!still.show_clicks);
    assert!(!still.show_shortcuts);
}
