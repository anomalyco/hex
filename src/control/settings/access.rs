//! The support and write contract shared by settings descriptions and writes.

use super::{ControlError, Key, managed, registry::needs};
use crate::labs::{Feature, Os};
use crate::policy::Policy;

pub(super) struct Environment<'a> {
    pub os: Os,
    pub dev_build: bool,
    pub policy: Policy,
    pub capability: &'a dyn Fn(&str) -> bool,
    pub feature_on_os: &'a dyn Fn(Feature) -> bool,
}

impl Environment<'static> {
    pub fn current() -> Self {
        Self {
            os: Os::CURRENT,
            dev_build: crate::dev_build::is_dev_build(),
            policy: Policy::current(),
            capability: &crate::rune_ui::capability,
            feature_on_os: &Feature::on_this_os,
        }
    }
}

pub(super) struct SettingAccess {
    pub supported: bool,
    pub writable: bool,
    pub refusal: Option<ControlError>,
}

pub(super) fn setting_access(key: &Key, env: &Environment<'_>) -> SettingAccess {
    let unsupported = unsupported(key, env);
    let supported = unsupported.is_none();
    let refusal = key.read_only.map(|why| {
        ControlError::new(
            "read-only",
            format!("`{}` can't be set here: {why}", key.key),
        )
    });
    let refusal = refusal
        .or_else(|| {
            env.policy
                .setting_lock(key.key)
                .map(|lock| managed(key.key, lock))
        })
        .or(unsupported);
    SettingAccess {
        supported,
        writable: refusal.is_none(),
        refusal,
    }
}

pub(super) fn check_write(key: &Key, env: &Environment<'_>) -> Result<(), ControlError> {
    match setting_access(key, env).refusal {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Recording keys, beyond still-image settings, including the shared
/// `screenshots.folder`.
fn recording_screenshot_key(name: &str) -> bool {
    name.starts_with("screenshots.record_")
        || name.starts_with("screenshots.export_")
        || matches!(
            name,
            "screenshots.scale_to_1x"
                | "screenshots.max_resolution"
                | "screenshots.frame_rate"
                | "screenshots.quality"
                | "screenshots.show_clicks"
                | "screenshots.show_shortcuts"
                | "screenshots.intro_seen"
        )
}

/// Why `name`'s screenshot or recording backend isn't available here: all
/// `screenshots.*` keys need a capture build; stills are macOS-only, while
/// screen recording keys and the shared folder work on every OS.
fn screenshot_setting_unsupported(name: &str, env: &Environment<'_>) -> Option<&'static str> {
    if !name.starts_with("screenshots.") {
        return None;
    }
    if name == "screenshots.folder" {
        return (!cfg!(hex_capture)).then_some("needs a capture build");
    }
    if recording_screenshot_key(name) {
        if !cfg!(hex_capture) {
            return Some("belongs to screen recording, which this build doesn't have");
        }
        let mac_only = matches!(
            name,
            "screenshots.record_camera"
                | "screenshots.record_camera_frame"
                | "screenshots.show_clicks"
                | "screenshots.show_shortcuts"
        );
        return (mac_only && env.os != Os::Macos)
            .then_some("belongs to the recording HUD and camera, which only macOS has");
    }
    if !cfg!(hex_capture) {
        return Some("belongs to screenshots, which this build doesn't have");
    }
    (env.os != Os::Macos).then_some("belongs to screenshots, which only macOS has")
}

fn unsupported(key: &Key, env: &Environment<'_>) -> Option<ControlError> {
    let name = key.key;
    if let Some(why) = screenshot_setting_unsupported(name, env) {
        return Some(ControlError::new("unsupported", format!("`{name}` {why}")));
    }
    let feature = Feature::for_settings_key(name);
    let why = if let Some(feature) = feature
        && !feature.audience().reaches(env.dev_build)
    {
        "belongs to a Labs feature that only dev builds have".to_owned()
    } else if let Some(feature) = feature
        && (name.starts_with("labs.")
            || matches!(
                name,
                "capture.replay_hotkey"
                    | "meetings.hotkey"
                    | "translate_hotkey"
                    | "translate_target"
                    | "translate_speak"
            ))
        && !(env.feature_on_os)(feature)
    {
        "belongs to a Labs feature this OS doesn't have".to_owned()
    } else if key.dev_build && !env.dev_build {
        "is only offered in dev builds".to_owned()
    } else if env.os != Os::Macos && name == "extra_dictation_hotkeys" {
        "belongs to Labs › More dictation shortcuts, which only macOS has".to_owned()
    } else {
        let capability = needs(name).filter(|name| !(env.capability)(name))?;
        if capability == "recording_options" {
            "is only offered on macOS: this OS's recorder uses fixed encoding and audio sources, \
             saves directly to screenshots.folder, and has no video editor"
                .to_owned()
        } else {
            format!("does nothing on this OS: it needs {capability}, which Hex has only elsewhere")
        }
    };
    Some(ControlError::new("unsupported", format!("`{name}` {why}")))
}

#[cfg(test)]
mod tests {
    use super::super::{AppSettings, describe, keys};
    use super::*;
    use crate::policy::Lock;

    fn capability(os: Os, name: &str) -> bool {
        match name {
            "calendar"
            | "dock_icon"
            | "screen_vocabulary"
            | "learn_from_corrections"
            | "meeting_import" => os == Os::Macos,
            "meeting_speaker_names" => os != Os::Linux,
            "meetings" | "keyboard_model_switching" => true,
            "fun" => os != Os::Windows,
            "typed_text" | "airpods_direct_capture" => os == Os::Linux,
            "app_model_switching" => os != Os::Linux,
            "listener_control" => os != Os::Macos,
            "share_shortcut" => os == Os::Windows,
            "recording_options" => os == Os::Macos,
            _ => panic!("add a capability fixture for {name}"),
        }
    }

    #[test]
    fn screenshot_options_are_offered_on_macos_in_every_build() {
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        let capabilities = |_: &str| true;
        let features = |feature: Feature| feature.oses().contains(&Os::Macos);
        for dev_build in [false, true] {
            let env = Environment {
                os: Os::Macos,
                dev_build,
                policy: Policy::default(),
                capability: &capabilities,
                feature_on_os: &features,
            };
            for name in [
                "screenshots.format",
                "screenshots.jpeg_quality",
                "screenshots.freeze_screen",
                "screenshots.timer_seconds",
                "screenshots.window_wallpaper",
                "screenshots.window_padding",
                "screenshots.window_shadow",
                "screenshots.copy_only",
                "screenshots.image_1x",
                "screenshots.text_hotkey",
                "screenshots.area_hotkey",
                "screenshots.window_hotkey",
                "screenshots.screen_hotkey",
                "screenshots.history_hotkey",
                "screenshots.history_enabled",
                "screenshots.history_days",
                "screenshots.cursor_info",
                "screenshots.hide_desktop_icons",
                "screenshots.toolbar_position",
                "screenshots.stack_corner",
                "screenshots.stack_order",
                "screenshots.save_file",
                "screenshots.copy_file",
                "screenshots.quick_access",
                "screenshots.confirm_delete",
                "screenshots.copy_closes",
                "screenshots.redaction_style",
                "screenshots.redaction_strength",
                "screenshots.dismiss_hint_shown",
                "screenshots.destination",
                "screenshots.record_save_file",
                "screenshots.record_quick_access",
                "screenshots.record_copy_file",
                "screenshots.record_open_editor",
            ] {
                let key = keys().find(|key| key.key == name).expect(name);
                assert!(!key.dev_build, "{name} is offered in every build");
                let described = describe(key, &json, &env);
                assert_eq!(
                    described.available,
                    cfg!(hex_capture),
                    "{name} availability"
                );
                assert_eq!(
                    check_write(key, &env).is_ok(),
                    cfg!(hex_capture),
                    "{name} writable"
                );
            }
            for name in ["screenshots.hotkey", "screenshots.record_hotkey"] {
                let key = keys().find(|key| key.key == name).expect(name);
                assert_eq!(check_write(key, &env).is_ok(), cfg!(hex_capture), "{name}");
            }
        }
    }

    #[test]
    fn capture_lab_is_offered_on_capture_builds_on_every_os() {
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        let capabilities = |_: &str| true;
        for os in [Os::Macos, Os::Windows, Os::Linux] {
            for dev_build in [false, true] {
                let features = |feature: Feature| {
                    if feature == Feature::Capture {
                        cfg!(hex_capture)
                    } else {
                        feature.oses().contains(&os)
                    }
                };
                let env = Environment {
                    os,
                    dev_build,
                    policy: Policy::default(),
                    capability: &capabilities,
                    feature_on_os: &features,
                };
                let capture = keys()
                    .find(|key| key.key == "labs.capture")
                    .expect("labs.capture");
                assert!(!capture.dev_build, "labs.capture is offered in every build");
                assert_eq!(
                    describe(capture, &json, &env).available,
                    cfg!(hex_capture),
                    "{os:?} dev={dev_build}"
                );
                assert_eq!(
                    check_write(capture, &env).is_ok(),
                    cfg!(hex_capture),
                    "{os:?} dev={dev_build}"
                );
                for name in ["screenshots.hotkey", "screenshots.format"] {
                    let key = keys().find(|key| key.key == name).expect(name);
                    let expected = cfg!(hex_capture) && os == Os::Macos;
                    assert_eq!(
                        describe(key, &json, &env).available,
                        expected,
                        "{os:?} dev={dev_build} {name}"
                    );
                    assert_eq!(
                        check_write(key, &env).is_ok(),
                        expected,
                        "{os:?} dev={dev_build} {name}"
                    );
                }
                for name in [
                    "labs.screenshots",
                    "labs.screen_recording",
                    "labs.screenshot_auto_close",
                    "labs.screenshot_copy_closes",
                    "labs.unified_capture",
                ] {
                    assert!(keys().all(|key| key.key != name), "{name}");
                }
            }
        }
    }

    #[test]
    fn every_key_describes_the_same_support_and_write_contract_in_every_environment() {
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        for os in [Os::Macos, Os::Windows, Os::Linux] {
            for dev_build in [false, true] {
                for session_features in [false, true] {
                    for policy in [
                        Policy::default(),
                        Policy::default()
                            .with(Lock::Labs)
                            .with(Lock::Meetings)
                            .with(Lock::Annotate),
                    ] {
                        let capabilities = |name: &str| {
                            capability(os, name)
                                && (name != "keyboard_model_switching" || session_features)
                        };
                        let features = |feature: Feature| {
                            feature.oses().contains(&os)
                                && (feature != Feature::Capture || cfg!(hex_capture))
                                && (!matches!(
                                    feature,
                                    Feature::AnnotateReplay | Feature::KeyboardModelSwitching
                                ) || session_features)
                        };
                        let env = Environment {
                            os,
                            dev_build,
                            policy,
                            capability: &capabilities,
                            feature_on_os: &features,
                        };
                        for key in keys() {
                            let described = describe(key, &json, &env);
                            let write = check_write(key, &env);
                            assert_eq!(
                                described.writable,
                                write.is_ok(),
                                "{}: {os:?}, dev={dev_build}",
                                key.key
                            );
                            let unlocked = Environment {
                                policy: Policy::default(),
                                ..env
                            };
                            assert_eq!(
                                described.available,
                                describe(key, &json, &unlocked).available,
                                "locks cannot change support: {}",
                                key.key
                            );
                            if !described.available {
                                assert!(!described.writable, "{}", key.key);
                            }
                            if key.read_only.is_some() {
                                assert_eq!(write.unwrap_err().code, "read-only");
                            }
                        }
                        for name in ["screenshots.hotkey", "extra_dictation_hotkeys"] {
                            let key = keys().find(|key| key.key == name).unwrap();
                            let expected = if name == "screenshots.hotkey" {
                                cfg!(hex_capture) && os == Os::Macos
                            } else {
                                os == Os::Macos
                            };
                            assert_eq!(describe(key, &json, &env).available, expected, "{name}");
                        }
                        for key in keys().filter(|key| {
                            key.key.starts_with("labs.")
                                || matches!(
                                    key.key,
                                    "capture.replay_hotkey"
                                        | "meetings.hotkey"
                                        | "translate_hotkey"
                                        | "translate_target"
                                        | "translate_speak"
                                )
                        }) {
                            if let Some(feature) = Feature::for_settings_key(key.key)
                                && (!features(feature) || !feature.audience().reaches(dev_build))
                            {
                                assert!(!describe(key, &json, &env).available, "{}", key.key);
                            }
                        }
                        let key = keys().find(|key| key.key == "meetings.enabled").unwrap();
                        let access = setting_access(key, &env);
                        assert!(access.supported);
                        assert_eq!(access.writable, policy.setting_lock(key.key).is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn screen_recording_settings_are_available_on_capture_builds_and_gate_the_portable_backend() {
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        for os in [Os::Macos, Os::Windows, Os::Linux] {
            let capabilities = |name: &str| capability(os, name);
            let features = |feature: Feature| {
                if feature == Feature::Capture {
                    cfg!(hex_capture)
                } else {
                    feature.oses().contains(&os)
                }
            };
            for dev_build in [false, true] {
                let env = Environment {
                    os,
                    dev_build,
                    policy: Policy::default(),
                    capability: &capabilities,
                    feature_on_os: &features,
                };
                let capture = keys()
                    .find(|key| key.key == "labs.capture")
                    .expect("labs.capture");
                assert_eq!(
                    describe(capture, &json, &env).available,
                    cfg!(hex_capture),
                    "{os:?} dev={dev_build}"
                );
                assert_eq!(
                    check_write(capture, &env).is_ok(),
                    cfg!(hex_capture),
                    "{os:?} dev={dev_build}"
                );
                // Available on every recording OS in every capture build.
                for name in [
                    "screenshots.record_hotkey",
                    "screenshots.folder",
                    "screenshots.record_microphone",
                    "screenshots.intro_seen",
                ] {
                    let key = keys().find(|key| key.key == name).expect(name);
                    let error = check_write(key, &env).err();
                    assert_eq!(
                        error.is_none(),
                        cfg!(hex_capture),
                        "{os:?} dev={dev_build} {name}: {error:?}"
                    );
                    assert_eq!(
                        describe(key, &json, &env).available,
                        cfg!(hex_capture),
                        "{name}"
                    );
                }
                // Delivery choices are offered on every recording OS in every
                // capture build.
                for name in [
                    "screenshots.record_save_file",
                    "screenshots.record_copy_file",
                ] {
                    let key = keys().find(|key| key.key == name).expect(name);
                    let write = check_write(key, &env);
                    assert_eq!(
                        write.is_ok(),
                        cfg!(hex_capture),
                        "{os:?} {name}: {:?}",
                        write.err().map(|error| error.message)
                    );
                    assert_eq!(
                        describe(key, &json, &env).available,
                        cfg!(hex_capture),
                        "{name}"
                    );
                }
                // macOS-only recording controls: encoding, audio sources and
                // editor/capture-kind options the portable backend lacks.
                for name in [
                    "screenshots.scale_to_1x",
                    "screenshots.max_resolution",
                    "screenshots.frame_rate",
                    "screenshots.quality",
                    "screenshots.record_codec",
                    "screenshots.export_size",
                    "screenshots.export_folder",
                    "screenshots.record_kind",
                    "screenshots.record_system_audio",
                    "screenshots.record_quick_access",
                    "screenshots.record_open_editor",
                    "screenshots.record_camera",
                    "screenshots.record_camera_frame",
                    "screenshots.show_clicks",
                    "screenshots.show_shortcuts",
                ] {
                    let key = keys().find(|key| key.key == name).expect(name);
                    let expected = cfg!(hex_capture) && os == Os::Macos;
                    let write = check_write(key, &env);
                    assert_eq!(
                        write.is_ok(),
                        expected,
                        "{os:?} dev={dev_build} {name}: {:?}",
                        write.err().map(|error| error.message)
                    );
                    assert_eq!(describe(key, &json, &env).available, expected, "{name}");
                }
                // Still-image options remain macOS-only, in capture builds.
                for name in [
                    "screenshots.hotkey",
                    "screenshots.area_hotkey",
                    "screenshots.format",
                    "screenshots.save_file",
                    "screenshots.copy_file",
                    "screenshots.quick_access",
                    "screenshots.confirm_delete",
                    "screenshots.copy_closes",
                    "screenshots.redaction_style",
                    "screenshots.redaction_strength",
                    "screenshots.destination",
                    "screenshots.history_enabled",
                ] {
                    let key = keys().find(|key| key.key == name).expect(name);
                    let expected = cfg!(hex_capture) && os == Os::Macos;
                    let write = check_write(key, &env);
                    assert_eq!(
                        write.is_ok(),
                        expected,
                        "{os:?} dev={dev_build} {name}: {:?}",
                        write.err().map(|error| error.message)
                    );
                    assert_eq!(describe(key, &json, &env).available, expected, "{name}");
                }
            }
        }
    }
}
